//! Export dialog logic (design/files.md section 7): format, scope, options, a `.part` file renamed on success and removed on cancel,
//! a preview of the first rows. The writers are csvedit-export's; a table with parse errors is refused (strict is the authority).
use csvedit_core::{ColType, Dialect, Table};
use csvedit_export::{ExportError, Row, Source, SqlDialect, SqlOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format { Csv, Tsv, Json, Jsonl, Markdown, SqlInsert, Xlsx, Parquet }
impl Format {
    pub const ALL: [Format; 8] = [Format::Csv, Format::Tsv, Format::Json, Format::Jsonl, Format::Markdown, Format::SqlInsert, Format::Xlsx, Format::Parquet];
    pub fn ext(self) -> &'static str { match self { Format::Csv => "csv", Format::Tsv => "tsv", Format::Json => "json", Format::Jsonl => "jsonl", Format::Markdown => "md", Format::SqlInsert => "sql", Format::Xlsx => "xlsx", Format::Parquet => "parquet" } }
    pub fn key(self) -> &'static str { match self { Format::Csv => "export.fmt.csv", Format::Tsv => "export.fmt.tsv", Format::Json => "export.fmt.json", Format::Jsonl => "export.fmt.jsonl", Format::Markdown => "export.fmt.md", Format::SqlInsert => "export.fmt.sql", Format::Xlsx => "export.fmt.xlsx", Format::Parquet => "export.fmt.parquet" } }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EolOpt { Keep, Lf, CrLf }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BomOpt { Keep, Add, Remove }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope { View, Selection, All }
/// The view is the default only when a filter is active; otherwise the whole file.
pub fn default_scope(filter_active: bool, _has_selection: bool) -> Scope { if filter_active { Scope::View } else { Scope::All } }
pub fn scope_available(s: Scope, filter_active: bool, has_selection: bool) -> bool { match s { Scope::All => true, Scope::View => filter_active, Scope::Selection => has_selection } }

#[derive(Clone, Debug)]
pub struct ExportSpec {
    pub format: Format, pub path: PathBuf, pub scope: Scope,
    /// Table rows (header = 0, never listed) of the current view, in view order.
    pub view_rows: Option<Vec<usize>>,
    /// Selection: inclusive table rows and table columns.
    pub sel_rows: (usize, usize), pub sel_cols: Vec<usize>,
    /// CSV / TSV: copy the cells as they are in the file (raw quoting kept) instead of re-serialising.
    pub raw: bool, pub always_quote: bool,
    pub json_objects: bool,
    /// JSON: per table column, the type that decides the JSON value (int, float, bool become numbers and booleans when the cell is exact). None = every value a string.
    pub json_types: Option<Vec<ColType>>,
    /// CSV / TSV: record terminator (Keep = as the file or the serializer has it) and byte order mark.
    pub eol: EolOpt, pub bom: BomOpt,
    pub sql_table: String, pub sql_create: bool, pub sql_mysql: bool, pub sql_batch: usize,
    pub sheet: String,
    /// Source file of the table (lets Parquet read it directly).
    pub from: Option<PathBuf>,
}
impl ExportSpec {
    pub fn new(format: Format, path: PathBuf) -> ExportSpec {
        let stem = default_sheet(&path);
        ExportSpec { format, path, scope: Scope::All, view_rows: None, sel_rows: (0, 0), sel_cols: vec![], raw: true, always_quote: false, json_objects: true, json_types: None, eol: EolOpt::Keep, bom: BomOpt::Keep,
            sql_table: "data".into(), sql_create: false, sql_mysql: false, sql_batch: 1000, sheet: stem, from: None }
    }
}

/// `<stem>-export.<ext>` next to the source, so a click on Export can never aim at the file that is open.
pub fn default_export_path(source: Option<&Path>, f: Format) -> PathBuf {
    match source {
        Some(p) => { let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "export".into()); p.with_file_name(format!("{stem}-export.{}", f.ext())) }
        None => PathBuf::from(format!("export.{}", f.ext())),
    }
}
/// The real file behind a path that may not exist yet: the parent is resolved (symlinks, `.`), the name is kept.
fn resolved(p: &Path) -> PathBuf {
    if let Ok(c) = std::fs::canonicalize(p) { return c }
    let name = p.file_name().map(|n| n.to_owned()).unwrap_or_default();
    let parent = p.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    std::fs::canonicalize(parent).map(|d| d.join(&name)).unwrap_or_else(|_| p.to_path_buf())
}
/// An export never overwrites the file it reads from, nor that file's sidecar.
fn check_target(s: &ExportSpec) -> Result<(), String> {
    let Some(src) = &s.from else { return Ok(()) };
    let target = resolved(&s.path);
    if target == resolved(src) || target == resolved(&csvedit_core::Sidecar::path_for(src)) {
        return Err(format!("{} est le fichier source (ou son fichier de réglages) : choisissez un autre nom, rien n'a été écrit", s.path.display()));
    }
    Ok(())
}
pub fn part_path(p: &Path) -> PathBuf { let mut s = p.as_os_str().to_owned(); s.push(".part"); PathBuf::from(s) }

pub fn sanitize_table(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect();
    let s = s.trim_matches('_').to_string();
    let s = { let mut o = String::new(); for c in s.chars() { if c == '_' && o.ends_with('_') { continue } o.push(c) } o };
    if s.is_empty() { "data".into() } else if s.chars().next().unwrap().is_ascii_digit() { format!("t_{s}") } else { s }
}
pub fn default_sheet(p: &Path) -> String { p.file_stem().map(|s| s.to_string_lossy().chars().take(31).collect()).unwrap_or_else(|| "Sheet1".into()) }
pub fn validate_sheet(s: &str) -> Result<String, String> {
    if s.is_empty() { return Err("sheet name is empty".into()) }
    if s.chars().count() > 31 { return Err("sheet name is longer than 31 characters".into()) }
    if let Some(c) = s.chars().find(|c| "[]:*?/\\".contains(*c)) { return Err(format!("sheet name cannot contain {c}")) }
    Ok(s.into())
}
pub const XLSX_MAX_DATA_ROWS: usize = 1_048_575;
pub fn xlsx_rows_ok(n: usize) -> bool { n <= XLSX_MAX_DATA_ROWS }
pub fn xlsx_rows_message(n: usize) -> Option<String> {
    if xlsx_rows_ok(n) { return None }
    let sp = |x: usize| { let s = x.to_string(); let mut o = String::new(); for (i, c) in s.chars().enumerate() { if i > 0 && (s.len() - i) % 3 == 0 { o.push(' ') } o.push(c) } o };
    Some(format!("{} lignes dépassent la limite d'Excel ({} lignes de données) : limitez la sélection ou exportez en CSV. Rien n'est tronqué en silence.", sp(n), sp(XLSX_MAX_DATA_ROWS)))
}
pub fn duplicate_headers(h: &[String]) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut dup = vec![];
    for n in h { if !seen.insert(n.clone()) && !dup.contains(n) { dup.push(n.clone()) } }
    dup
}
pub fn rename_suggestion(h: &[String]) -> Vec<String> { csvedit_export::unique_names(h) }

