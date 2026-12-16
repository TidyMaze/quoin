//! Export of a table or a query result: JSON, JSONL, Markdown, SQL INSERT, CSV, XLSX, Parquet.
//! Our strict validator stays the authority: a table with errors is refused (`TableSource::new`).
//! Everything is text (typing stays ours), NULL (query results only) maps to JSON null / SQL NULL / empty cell.
use quoin_core::{Dialect, Table};
#[cfg(feature = "sql")]
use quoin_query::{QueryError, ResultTable};
use serde_json::{Map, Value};
use std::io::{self, Write};
use std::path::Path;

#[derive(Debug)]
pub enum ExportError {
    Invalid { errors: usize, first: String },
    Io(io::Error),
    #[cfg(feature = "sql")]
    Query(QueryError),
    Xlsx(String),
    /// Not enough free disk space (bytes).
    NoSpace { need: u64, free: u64 },
    TooManyRows,
    TooManyCols,
    CellTooLong { row: usize, col: usize, chars: usize },
    NulByte,
    EmptyIdentifier,
}
impl std::fmt::Display for ExportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ExportError::Invalid { errors, first } => {
                if quoin_core::lang::lang() == quoin_core::lang::Lang::Fr { write!(f, "{errors} {}, export refusé (la première : {first}) ; corrigez le fichier ou ouvrez-le avec les options tolérantes", if *errors < 2 { "erreur de lecture" } else { "erreurs de lecture" }) }
                else { write!(f, "{errors} {}, refusing to export (first: {first}); fix the file or open with lenient flags", if *errors == 1 { "parse error" } else { "parse errors" }) }
            }
            ExportError::Io(e) => write!(f, "{e}"),
            #[cfg(feature = "sql")]
            ExportError::Query(e) => write!(f, "{e}"),
            ExportError::Xlsx(e) => write!(f, "xlsx: {e}"),
            ExportError::NoSpace { need, free } => write!(f, "not enough free disk space: need about {} MB, {} MB free", need >> 20, free >> 20),
            ExportError::TooManyRows => write!(f, "xlsx holds at most 1048576 rows (header included)"),
            ExportError::TooManyCols => write!(f, "xlsx holds at most 16384 columns"),
            ExportError::CellTooLong { row, col, chars } => write!(f, "xlsx cell at row {row}, column {col} has {chars} chars, the limit is 32767"),
            ExportError::NulByte => write!(f, "a NUL byte cannot be written in an SQL string literal"),
            ExportError::EmptyIdentifier => write!(f, "empty table or column name"),
        }
    }
}
impl std::error::Error for ExportError {}
impl From<io::Error> for ExportError { fn from(e: io::Error) -> Self { ExportError::Io(e) } }
#[cfg(feature = "sql")]
impl From<QueryError> for ExportError { fn from(e: QueryError) -> Self { ExportError::Query(e) } }

// ---------- atomic output ----------
/// Free bytes on the volume holding `p` (or its nearest existing parent).
pub fn free_space(p: &Path) -> Option<u64> {
    let mut d = p.to_path_buf();
    while !d.exists() { if !d.pop() { return None } }
    let c = std::ffi::CString::new(d.as_os_str().as_encoded_bytes()).ok()?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 { return None }
    Some(st.f_bavail as u64 * st.f_frsize as u64)
}
pub fn part_path(p: &Path) -> std::path::PathBuf { let mut s = p.as_os_str().to_owned(); s.push(".part"); s.into() }
/// Run `f(<path>.part)` then rename over `path`. Refuses first when the free space is below `need` + 64 MB; a failure removes the `.part`
/// and leaves `path` as it was.
pub fn write_atomic<T, E: From<ExportError>>(path: &Path, need: u64, f: impl FnOnce(&Path) -> Result<T, E>) -> Result<T, E> {
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    if let Some(free) = free_space(dir) {
        let need = need.saturating_add(64 << 20);
        if free < need { return Err(ExportError::NoSpace { need, free }.into()) }
    }
    let part = part_path(path);
    match f(&part) {
        Ok(v) => match std::fs::rename(&part, path) { Ok(()) => Ok(v), Err(e) => { let _ = std::fs::remove_file(&part); Err(ExportError::Io(e).into()) } },
        Err(e) => { let _ = std::fs::remove_file(&part); Err(e) }
    }
}
/// Stream into `<path>.part` (1 MB buffer), then rename.
pub fn write_atomic_stream(path: &Path, need: u64, f: impl FnOnce(&mut dyn Write) -> io::Result<()>) -> io::Result<()> {
    write_atomic(path, need, |part| -> Result<(), ExportError> {
        let mut w = io::BufWriter::with_capacity(1 << 20, std::fs::File::create(part)?);
        f(&mut w)?;
        w.flush()?;
        Ok(())
    }).map_err(|e| match e { ExportError::Io(e) => e, e => io::Error::other(e.to_string()) })
}

