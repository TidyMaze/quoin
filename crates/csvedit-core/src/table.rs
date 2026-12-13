use crate::index::{Agg, CHUNK, Ctl, Delta, HEAD, Index, KCP, run_head, run_rest};
use std::collections::BTreeMap;
use std::sync::Mutex;
use crate::ops::Op;
use crate::store::Order;
use crate::parse::{parse, sniff};
use crate::types::*;
use crate::validate::{ParseError, decode_bytes, quick_utf8};
use memmap2::Mmap;
use std::borrow::Cow;
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::Arc;

/// (start, len) in bytes of the text. 64-bit: files may exceed 4 GiB.
pub type Span = (usize, usize);
const OWNED: u32 = 1 << 31;
/// File-backed tables at least this big are re-opened after a save (the replaced inode would otherwise stay pinned by the old
/// mapping, doubling disk use) and lose their undo history; smaller ones keep the old mapping and their history.
const REOPEN_AFTER_SAVE: u64 = 256 << 20;

/// A cell: either a byte range (raw text, quotes included) in the source text, or an edited value in the arena.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Cell { a: usize, b: u32 }
impl Cell {
    pub(crate) fn span(start: usize, len: usize) -> Cell { debug_assert!(len < OWNED as usize, "cell larger than 2 GiB"); Cell { a: start, b: len as u32 } }
    pub(crate) const EMPTY: Cell = Cell { a: 0, b: 0 };
    pub fn is_owned(&self) -> bool { self.b & OWNED != 0 }
    pub(crate) fn start(&self) -> usize { self.a }
    pub(crate) fn len(&self) -> usize { self.b as usize }
}
#[derive(Clone, Debug)]
pub struct Row { pub(crate) cells: Vec<Cell>, pub(crate) eol: Eol, pub(crate) pre: Option<Span> }

pub(crate) enum Source { Owned(String), Mmap { map: Arc<Mmap>, start: usize, valid: usize } }
impl Source {
    pub(crate) fn text_bytes(&self) -> &[u8] { self.text().as_bytes() }
    fn text(&self) -> &str {
        match self {
            Source::Owned(s) => s,
            // SAFETY: only built after the mapped bytes were validated as UTF-8. If another process
            // truncates/rewrites the file while mapped the usual mmap caveats apply (documented in API.md).
            // `valid` = length of the prefix already checked as UTF-8 (the whole text once indexing is complete).
            Source::Mmap { map, start, valid } => unsafe { std::str::from_utf8_unchecked(&map[*start..*start + *valid]) },
        }
    }
}

pub struct Table {
    pub(crate) src: Source,
    pub(crate) base: usize,
    pub(crate) arena: Vec<Box<str>>,
    pub(crate) rows: Vec<Row>,
    /// Compact index of the unedited file; `rows` is empty while this is Some (see `mat`).
    pub(crate) idx: Option<Index>,
    /// File-backed tables: edited rows by FILE row number (copy-on-write overlay; the mapping is never modified).
    pub(crate) edits: BTreeMap<usize, Row>,
    /// File-backed tables after a structural edit: view order as pieces of file rows and new rows.
    pub(crate) order: Option<Order>,
    /// File-backed tables: sorted view (see `store::Layer`).
    pub(crate) sorted: Option<crate::store::Layer>,
    pub(crate) cursor: Mutex<(usize, usize)>,
    /// Bytes read through the mapping since the resident pages were last dropped (see `note_read`).
    pub(crate) touched: AtomicUsize,
    /// The mapped file was truncated/replaced by another process: reads return nothing instead of faulting (see `check_disk`).
    pub(crate) changed: AtomicBool,
    pub(crate) calls: AtomicUsize,
    pub(crate) disk_now: AtomicU64,
    /// Bumped by every edit, undo, redo and materialization (stamp for prepared changes).
    pub(crate) edit_gen: u64,
    /// Declared unique key (see `Table::set_unique_key`).
    pub(crate) ukey: Option<crate::ukey::UKey>,
    pub(crate) file: Option<Arc<std::fs::File>>,
    pub(crate) ropts: Option<OpenOptions>,
    pub(crate) bg: Option<Bg>,
    pub(crate) dialect: Dialect,
    pub(crate) encoding: Encoding,
    pub(crate) default_eol: Eol,
    pub(crate) final_eol: Eol,
    pub(crate) tail: Option<Span>,
    pub(crate) allow: Allow,
    pub(crate) pre_errors: Vec<ParseError>,
    pub(crate) errors: Vec<ParseError>,
    pub(crate) error_total: usize,
    pub(crate) undo: Vec<Op>,
    pub(crate) redo: Vec<Op>,
    pub(crate) clean_depth: Option<usize>,
    pub(crate) ncols: usize,
    pub(crate) repaired: bool,
    pub(crate) lossy: bool,
}