// ---------- the source over a scope ----------
struct Subset<'a> { t: &'a Table, rows: Vec<usize>, all: Option<(usize, usize)>, cols: Vec<usize>, cancel: &'a AtomicBool, done: Arc<AtomicU64> }
impl Subset<'_> {
    fn n_rows(&self) -> usize { match self.all { Some((a, b)) => b - a, None => self.rows.len() } }
}
impl Source for Subset<'_> {
    fn header(&self) -> Vec<String> { let h = self.t.header_names(); self.cols.iter().map(|&c| h.get(c).cloned().unwrap_or_default()).collect() }
    fn rows(&self) -> Box<dyn Iterator<Item = Result<Row, ExportError>> + '_> {
        let t = self.t;
        let (cancel, done) = (self.cancel, self.done.clone());
        let ids: Box<dyn Iterator<Item = usize> + '_> = match self.all { Some((a, b)) => Box::new(a..b), None => Box::new(self.rows.iter().copied()) };
        Box::new(ids.map(move |r| {
            let n = done.fetch_add(1, Ordering::Relaxed);
            if n % 512 == 0 && cancel.load(Ordering::Relaxed) { return Err(ExportError::Io(io::Error::new(io::ErrorKind::Other, CANCELLED))) }
            let l = t.row_len(r);
            Ok(self.cols.iter().map(|&c| if c < l { Some(t.get(r, c).into_owned()) } else { None }).collect())
        }))
    }
}
fn subset<'a>(t: &'a Table, s: &ExportSpec, cancel: &'a AtomicBool, limit: Option<usize>) -> Subset<'a> {
    let h = t.header_rows();
    let all_cols: Vec<usize> = (0..t.ncols()).collect();
    let (mut rows, mut all, cols) = match s.scope {
        Scope::All => (vec![], Some((h, t.nrows())), all_cols),
        Scope::View => match &s.view_rows { Some(v) => (v.clone(), None, all_cols), None => (vec![], Some((h, t.nrows())), all_cols) },
        Scope::Selection => { let (a, b) = s.sel_rows; (vec![], Some((a.max(h), (b + 1).min(t.nrows()).max(a.max(h)))), if s.sel_cols.is_empty() { all_cols } else { s.sel_cols.clone() }) }
    };
    if let Some(n) = limit { match all { Some((a, b)) => all = Some((a, b.min(a + n))), None => rows.truncate(n) } }
    Subset { t, rows, all, cols, cancel, done: Arc::new(AtomicU64::new(0)) }
}
fn whole_file(s: &ExportSpec) -> bool { s.scope == Scope::All || (s.scope == Scope::View && s.view_rows.is_none()) }

