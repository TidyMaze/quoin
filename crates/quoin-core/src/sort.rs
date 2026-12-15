//! Sorting as a permutation: stable, multi-key, parallel key extraction, cancellable, bounded memory.
//!
//! Every key is encoded as bytes whose memcmp order is the requested order (descending = inverted bytes; numeric non-numbers always
//! last), concatenated per row: one comparison function whatever the keys, and records that can be spilled to disk. Rows are cut
//! into runs of at most `mem_budget` bytes; one run = sorted in memory (stable, rayon) and, when there is more than one run,
//! written to a temp file; runs are merged with a k-way heap (ties broken by row number = stable) into the permutation. The
//! permutation is a `Vec<u32>` up to `perm_in_memory_rows` rows (64 MB at the default), a temp file read through a block cache above
//! that: 145 M rows = 580 MB of disk, a few hundred KB of RAM. Peak memory = one run + one read buffer per run (256 KB each).
use crate::ops::EditError;
use crate::parse::{Next, Sink, parse_row_with};
use crate::query::SortKind;
use crate::table::{Cell, Row, Table};
use crate::types::*;
use rayon::prelude::*;
use std::io::{self, BufRead, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SortKey { pub col: usize, pub kind: SortKind, pub desc: bool }

#[derive(Clone, Debug)]
pub struct SortOpts {
    /// Bytes of keys + row ids held in memory at once (one run). Default 256 MiB.
    pub mem_budget: usize,
    /// The permutation stays in memory up to this many rows (default 16 M = 64 MB), else it is a temp file.
    pub perm_in_memory_rows: usize,
    /// Directory of the temp files (default: the system temp dir).
    pub temp_dir: Option<PathBuf>,
}
impl Default for SortOpts { fn default() -> Self { SortOpts { mem_budget: 256 << 20, perm_in_memory_rows: 1 << 24, temp_dir: None } } }

#[derive(Debug)]
#[non_exhaustive]
pub enum SortError { DiskChanged, ReadOnly(usize), OutOfRange, TooLarge, Cancelled, Io(io::Error) }
impl std::fmt::Display for SortError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SortError::DiskChanged => write!(f, "the file changed on disk"),
            SortError::ReadOnly(n) => write!(f, "read-only: {n} unresolved error(s) or still indexing"),
            SortError::OutOfRange => write!(f, "sort column out of range"),
            SortError::TooLarge => write!(f, "cannot sort: too many rows for this operation (or pending row edits on a huge file: save first)"),
            SortError::Cancelled => write!(f, "sort cancelled"),
            SortError::Io(e) => write!(f, "sort: {e}"),
        }
    }
}
impl std::error::Error for SortError {}
impl From<io::Error> for SortError { fn from(e: io::Error) -> Self { SortError::Io(e) } }
impl From<SortError> for EditError {
    fn from(e: SortError) -> Self {
        match e { SortError::ReadOnly(n) => EditError::ReadOnly(n), SortError::OutOfRange => EditError::OutOfRange, SortError::TooLarge => EditError::TooLarge,
            SortError::Cancelled => EditError::Cancelled, SortError::DiskChanged => EditError::DiskChanged, SortError::Io(e) => EditError::Io(e.to_string()) }
    }
}

const BLK: usize = 1024; // 4 KB: sequential reads amortize, random reads (composition, sorted view) stay cheap
struct DiskState { file: std::fs::File, block: usize, buf: Vec<u32> }
enum Inner { Mem(Vec<u32>), Disk { n: usize, st: Mutex<DiskState> } }

