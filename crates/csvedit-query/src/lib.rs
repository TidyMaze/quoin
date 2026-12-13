//! SQL layer over DuckDB (bundled). Our own strict validator (`csvedit-core`) stays the authority:
//! a table with errors is refused; DuckDB then gets either the exact dialect (`read_csv`, clean on-disk file)
//! or the cells themselves (Appender: edited, lenient, UTF-16, comment lines...). Everything is VARCHAR (typing stays ours).
use csvedit_core::{ColType, DateFmt, NumLocale, Table, TypeSpec};
use duckdb::Connection;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};

mod analytics;
pub mod completion;
pub use analytics::{Agg, JoinKind};

#[derive(Debug)]
pub enum QueryError {
    /// The file has parse errors (core refuses; fix them or open with lenient flags).
    Invalid { errors: usize, first: String },
    Empty,
    NotSelect(String),
    NoColumn(String),
    DuplicateKey { side: String, key: String },
    Cancelled,
    TooManyPivotValues(usize),
    /// Not enough free disk space for an export (`need` / `free` in bytes).
    NoSpace { need: u64, free: u64 },
    Duck(String),
}
impl std::fmt::Display for QueryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            QueryError::Invalid { errors, first } => write!(f, "{errors} parse error(s), refusing to query (first: {first}); fix the file or open with lenient flags"),
            QueryError::Empty => write!(f, "table has no columns"),
            QueryError::NotSelect(s) => write!(f, "only read-only SELECT-like statements are accepted, got: {s}"),
            QueryError::NoColumn(c) => write!(f, "no column {c:?}"),
            QueryError::DuplicateKey { side, key } => write!(f, "key is not unique in {side}: {key:?}"),
            QueryError::Cancelled => write!(f, "query cancelled"),
            QueryError::TooManyPivotValues(n) => write!(f, "pivot column has {n} distinct values (max {})", crate::analytics::MAX_PIVOT),
            QueryError::NoSpace { need, free } => write!(f, "not enough free disk space: need about {} MB, {} MB free", need >> 20, free >> 20),
            QueryError::Duck(s) => write!(f, "{s}"),
        }
    }
}
impl std::error::Error for QueryError {}
impl From<duckdb::Error> for QueryError { fn from(e: duckdb::Error) -> Self { QueryError::Duck(e.to_string()) } }
pub type Result<T> = std::result::Result<T, QueryError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadPath {
    /// the clean file, streamed through a `read_csv` view
    ReadCsv,
    /// the edited file: `read_csv` view patched with the (small) edited/deleted/inserted rows of the overlay, nothing copied
    Overlay,
    /// every cell copied into a DuckDB table (in-memory, lenient or column-edited tables)
    Appender,
}

/// SQL string literal.
pub fn lit(s: &str) -> String { format!("'{}'", s.replace('\'', "''")) }
/// SQL identifier.
pub fn qi(s: &str) -> String { format!("\"{}\"", s.replace('"', "\"\"")) }

/// Column names made unique and non-empty (lenient files may carry duplicate/empty headers).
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