/// Drop the resident pages of `[lo, hi)` of a read-only file mapping by re-mapping that range from the file (the only call that
/// lowers RSS on macOS; madvise(DONTNEED) does not). Contents are identical, so concurrent readers are unaffected.
#[cfg(unix)]
fn release_pages(map: &Mmap, file: &std::fs::File, lo: usize, hi: usize) {
    use std::os::fd::AsRawFd;
    // SAFETY: sysconf has no preconditions.
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(4096) as usize;
    let (a, b) = (lo.div_ceil(page) * page, hi / page * page);
    if b <= a { return }
    // SAFETY: [a, b) lies inside `map` (page aligned, hi <= len); MAP_FIXED replaces it with the same bytes of the same file.
    unsafe { libc::mmap(map.as_ptr().add(a) as *mut libc::c_void, b - a, libc::PROT_READ, libc::MAP_PRIVATE | libc::MAP_FIXED, file.as_raw_fd(), a as libc::off_t); }
}
/// A file that did not exist gets the mode a normal `File::create` would give it, not the temp file's 0600.
#[cfg(unix)]
fn default_mode(p: &Path) {
    use std::os::unix::fs::PermissionsExt;
    // SAFETY: umask only swaps the process mask; it is restored on the next line.
    let mask = unsafe { let m = libc::umask(0o022); libc::umask(m); m };
    let _ = std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o666 & !(mask as u32)));
}
#[cfg(not(unix))]
fn default_mode(_: &Path) {}
/// Free bytes on the filesystem of `dir` (None if unknown).
#[cfg(unix)]
fn free_space(dir: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    // SAFETY: valid NUL-terminated path, zeroed out-struct filled by statvfs.
    unsafe {
        let mut st: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(c.as_ptr(), &mut st) != 0 { return None }
        Some(st.f_bavail as u64 * st.f_frsize as u64)
    }
}
#[cfg(not(unix))]
fn free_space(_: &Path) -> Option<u64> { None }

#[cfg(not(unix))]
fn release_pages(_: &Mmap, _: &std::fs::File, _: usize, _: usize) {}

/// Background indexer handle.
pub(crate) struct Bg { rx: std::sync::Mutex<Receiver<Delta>>, cancel: Arc<AtomicBool>, scanned: Arc<AtomicUsize>, handle: Option<std::thread::JoinHandle<()>>, map: Arc<Mmap>, opts: OpenOptions }
impl Drop for Bg {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() { let _ = h.join(); }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum DiskState { Ok, Truncated { was: u64, now: u64 }, Grown { was: u64, now: u64 } }

/// Output of `Table::save_stream`, consumed by `save_finish`.
pub struct SaveTicket { tmp: tempfile::NamedTempFile, path: std::path::PathBuf, total: u64, undo_len: usize }

#[derive(Debug)]
#[non_exhaustive]
pub enum SaveError { DiskChanged, Errors(usize), Io(io::Error), Indexing, NoSpace { needed: u64, free: u64 }, Cancelled }
impl std::fmt::Display for SaveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SaveError::DiskChanged => write!(f, "the file changed on disk: refusing to save from a stale mapping"),
            SaveError::Errors(n) => write!(f, "refusing to save: {n} unresolved error(s); pick a repair action"),
            SaveError::Io(e) => write!(f, "{e}"),
            SaveError::Indexing => write!(f, "refusing to save while the file is still being indexed (wait_indexed first)"),
            SaveError::NoSpace { needed, free } => write!(f, "not enough free disk space to save: need about {} MB, {} MB free", needed / 1_000_000, free / 1_000_000),
            SaveError::Cancelled => write!(f, "save cancelled (original file untouched)"),
        }
    }
}
impl std::error::Error for SaveError {}
impl From<io::Error> for SaveError { fn from(e: io::Error) -> Self { SaveError::Io(e) } }

pub(crate) fn unquote<'a>(raw: &'a str, d: &Dialect) -> Cow<'a, str> {
    let q = match d.quote {
        Some(q) => q,
        None => return tsv_unescape(raw, d),
    };
    let b = raw.as_bytes();
    if b.first() != Some(&q) { return Cow::Borrowed(raw) }
    let bs = d.backslash;
    let mut out = String::with_capacity(raw.len());
    let (mut start, mut i) = (1, 1);
    while i < b.len() {
        let c = b[i];
        if c == q {
            if b.get(i + 1) == Some(&q) { out.push_str(&raw[start..i + 1]); i += 2; start = i; continue }
            if start == 1 && out.is_empty() && i == b.len() - 1 { return Cow::Borrowed(&raw[1..i]) }
            out.push_str(&raw[start..i]);
            out.push_str(&raw[i + 1..]);
            return Cow::Owned(out);
        } else if bs && c == b'\\' && i + 1 < b.len() && (b[i + 1] == q || b[i + 1] == b'\\') {
            out.push_str(&raw[start..i]);
            out.push(b[i + 1] as char);
            i += 2; start = i; continue;
        } else if bs && c == b'\\' { i += 2; continue }
        i += 1;
    }
    out.push_str(&raw[start.min(raw.len())..]);
    Cow::Owned(out)
}

fn tsv_unescape<'a>(raw: &'a str, d: &Dialect) -> Cow<'a, str> {
    if !d.tsv_escapes || !raw.contains('\\') { return Cow::Borrowed(raw) }
    let mut out = String::with_capacity(raw.len());
    let mut it = raw.chars();
    while let Some(c) = it.next() {
        if c != '\\' { out.push(c); continue }
        match it.next() {
            Some('t') => out.push('\t'), Some('n') => out.push('\n'), Some('r') => out.push('\r'), Some('\\') => out.push('\\'),
            Some(o) => { out.push('\\'); out.push(o) }
            None => out.push('\\'),
        }
    }
    Cow::Owned(out)
}