/// A permutation of `0..len` (`get(i)` = index of the source row placed at position `i`). In memory or in a temp file.
pub struct Perm { inner: Inner }
impl Perm {
    pub fn from_vec(v: Vec<u32>) -> Perm { Perm { inner: Inner::Mem(v) } }
    pub fn len(&self) -> usize { match &self.inner { Inner::Mem(v) => v.len(), Inner::Disk { n, .. } => *n } }
    pub fn is_empty(&self) -> bool { self.len() == 0 }
    pub fn is_disk(&self) -> bool { matches!(self.inner, Inner::Disk { .. }) }
    pub fn get(&self, i: usize) -> u32 {
        match &self.inner {
            Inner::Mem(v) => v[i],
            Inner::Disk { n, st } => {
                assert!(i < *n, "permutation index out of range");
                let mut s = st.lock().unwrap();
                let b = i / BLK;
                if s.block != b {
                    let want = (*n - b * BLK).min(BLK);
                    let mut bytes = vec![0u8; want * 4];
                    read_at(&mut s.file, &mut bytes, (b * BLK * 4) as u64).expect("read permutation temp file");
                    s.buf = bytes.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect();
                    s.block = b;
                }
                s.buf[i - b * BLK]
            }
        }
    }
    pub fn to_vec(&self) -> Vec<u32> { match &self.inner { Inner::Mem(v) => v.clone(), Inner::Disk { n, .. } => (0..*n).map(|i| self.get(i)).collect() } }
}

#[cfg(unix)]
fn read_at(f: &mut std::fs::File, buf: &mut [u8], off: u64) -> io::Result<()> { std::os::unix::fs::FileExt::read_exact_at(f, buf, off) }
#[cfg(not(unix))]
fn read_at(f: &mut std::fs::File, buf: &mut [u8], off: u64) -> io::Result<()> { f.seek(SeekFrom::Start(off))?; f.read_exact(buf) }

/// Where the sorted row ids go: memory or a temp file.
pub(crate) enum Out { Mem(Vec<u32>), Disk { w: BufWriter<std::fs::File>, n: usize } }
impl Out {
    pub(crate) fn new(n: usize, o: &SortOpts) -> io::Result<Out> {
        if n <= o.perm_in_memory_rows { Ok(Out::Mem(Vec::with_capacity(n))) } else { Ok(Out::Disk { w: BufWriter::with_capacity(1 << 20, temp(o)?), n: 0 }) }
    }
    pub(crate) fn push(&mut self, x: u32) -> io::Result<()> {
        match self { Out::Mem(v) => v.push(x), Out::Disk { w, n } => { w.write_all(&x.to_le_bytes())?; *n += 1 } }
        Ok(())
    }
    pub(crate) fn finish(self) -> io::Result<Perm> {
        match self {
            Out::Mem(v) => Ok(Perm::from_vec(v)),
            Out::Disk { w, n } => { let file = w.into_inner().map_err(|e| e.into_error())?; Ok(Perm { inner: Inner::Disk { n, st: Mutex::new(DiskState { file, block: usize::MAX, buf: vec![] }) } }) }
        }
    }
}
fn temp(o: &SortOpts) -> io::Result<std::fs::File> { match &o.temp_dir { Some(d) => tempfile::tempfile_in(d), None => tempfile::tempfile() } }

// ---- key encoding ----
fn invert(b: &mut [u8]) { for x in b { *x = !*x } }
fn esc(out: &mut Vec<u8>, b: u8) { if b == 0 { out.extend_from_slice(&[0, 0xFF]) } else { out.push(b) } }
/// Append the memcmp-comparable encoding of `v` for `k`. Self-delimiting, so per-row keys can be concatenated.
pub(crate) fn encode_key(out: &mut Vec<u8>, v: &str, k: &SortKey) {
    let s = out.len();
    match k.kind {
        SortKind::Numeric => match v.trim().parse::<f64>().ok().filter(|x| !x.is_nan()) {
            Some(x) => {
                out.push(0);
                let b = (if x == 0.0 { 0.0 } else { x }).to_bits();
                out.extend_from_slice(&(if b >> 63 == 1 { !b } else { b | 1 << 63 }).to_be_bytes());
                if k.desc { invert(&mut out[s + 1..]) }
            }
            None => out.push(1), // not a number: after every number, ties among themselves, in both directions
        },
        SortKind::Text => {
            for &b in v.as_bytes() { esc(out, b) }
            out.extend_from_slice(&[0, 1]);
            if k.desc { invert(&mut out[s..]) }
        }
        SortKind::Natural => {
            let b = v.as_bytes();
            let mut i = 0;
            while i < b.len() {
                if b[i].is_ascii_digit() {
                    let si = i;
                    while i < b.len() && b[i].is_ascii_digit() { i += 1 }
                    let run = &b[si..i];
                    let z = run.iter().take_while(|&&c| c == b'0').count();
                    let run = &run[z..];
                    out.push(b'0'); // a number sorts where a digit sorts: after punctuation, before letters
                    out.extend_from_slice(&(run.len() as u32).to_be_bytes());
                    out.extend_from_slice(run);
                } else { esc(out, b[i].to_ascii_lowercase()); i += 1 }
            }
            out.extend_from_slice(&[0, 1]);
            if k.desc { invert(&mut out[s..]) }
        }
    }
}