/// Resource limits of one DuckDB instance. The whole process (GUI, CLI, MCP) must stay under 1 GB RSS:
/// DuckDB's buffer manager is capped by `memory_limit_mb` and spills sorts, joins and big results to `temp_dir`.
#[derive(Debug, Clone)]
pub struct Limits {
    pub memory_limit_mb: usize,
    pub threads: usize,
    /// Where DuckDB spills (created, removed when the last `Db` clone drops).
    pub temp_dir: PathBuf,
    /// Cap on the spill directory (also clamped to half the free disk space at start).
    pub max_temp_mb: u64,
}
/// Hard ceiling on `memory_limit_mb`, whatever the user or environment asks: leaves room for the table, the GUI and the allocator.
pub const MAX_MEMORY_MB: usize = 800;
impl Default for Limits {
    fn default() -> Self {
        Limits { memory_limit_mb: 600, threads: 2, temp_dir: std::env::temp_dir().join(format!("quoin-duckdb-{}", std::process::id())), max_temp_mb: 4096 }
    }
}
impl Limits {
    /// `QUOIN_SQL_MEMORY_MB`, `QUOIN_SQL_THREADS`, `QUOIN_SQL_TEMP_DIR`, `QUOIN_SQL_MAX_TEMP_MB` over the defaults.
    pub fn from_env() -> Limits { Limits::from_env_with(|k| std::env::var(k).ok()) }
    pub fn from_env_with(get: impl Fn(&str) -> Option<String>) -> Limits {
        let mut l = Limits::default();
        if let Some(v) = get("QUOIN_SQL_MEMORY_MB").and_then(|v| v.parse::<usize>().ok()) { l.memory_limit_mb = v.clamp(32, MAX_MEMORY_MB) }
        if let Some(v) = get("QUOIN_SQL_THREADS").and_then(|v| v.parse::<usize>().ok()) { l.threads = v.clamp(1, 8) }
        if let Some(v) = get("QUOIN_SQL_TEMP_DIR") { l.temp_dir = PathBuf::from(v) }
        if let Some(v) = get("QUOIN_SQL_MAX_TEMP_MB").and_then(|v| v.parse::<u64>().ok()) { l.max_temp_mb = v }
        l
    }
}

/// Free bytes on the volume holding `p` (or its nearest existing parent).
pub fn free_space(p: &Path) -> Option<u64> {
    let mut d = p.to_path_buf();
    while !d.exists() { if !d.pop() { return None } }
    let c = std::ffi::CString::new(d.as_os_str().as_encoded_bytes()).ok()?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 { return None }
    Some(st.f_bavail as u64 * st.f_frsize as u64)
}

struct Inner {
    limits: Limits,
    conn: Mutex<Connection>,
    tables: Mutex<HashMap<String, (Vec<String>, LoadPath)>>,
    /// read_csv views: (CREATE VIEW text with `__SIZE__`, current max_line_size). A row longer than the size makes the view grow (x8, capped by the memory limit).
    views: Mutex<HashMap<String, (String, usize)>>,
    next: AtomicUsize,
}

/// An in-memory DuckDB with one or more registered tables. Cheap to clone (shared).
#[derive(Clone)]
pub struct Db(Arc<Inner>);

impl Drop for Inner {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.limits.temp_dir);
        let _ = std::fs::remove_dir(self.limits.temp_dir.parent().unwrap_or(Path::new("/nonexistent"))); // the shared parent, only when empty
    }
}

/// Memory limit while a COPY (Parquet...) runs.
const EXPORT_MEMORY_MB: usize = 400;
const MAX_OVERLAY_RANGES: usize = 5000;
const INITIAL_LINE: usize = 2 << 20;
const NULLSTR: &str = "\u{1}csvedit-null\u{1}";