/// The same estimate from row counts (the panel does not build the row list every frame).
pub fn estimate_for_rows(file_len: u64, scoped_rows: u64, data_rows: u64) -> u64 { if scoped_rows >= data_rows { file_len } else { file_len * scoped_rows / data_rows.max(1) } }

/// Bytes the export will roughly write: the file size scaled by the share of rows.
pub fn estimate_bytes(t: &Table, s: &ExportSpec, file_len: u64) -> u64 {
    let data = t.nrows().saturating_sub(t.header_rows()).max(1) as u64;
    let n = subset(t, s, &AtomicBool::new(false), None).n_rows() as u64;
    if whole_file(s) || n >= data { file_len } else { file_len * n / data }
}

struct CountingWriter<'a, W: Write> { inner: W, cancel: &'a AtomicBool, done: u64, progress: &'a mut dyn FnMut(u64) }
impl<W: Write> Write for CountingWriter<'_, W> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        if self.cancel.load(Ordering::Relaxed) { return Err(io::Error::new(io::ErrorKind::Other, CANCELLED)) }
        let n = self.inner.write(b)?;
        self.done += n as u64;
        (self.progress)(self.done);
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> { self.inner.flush() }
}

fn dialect_for(t: &Table, s: &ExportSpec) -> Dialect {
    match s.format {
        Format::Tsv => Dialect { delim: b'\t', quote: None, backslash: false, tsv_escapes: false, comment: None, header: true, always_quote: false },
        _ => { let mut d = t.dialect().clone(); if d.quote.is_none() || d.delim == b'\t' { d.delim = b','; d.quote = Some(b'"') } d.always_quote = s.always_quote; d.comment = None; d.header = true; d }
    }
}
/// The io error text of a cancel. (Not `ErrorKind::Interrupted`: `write_all` retries that one forever.)
const CANCELLED: &str = "cancelled";
fn is_cancel(e: &io::Error) -> bool { e.to_string() == CANCELLED }
fn map_err(e: ExportError) -> String {
    match e { ExportError::Io(x) if is_cancel(&x) => CANCELLED.into(), e => e.to_string() }
}
/// Rewrites the record terminators outside quotes and the leading BOM of a CSV / TSV stream. Call `finish` at the end.
struct EolBom<'a> { w: &'a mut dyn Write, eol: EolOpt, bom: BomOpt, quote: Option<u8>, head: Vec<u8>, decided: bool, in_q: bool, pending_cr: bool }
const BOM: [u8; 3] = [0xEF, 0xBB, 0xBF];
impl<'a> EolBom<'a> {
    fn new(w: &'a mut dyn Write, eol: EolOpt, bom: BomOpt, quote: Option<u8>) -> Self { EolBom { w, eol, bom, quote, head: vec![], decided: false, in_q: false, pending_cr: false } }
    fn term(&self) -> &'static [u8] { match self.eol { EolOpt::Lf => b"\n", EolOpt::CrLf => b"\r\n", EolOpt::Keep => b"\n" } }
    fn decide(&mut self) -> io::Result<()> {
        self.decided = true;
        let mut head = std::mem::take(&mut self.head);
        let has = head.starts_with(&BOM);
        if has { head.drain(..3); }
        if self.bom == BomOpt::Add || (self.bom == BomOpt::Keep && has) { self.w.write_all(&BOM)? }
        self.body(&head)
    }
    fn body(&mut self, b: &[u8]) -> io::Result<()> {
        if self.eol == EolOpt::Keep { return self.w.write_all(b) }
        let term = self.term();
        let mut from = 0;
        for (i, &c) in b.iter().enumerate() {
            if self.pending_cr {
                self.pending_cr = false;
                self.w.write_all(term)?;
                if c == b'\n' { from = i + 1; continue }
                from = i;
            }
            if Some(c) == self.quote { self.in_q = !self.in_q }
            else if !self.in_q && c == b'\n' { self.w.write_all(&b[from..i])?; self.w.write_all(term)?; from = i + 1 }
            else if !self.in_q && c == b'\r' { self.w.write_all(&b[from..i])?; self.pending_cr = true; from = i + 1 }
        }
        self.w.write_all(&b[from..])
    }
    fn finish(&mut self) -> io::Result<()> {
        if !self.decided { self.decide()? }
        if self.pending_cr { self.pending_cr = false; let t = self.term(); self.w.write_all(t)? }
        Ok(())
    }
}
impl Write for EolBom<'_> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        if !self.decided {
            self.head.extend_from_slice(b);
            if self.head.len() >= 3 { self.decide()? }
        } else { self.body(b)? }
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> { self.w.flush() }
}