// ---- row scanning ----
struct Null;
impl Sink for Null { fn cell(&mut self, _s: usize, _e: usize, _q: crate::parse::Q) -> bool { true } }

impl Table {
    /// Visit view rows `a..b` in order with their cells. File-backed tables without structural edits are scanned sequentially from one
    /// checkpoint (own cursor, safe to call from many threads); other tables go row by row.
    pub(crate) fn scan_range(&self, a: usize, b: usize, f: &mut dyn FnMut(usize, &[Cell])) {
        let fast = self.idx.is_some() && self.order.is_none() && self.sorted.is_none();
        if !fast {
            for v in a..b { if let Some(c) = self.cells_of(v) { f(v, &c) } }
            return;
        }
        let Some(mut off) = self.row_start(a) else { return };
        let text = self.src.text_bytes();
        let bs = self.bs();
        let mut row = Row { cells: vec![], eol: Eol::None, pre: None };
        let mut ed = self.edits.range(a..b).peekable();
        for v in a..b {
            row.cells.clear();
            row.pre = None;
            match parse_row_with(text, &self.dialect, bs, off, &mut row) { Next::Row(e) => { self.note_read(e.next - off); off = e.next } Next::Tail(_) => return }
            match ed.peek() {
                Some((k, r)) if **k == v => { f(v, &r.cells); ed.next(); }
                _ => f(v, &row.cells),
            }
        }
        let _ = Null;
    }

    /// Key bytes of view rows `[a, b)` (data rows): concatenated keys + end offset of each row.
    fn extract(&self, a: usize, b: usize, keys: &[SortKey]) -> (Vec<u8>, Vec<u32>) {
        let (mut arena, mut ends) = (Vec::with_capacity((b - a) * 12), Vec::with_capacity(b - a));
        self.scan_range(a, b, &mut |_, cells| {
            for k in keys {
                match cells.get(k.col) { Some(&c) => encode_key(&mut arena, &self.value_of(c), k), None => encode_key(&mut arena, "", k) }
            }
            ends.push(arena.len() as u32);
        });
        (arena, ends)
    }

    /// Stable permutation that sorts the data rows (header excluded) by `keys` (lexicographic). `get(i)` is the data-row index
    /// (0 = first row after the header) to place at position `i`. `progress(done, total)` is called from the calling thread after
    /// every block; setting `cancel` aborts with `SortError::Cancelled` (temp files are removed). Memory: see `SortOpts`.
    pub fn sort_perm(&self, keys: &[SortKey], cancel: &AtomicBool, progress: &mut dyn FnMut(u64, u64)) -> Result<Perm, SortError> {
        self.sort_perm_with(keys, cancel, progress, &SortOpts::default())
    }