impl Db {
    /// In-memory DuckDB with `Limits::from_env()` (600 MB by default).
    pub fn new() -> Result<Db> { Db::with_limits(Limits::from_env()) }
    pub fn with_limits(mut limits: Limits) -> Result<Db> {
        // one spill directory per Db: dropping one instance must never delete another's files
        static N: AtomicUsize = AtomicUsize::new(0);
        limits.temp_dir = limits.temp_dir.join(format!("db{}", N.fetch_add(1, Ordering::Relaxed)));
        let conn = Connection::open_in_memory()?;
        let mem = limits.memory_limit_mb.clamp(32, MAX_MEMORY_MB);
        let free_mb = free_space(&std::env::temp_dir()).map_or(u64::MAX, |f| f >> 21);
        let max_temp = limits.max_temp_mb.min(free_mb);
        std::fs::create_dir_all(&limits.temp_dir).map_err(|e| QueryError::Duck(format!("temp dir: {e}")))?;
        conn.execute_batch(&format!(
            "SET memory_limit = '{mem}MB'; SET threads = {}; SET temp_directory = {}; SET max_temp_directory_size = '{max_temp}MB'; SET preserve_insertion_order = true;",
            limits.threads.max(1), lit(&limits.temp_dir.to_string_lossy())))?;
        Ok(Db(Arc::new(Inner { limits, conn: Mutex::new(conn), tables: Default::default(), next: AtomicUsize::new(0), views: Default::default() })))
    }
    pub fn limits(&self) -> &Limits { &self.0.limits }
    /// Current value of a DuckDB setting, as text.
    pub fn setting(&self, name: &str) -> Result<String> {
        let conn = self.0.conn.lock().unwrap();
        Ok(conn.query_row(&format!("SELECT CAST(current_setting({}) AS VARCHAR)", lit(name)), [], |r| r.get::<_, String>(0))?)
    }
    /// Table registered as `t`.
    pub fn open(table: &Table, path: Option<&Path>) -> Result<Db> {
        let db = Db::new()?;
        db.register("t", table, path)?;
        Ok(db)
    }
    /// Register `table` under SQL name `name`. `path` = the file the table was opened from (enables the fast `read_csv` path when unedited).
    pub fn register(&self, name: &str, table: &Table, path: Option<&Path>) -> Result<LoadPath> {
        if table.is_read_only() {
            return Err(QueryError::Invalid { errors: table.error_count(), first: table.errors().first().map(|e| e.to_string()).unwrap_or_default() });
        }
        if table.ncols() == 0 { return Err(QueryError::Empty) }
        let cols = unique_names(&table.header_names());
        let conn = self.0.conn.lock().unwrap();
        let ddl = cols.iter().map(|c| format!("{} VARCHAR", qi(c))).collect::<Vec<_>>().join(", ");
        let kind: Option<String> = conn.query_row("SELECT table_type FROM information_schema.tables WHERE table_name = ?", [name], |r| r.get(0)).ok();
        match kind.as_deref() { Some("VIEW") => conn.execute_batch(&format!("DROP VIEW {}", qi(name)))?, Some(_) => conn.execute_batch(&format!("DROP TABLE {}", qi(name)))?, None => {} }
        conn.execute_batch(&format!("DROP TABLE IF EXISTS {0}; DROP TABLE IF EXISTS {1}", qi(&format!("{name}__ov_edits")), qi(&format!("{name}__ov_new"))))?;
        let d = table.dialect();
        let enc = table.encoding();
        let dirty = table.is_dirty();
        // an edited file-backed table is patched from core's overlay (edited/deleted/inserted rows), as long as it only has row-level edits
        let ov = if dirty { overlay_of(table, cols.len()) } else { None };
        let fast = path.filter(|_| {
            (!dirty || ov.is_some()) && !table.is_lossy() && matches!(enc, csvedit_core::Encoding::Utf8 | csvedit_core::Encoding::Utf8Bom)
                && table.ncols() > 1 /* blank line = 1 empty field for us, skipped by DuckDB */ && d.comment.is_none() && !d.tsv_escapes && table.allow().names().is_empty()
        });
        let how = if let Some(p) = fast {
            let colspec = cols.iter().map(|c| format!("{}: 'VARCHAR'", lit(c))).collect::<Vec<_>>().join(", ");
            let (quote, escape) = match d.quote { None => (String::new(), String::new()), Some(q) => ((q as char).to_string(), if d.backslash { "\\".to_string() } else { (q as char).to_string() }) };
            let size = INITIAL_LINE;
            let scan = format!(
                "read_csv({}, delim={}, quote={}, escape={}, header={}, columns={{{colspec}}}, nullstr={}, auto_detect=false, max_line_size=__SIZE__, parallel=true)",
                lit(&p.to_string_lossy()), lit(&(d.delim as char).to_string()), lit(&quote), lit(&escape), table.header_rows() == 1, lit(NULLSTR));
            let sql = match &ov {
                None => format!("CREATE VIEW {} AS SELECT * FROM {scan}", qi(name)),
                Some(ov) => ov.create_view(&conn, name, &cols, &scan, table.header_rows())?,
            };
            let sql_now = sql.replace("__SIZE__", &size.to_string());
            conn.execute_batch(&sql_now)?; // a view: the file is streamed on every query, nothing is copied into RAM
            self.0.views.lock().unwrap().insert(name.to_string(), (sql, size));
            if ov.is_some() { LoadPath::Overlay } else { LoadPath::ReadCsv }
        } else {
            conn.execute_batch(&format!("CREATE TABLE {}({ddl})", qi(name)))?;
            let mut ap = conn.appender(name)?;
            for r in table.header_rows()..table.nrows() {
                let n = table.row_len(r);
                let row = (0..cols.len()).map(|c| if c < n { Some(table.get(r, c).into_owned()) } else { None });
                ap.append_row(duckdb::appender_params_from_iter(row))?;
            }
            ap.flush()?;
            LoadPath::Appender
        };
        self.0.tables.lock().unwrap().insert(name.to_string(), (cols, how));
        Ok(how)
    }
    /// Typed companion view `<base>_typed` over a registered table: each column is `TRY_CAST` to the type OUR inference gave
    /// (Int -> BIGINT, Float -> DOUBLE, Bool -> BOOLEAN, Date -> DATE, Datetime -> TIMESTAMP; Text/Enum/Empty stay VARCHAR).
    /// Empty cells and cells that do not fit become NULL, never an error. Text/Empty columns stay VARCHAR, as is.
    pub fn typed_view(&self, base: &str, types: &[ColType]) -> Result<String> {
        let specs: Vec<TypeSpec> = types.iter().map(|t| TypeSpec::auto(*t)).collect();
        self.typed_view_spec(base, &specs)
    }
    /// Like `typed_view` with core's overrides: number locale (`1 234,5`, `1,234.5`, `1.234,5`, no-break spaces) and date format
    /// (Dmy / Mdy / Iso / Auto / a strftime subset). Cells that do not parse become NULL.
    pub fn typed_view_spec(&self, base: &str, specs: &[TypeSpec]) -> Result<String> {
        let cols = self.columns(base).ok_or_else(|| QueryError::NoColumn(format!("table {base}")))?;
        if cols.len() != specs.len() { return Err(QueryError::NoColumn(format!("{} column types for {} columns", specs.len(), cols.len()))) }
        let conn = self.0.conn.lock().unwrap();
        let mut sel = vec![];
        for (c, sp) in cols.iter().zip(specs) {
            let q = qi(c);
            let blank = format!("NULLIF(trim({q}), '')");
            sel.push(match sp.ty {
                ColType::Int => format!("TRY_CAST({} AS BIGINT) AS {q}", num_text(&blank, &sp.locale)),
                ColType::Float => format!("TRY_CAST({} AS DOUBLE) AS {q}", num_text(&blank, &sp.locale)),
                ColType::Bool => format!("TRY_CAST({blank} AS BOOLEAN) AS {q}"),
                ColType::Date => format!("{} AS {q}", date_expr(&blank, &sp.date, false)),
                ColType::Datetime => format!("{} AS {q}", date_expr(&blank, &sp.date, true)),
                ColType::Text | ColType::Enum | ColType::Empty => q,
            });
        }
        let name = format!("{base}_typed");
        conn.execute_batch(&format!("CREATE OR REPLACE VIEW {} AS SELECT {} FROM {}", qi(&name), sel.join(", "), qi(base)))?;
        Ok(name)
    }
    pub fn load_path(&self, name: &str) -> Option<LoadPath> { self.0.tables.lock().unwrap().get(name).map(|x| x.1) }
    /// Column names (as DuckDB sees them) of a registered table.
    pub fn columns(&self, name: &str) -> Option<Vec<String>> { self.0.tables.lock().unwrap().get(name).map(|x| x.0.clone()) }