/// JSON number grammar (RFC 8259): no leading zeros, no plus sign, no bare dot, no NaN or inf.
pub fn json_number(s: &str) -> bool {
    let b = s.as_bytes();
    let mut i = 0;
    if b.get(i) == Some(&b'-') { i += 1 }
    match b.get(i) { Some(b'0') => i += 1, Some(b'1'..=b'9') => { while b.get(i).is_some_and(u8::is_ascii_digit) { i += 1 } } _ => return false }
    if b.get(i) == Some(&b'.') { i += 1; let st = i; while b.get(i).is_some_and(u8::is_ascii_digit) { i += 1 } if i == st { return false } }
    if matches!(b.get(i), Some(b'e' | b'E')) { i += 1; if matches!(b.get(i), Some(b'+' | b'-')) { i += 1 } let st = i; while b.get(i).is_some_and(u8::is_ascii_digit) { i += 1 } if i == st { return false } }
    i == b.len()
}
fn json_str(w: &mut dyn Write, s: &str) -> io::Result<()> {
    w.write_all(b"\"")?;
    let mut buf = [0u8; 4];
    for c in s.chars() {
        match c {
            '"' => w.write_all(b"\\\"")?, '\\' => w.write_all(b"\\\\")?, '\n' => w.write_all(b"\\n")?, '\r' => w.write_all(b"\\r")?, '\t' => w.write_all(b"\\t")?,
            c if (c as u32) < 0x20 => write!(w, "\\u{:04x}", c as u32)?,
            c => w.write_all(c.encode_utf8(&mut buf).as_bytes())?,
        }
    }
    w.write_all(b"\"")
}
/// JSON / JSONL where int, float and bool columns become numbers and booleans when the cell is exact (as written in the file);
/// anything doubtful (leading zeros, "maybe" in a bool column) stays a string, an empty typed cell is null.
fn write_json_typed(src: &Subset, types: &[ColType], w: &mut dyn Write, keyed: bool, lines: bool) -> Result<(), ExportError> {
    let keys = csvedit_export::unique_names(&src.header());
    let kinds: Vec<ColType> = src.cols.iter().map(|&c| types.get(c).copied().unwrap_or(ColType::Text)).collect();
    if !lines { w.write_all(b"[")? }
    for (n, r) in src.rows().enumerate() {
        let r = r?;
        if n > 0 && !lines { w.write_all(b",\n")? }
        w.write_all(if keyed { b"{" } else { b"[" })?;
        for (i, cell) in r.iter().enumerate() {
            if i > 0 { w.write_all(b",")? }
            if keyed { json_str(w, &keys[i])?; w.write_all(b":")? }
            match (cell, kinds[i]) {
                (None, _) => w.write_all(b"null")?,
                (Some(v), ColType::Int | ColType::Float | ColType::Bool) if v.is_empty() => w.write_all(b"null")?,
                (Some(v), ColType::Int) if json_number(v) && !v.contains(['.', 'e', 'E']) => w.write_all(v.as_bytes())?,
                (Some(v), ColType::Float) if json_number(v) => w.write_all(v.as_bytes())?,
                (Some(v), ColType::Bool) if v == "true" || v == "false" => w.write_all(v.as_bytes())?,
                (Some(v), _) => json_str(w, v)?,
            }
        }
        w.write_all(if keyed { b"}" } else { b"]" })?;
        if lines { w.write_all(b"\n")? }
    }
    if !lines { w.write_all(b"]\n")? }
    Ok(())
}

/// Column types for typed JSON: the sidecar override when there is one (plain number locale only), else the detected type over the first 50 000 rows.
pub fn column_kinds(t: &Table, file: Option<&Path>) -> Vec<ColType> {
    let side = file.and_then(|f| csvedit_core::Sidecar::load(f).ok().flatten());
    let names = t.header_names();
    (0..t.ncols()).map(|c| {
        if let Some(Ok(sp)) = side.as_ref().and_then(|s| names.get(c).and_then(|n| s.type_of(n))) { return if sp.locale == csvedit_core::NumLocale::PLAIN { sp.ty } else { ColType::Text } }
        let mut st = t.stats_state(c, None);
        t.stats_step(&mut st, 50_000);
        st.snapshot().ty
    }).collect()
}