/// Minimal serialization of a value for the dialect.
pub(crate) fn serialize(value: &str, d: &Dialect, first: bool, single: bool, out: &mut String) {
    let delim = d.delim as char;
    match d.quote {
        None => {
            for ch in value.chars() {
                match ch {
                    '\\' if d.tsv_escapes => out.push_str("\\\\"),
                    '\t' if d.tsv_escapes => out.push_str("\\t"),
                    '\n' if d.tsv_escapes => out.push_str("\\n"),
                    '\r' if d.tsv_escapes => out.push_str("\\r"),
                    '\n' | '\r' => out.push(' '),
                    c if c == delim => out.push(' '),
                    c => out.push(c),
                }
            }
        }
        Some(q) => {
            let qc = q as char;
            let need = d.always_quote
                || (value.is_empty() && single)
                || value.chars().any(|c| c == delim || c == qc || c == '\n' || c == '\r')
                || (first && (value.starts_with('\u{FEFF}') || d.comment.is_some_and(|c| value.as_bytes().first() == Some(&c))));
            if !need { out.push_str(value); return }
            out.push(qc);
            for ch in value.chars() {
                if ch == qc { if d.backslash { out.push('\\') } else { out.push(qc) } }
                else if ch == '\\' && d.backslash { out.push('\\') }
                out.push(ch);
            }
            out.push(qc);
        }
    }
}

/// Resident-page budget of random/sequential reads through the mapping: after this many bytes read, every resident page of the
/// mapping is dropped (it stays in the page cache), so the process RSS stays near this figure whatever the file size and access pattern.
const RELEASE_EVERY: usize = 96 << 20;

impl Table {
    /// Account `n` bytes read from the mapped file; drops the resident pages when the budget is used up.
    pub(crate) fn note_read(&self, n: usize) {
        if self.touched.fetch_add(n, Ordering::Relaxed) + n >= RELEASE_EVERY && self.touched.swap(0, Ordering::Relaxed) >= RELEASE_EVERY
            && let (Source::Mmap { map, .. }, Some(f)) = (&self.src, &self.file) { release_pages(map, f, 0, map.len()) }
    }

    fn with_ext_defaults(path: &Path, opts: &OpenOptions) -> OpenOptions {
        let mut o = opts.clone();
        if o.delimiter.is_none() && !o.sniff {
            match path.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref() {
                Some("csv") => o.delimiter = Some(b','),
                Some("tsv") | Some("tab") => { o.delimiter = Some(b'\t'); o.quote = None }
                _ => {}
            }
        }
        o
    }

    /// Open a file (memory-mapped when UTF-8) and wait until the whole index is built and validated.
    /// `.csv`/`.tsv`/`.tab` extensions declare comma/TAB (TSV = no quoting).
    pub fn open(path: &Path, opts: &OpenOptions) -> Result<Table, OpenError> {
        let mut t = Table::open_lazy(path, opts)?;
        t.wait_indexed();
        Ok(t)
    }

    /// Open a file and return as soon as the first screen is parsed; the full row index and the strict validation run in a
    /// background thread (see `poll`, `wait_indexed`, `index_progress`). While indexing the table is read-only and
    /// `nrows()`/`errors()` grow as chunks complete. Non-UTF-8 / UTF-16 files are decoded synchronously (as `open`).
    pub fn open_lazy(path: &Path, opts: &OpenOptions) -> Result<Table, OpenError> {
        let file = std::fs::File::open(path)?;
        let len = file.metadata()?.len();
        let o = Table::with_ext_defaults(path, opts);
        if len == 0 { return Table::from_bytes(Vec::new(), &o) }
        // SAFETY: read-only mapping; see Source::text.
        let map = Arc::new(unsafe { Mmap::map(&file)? });
        Table::build_lazy(map, Arc::new(file), &o)
    }

    pub fn from_bytes(bytes: Vec<u8>, opts: &OpenOptions) -> Result<Table, OpenError> {
        Table::build(Input::Vec(bytes), opts)
    }

    /// Test hook: build with the parallel indexer cut into `chunk`-byte chunks (small chunks stress the quote fix-up).
    #[doc(hidden)]
    pub fn from_bytes_chunked(bytes: Vec<u8>, opts: &OpenOptions, chunk: usize, k: usize) -> Result<Table, OpenError> {
        let ok = quick_utf8(&bytes, opts.encoding).filter(|&(_, bom)| std::str::from_utf8(&bytes[bom..]).is_ok());
        let Some((enc, bom)) = ok else { return Table::build(Input::Vec(bytes), opts) };
        let text = String::from_utf8(bytes[bom..].to_vec()).expect("validated");
        let dialect = Table::resolve_dialect(opts, text.as_bytes())?;
        let mut agg = Agg::new(&dialect, opts.allow, bom, k);
        let mut deltas = vec![run_head(text.as_bytes(), &dialect, opts.allow, &mut agg, chunk.max(1))];
        let (cancel, scanned) = (AtomicBool::new(false), AtomicUsize::new(0));
        run_rest(text.as_bytes(), &mut agg, chunk.max(1), &Ctl { cancel: &cancel, scanned: &scanned, release: &|_, _| {} }, &mut |d| { deltas.push(d); true });
        let mut t = Table::shell(Source::Owned(text), bom, dialect, enc, opts.allow, k.max(1));
        for d in deltas { t.apply_delta(d) }
        Ok(t)
    }

    fn resolve_dialect(opts: &OpenOptions, text_bytes: &[u8]) -> Result<Dialect, OpenError> {
        let delim = match (opts.delimiter, opts.sniff) {
            (Some(d), _) => d,
            (None, true) => sniff(text_bytes),
            (None, false) => return Err(OpenError::DelimiterUnconfirmed { proposed: sniff(text_bytes) }),
        };
        Ok(Dialect { delim, quote: opts.quote, backslash: opts.backslash && opts.quote.is_some(), tsv_escapes: opts.tsv_escapes,
            comment: opts.comment, header: opts.header, always_quote: false })
    }