    /// Run a read-only statement and keep its result as a virtual table (paged). Blocks: call from a worker, or use `spawn_query`.
    pub fn query(&self, sql: &str) -> Result<ResultTable> {
        let conn = self.0.conn.lock().unwrap();
        self.query_on(&conn, sql, true, None)
    }
    /// Like `query`, keeping only the first `limit` rows (the limit is part of the statement: the rest is never materialised).
    pub fn query_limit(&self, sql: &str, limit: usize) -> Result<ResultTable> {
        let conn = self.0.conn.lock().unwrap();
        self.query_on(&conn, sql, true, Some(limit))
    }
    /// SQL generated by this crate (identifiers quoted, values literal-escaped): no statement-kind guard.
    pub(crate) fn query_trusted(&self, sql: &str) -> Result<ResultTable> {
        let conn = self.0.conn.lock().unwrap();
        self.query_on(&conn, sql, false, None)
    }
    /// Stream a SELECT built by this crate straight to a file (nothing is materialised): `<path>.part` then rename, with a free-space check
    /// against `need` bytes (plus 64 MB). A failure leaves neither the target nor the `.part`.
    pub fn copy_select_to(&self, select: &str, path: &Path, options: &str, need: u64) -> Result<()> {
        let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
        if let Some(free) = free_space(dir) {
            let need = need.saturating_add(64 << 20);
            if free < need { return Err(QueryError::NoSpace { need, free }) }
        }
        let mut part = path.as_os_str().to_owned();
        part.push(".part");
        let part = PathBuf::from(part);
        let sql = format!("COPY ({select}) TO {} ({options})", lit(&part.to_string_lossy()));
        // the Parquet writer keeps row groups outside the buffer manager (measured: RSS ~ limit + 160 MB on 10 GB): export under a tighter limit
        let run = {
            let conn = self.0.conn.lock().unwrap();
            let normal = self.0.limits.memory_limit_mb.clamp(32, MAX_MEMORY_MB);
            let _ = conn.execute_batch(&format!("SET memory_limit = '{}MB'", normal.min(EXPORT_MEMORY_MB)));
            let r = self.run_growing(&conn, &sql);
            let _ = conn.execute_batch(&format!("SET memory_limit = '{normal}MB'"));
            r
        };
        match run {
            Ok(()) => std::fs::rename(&part, path).map_err(|e| { let _ = std::fs::remove_file(&part); QueryError::Duck(format!("rename: {e}")) }),
            Err(e) => { let _ = std::fs::remove_file(&part); Err(e) }
        }
    }
    fn run_growing(&self, conn: &Connection, sql: &str) -> Result<()> {
        loop {
            match conn.execute_batch(sql) {
                Ok(()) => return Ok(()),
                Err(e) if e.to_string().contains("Maximum line size") && self.grow_views(conn)? => continue,
                Err(e) => return Err(e.into()),
            }
        }
    }
    /// x8 every read_csv view below the cap; false when none can grow.
    fn grow_views(&self, conn: &Connection) -> Result<bool> {
        let cap = (self.0.limits.memory_limit_mb.clamp(32, MAX_MEMORY_MB) << 20) / 3;
        let mut grew = false;
        for (name, (tpl, size)) in self.0.views.lock().unwrap().iter_mut() {
            if *size >= cap { continue }
            *size = (*size * 8).min(cap);
            conn.execute_batch(&format!("DROP VIEW IF EXISTS {}; {}", qi(name), tpl.replace("__SIZE__", &size.to_string())))?;
            grew = true;
        }
        Ok(grew)
    }
    fn query_on(&self, conn: &Connection, sql: &str, user: bool, limit: Option<usize>) -> Result<ResultTable> {
        let body = if user { guard_select(sql)? } else { sql.to_string() };
        let name = format!("__result_{}", self.0.next.fetch_add(1, Ordering::Relaxed));
        // the closing paren sits on its own line so a trailing `-- comment` cannot swallow it; a second statement cannot parse inside it
        // `execute` prepares ONE statement: a smuggled `; DROP ...` is refused (execute_batch would run it)
        let lim = limit.map_or(String::new(), |l| format!(" LIMIT {l}"));
        let create = format!("CREATE TABLE {} AS SELECT * FROM (\n{body}\n){lim}", qi(&name));
        let mut run = conn.execute(&create, []);
        // a row longer than a view's max_line_size: grow the view(s) and retry, up to a third of the memory limit
        while let Err(e) = &run {
            if !e.to_string().contains("Maximum line size") || !self.grow_views(conn)? { break }
            run = conn.execute(&create, []);
        }
        run.map_err(|e| {
            let m = e.to_string();
            if m.contains("INTERRUPT") { QueryError::Cancelled } else { QueryError::Duck(m) }
        })?;
        let columns = column_names(conn, &name)?;
        let total: usize = conn.query_row(&format!("SELECT count(*) FROM {}", qi(&name)), [], |r| r.get::<_, i64>(0))? as usize;
        Ok(ResultTable { db: self.clone(), name, columns, total })
    }
    /// Run on a worker thread with its own connection; never blocks the caller.
    pub fn spawn_query(&self, sql: String) -> QueryJob {
        let (tx, rx) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let conn = self.0.conn.lock().unwrap().try_clone();
        let (interrupt, handle) = match &conn { Ok(c) => (Some(c.interrupt_handle()), None::<()>), Err(_) => (None, None) };
        let _ = handle;
        let db = self.clone();
        let flag = cancelled.clone();
        std::thread::spawn(move || {
            let res = match conn {
                Err(e) => Err(QueryError::from(e)),
                Ok(c) => if flag.load(Ordering::SeqCst) { Err(QueryError::Cancelled) } else { db.query_on(&c, &sql, true, None) },
            };
            let res = match res { Err(_) if flag.load(Ordering::SeqCst) => Err(QueryError::Cancelled), r => r };
            let _ = tx.send(res);
        });
        QueryJob { rx: Mutex::new(rx), cancelled, interrupt }
    }
    pub(crate) fn run_sql_rows(&self, sql: &str) -> Result<Vec<Vec<Option<String>>>> {
        let conn = self.0.conn.lock().unwrap();
        fetch_rows(&conn, sql, 0)
    }
}