fn write_text(t: &Table, s: &ExportSpec, w: &mut dyn Write, cancel: &AtomicBool, limit: Option<usize>) -> Result<usize, String> {
    let src = subset(t, s, cancel, limit);
    let n = src.n_rows();
    let cerr = |e: io::Error| if is_cancel(&e) { CANCELLED.to_string() } else { e.to_string() };
    match s.format {
        Format::Csv | Format::Tsv => {
            let dialect = dialect_for(t, s);
            let raw = s.raw && s.format == Format::Csv && !s.always_quote && whole_file(s) && limit.is_none();
            let quote = if raw { t.dialect().quote } else { dialect.quote };
            let bom = if s.bom == BomOpt::Keep && t.encoding() == csvedit_core::Encoding::Utf8Bom { BomOpt::Add } else { s.bom };
            let mut f = EolBom::new(w, s.eol, bom, quote);
            if raw { t.write_to(&mut f).map_err(cerr)? } else { csvedit_export::write_csv(&src, &mut f, &dialect).map_err(map_err)? }
            f.finish().map_err(cerr)?;
        }
        Format::Json | Format::Jsonl => {
            let lines = s.format == Format::Jsonl;
            match &s.json_types {
                Some(ty) => write_json_typed(&src, ty, w, s.json_objects, lines).map_err(map_err)?,
                None if lines => csvedit_export::write_jsonl(&src, w, s.json_objects).map_err(map_err)?,
                None => csvedit_export::write_json(&src, w, s.json_objects).map_err(map_err)?,
            }
        }
        Format::Markdown => csvedit_export::write_markdown(&src, w).map_err(map_err)?,
        Format::SqlInsert => csvedit_export::write_sql_insert(&src, w, &SqlOptions { table: sanitize_table(&s.sql_table), dialect: if s.sql_mysql { SqlDialect::MySql } else { SqlDialect::Ansi }, create_table: s.sql_create, batch: s.sql_batch.max(1) }).map_err(map_err)?,
        Format::Xlsx | Format::Parquet => return Err("not a text format".into()),
    }
    Ok(n)
}

fn check_ready(t: &Table, s: &ExportSpec) -> Result<(), String> {
    if t.is_read_only() { return Err(format!("{} parse error(s): fix the file first, nothing is exported", t.error_count())) }
    if matches!(s.format, Format::Json | Format::Jsonl) {
        let d = duplicate_headers(&t.header_names());
        if !d.is_empty() { return Err(format!("duplicate column names ({}): rename them first; JSON keys would collide (suggested: {})", d.join(", "), rename_suggestion(&t.header_names()).join(", "))) }
    }
    Ok(())
}

#[derive(Debug)]
pub struct Done { pub path: PathBuf, pub rows: usize }