    pub fn sort_perm_with(&self, keys: &[SortKey], cancel: &AtomicBool, progress: &mut dyn FnMut(u64, u64), o: &SortOpts) -> Result<Perm, SortError> {
        if self.check_disk() { return Err(SortError::DiskChanged) }
        if self.is_indexing() || !self.errors.is_empty() { return Err(SortError::ReadOnly(self.error_total)) }
        if keys.iter().any(|k| k.col >= self.ncols) { return Err(SortError::OutOfRange) }
        let h = self.header_rows();
        let n = self.nrows().saturating_sub(h);
        if n > u32::MAX as usize { return Err(SortError::TooLarge) }
        let total = 2 * n as u64;
        let budget = o.mem_budget.clamp(1, 1 << 30);
        let block = (budget / 64).clamp(1, 16384);
        let mut runs: Vec<std::fs::File> = vec![];
        let (mut arena, mut ends, mut rows): (Vec<u8>, Vec<u32>, Vec<u32>) = (vec![], vec![], vec![]);
        let mut done = 0usize;
        while done < n {
            if cancel.load(Ordering::Relaxed) { return Err(SortError::Cancelled) }
            let e = (done + block).min(n);
            // parallel extraction of [done, e) in sub-blocks of 2048 rows, appended in order
            let parts: Vec<(Vec<u8>, Vec<u32>)> = (done..e).step_by(2048).collect::<Vec<_>>().into_par_iter().map(|s| self.extract(h + s, h + (s + 2048).min(e), keys)).collect();
            for (a, en) in parts {
                let base = arena.len() as u32;
                arena.extend_from_slice(&a);
                ends.extend(en.iter().map(|x| x + base));
            }
            rows.extend(done as u32..e as u32);
            done = e;
            progress(done as u64, total);
            if arena.len() + 12 * rows.len() >= budget && done < n {
                runs.push(write_run(&arena, &ends, &rows, o)?);
                arena.clear(); ends.clear(); rows.clear();
            }
        }
        let mut out = Out::new(n, o)?;
        if runs.is_empty() {
            let ord = sorted_order(&arena, &ends);
            for (i, &x) in ord.iter().enumerate() {
                if i % 65536 == 0 && cancel.load(Ordering::Relaxed) { return Err(SortError::Cancelled) }
                out.push(rows[x as usize])?;
            }
            progress(total, total);
            return Ok(out.finish()?);
        }
        if !rows.is_empty() { runs.push(write_run(&arena, &ends, &rows, o)?) }
        drop((arena, ends, rows));
        merge(runs, n, &mut out, cancel, progress)?;
        Ok(out.finish()?)
    }
}

fn key_of<'a>(arena: &'a [u8], ends: &[u32], i: usize) -> &'a [u8] { let s = if i == 0 { 0 } else { ends[i - 1] as usize }; &arena[s..ends[i] as usize] }

/// Stable order of the records of one run.
fn sorted_order(arena: &[u8], ends: &[u32]) -> Vec<u32> {
    let mut ord: Vec<u32> = (0..ends.len() as u32).collect();
    ord.par_sort_by(|&x, &y| key_of(arena, ends, x as usize).cmp(key_of(arena, ends, y as usize)));
    ord
}

fn write_run(arena: &[u8], ends: &[u32], rows: &[u32], o: &SortOpts) -> io::Result<std::fs::File> {
    let ord = sorted_order(arena, ends);
    let mut w = BufWriter::with_capacity(1 << 20, temp(o)?);
    for &i in &ord {
        let k = key_of(arena, ends, i as usize);
        w.write_all(&rows[i as usize].to_le_bytes())?;
        w.write_all(&(k.len() as u32).to_le_bytes())?;
        w.write_all(k)?;
    }
    let mut f = w.into_inner().map_err(|e| e.into_error())?;
    f.seek(SeekFrom::Start(0))?;
    Ok(f)
}

struct Reader { r: io::BufReader<std::fs::File>, row: u32, key: Vec<u8> }
impl Reader {
    fn advance(&mut self) -> io::Result<bool> {
        if self.r.fill_buf()?.is_empty() { return Ok(false) }
        let mut h = [0u8; 8];
        self.r.read_exact(&mut h)?;
        self.row = u32::from_le_bytes([h[0], h[1], h[2], h[3]]);
        let len = u32::from_le_bytes([h[4], h[5], h[6], h[7]]) as usize;
        self.key.resize(len, 0);
        self.r.read_exact(&mut self.key)?;
        Ok(true)
    }
}
fn less(rs: &[Reader], a: usize, b: usize) -> bool { (&rs[a].key, rs[a].row) < (&rs[b].key, rs[b].row) }
fn sift_down(rs: &[Reader], heap: &mut [usize], mut i: usize) {
    loop {
        let (l, r) = (2 * i + 1, 2 * i + 2);
        let mut m = i;
        if l < heap.len() && less(rs, heap[l], heap[m]) { m = l }
        if r < heap.len() && less(rs, heap[r], heap[m]) { m = r }
        if m == i { return }
        heap.swap(i, m);
        i = m;
    }
}