fn column_names(conn: &Connection, table: &str) -> Result<Vec<String>> {
    let mut st = conn.prepare(&format!("SELECT name FROM pragma_table_info({}) ORDER BY cid", lit(table)))?;
    let v = st.query_map([], |r| r.get::<_, String>(0))?.collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(v)
}

fn fetch_rows(conn: &Connection, sql: &str, ncols_hint: usize) -> Result<Vec<Vec<Option<String>>>> {
    let _ = ncols_hint;
    let mut st = conn.prepare(sql)?;
    let mut rows = st.query([])?;
    let mut out = vec![];
    let mut n = 0;
    while let Some(r) = rows.next()? {
        if n == 0 { n = r.as_ref().column_count() }
        out.push((0..n).map(|i| r.get::<_, Option<String>>(i)).collect::<std::result::Result<Vec<_>, _>>()?);
    }
    Ok(out)
}

/// First keyword must be a read-only statement start; comments are skipped. The wrapper makes everything else fail to parse.
fn guard_select(sql: &str) -> Result<String> {
    let mut s = sql.trim_start();
    loop {
        if let Some(r) = s.strip_prefix("--") { s = r.split_once('\n').map_or("", |x| x.1).trim_start() }
        else if let Some(r) = s.strip_prefix("/*") { s = r.split_once("*/").map_or("", |x| x.1).trim_start() }
        else { break }
    }
    let kw: String = s.chars().take_while(|c| c.is_ascii_alphabetic()).collect::<String>().to_lowercase();
    if !["select", "with", "from", "values", "table", "pivot", "unpivot", "summarize", "describe"].contains(&kw.as_str()) {
        return Err(QueryError::NotSelect(sql.chars().take(40).collect()));
    }
    Ok(sql.trim().trim_end_matches(';').to_string())
}