pub type Row = Vec<Option<String>>;
type Rows<'a> = Box<dyn Iterator<Item = Result<Row, ExportError>> + 'a>;

/// Anything exportable: a header and a stream of rows (None = SQL NULL).
pub trait Source {
    fn header(&self) -> Vec<String>;
    fn rows(&self) -> Rows<'_>;
}

/// A validated table (data rows only, header apart).
pub struct TableSource<'a>(&'a Table);
impl<'a> TableSource<'a> {
    pub fn new(t: &'a Table) -> Result<Self, ExportError> {
        if t.is_read_only() { return Err(ExportError::Invalid { errors: t.error_count(), first: t.errors().first().map(|e| e.to_string()).unwrap_or_default() }) }
        Ok(TableSource(t))
    }
}
impl Source for TableSource<'_> {
    fn header(&self) -> Vec<String> { self.0.header_names() }
    fn rows(&self) -> Rows<'_> {
        let t = self.0;
        let n = t.ncols();
        Box::new((t.header_rows()..t.nrows()).map(move |r| { let l = t.row_len(r); Ok((0..n).map(|c| if c < l { Some(t.get(r, c).into_owned()) } else { None }).collect()) }))
    }
}
#[cfg(feature = "sql")]
impl Source for ResultTable {
    fn header(&self) -> Vec<String> { self.columns().to_vec() }
    fn rows(&self) -> Rows<'_> {
        const PAGE: usize = 8192;
        let total = self.total_rows();
        Box::new((0..total.div_ceil(PAGE)).flat_map(move |p| match self.page(p * PAGE, PAGE) {
            Ok(v) => v.into_iter().map(Ok).collect::<Vec<_>>(),
            Err(e) => vec![Err(ExportError::Query(e))],
        }))
    }
}

/// Column names made unique and non-empty (same rule as quoin-query, duplicated so default builds need no DuckDB).
pub fn unique_names(names: &[String]) -> Vec<String> {
    let mut seen: std::collections::HashSet<String> = Default::default();
    let mut out = vec![];
    for (i, n) in names.iter().enumerate() {
        let base = if n.is_empty() { format!("col{}", i + 1) } else { n.clone() };
        let mut cand = base.clone();
        let mut k = 2;
        while !seen.insert(cand.to_lowercase()) { cand = format!("{base}_{k}"); k += 1 }
        out.push(cand);
    }
    out
}

fn keys(src: &dyn Source) -> Vec<String> { unique_names(&src.header()) }