    /// Empty indexed table, filled by `apply_delta`.
    fn shell(src: Source, bom: usize, dialect: Dialect, encoding: Encoding, allow: Allow, k: usize) -> Table {
        Table { src, base: bom, arena: vec![], rows: vec![], idx: Some(Index { k, ..Index::default() }), edits: BTreeMap::new(), order: None, sorted: None, cursor: Mutex::new((0, 0)), touched: AtomicUsize::new(0), changed: AtomicBool::new(false), calls: AtomicUsize::new(0), disk_now: AtomicU64::new(0), edit_gen: 0, ukey: None, file: None, ropts: None, bg: None, dialect, encoding, default_eol: Eol::Lf, final_eol: Eol::None,
            tail: None, allow, pre_errors: vec![], errors: vec![], error_total: 0, undo: vec![], redo: vec![], clean_depth: Some(0), ncols: 0, repaired: false, lossy: false }
    }

    fn build_lazy(map: Arc<Mmap>, file: Arc<std::fs::File>, opts: &OpenOptions) -> Result<Table, OpenError> {
        let Some((enc, bom)) = quick_utf8(&map, opts.encoding) else { return Table::build(Input::Mapped(map), opts) };
        let text: &[u8] = &map[bom..];
        let dialect = Table::resolve_dialect(opts, text)?;
        let mut agg = Agg::new(&dialect, opts.allow, bom, KCP);
        let head = run_head(text, &dialect, opts.allow, &mut agg, HEAD);
        if head.invalid { return Table::build(Input::Mapped(map), opts) }
        let mut t = Table::shell(Source::Mmap { map: map.clone(), start: bom, valid: 0 }, bom, dialect.clone(), enc, opts.allow, KCP);
        t.file = Some(file.clone());
        t.ropts = Some(opts.clone());
        t.apply_delta(head);
        release_pages(&map, &file, bom, bom + t.idx.as_ref().map_or(0, |i| i.bytes_done));
        if t.idx.as_ref().is_some_and(|i| !i.complete) {
            let (tx, rx) = channel();
            let (cancel, scanned) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicUsize::new(0)));
            let (m2, c2, s2, file2) = (map.clone(), cancel.clone(), scanned.clone(), file.clone());
            let handle = std::thread::Builder::new().name("csvedit-index".into()).spawn(move || {
                let text: &[u8] = &m2[bom..];
                // Scanned pages are dropped from the resident set (they stay in the page cache): RSS stays far below the file size.
                let release = |lo: usize, hi: usize| release_pages(&m2, &file2, bom + lo, bom + hi);
                run_rest(text, &mut agg, CHUNK, &Ctl { cancel: &c2, scanned: &s2, release: &release }, &mut |d| tx.send(d).is_ok());
            }).map_err(OpenError::Io)?;
            t.bg = Some(Bg { rx: std::sync::Mutex::new(rx), cancel, scanned, handle: Some(handle), map, opts: opts.clone() });
        }
        Ok(t)
    }

    pub(crate) fn apply_delta(&mut self, d: Delta) {
        let idx = self.idx.as_mut().expect("indexed table");
        idx.cps.extend_from_slice(&d.cps);
        idx.nrows += d.nrows;
        idx.rows_end = d.rows_end;
        idx.eol_counts = d.eol_counts;
        idx.comments = d.comments;
        idx.bytes_done = idx.bytes_done.max(d.end);
        self.errors.extend(d.errors);
        self.error_total += d.error_total;
        idx.ncols = idx.ncols.max(d.ncols);
        self.ncols = self.ncols.max(d.ncols);
        if let Source::Mmap { valid, .. } = &mut self.src { *valid = idx.bytes_done }
        if let Some(f) = d.done {
            idx.complete = true;
            self.default_eol = f.default_eol;
            self.final_eol = f.final_eol;
            self.tail = f.tail;
            self.bg = None;
        }
    }

    /// Merge the chunks the background indexer has finished. Returns true if anything changed. Cheap; call from a UI tick.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        while let Some(Ok(msg)) = self.bg.as_ref().map(|b| b.rx.lock().unwrap().try_recv()) {
            changed = true;
            if msg.invalid { self.reload_lossy(); return true }
            self.apply_delta(msg);
        }
        changed
    }

    /// Block until the index is complete (or the file turned out not to be valid UTF-8 and was reloaded lossily).
    pub fn wait_indexed(&mut self) {
        while self.bg.is_some() {
            let got = self.bg.as_ref().unwrap().rx.lock().unwrap().recv();
            let msg = match got { Ok(d) => d, Err(_) => { self.bg = None; break } };
            if msg.invalid { self.reload_lossy(); return }
            self.apply_delta(msg);
        }
    }

    /// Invalid UTF-8 found by the background pass: rebuild like the sequential path (lossy decode, errors listed).
    fn reload_lossy(&mut self) {
        let Some(bg) = self.bg.take() else { return };
        let (map, opts) = (bg.map.clone(), bg.opts.clone());
        drop(bg);
        *self = Table::build(Input::Mapped(map), &opts).expect("options already accepted once");
    }

    pub fn is_indexing(&self) -> bool { self.idx.as_ref().is_some_and(|i| !i.complete) }

    pub fn index_progress(&self) -> IndexProgress {
        let total = self.base_text_len();
        match &self.idx {
            Some(i) if !i.complete => IndexProgress { bytes_done: self.bg.as_ref().map_or(i.bytes_done, |b| b.scanned.load(Ordering::Relaxed).max(i.bytes_done)), bytes_total: total, rows: i.nrows, errors: self.error_total, done: false },
            _ => IndexProgress { bytes_done: total, bytes_total: total, rows: self.nrows(), errors: self.error_total, done: true },
        }
    }
    fn base_text_len(&self) -> usize { match &self.src { Source::Owned(s) => s.len(), Source::Mmap { map, start, .. } => map.len() - start } }

    fn build(input: Input, opts: &OpenOptions) -> Result<Table, OpenError> {
        let bytes: &[u8] = match &input { Input::Mapped(m) => m, Input::Vec(v) => v };
        let dec = decode_bytes(bytes, opts.encoding);
        let text_bytes: &[u8] = match &dec.text { Some(s) => s.as_bytes(), None => &bytes[dec.bom_len..] };
        let dialect = Table::resolve_dialect(opts, text_bytes)?;
        let parsed = parse(text_bytes, &dialect, usize::MAX);
        let encoding = dec.encoding;
        let bom_len = dec.bom_len;
        let lossy = dec.lossy;
        let pre_errors = dec.errors;
        let src = match (dec.text, input) {
            (Some(s), _) => Source::Owned(s),
            (None, Input::Mapped(map)) => { let valid = map.len() - bom_len; Source::Mmap { map, start: bom_len, valid } }
            (None, Input::Vec(v)) => Source::Owned(String::from_utf8(v[bom_len..].to_vec()).expect("validated")),
        };
        let base = if matches!(encoding, Encoding::Utf8 | Encoding::Utf8Bom) { bom_len } else { 0 };
        let mut counts = [0usize; 3];
        for r in &parsed.rows { match r.eol { Eol::Lf => counts[0] += 1, Eol::CrLf => counts[1] += 1, Eol::Cr => counts[2] += 1, Eol::None => {} } }
        let default_eol = if counts[1] > counts[0] && counts[1] >= counts[2] { Eol::CrLf } else if counts[2] > counts[0] { Eol::Cr } else { Eol::Lf };
        let final_eol = parsed.rows.last().map(|r| r.eol).unwrap_or(Eol::None);
        let mut t = Table { src, base, arena: vec![], rows: parsed.rows, idx: None, edits: BTreeMap::new(), order: None, sorted: None, cursor: Mutex::new((0, 0)), touched: AtomicUsize::new(0), changed: AtomicBool::new(false), calls: AtomicUsize::new(0), disk_now: AtomicU64::new(0), edit_gen: 0, ukey: None, file: None, ropts: None, bg: None, dialect, encoding, default_eol, final_eol, tail: parsed.tail,
            allow: opts.allow, pre_errors, errors: vec![], error_total: 0, undo: vec![], redo: vec![], clean_depth: Some(0), ncols: 0,
            repaired: false, lossy, };
        t.recompute_cols();
        t.revalidate();
        Ok(t)
    }

    pub fn from_rows(rows: Vec<Vec<String>>, dialect: Dialect) -> Table {
        let mut t = Table { src: Source::Owned(String::new()), base: 0, arena: vec![], rows: vec![], idx: None, edits: BTreeMap::new(), order: None, sorted: None, cursor: Mutex::new((0, 0)), touched: AtomicUsize::new(0), changed: AtomicBool::new(false), calls: AtomicUsize::new(0), disk_now: AtomicU64::new(0), edit_gen: 0, ukey: None, file: None, ropts: None, bg: None, dialect, encoding: Encoding::Utf8, default_eol: Eol::Lf,
            final_eol: Eol::Lf, tail: None, allow: Allow::default(), pre_errors: vec![], errors: vec![], error_total: 0, undo: vec![], redo: vec![],
            clean_depth: Some(0), ncols: 0, repaired: false, lossy: false };
        for r in rows {
            let cells = r.iter().map(|v| t.owned(v)).collect();
            t.rows.push(Row { cells, eol: Eol::Lf, pre: None });
        }
        t.recompute_cols();
        t
    }

    pub(crate) fn owned(&mut self, v: &str) -> Cell {
        self.arena.push(v.into());
        Cell { a: self.arena.len() - 1, b: OWNED }
    }
    pub(crate) fn recompute_cols(&mut self) {
        if let Some(i) = &self.idx {
            let w = self.edits.values().map(|r| r.cells.len()).chain(self.order.iter().flat_map(|o| o.pieces.iter().filter_map(|p| match p { crate::store::Piece::New(r) => Some(r.cells.len()), _ => None }))).max().unwrap_or(0);
            let file_rows = self.order.as_ref().is_none_or(|o| o.pieces.iter().any(|p| matches!(p, crate::store::Piece::File { .. })));
            self.ncols = if file_rows { i.ncols.max(w) } else { w };
            return;
        }
        self.ncols = self.rows.iter().map(|r| r.cells.len()).max().unwrap_or(0) }

    // ---- read access ----
    pub fn text(&self) -> &str { self.src.text() }
    pub fn ncols(&self) -> usize { self.ncols }
    pub fn dialect(&self) -> &Dialect { &self.dialect }
    pub fn encoding(&self) -> Encoding { self.encoding }
    pub fn default_eol(&self) -> Eol { self.default_eol }
    pub fn allow(&self) -> Allow { self.allow }
    pub fn header_rows(&self) -> usize { if self.dialect.header && self.nrows() > 0 { 1 } else { 0 } }
    pub fn is_dirty(&self) -> bool { Some(self.undo.len()) != self.clean_depth }
    pub fn is_lossy(&self) -> bool { self.lossy }
    /// Number of comment lines kept outside the grid (comment option).
    pub fn comment_lines(&self) -> usize {
        if let Some(i) = &self.idx { return i.comments }
        let t = self.text();
        let cnt = |s: Span| { let sl = &t.as_bytes()[s.0..s.0 + s.1]; let mut n = 0; let mut i = 0; while i < sl.len() { n += 1; i += crate::parse::line_end(&sl[i..], 0) } n };
        self.rows.iter().filter_map(|r| r.pre).chain(self.tail).map(cnt).sum()
    }
    pub fn eol_counts(&self) -> [usize; 3] {
        if let Some(i) = &self.idx { return i.eol_counts }
        let mut c = [0; 3];
        for r in &self.rows { match r.eol { Eol::Lf => c[0] += 1, Eol::CrLf => c[1] += 1, Eol::Cr => c[2] += 1, _ => {} } }
        c
    }
    pub fn has_final_newline(&self) -> bool { self.final_eol != Eol::None }
    /// STRICT, or LENIENT(feature,...) including dialect-level opt-ins.
    pub fn mode_label(&self) -> String {
        let mut f: Vec<&str> = self.allow.names();
        if self.dialect.backslash { f.push("backslash") }
        if self.dialect.comment.is_some() { f.push("comments") }
        if self.dialect.tsv_escapes { f.push("tsv-escapes") }
        if f.is_empty() { "STRICT".into() } else { format!("LENIENT({})", f.join(",")) }
    }

    /// Byte range (in `text()`) of the raw text of an unedited cell; None if edited/missing.
    pub fn cell_range(&self, r: usize, c: usize) -> Option<(usize, usize)> {
        let cell = self.cell_at(r, c)?;
        if cell.is_owned() { None } else { Some((cell.a, cell.a + cell.b as usize)) }
    }
    pub(crate) fn raw_of(&self, cell: Cell) -> &str {
        if cell.is_owned() { &self.arena[cell.a] } else { &self.src.text()[cell.a..cell.a + cell.b as usize] }
    }
    pub(crate) fn value_of(&self, cell: Cell) -> Cow<'_, str> {
        if cell.is_owned() { Cow::Borrowed(&self.arena[cell.a]) } else { unquote(self.raw_of(cell), &self.dialect) }
    }
    /// Cell value (unquoted/unescaped); "" when the row is shorter.
    pub fn get(&self, r: usize, c: usize) -> Cow<'_, str> {
        match self.cell_at(r, c) { Some(cell) => self.value_of(cell), None => Cow::Borrowed("") }
    }
    /// Raw text of a cell as in the file ("" if missing or edited-then-unserialized value).
    pub fn raw(&self, r: usize, c: usize) -> &str {
        match self.cell_at(r, c) { Some(cell) => self.raw_of(cell), None => "" }
    }
    pub fn header_names(&self) -> Vec<String> {
        if self.header_rows() == 0 { (1..=self.ncols).map(|i| format!("col{i}")).collect() }
        else { (0..self.ncols).map(|c| self.get(0, c).into_owned()).collect() }
    }

    // ---- write ----
    fn push_cell(&self, buf: &mut String, cell: Cell, first: bool, single: bool, target: Option<&Dialect>) {
        let d = target.unwrap_or(&self.dialect);
        if target.is_none() && !cell.is_owned() {
            let raw = self.raw_of(cell);
            let bad_first = first && d.quote.is_some() && d.comment.is_some_and(|c| raw.as_bytes().first() == Some(&c));
            if !bad_first { buf.push_str(raw); return }
        }
        serialize(&self.value_of(cell), d, first, single, buf);
    }

    /// Serialize the table (unchecked: writes even when errors remain; use `save` for the guarded path).
    pub fn write_to<W: Write + ?Sized>(&self, w: &mut W) -> io::Result<()> { self.write_inner(w, None) }

    /// Re-serialize every cell in another dialect (convert).
    pub fn write_as<W: Write + ?Sized>(&self, w: &mut W, target: &Dialect) -> io::Result<()> { self.write_inner(w, Some(target)) }

    fn write_inner<W: Write + ?Sized>(&self, w: &mut W, target: Option<&Dialect>) -> io::Result<()> { self.write_view(w, target, &mut |_| true) }

    /// Run of unedited, contiguous FILE rows starting at view row `v` that can be copied verbatim: (first file row, count).
    /// The file's last row is never part of a run (its line ending depends on what follows it).
    fn verbatim_run(&self, v: usize) -> Option<(usize, usize)> {
        if self.sorted.is_some() { return None }
        let idx = self.idx.as_ref()?;
        let (fr, remaining) = match &self.order {
            None => (v, idx.nrows.checked_sub(v)?),
            Some(o) => { let (pi, off) = o.find(v)?; match &o.pieces[pi] { crate::store::Piece::File { start, len } => (start + off, len - off), _ => return None } }
        };
        let mut n = remaining.min(idx.nrows - fr);
        if let Some((&e, _)) = self.edits.range(fr..fr + n).next() { n = e - fr }
        if fr + n >= idx.nrows { n = idx.nrows - 1 - fr.min(idx.nrows - 1); if fr >= idx.nrows - 1 { return None } }
        (n > 0).then_some((fr, n))
    }

    /// Serialize the view. File-backed tables copy untouched row ranges verbatim from the mapping (byte-exact, no per-cell work);
    /// `progress(bytes_copied_so_far)` returning false aborts with `ErrorKind::Interrupted`.
    fn write_view<W: Write + ?Sized>(&self, w: &mut W, target: Option<&Dialect>, progress: &mut dyn FnMut(u64) -> bool) -> io::Result<()> {
        let d = target.unwrap_or(&self.dialect);
        w.write_all(self.encoding.bom())?;
        let mut buf = String::with_capacity(1 << 17);
        let text = self.src.text();
        let n = self.nrows();
        let last = n.wrapping_sub(1);
        let verbatim = target.is_none() && self.idx.is_some() && matches!(self.encoding, Encoding::Utf8 | Encoding::Utf8Bom);
        let mut scratch = Row { cells: vec![], eol: Eol::None, pre: None };
        let (mut i, mut done) = (0usize, 0u64);
        while i < n {
            if verbatim && let Some((fr, cnt)) = self.verbatim_run(i) {
                let (Some(a), Some(b)) = (self.row_start(fr), self.row_start(fr + cnt)) else { return Err(io::Error::other("file changed on disk while saving")) };
                self.flush(w, &buf)?;
                buf.clear();
                let bytes = self.src.text_bytes();
                let mut p = a;
                while p < b {
                    let q = (p + (8 << 20)).min(b);
                    w.write_all(&bytes[p..q])?;
                    if let (Source::Mmap { map, start, .. }, Some(f)) = (&self.src, &self.file) { release_pages(map, f, start + p, start + q) }
                    done += (q - p) as u64;
                    if !progress(done) { return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled")) }
                    p = q;
                }
                i += cnt;
                continue;
            }
            let row = self.row_ref(i, &mut scratch);
            if let Some((s, l)) = row.pre { buf.push_str(&text[s..s + l]) }
            let single = row.cells.len() == 1;
            let row_start = buf.len();
            for (j, &c) in row.cells.iter().enumerate() {
                if j > 0 { buf.push(d.delim as char) }
                self.push_cell(&mut buf, c, j == 0, single, target);
            }
            let eol = if i == last && self.tail.is_none() { self.final_eol } else if row.eol == Eol::None { self.default_eol } else { row.eol };
            // an empty last record without terminator would vanish: give it one
            let eol = if eol == Eol::None && buf.len() == row_start { self.default_eol } else { eol };
            buf.push_str(eol.as_str());
            if buf.len() >= 1 << 16 { self.flush(w, &buf)?; buf.clear() }
            i += 1;
        }
        if let Some((s, l)) = self.tail { buf.push_str(&text[s..s + l]) }
        self.flush(w, &buf)
    }

    fn flush<W: Write + ?Sized>(&self, w: &mut W, s: &str) -> io::Result<()> {
        match self.encoding {
            Encoding::Utf8 | Encoding::Utf8Bom => w.write_all(s.as_bytes()),
            e => {
                let mut out = Vec::with_capacity(s.len() * 2);
                for u in s.encode_utf16() { out.extend_from_slice(&if e == Encoding::Utf16Le { u.to_le_bytes() } else { u.to_be_bytes() }) }
                w.write_all(&out)
            }
        }
    }

    /// Write only `rows` (indices) and `cols` (None = all), raw cells kept as in the file. Every record is terminated.
    pub fn write_subset<W: Write + ?Sized>(&self, w: &mut W, rows: &[usize], cols: Option<&[usize]>) -> io::Result<()> {
        w.write_all(self.encoding.bom())?;
        let mut buf = String::with_capacity(1 << 17);
        let d = &self.dialect;
        let mut scratch = Row { cells: vec![], eol: Eol::None, pre: None };
        for &ri in rows {
            let row = self.row_ref(ri, &mut scratch);
            let n = cols.map_or(row.cells.len(), |c| c.len());
            let mut first = true;
            for k in 0..n {
                let ci = cols.map_or(k, |c| c[k]);
                if !first { buf.push(d.delim as char) }
                match row.cells.get(ci) { Some(&c) => self.push_cell(&mut buf, c, first, n == 1, None), None => { if n == 1 && d.quote.is_some() { buf.push_str("\"\"") } } }
                first = false;
            }
            buf.push_str(if row.eol == Eol::None { self.default_eol } else { row.eol }.as_str());
            if buf.len() >= 1 << 16 { self.flush(w, &buf)?; buf.clear() }
        }
        self.flush(w, &buf)
    }

    pub fn to_bytes(&self) -> Vec<u8> { let mut v = Vec::new(); self.write_to(&mut v).unwrap(); v }

    /// Atomic save (temp file in the same directory + rename). Refused while errors remain or the index is still being built.
    pub fn save(&mut self, path: &Path) -> Result<(), SaveError> { self.save_with(path, &mut |_, _| true) }

    /// Streaming save: untouched row ranges of a file-backed table are copied verbatim, edited rows are serialized, all into a temp
    /// file next to `path`, then renamed over it. Free disk space is checked first (`SaveError::NoSpace`). `progress(done, total)`
    /// (bytes) returning false cancels (`SaveError::Cancelled`, temp file removed, original untouched). After a successful save of a
    /// file-backed table the new file is re-opened lazily and the undo history is cleared (the old mapping is released).
    pub fn save_with(&mut self, path: &Path, progress: &mut dyn FnMut(u64, u64) -> bool) -> Result<(), SaveError> {
        let ticket = self.save_stream(path, progress)?;
        self.save_finish(ticket)
    }

    /// First half of a save, `&self`: checks, then streams the whole new file into a temp file next to `path` (no rename yet). Run it
    /// under a READ lock in a job: the grid keeps painting, `progress(done, total)` returning false cancels (`SaveError::Cancelled`).
    /// Edit nothing between this and `save_finish` (the ticket is refused if the undo history moved).
    pub fn save_stream(&self, path: &Path, progress: &mut dyn FnMut(u64, u64) -> bool) -> Result<SaveTicket, SaveError> {
        if self.check_disk() { return Err(SaveError::DiskChanged) }
        if self.is_indexing() { return Err(SaveError::Indexing) }
        if !self.errors.is_empty() { return Err(SaveError::Errors(self.error_total)) }
        let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let total = self.base_text_len() as u64;
        if let Some(free) = free_space(dir) && free < total + (64 << 20) { return Err(SaveError::NoSpace { needed: total + (64 << 20), free }) }
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        {
            let mut bw = io::BufWriter::with_capacity(1 << 20, &mut tmp);
            match self.write_view(&mut bw, None, &mut |n| progress(n, total)) {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => return Err(SaveError::Cancelled),
                r => r?,
            }
            bw.flush()?;
        }
        // the replacement keeps the mode of the file it replaces (a temp file is 0600)
        match std::fs::metadata(path) {
            Ok(m) => { let _ = std::fs::set_permissions(tmp.path(), m.permissions()); }
            Err(_) => default_mode(tmp.path()),
        }
        Ok(SaveTicket { tmp, path: path.to_path_buf(), total, undo_len: self.undo.len() })
    }

    /// Second half (short, `&mut self`): atomic rename, clean flag, lazy re-open of big files. Dropping the ticket instead removes the temp file.
    pub fn save_finish(&mut self, t: SaveTicket) -> Result<(), SaveError> {
        if t.undo_len != self.undo.len() { return Err(SaveError::Io(io::Error::other("the table changed while it was being saved; save again"))) }
        t.tmp.persist(&t.path).map_err(|e| e.error)?;
        self.clean_depth = Some(self.undo.len());
        if self.idx.is_some() && t.total >= REOPEN_AFTER_SAVE && let Some(mut o) = self.ropts.clone() {
            o.header = self.dialect.header;
            *self = Table::open_lazy(&t.path, &o).map_err(|e| match e { OpenError::Io(e) => SaveError::Io(e), e => SaveError::Io(io::Error::other(e.to_string())) })?;
        }
        Ok(())
    }

    /// Drop the resident pages of view rows `r0..r1` of a file-backed table (no-op otherwise). Thread-safe; call it every few MB
    /// of a scan done with `get`. (Core's own scans already do this through `note_read`.)
    pub fn release_rows(&self, r0: usize, r1: usize) {
        if self.order.is_some() || self.sorted.is_some() { return }
        let (Source::Mmap { map, start, .. }, Some(f)) = (&self.src, &self.file) else { return };
        let Some(a) = self.row_start(r0) else { return };
        let b = self.row_start(r1).unwrap_or(self.src.text_bytes().len());
        release_pages(map, f, start + a, start + b);
    }

    /// True when the mapped file was truncated, grown or replaced by another process since it was opened. Cheap (one fstat); call it
    /// from a UI tick. After this returns true every read returns nothing (empty cells), never faults; the table keeps what it has
    /// in memory but should be closed and re-opened.
    pub fn check_disk(&self) -> bool {
        if self.changed.load(Ordering::Relaxed) { return true }
        if let (Source::Mmap { map, .. }, Some(f)) = (&self.src, &self.file) {
            let now = f.metadata().map(|m| m.len()).unwrap_or(0);
            if now as usize != map.len() { self.disk_now.store(now, Ordering::Relaxed); self.changed.store(true, Ordering::Relaxed); }
        }
        self.changed.load(Ordering::Relaxed)
    }
    /// Sticky: once the mapped file differs from what was opened it stays `Truncated`/`Grown` (even if the bytes are restored): show a
    /// banner, stop editing, re-open. Edits, `save_stream` and `sort_perm` return `DiskChanged`; plain reads return empty cells.
    pub fn disk_state(&self) -> DiskState {
        if !self.check_disk() { return DiskState::Ok }
        let was = match &self.src { Source::Mmap { map, .. } => map.len() as u64, _ => 0 };
        let now = self.disk_now.load(Ordering::Relaxed);
        if now < was { DiskState::Truncated { was, now } } else { DiskState::Grown { was, now } }
    }
    pub fn changed_on_disk(&self) -> bool { self.changed.load(Ordering::Relaxed) }

    /// Sniffed delimiter (a hint only; never applied silently).
    pub fn sniff_delimiter(&self) -> u8 { sniff(self.src.text_bytes()) }

    pub fn errors(&self) -> &[ParseError] { &self.errors }
    pub fn error_count(&self) -> usize { self.error_total }
    /// Read-only view while errors remain: edit ops return `EditError::ReadOnly`.
    pub fn is_read_only(&self) -> bool { self.is_indexing() || !self.errors.is_empty() }
}

pub(crate) enum Input { Mapped(Arc<Mmap>), Vec(Vec<u8>) }