/// A query result kept inside DuckDB, fetched in pages. Dropped = freed.
pub struct ResultTable { db: Db, name: String, columns: Vec<String>, total: usize }
impl ResultTable {
    pub fn columns(&self) -> &[String] { &self.columns }
    pub fn total_rows(&self) -> usize { self.total }
    /// Rows `offset..offset+limit`, every value as text (None = SQL NULL).
    pub fn page(&self, offset: usize, limit: usize) -> Result<Vec<Vec<Option<String>>>> {
        let sel = self.columns.iter().map(|c| format!("CAST({} AS VARCHAR)", qi(c))).collect::<Vec<_>>().join(", ");
        self.db.run_sql_rows(&format!("SELECT {sel} FROM {} ORDER BY rowid LIMIT {limit} OFFSET {offset}", qi(&self.name)))
    }
    /// SQL name of the materialised result (for COPY by csvedit-export).
    pub fn table_name(&self) -> &str { &self.name }
    pub fn db(&self) -> &Db { &self.db }
    /// Run `COPY` of this result to a file; `options` is the DuckDB option list, e.g. `FORMAT PARQUET`.
    /// Written to `<path>.part` then renamed: a failure or a kill never leaves a half file under the final name.
    pub fn copy_to(&self, path: &Path, options: &str) -> Result<()> {
        let est = self.estimated_bytes();
        self.copy_to_sized(path, options, est)
    }
    /// Like `copy_to` with the expected output size, checked against the free disk space (plus a 64 MB margin) before writing.
    pub fn copy_to_sized(&self, path: &Path, options: &str, need: u64) -> Result<()> {
        self.db.copy_select_to(&format!("SELECT * FROM {} ORDER BY rowid", qi(&self.name)), path, options, need)
    }
    /// DuckDB's estimate of the materialised result size (bytes), 0 when unknown.
    fn estimated_bytes(&self) -> u64 {
        let conn = self.db.0.conn.lock().unwrap();
        conn.query_row(&format!("SELECT estimated_size * 64 FROM duckdb_tables() WHERE table_name = {}", lit(&self.name)), [], |r| r.get::<_, i64>(0)).map_or(0, |v| v.max(0) as u64)
    }
}
impl Drop for ResultTable {
    fn drop(&mut self) {
        if let Ok(c) = self.db.0.conn.lock() { let _ = c.execute_batch(&format!("DROP TABLE IF EXISTS {}", qi(&self.name))); }
    }
}