/// Write `spec.path` through `<path>.part`, renamed on success; on error or cancel the `.part` is removed and an existing target is untouched.
/// `progress(bytes_done, bytes_estimated)`; returns the error text, "cancelled" for a cancel.
pub fn run_export(t: &Table, s: &ExportSpec, cancel: &AtomicBool, progress: &mut dyn FnMut(u64, u64)) -> Result<Done, String> {
    check_ready(t, s)?;
    check_target(s)?;
    let part = part_path(&s.path);
    let est = std::fs::metadata(s.from.as_deref().unwrap_or(&s.path)).map(|m| m.len()).unwrap_or(0);
    let est = estimate_bytes(t, s, if est == 0 { 1 } else { est });
    let res = write_part(t, s, &part, cancel, est, progress);
    match res {
        Ok(rows) => match std::fs::rename(&part, &s.path) { Ok(()) => Ok(Done { path: s.path.clone(), rows }), Err(e) => { let _ = std::fs::remove_file(&part); Err(e.to_string()) } },
        Err(e) => { let _ = std::fs::remove_file(&part); Err(e) }
    }
}
fn write_part(t: &Table, s: &ExportSpec, part: &Path, cancel: &AtomicBool, est: u64, progress: &mut dyn FnMut(u64, u64)) -> Result<usize, String> {
    match s.format {
        Format::Xlsx => {
            let sheet = validate_sheet(&s.sheet)?;
            let src = subset(t, s, cancel, None);
            if let Some(m) = xlsx_rows_message(src.n_rows()) { return Err(m) }
            csvedit_export::write_xlsx(&src, part, &sheet).map_err(map_err)?;
            Ok(src.n_rows())
        }
        Format::Parquet => {
            #[cfg(feature = "sql")]
            {
                if whole_file(s) { csvedit_export::write_parquet(t, s.from.as_deref(), part).map_err(map_err)?; return Ok(t.nrows().saturating_sub(t.header_rows())) }
                // a view or a selection: the rows go to a strict CSV next to the target, DuckDB reads that, the CSV is always removed
                let tmp = { let mut p = part.as_os_str().to_owned(); p.push(".subset.csv"); PathBuf::from(p) };
                let mut cs = s.clone();
                cs.format = Format::Csv; cs.raw = false; cs.always_quote = false; cs.eol = EolOpt::Keep; cs.bom = BomOpt::Keep; cs.path = tmp.clone();
                let r = (|| -> Result<usize, String> {
                    let f = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
                    let mut p = |d: u64| progress(d / 2, est.max(d));
                    let mut w = CountingWriter { inner: io::BufWriter::with_capacity(1 << 20, f), cancel, done: 0, progress: &mut p };
                    let n = write_text(t, &cs, &mut w, cancel, None)?;
                    w.flush().map_err(|e| e.to_string())?;
                    drop(w);
                    let sub = Table::open(&tmp, &csvedit_core::OpenOptions { delimiter: Some(b','), ..Default::default() }).map_err(|e| e.to_string())?;
                    csvedit_export::write_parquet(&sub, Some(&tmp), part).map_err(map_err)?;
                    Ok(n)
                })();
                let _ = std::fs::remove_file(&tmp);
                r
            }
            #[cfg(not(feature = "sql"))]
            { let _ = part; Err("parquet needs the sql build (DuckDB)".into()) }
        }
        _ => {
            let f = std::fs::File::create(part).map_err(|e| e.to_string())?;
            let mut p = |d: u64| progress(d, est.max(d));
            let mut w = CountingWriter { inner: io::BufWriter::with_capacity(1 << 20, f), cancel, done: 0, progress: &mut p };
            let n = write_text(t, s, &mut w, cancel, None)?;
            w.flush().map_err(|e| e.to_string())?;
            Ok(n)
        }
    }
}

/// The first `rows` rows as the file would contain them (text formats), never written to disk.
pub fn preview(t: &Table, s: &ExportSpec, rows: usize) -> Result<String, String> {
    check_ready(t, s)?;
    if matches!(s.format, Format::Xlsx | Format::Parquet) { return Ok(String::new()) }
    let mut out = Vec::new();
    write_text(t, s, &mut out, &AtomicBool::new(false), Some(rows))?;
    Ok(String::from_utf8_lossy(&out).into_owned())
}

// ---------- the panel ----------
use super::job::Job;
use super::{Panel, PanelEvent};
use crate::panels::i18n_panels::tf;
use crate::model::Doc;
use crate::panels::i18n_panels::tp;
use crate::theme::Palette;
use eframe::egui::{self, RichText};
use std::sync::RwLock;