// ---------- JSON ----------
fn row_value(keys: &[String], row: Row, keyed: bool) -> Value {
    let v = |c: Option<String>| c.map_or(Value::Null, Value::String);
    if keyed { Value::Object(keys.iter().cloned().zip(row.into_iter().map(v)).collect::<Map<_, _>>()) } else { Value::Array(row.into_iter().map(v).collect()) }
}
/// JSON array of objects (`keyed`) or of arrays. Streamed.
pub fn write_json<W: Write + ?Sized>(src: &dyn Source, w: &mut W, keyed: bool) -> Result<(), ExportError> {
    let k = keys(src);
    w.write_all(b"[")?;
    for (i, r) in src.rows().enumerate() {
        if i > 0 { w.write_all(b",\n")? }
        serde_json::to_writer(&mut *w, &row_value(&k, r?, keyed)).map_err(io::Error::other)?;
    }
    w.write_all(b"]\n")?;
    Ok(())
}
/// One JSON value per line (embedded newlines are escaped).
pub fn write_jsonl<W: Write + ?Sized>(src: &dyn Source, w: &mut W, keyed: bool) -> Result<(), ExportError> {
    let k = keys(src);
    for r in src.rows() {
        serde_json::to_writer(&mut *w, &row_value(&k, r?, keyed)).map_err(io::Error::other)?;
        w.write_all(b"\n")?;
    }
    Ok(())
}

// ---------- Markdown ----------
/// Backslash-escape what Markdown/GFM would interpret; line breaks become `<br>`.
pub fn md_escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\\' | '|' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '&' => { o.push('\\'); o.push(c) }
            '\r' => { if it.peek() == Some(&'\n') { it.next(); } o.push_str("<br>") }
            '\n' => o.push_str("<br>"),
            _ => o.push(c),
        }
    }
    o
}
pub fn write_markdown<W: Write + ?Sized>(src: &dyn Source, w: &mut W) -> Result<(), ExportError> {
    let h = src.header();
    writeln!(w, "| {} |", h.iter().map(|s| md_escape(s)).collect::<Vec<_>>().join(" | "))?;
    writeln!(w, "|{}", "---|".repeat(h.len()))?;
    for r in src.rows() {
        writeln!(w, "| {} |", r?.iter().map(|c| c.as_deref().map(md_escape).unwrap_or_default()).collect::<Vec<_>>().join(" | "))?;
    }
    Ok(())
}

// ---------- CSV ----------
/// CSV through the core serializer (quotes, CRLF-in-field and delimiters handled by the same code as save).
pub fn write_csv<W: Write + ?Sized>(src: &dyn Source, w: &mut W, dialect: &Dialect) -> Result<(), ExportError> {
    let mut rows = vec![src.header()];
    for r in src.rows() { rows.push(r?.into_iter().map(|c| c.unwrap_or_default()).collect()) }
    let mut d = dialect.clone();
    d.header = true;
    Table::from_rows(rows, d).write_to(w)?;
    Ok(())
}

// ---------- SQL INSERT ----------
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SqlDialect {
    /// Standard SQL (PostgreSQL, SQLite, DuckDB...): `"id"`, `'` doubled.
    #[default]
    Ansi,
    /// MySQL / MariaDB: `` `id` ``, backslash also doubled (it is an escape there).
    MySql,
}
#[derive(Debug, Clone)]
pub struct SqlOptions {
    pub table: String,
    pub dialect: SqlDialect,
    /// Emit `CREATE TABLE ... (col TEXT, ...)` first.
    pub create_table: bool,
    /// Rows per INSERT statement (>= 1).
    pub batch: usize,
}
impl Default for SqlOptions { fn default() -> Self { SqlOptions { table: "data".into(), dialect: SqlDialect::Ansi, create_table: false, batch: 1 } } }