pub struct QueryJob { rx: Mutex<Receiver<Result<ResultTable>>>, cancelled: Arc<AtomicBool>, interrupt: Option<Arc<duckdb::InterruptHandle>> }
impl QueryJob {
    /// Non-blocking: the result once ready (taken once).
    pub fn try_result(&self) -> Option<Result<ResultTable>> { self.rx.lock().unwrap().try_recv().ok() }
    pub fn wait(&self) -> Result<ResultTable> { self.rx.lock().unwrap().recv().unwrap_or(Err(QueryError::Cancelled)) }
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        if let Some(h) = &self.interrupt { h.interrupt() }
    }
}

/// Text of a number in plain form: thousands separators dropped (space also means the no-break spaces), decimal mark made `.`.
fn num_text(v: &str, l: &NumLocale) -> String {
    if *l == NumLocale::PLAIN { return v.to_string() }
    let mut e = v.to_string();
    if let Some(t) = l.thousands {
        e = format!("replace({e}, {}, '')", lit(&t.to_string()));
        if t == ' ' { e = format!("replace(replace({e}, {}, ''), {}, '')", lit("\u{a0}"), lit("\u{202f}")) }
    }
    if l.decimal != '.' { e = format!("replace({e}, {}, '.')", lit(&l.decimal.to_string())) }
    e
}

/// DATE / TIMESTAMP expression for a text expression `v`; unparsable text is NULL.
fn date_expr(v: &str, f: &DateFmt, time: bool) -> String {
    let (ty, seps): (&str, &[&str]) = (if time { "TIMESTAMP" } else { "DATE" }, &["/", "-", "."]);
    let strp = |fmt: &str| format!("TRY_STRPTIME({v}, {})", lit(fmt));
    let fmts: Vec<String> = match f {
        DateFmt::Auto | DateFmt::Iso => return format!("TRY_CAST({v} AS {ty})"),
        DateFmt::Custom(c) => vec![c.clone()],
        DateFmt::Dmy | DateFmt::Mdy => {
            let (a, b) = if *f == DateFmt::Dmy { ("%d", "%m") } else { ("%m", "%d") };
            let mut out = vec![];
            for s in seps {
                if time { out.push(format!("{a}{s}{b}{s}%Y %H:%M:%S")); out.push(format!("{a}{s}{b}{s}%Y %H:%M")); }
                out.push(format!("{a}{s}{b}{s}%Y"));
            }
            out
        }
    };
    format!("CAST(COALESCE({}) AS {ty})", fmts.iter().map(|x| strp(x)).collect::<Vec<_>>().join(", "))
}