pub struct ExportPanel {
    spec: ExportSpec, path_text: String, job: Option<(Job<Result<Done, String>>, Arc<AtomicU64>, std::time::Instant)>, pct: Arc<AtomicU64>, prev: Option<(String, Result<String, String>)>, msg: Option<(bool, String)>, scope_set: bool, last_doc: Option<PathBuf>, typed_json: bool,
}
impl Default for ExportPanel { fn default() -> Self { ExportPanel::new() } }
impl ExportPanel {
    pub fn new() -> ExportPanel { ExportPanel { spec: ExportSpec::new(Format::Csv, PathBuf::new()), path_text: String::new(), job: None, pct: Arc::new(AtomicU64::new(0)), prev: None, msg: None, scope_set: false, last_doc: None, typed_json: false } }
    pub fn spec(&self) -> &ExportSpec { &self.spec }
}
impl Panel for ExportPanel {
    fn id(&self) -> &'static str { "export" }
    fn title(&self) -> String { tp("export.title").to_string() }
    fn busy(&self) -> bool { self.job.is_some() }
    fn cancel(&mut self) { if let Some((j, _, _)) = &self.job { j.cancel() } }
    fn ui(&mut self, ui: &mut egui::Ui, p: &Palette, doc: Option<&mut Doc>) -> Vec<PanelEvent> {
        let mut ev = vec![];
        let Some(doc) = doc else { ui.label(RichText::new(tp("panel.no_file")).color(p.dim)); return ev };
        if self.job.is_some() { ui.ctx().request_repaint_after(std::time::Duration::from_millis(80)) }
        if let Some(r) = self.job.as_mut().and_then(|(j, _, _)| j.try_take()) {
            self.job = None;
            match r {
                Ok(d) => { let m = tf("export.done", &[("path", d.path.display().to_string()), ("n", d.rows.to_string())]); ev.push(PanelEvent::Status(m.clone())); self.msg = Some((true, m)) }
                Err(e) if e == "cancelled" => self.msg = Some((false, tp("export.cancelled").to_string())),
                Err(e) => self.msg = Some((false, e)),
            }
        }
        let filter = doc.filter_active().is_some();
        let ((r0, c0), (r1, c1)) = doc.selection();
        let has_sel = r1 > r0 || c1 > c0;
        if self.last_doc.as_deref() != doc.path() || !self.scope_set {
            self.last_doc = doc.path().map(|x| x.to_path_buf());
            self.scope_set = true;
            self.spec.scope = default_scope(filter, has_sel);
            let stem = doc.path().and_then(|x| x.file_stem()).map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "export".into());
            self.spec.sql_table = sanitize_table(&stem);
            self.spec.sheet = default_sheet(Path::new(&stem));
            self.path_text = doc.path().map(|x| default_export_path(Some(x), self.spec.format).display().to_string()).unwrap_or_else(|| format!("{stem}.{}", self.spec.format.ext()));
        }
        ui.horizontal_wrapped(|ui| {
            for f in Format::ALL {
                if ui.selectable_label(self.spec.format == f, tp(f.key())).clicked() {
                    self.spec.format = f;
                    let pth = PathBuf::from(&self.path_text);
                    self.path_text = pth.with_extension(f.ext()).display().to_string();
                }
            }
        });
        ui.horizontal(|ui| {
            ui.label(tp("export.scope"));
            let nrows = doc.nrows();
            for (s, key, avail) in [(Scope::View, "export.scope.view", filter), (Scope::Selection, "export.scope.selection", has_sel), (Scope::All, "export.scope.all", true)] {
                let label = match s { Scope::View => format!("{} ({nrows})", tp(key)), Scope::Selection => format!("{} ({}×{})", tp(key), r1 - r0 + 1, c1 - c0 + 1), Scope::All => tp(key).to_string() };
                let r = ui.add_enabled(avail, egui::Button::selectable(self.spec.scope == s, label));
                if r.clicked() { self.spec.scope = s }
                if !avail { r.on_disabled_hover_text(tp(if s == Scope::View { "export.no_view" } else { "export.no_selection" })); }
            }
        });
        match self.spec.format {
            Format::Csv | Format::Tsv => {
                if self.spec.format == Format::Csv { crate::theme::check(ui, &mut self.spec.raw, tp("export.raw")); crate::theme::check(ui, &mut self.spec.always_quote, tp("export.always_quote")); }
                ui.horizontal(|ui| { ui.label(tp("export.eol")); for (v, k) in [(EolOpt::Keep, "export.eol.keep"), (EolOpt::Lf, "export.eol.lf"), (EolOpt::CrLf, "export.eol.crlf")] { ui.selectable_value(&mut self.spec.eol, v, tp(k)); } });
                ui.horizontal(|ui| { ui.label(tp("export.bom")); for (v, k) in [(BomOpt::Keep, "export.bom.keep"), (BomOpt::Add, "export.bom.add"), (BomOpt::Remove, "export.bom.remove")] { ui.selectable_value(&mut self.spec.bom, v, tp(k)); } });
            }
            Format::Json | Format::Jsonl => { ui.horizontal(|ui| { ui.selectable_value(&mut self.spec.json_objects, true, tp("export.json.objects")); ui.selectable_value(&mut self.spec.json_objects, false, tp("export.json.arrays")); }); crate::theme::check(ui, &mut self.typed_json, tp("export.json.typed")); }
            Format::SqlInsert => { ui.horizontal(|ui| { let l = ui.label(tp("export.sql.table")); ui.add(egui::TextEdit::singleline(&mut self.spec.sql_table)).labelled_by(l.id); }); crate::theme::check(ui, &mut self.spec.sql_create, tp("export.sql.create")); crate::theme::check(ui, &mut self.spec.sql_mysql, tp("export.sql.mysql")); }
            Format::Xlsx => { ui.horizontal(|ui| { let l = ui.label(tp("export.xlsx.sheet")); ui.add(egui::TextEdit::singleline(&mut self.spec.sheet)).labelled_by(l.id); }); if let Err(e) = validate_sheet(&self.spec.sheet) { ui.colored_label(p.error, format!("! {e}")); } }
            Format::Markdown => {}
            Format::Parquet => { if !cfg!(feature = "sql") { ui.colored_label(p.warn, tp("export.parquet.nosql")); } ui.label(RichText::new(tp("export.parquet.whole")).small().color(p.dim)); }
        }
        ui.horizontal(|ui| {
            let l = ui.label(tp("export.file"));
            ui.add(egui::TextEdit::singleline(&mut self.path_text).desired_width(280.0)).labelled_by(l.id);
            if ui.button(tp("export.browse")).clicked() { if let Some(f) = rfd::FileDialog::new().set_file_name(Path::new(&self.path_text).file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()).save_file() { self.path_text = f.display().to_string() } }
        });
        // the cheap spec (what the preview and the estimate need); the full row list is built only when Go is pressed
        self.spec.path = PathBuf::from(&self.path_text);
        self.spec.from = doc.path().map(|x| x.to_path_buf());
        self.spec.view_rows = filter.then(|| (0..doc.nrows().min(5)).map(|i| doc.trow(i)).collect());
        self.spec.sel_rows = (doc.trow(r0), doc.trow(r1));
        self.spec.sel_cols = (c0..=c1).map(|j| doc.tcol(j)).collect();
        let key = format!("{:?}|{}", self.spec, doc.version);
        if self.prev.as_ref().is_none_or(|(k, _)| *k != key) { let r = preview(&doc.table(), &self.spec, 5); self.prev = Some((key, r)) }
        ui.label(RichText::new(tp("export.preview")).small().color(p.dim));
        match self.prev.as_ref().map(|(_, r)| r) { Some(Ok(s)) if !s.is_empty() => { egui::ScrollArea::both().max_height(90.0).id_salt("export_prev").show(ui, |ui| { ui.add(egui::Label::new(RichText::new(s).monospace().small()).extend()); }); } Some(Err(e)) => { ui.colored_label(p.error, e); } _ => {} }
        let file_len = doc.path().and_then(|x| std::fs::metadata(x).ok()).map_or(0, |m| m.len());
        let data_rows = doc.table().nrows().saturating_sub(doc.table().header_rows()).max(1) as u64;
        let scoped = match self.spec.scope { Scope::All => data_rows, Scope::View => doc.nrows() as u64, Scope::Selection => (r1 - r0 + 1) as u64 };
        ui.label(RichText::new(tf("export.estimate", &[("mb", format!("{:.1}", estimate_for_rows(file_len, scoped, data_rows) as f64 / 1_048_576.0))])).small().color(p.dim));
        let reason = if doc.is_read_only() { Some(tf("export.readonly", &[("n", doc.error_count().to_string())])) } else if self.spec.path.as_os_str().is_empty() { Some(tp("export.no_path").to_string()) } else { None };
        ui.horizontal(|ui| {
            let mut b = ui.add_enabled(self.job.is_none() && reason.is_none(), egui::Button::new(tp("export.go")));
            if let Some(r) = &reason { b = b.on_disabled_hover_text(r.as_str()) }
            if b.clicked() {
                self.msg = None;
                let (table, mut spec) = (doc.table_arc() as Arc<RwLock<Table>>, self.spec.clone());
                spec.view_rows = filter.then(|| (0..doc.nrows()).map(|i| doc.trow(i)).collect());
                let pct = Arc::new(AtomicU64::new(0));
                self.pct = pct.clone();
                let p2 = pct.clone();
                let typed = self.typed_json && matches!(self.spec.format, Format::Json | Format::Jsonl);
                self.job = Some((Job::spawn(move |cancel, _| { let g = table.read().map_err(|_| "lock".to_string())?; let mut spec = spec; if typed { spec.json_types = Some(column_kinds(&g, spec.from.as_deref())) } run_export(&g, &spec, cancel, &mut |d, n| p2.store(if n == 0 { 0 } else { (d.min(n) * 1000 / n) as u64 }, Ordering::Relaxed)) }), pct, std::time::Instant::now()));
            }
            if let Some((j, pct, t0)) = &self.job {
                ui.spinner();
                let f = pct.load(Ordering::Relaxed) as f32 / 10.0;
                ui.label(format!("{f:.0} %  ·  {:.0} s", t0.elapsed().as_secs_f32()));
                if ui.button(tp("job.cancel")).clicked() { j.cancel() }
            }
        });
        if let Some((ok, m)) = &self.msg { ui.colored_label(if *ok { p.ok } else { p.error }, m); }
        ev
    }
}