fn sql_ident(s: &str, d: SqlDialect) -> Result<String, ExportError> {
    if s.is_empty() { return Err(ExportError::EmptyIdentifier) }
    if s.contains('\0') { return Err(ExportError::NulByte) }
    Ok(match d { SqlDialect::Ansi => format!("\"{}\"", s.replace('"', "\"\"")), SqlDialect::MySql => format!("`{}`", s.replace('`', "``")) })
}
fn sql_lit(s: &str, d: SqlDialect) -> Result<String, ExportError> {
    if s.contains('\0') { return Err(ExportError::NulByte) }
    let e = s.replace('\'', "''");
    Ok(match d { SqlDialect::Ansi => format!("'{e}'"), SqlDialect::MySql => format!("'{}'", e.replace('\\', "\\\\")) })
}
pub fn write_sql_insert<W: Write + ?Sized>(src: &dyn Source, w: &mut W, o: &SqlOptions) -> Result<(), ExportError> {
    let cols = keys(src).iter().map(|c| sql_ident(c, o.dialect)).collect::<Result<Vec<_>, _>>()?;
    let tab = sql_ident(&o.table, o.dialect)?;
    if o.create_table { writeln!(w, "CREATE TABLE {tab} ({});", cols.iter().map(|c| format!("{c} TEXT")).collect::<Vec<_>>().join(", "))? }
    let head = format!("INSERT INTO {tab} ({}) VALUES ", cols.join(", "));
    let batch = o.batch.max(1);
    let mut pending = 0;
    for r in src.rows() {
        let vals = r?.iter().map(|c| match c { None => Ok("NULL".to_string()), Some(s) => sql_lit(s, o.dialect) }).collect::<Result<Vec<_>, _>>()?;
        if pending == 0 { w.write_all(head.as_bytes())? } else { w.write_all(b", ")? }
        write!(w, "({})", vals.join(", "))?;
        pending += 1;
        if pending == batch { w.write_all(b";\n")?; pending = 0 }
    }
    if pending > 0 { w.write_all(b";\n")? }
    Ok(())
}

// ---------- XLSX ----------
const XLSX_MAX_ROWS: usize = 1_048_576;
const XLSX_MAX_CHARS: usize = 32_767;
/// One sheet, every cell a string (never a formula). Errors, not silent truncation, when Excel's limits are exceeded.
pub fn write_xlsx(src: &dyn Source, path: &Path, sheet: &str) -> Result<(), ExportError> {
    use rust_xlsxwriter::Workbook;
    let x = |e: rust_xlsxwriter::XlsxError| ExportError::Xlsx(e.to_string());
    let h = src.header();
    if h.len() > 16_384 { return Err(ExportError::TooManyCols) }
    let mut wb = Workbook::new();
    let ws = wb.add_worksheet();
    ws.set_name(sheet).map_err(x)?;
    let check = |r: usize, c: usize, s: &str| { let n = s.chars().count(); if n > XLSX_MAX_CHARS { Err(ExportError::CellTooLong { row: r + 1, col: c + 1, chars: n }) } else { Ok(()) } };
    for (c, s) in h.iter().enumerate() { check(0, c, s)?; ws.write_string_only(0, c as u16, s).map_err(x)?; }
    let mut r = 1usize;
    for row in src.rows() {
        if r >= XLSX_MAX_ROWS { return Err(ExportError::TooManyRows) }
        for (c, v) in row?.iter().enumerate() {
            if let Some(s) = v { check(r, c, s)?; ws.write_string_only(r as u32, c as u16, s).map_err(x)?; }
        }
        r += 1;
    }
    write_atomic(path, 0, |part| wb.save_to_path(part).map_err(x))
}

// ---------- Parquet / DuckDB-side ----------
/// A validated table to Parquet through DuckDB (`path` = the file it was opened from, enables the fast loader). All columns VARCHAR.
#[cfg(feature = "sql")]
pub fn write_parquet(t: &Table, from: Option<&Path>, out: &Path) -> Result<(), ExportError> {
    let db = quoin_query::Db::open(t, from)?;
    // streamed: COPY straight from the table/view, never materialised (a 10 GB file stays inside the memory limit)
    let est = from.and_then(|p| std::fs::metadata(p).ok()).map_or(0, |m| m.len() / 2);
    Ok(db.copy_select_to("SELECT * FROM t", out, "FORMAT PARQUET", est)?)
}
#[cfg(feature = "sql")]
pub fn write_result_parquet(r: &ResultTable, out: &Path) -> Result<(), ExportError> { Ok(r.copy_to(out, "FORMAT PARQUET")?) }