/// The row-level overlay of an edited file-backed table, when it can be applied to a `read_csv` scan of the source.
struct Overlay { edits: Vec<(usize, Vec<String>)>, deleted: Vec<std::ops::Range<usize>>, new: Vec<Vec<String>> }
fn overlay_of(t: &Table, ncols: usize) -> Option<Overlay> {
    use csvedit_core::LayoutPiece;
    let lay = t.overlay_layout()?;
    let h = lay.header_rows;
    let edits: Vec<_> = t.overlay_edits()?.into_iter().filter(|(fr, _)| *fr >= h).collect();
    let deleted: Vec<_> = t.overlay_deleted().ok()?.into_iter().filter_map(|r| { let lo = r.start.max(h); (lo < r.end).then_some(lo..r.end) }).collect();
    let new: Vec<Vec<String>> = lay.pieces.into_iter().filter_map(|p| match p { LayoutPiece::New(v) => Some(v), _ => None }).collect();
    // a column operation changes the width of the rows: not a row-level overlay
    // inline predicate size: beyond this many deleted ranges the copy path is the safer choice
    if deleted.len() > MAX_OVERLAY_RANGES { return None }
    if edits.iter().any(|(_, v)| v.len() != ncols) || new.iter().any(|v| v.len() != ncols) { return None }
    Some(Overlay { edits, deleted, new })
}
impl Overlay {
    /// Fills the small aux tables and returns the `CREATE VIEW` text (with `__SIZE__`).
    fn create_view(&self, conn: &Connection, name: &str, cols: &[String], scan: &str, header_rows: usize) -> Result<String> {
        let ddl = cols.iter().map(|c| format!("{} VARCHAR", qi(c))).collect::<Vec<_>>().join(", ");
        let (te, tn) = (qi(&format!("{name}__ov_edits")), qi(&format!("{name}__ov_new")));
        conn.execute_batch(&format!("CREATE TABLE {te}(__fr BIGINT, {ddl}); CREATE TABLE {tn}({ddl})"))?;
        {
            let mut ap = conn.appender(&format!("{name}__ov_edits"))?;
            for (fr, v) in &self.edits {
                let row = std::iter::once(duckdb::types::Value::BigInt(*fr as i64)).chain(v.iter().map(|c| duckdb::types::Value::Text(c.clone())));
                ap.append_row(duckdb::appender_params_from_iter(row))?;
            }
            ap.flush()?;
            let mut ap = conn.appender(&format!("{name}__ov_new"))?;
            for v in &self.new { ap.append_row(duckdb::appender_params_from_iter(v.iter().cloned()))?; }
            ap.flush()?;
        }
        let pick = cols.iter().map(|c| format!("CASE WHEN e.__fr IS NULL THEN b.{q} ELSE e.{q} END AS {q}", q = qi(c))).collect::<Vec<_>>().join(", ");
        // streaming row numbers: DuckDB keeps scan order with preserve_insertion_order (checked on 142 M rows), file row = rn + header_rows - 1
        let base = format!("SELECT row_number() OVER () + {} AS __fr, * FROM {scan}", header_rows as i64 - 1);
        // deleted file rows as an inline predicate: a range join (NOT EXISTS ... >= lo AND < hi) makes DuckDB materialise the whole scan (measured 412 MB on 1 GB)
        let del = if self.deleted.is_empty() { String::new() } else {
            let singles: Vec<String> = self.deleted.iter().filter(|r| r.end == r.start + 1).map(|r| r.start.to_string()).collect();
            let mut conds: Vec<String> = self.deleted.iter().filter(|r| r.end > r.start + 1).map(|r| format!("(b.__fr >= {} AND b.__fr < {})", r.start, r.end)).collect();
            if !singles.is_empty() { conds.push(format!("b.__fr IN ({})", singles.join(", "))) }
            format!(" WHERE NOT ({})", conds.join(" OR "))
        };
        let patched = format!("SELECT {pick} FROM ({base}) b LEFT JOIN {te} e ON e.__fr = b.__fr{del}");
        let tail = if self.new.is_empty() { String::new() } else { format!(" UNION ALL SELECT * FROM {tn}") };
        Ok(format!("CREATE VIEW {} AS {patched}{tail}", qi(name)))
    }
}