fn merge(runs: Vec<std::fs::File>, n: usize, out: &mut Out, cancel: &AtomicBool, progress: &mut dyn FnMut(u64, u64)) -> Result<(), SortError> {
    let per = ((8 << 20) / runs.len().max(1)).clamp(64 << 10, 1 << 20);
    let mut rs: Vec<Reader> = runs.into_iter().map(|f| Reader { r: io::BufReader::with_capacity(per, f), row: 0, key: vec![] }).collect();
    let mut heap: Vec<usize> = vec![];
    for (i, r) in rs.iter_mut().enumerate() { if r.advance()? { heap.push(i) } }
    for i in (0..heap.len() / 2).rev() { sift_down(&rs, &mut heap, i) }
    let total = 2 * n as u64;
    let mut done = 0usize;
    while !heap.is_empty() {
        let top = heap[0];
        out.push(rs[top].row)?;
        done += 1;
        if done.is_multiple_of(65536) {
            if cancel.load(Ordering::Relaxed) { return Err(SortError::Cancelled) }
            progress(n as u64 + done as u64, total);
        }
        if !rs[top].advance()? { heap.swap_remove(0); }
        if !heap.is_empty() { sift_down(&rs, &mut heap, 0) }
    }
    progress(total, total);
    Ok(())
}

/// `out[q] = old[d[q]]`: the layer after sorting a view that already had the layer `old`.
pub(crate) fn compose(old: &Perm, d: &Perm, o: &SortOpts) -> io::Result<Perm> {
    let mut out = Out::new(d.len(), o)?;
    for q in 0..d.len() { out.push(old.get(d.get(q) as usize))? }
    out.finish()
}

impl Table {
    /// Sort the view (header excluded) by `keys`: one undo step, stable. File-backed tables get a sorted *layer* (the permutation, in
    /// memory or in a temp file; nothing is materialized, edits stay in the overlay); other tables permute their rows. A file-backed
    /// table with pending row insertions/deletions/moves is materialized first, which is refused above `MAT_LIMIT_ROWS` rows
    /// (`SortError::TooLarge`: save first).
    pub fn sort_view(&mut self, keys: &[SortKey], cancel: &AtomicBool, progress: &mut dyn FnMut(u64, u64)) -> Result<(), SortError> {
        self.sort_view_with(keys, cancel, progress, &SortOpts::default())
    }

    pub fn sort_view_with(&mut self, keys: &[SortKey], cancel: &AtomicBool, progress: &mut dyn FnMut(u64, u64), o: &SortOpts) -> Result<(), SortError> {
        if self.is_indexing() || !self.errors.is_empty() { return Err(SortError::ReadOnly(self.error_total)) }
        if keys.iter().any(|k| k.col >= self.ncols) { return Err(SortError::OutOfRange) }
        if self.idx.is_some() && self.order.is_some() {
            if self.nrows() > crate::store::MAT_LIMIT_ROWS { return Err(SortError::TooLarge) }
            self.mat();
        }
        let h = self.header_rows();
        let perm = self.sort_perm_with(keys, cancel, progress, o)?;
        if (0..perm.len()).all(|i| perm.get(i) as usize == i) { return Ok(()) }
        if self.idx.is_none() { self.permute(h, perm.to_vec()); return Ok(()) }
        let before = self.sorted.clone();
        let delta = std::sync::Arc::new(perm);
        let after = match &before { None => delta.clone(), Some(l) => std::sync::Arc::new(compose(&l.perm, &delta, o)?) };
        let delta = (!delta.is_disk()).then_some(delta);
        self.exec(crate::ops::Op::Sort { before, after: Some(crate::store::Layer { perm: after, h }), delta, h, fwd: true });
        Ok(())
    }
}
