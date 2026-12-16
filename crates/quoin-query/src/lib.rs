//! SQL layer over DuckDB (bundled). Our own strict validator (`quoin-core`) stays the authority:
//! a table with errors is refused; DuckDB then gets either the exact dialect (`read_csv`, clean on-disk file)
//! or the cells themselves (Appender: edited, lenient, UTF-16, comment lines...). Everything is VARCHAR (typing stays ours).
use quoin_core::{ColType, DateFmt, NumLocale, Table, TypeSpec};
use duckdb::Connection;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};

mod analytics;
pub mod completion;
pub mod cache;
pub use analytics::{Agg, JoinKind, SPILLING_MEDIAN_RUNS};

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
    /// DuckDB hit the spill cap (`max_temp_directory_size`): cap in MB, free disk in MB at start (None: unknown), whether the cap is free disk minus `KEEP_FREE_MB` (and not the configured one), and the spill folder.
    NoTempSpace { cap_mb: u64, free_mb: Option<u64>, from_disk: bool, dir: String },
    Duck(String),
}
impl std::fmt::Display for QueryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            QueryError::Invalid { errors, first } => {
                if quoin_core::lang::lang() == quoin_core::lang::Lang::Fr { write!(f, "{errors} {}, requête refusée (la première : {first}) ; corrigez le fichier ou ouvrez-le avec les options tolérantes", if *errors < 2 { "erreur de lecture" } else { "erreurs de lecture" }) }
                else { write!(f, "{errors} {}, refusing to query (first: {first}); fix the file or open with lenient flags", if *errors == 1 { "parse error" } else { "parse errors" }) }
            }
            QueryError::Empty => write!(f, "table has no columns"),
            QueryError::NotSelect(s) => write!(f, "only read-only SELECT-like statements are accepted, got: {s}"),
            QueryError::NoColumn(c) => write!(f, "no column {c:?}"),
            QueryError::DuplicateKey { side, key } => write!(f, "key is not unique in {side}: {key:?}"),
            QueryError::Cancelled => write!(f, "query cancelled"),
            QueryError::TooManyPivotValues(n) => write!(f, "pivot column has {n} distinct values (max {})", crate::analytics::MAX_PIVOT),
            QueryError::NoSpace { need, free } => write!(f, "not enough free disk space: need about {} MB, {} MB free", need >> 20, free >> 20),
            QueryError::NoTempSpace { cap_mb, free_mb, from_disk, dir } => {
                let fr = quoin_core::lang::lang() == quoin_core::lang::Lang::Fr;
                let keep = KEEP_FREE_MB >> 10;
                if fr {
                    let free = match free_mb { Some(m) => format!(" (espace libre au départ : {}{})", fmt_size(*m, true), if *from_disk { format!(", dont {keep} Gio sont toujours gardés") } else { String::new() }), None => String::new() };
                    write!(f, "Espace disque insuffisant pour les fichiers temporaires de cette opération : elle déborde sur disque au-delà du plafond {}{free}. Dossier : {dir}. Libérez de la place, filtrez le fichier d'abord ou choisissez une opération plus légère.", fmt_size(*cap_mb, true))
                } else {
                    let free = match free_mb { Some(m) => format!(" (free space at start: {}{})", fmt_size(*m, false), if *from_disk { format!(", of which {keep} GiB are always kept") } else { String::new() }), None => String::new() };
                    write!(f, "Not enough disk space for this operation's temporary files: it spills to disk beyond the cap of {}{free}. Folder: {dir}. Free some space, filter the file first or choose a lighter operation.", fmt_size(*cap_mb, false))
                }
            }
            QueryError::Duck(s) => write!(f, "{s}"),
        }
    }
}
impl std::error::Error for QueryError {}
impl From<duckdb::Error> for QueryError { fn from(e: duckdb::Error) -> Self { QueryError::from_engine(e.to_string()) } }
impl QueryError {
    /// An engine error text as our error: the spill-cap failure becomes `NoTempSpace` (with the cap, free disk and folder of the running instance), the rest stays `Duck`.
    pub fn from_engine(m: String) -> QueryError {
        if !m.contains("max_temp_directory_size") { return QueryError::Duck(m) }
        let (cap_mb, free_mb, from_disk, dir) = SPILL.lock().unwrap().clone().unwrap_or_default();
        QueryError::NoTempSpace { cap_mb, free_mb, from_disk, dir }
    }
}
/// What the running DuckDB was told about its spill folder at start: (cap MB, free disk MB or None, cap set by the free-disk reserve, folder). Read when the cap is hit.
static SPILL: Mutex<Option<(u64, Option<u64>, bool, String)>> = Mutex::new(None);
fn note_spill(cap_mb: u64, free_mb: u64, configured_mb: u64, dir: &Path) {
    let known = free_mb != u64::MAX;
    *SPILL.lock().unwrap() = Some((cap_mb, known.then_some(free_mb), known && cap_mb < configured_mb, dir.to_string_lossy().into_owned()))
}
/// Sizes for the user in French: Mio below 1 Gio, else Gio with one decimal.
/// A size in MiB/GiB (`Mio`/`Gio` in French).
fn fmt_size(mb: u64, fr: bool) -> String { let (m, g) = if fr { ("Mio", "Gio") } else { ("MiB", "GiB") }; if mb >= 1024 { format!("{:.1} {g}", mb as f64 / 1024.0) } else { format!("{mb} {m}") } }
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
    /// Cap on the spill directory (also clamped at start to the free disk space minus `KEEP_FREE_MB`, so the disk never fills up).
    pub max_temp_mb: u64,
}
/// Hard ceiling on `memory_limit_mb`, whatever the user or environment asks: leaves room for the table, the GUI and the allocator.
pub const MAX_MEMORY_MB: usize = 800;
/// What the whole process (app + every DuckDB operation of a session) may use; DuckDB's limit is set from what is left (T22).
pub const PROCESS_BUDGET_MB: usize = 1024;
/// What DuckDB uses beyond `memory_limit` (Parquet writer, hash tables outside the buffer manager, allocator slack): measured 250-330 MB.
pub const DUCKDB_OVERHEAD_MB: usize = 330;
/// Never lower than this: DuckDB needs a few buffers to spill at all.
pub const MIN_MEMORY_MB: usize = 64;
/// Resident memory of this process right now, in MB (0 when the platform gives no answer).
pub fn current_rss_mb() -> usize {
    #[cfg(target_os = "macos")]
    unsafe {
        let mut info: libc::proc_taskinfo = std::mem::zeroed();
        let n = libc::proc_pidinfo(libc::getpid(), libc::PROC_PIDTASKINFO, 0, &mut info as *mut _ as *mut libc::c_void, std::mem::size_of::<libc::proc_taskinfo>() as libc::c_int);
        if n as usize == std::mem::size_of::<libc::proc_taskinfo>() { return (info.pti_resident_size >> 20) as usize }
        0
    }
    #[cfg(target_os = "linux")]
    { std::fs::read_to_string("/proc/self/statm").ok().and_then(|t| t.split_whitespace().nth(1)?.parse::<usize>().ok()).map_or(0, |pages| pages * 4096 >> 20) }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    { 0 }
}
/// Memory the allocator holds free inside the process (MB): resident but reusable by the next allocation, so it does not add to what DuckDB can
/// still grow by. Measured: after a 3 M-row result is dropped the process stays at 376 MB with 5 MB in use.
pub fn allocator_free_mb() -> usize {
    #[cfg(target_os = "macos")]
    unsafe {
        #[repr(C)] #[derive(Default)] struct MStats { blocks_in_use: u32, size_in_use: usize, max_size_in_use: usize, size_allocated: usize }
        unsafe extern "C" { fn malloc_zone_statistics(zone: *mut libc::c_void, stats: *mut MStats); }
        let mut s = MStats::default();
        malloc_zone_statistics(std::ptr::null_mut(), &mut s);
        return s.size_allocated.saturating_sub(s.size_in_use) >> 20
    }
    #[cfg(target_os = "linux")]
    { unsafe { (libc::mallinfo2().fordblks >> 20) as usize } }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    { 0 }
}
/// The resident memory of the process that cannot be reused by DuckDB: RSS now minus what the allocator holds free.
pub fn live_rss_mb() -> usize { let rss = current_rss_mb(); rss.saturating_sub(allocator_free_mb() * REUSABLE_PERCENT / 100) }
/// How much of the allocator's free memory the next operation can really reuse (the rest is fragmented: measured on 10 GB, a diff at a 300 MB
/// limit grew the process by 197 MB on top of the retained pages).
const REUSABLE_PERCENT: usize = 50;
/// The DuckDB memory limit for the next query: the lowest of `want_mb`, the configured limit and what is left of the process budget
/// (1 GB - resident memory now - DuckDB's own overhead). RSS never shrinks, so each operation of a session gets a little less.
pub fn budget_limit_mb(want_mb: usize, configured_mb: usize, rss_mb: usize) -> usize {
    let left = PROCESS_BUDGET_MB.saturating_sub(rss_mb).saturating_sub(DUCKDB_OVERHEAD_MB);
    want_mb.min(configured_mb).min(left).max(MIN_MEMORY_MB)
}
/// Free disk space that spilling never uses.
pub const KEEP_FREE_MB: u64 = 10 * 1024;
/// A file-backed table at least this big (bytes) gets the spilling plans of group-by median and diff.
pub const BIG_TABLE_BYTES: u64 = 256 << 20;
/// `QUOIN_SQL_BIG_BYTES` overrides the threshold (tests of callers that build their own `Db`).
fn big_table_bytes() -> u64 { std::env::var("QUOIN_SQL_BIG_BYTES").ok().and_then(|v| v.parse().ok()).unwrap_or(BIG_TABLE_BYTES) }
impl Default for Limits {
    fn default() -> Self {
        Limits { memory_limit_mb: 600, threads: 2, temp_dir: std::env::temp_dir().join(format!("quoin-duckdb-{}", std::process::id())), max_temp_mb: 1 << 20 }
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
    /// size in bytes of the file behind each read_csv/overlay table (0 for in-memory tables)
    sizes: Mutex<HashMap<String, u64>>,
    long_range: AtomicUsize,
    big_bytes: AtomicU64,
    next: AtomicUsize,
    /// 0 = the budget reads the process size live; a test can force a value.
    base_mb: AtomicUsize,
    /// Set for a Db on the process-wide DuckDB instance: the schema holding this Db's tables, dropped with it.
    schema: Option<String>,
}

/// The schema the connection works in (`main`, or the Db's own on the shared instance): appenders need it spelled out.
fn current_schema(conn: &Connection) -> String { conn.query_row("SELECT current_schema()", [], |r| r.get::<_, String>(0)).unwrap_or_else(|_| "main".into()) }


/// An in-memory DuckDB with one or more registered tables. Cheap to clone (shared).
#[derive(Clone)]
pub struct Db(Arc<Inner>);

impl Drop for Inner {
    fn drop(&mut self) {
        if let Some(sc) = &self.schema {
            // the shared instance keeps running: this Db's tables go, its buffers return to the one pool
            if let Ok(c) = self.conn.lock() { let _ = c.execute_batch(&format!("USE memory.main; DROP SCHEMA IF EXISTS {} CASCADE", qi(sc))); }
            return
        }
        let _ = std::fs::remove_dir_all(&self.limits.temp_dir);
        let _ = std::fs::remove_dir(self.limits.temp_dir.parent().unwrap_or(Path::new("/nonexistent"))); // the shared parent, only when empty
    }
}

/// Memory limit while a COPY (Parquet...) runs.
const EXPORT_MEMORY_MB: usize = 400;
const INITIAL_LINE: usize = 2 << 20;
const NULLSTR: &str = "\u{1}quoin-null\u{1}";

impl Db {
    /// In-memory DuckDB with `Limits::from_env()` (600 MB by default).
    pub fn new() -> Result<Db> {
        if std::env::var_os("QUOIN_SQL_SHARED").is_some_and(|v| v == "off") { return Db::with_limits(Limits::from_env()) }
        Db::shared(Limits::from_env())
    }
    /// A Db on the ONE DuckDB instance of the process (own schema, own connection): its buffer pool and allocator are shared by every
    /// operation of a session, so what one operation frees the next reuses instead of the process growing by a new instance each time.
    fn shared(limits: Limits) -> Result<Db> {
        static ROOT: Mutex<Option<(Connection, PathBuf)>> = Mutex::new(None);
        static S: AtomicUsize = AtomicUsize::new(0);
        let mut g = ROOT.lock().unwrap();
        if g.is_none() {
            let mut l = limits.clone();
            l.temp_dir = l.temp_dir.join("shared");
            #[cfg(duckdb_static_ext)]
            static_ext::register();
            let conn = Connection::open_in_memory()?;
            let mem = l.memory_limit_mb.clamp(32, MAX_MEMORY_MB);
            let free_mb = free_space(&l.temp_dir).map_or(u64::MAX, |f| f >> 20);
            let max_temp = l.max_temp_mb.min(free_mb.saturating_sub(KEEP_FREE_MB).max(1024));
            note_spill(max_temp, free_mb, l.max_temp_mb, &l.temp_dir);
            std::fs::create_dir_all(&l.temp_dir).map_err(|e| QueryError::Duck(format!("temp dir: {e}")))?;
            conn.execute_batch(&format!(
                "SET memory_limit = '{mem}MB'; SET threads = {}; SET temp_directory = {}; SET max_temp_directory_size = '{max_temp}MB'; SET preserve_insertion_order = true; SET disabled_optimizers = 'common_subexpressions';",
                l.threads.max(1), lit(&l.temp_dir.to_string_lossy())))?;
            *g = Some((conn, l.temp_dir));
        }
        let (root, dir) = g.as_ref().unwrap();
        let conn = root.try_clone()?;
        let schema = format!("quoin_{}", S.fetch_add(1, Ordering::Relaxed));
        conn.execute_batch(&format!("CREATE SCHEMA {0}; USE memory.{0}", qi(&schema)))?;
        let mut limits = limits; limits.temp_dir = dir.clone();
        let base_mb = 0usize;
        Ok(Db(Arc::new(Inner { limits, conn: Mutex::new(conn), tables: Default::default(), next: AtomicUsize::new(0), views: Default::default(), sizes: Default::default(), big_bytes: AtomicU64::new(big_table_bytes()), long_range: AtomicUsize::new(LONG_RANGE), base_mb: AtomicUsize::new(base_mb), schema: Some(schema) })))
    }
    pub fn with_limits(mut limits: Limits) -> Result<Db> {
        // one spill directory per Db: dropping one instance must never delete another's files
        static N: AtomicUsize = AtomicUsize::new(0);
        limits.temp_dir = limits.temp_dir.join(format!("db{}", N.fetch_add(1, Ordering::Relaxed)));
        #[cfg(duckdb_static_ext)]
        static_ext::register();
        let conn = Connection::open_in_memory()?;
        let mem = limits.memory_limit_mb.clamp(32, MAX_MEMORY_MB);
        let free_mb = free_space(&limits.temp_dir).map_or(u64::MAX, |f| f >> 20);
        let max_temp = limits.max_temp_mb.min(free_mb.saturating_sub(KEEP_FREE_MB).max(1024));
        note_spill(max_temp, free_mb, limits.max_temp_mb, &limits.temp_dir);
        std::fs::create_dir_all(&limits.temp_dir).map_err(|e| QueryError::Duck(format!("temp dir: {e}")))?;
        conn.execute_batch(&format!(
            "SET memory_limit = '{mem}MB'; SET threads = {}; SET temp_directory = {}; SET max_temp_directory_size = '{max_temp}MB'; SET preserve_insertion_order = true; SET disabled_optimizers = 'common_subexpressions';",
            limits.threads.max(1), lit(&limits.temp_dir.to_string_lossy())))?;
        let base_mb = 0usize;
        Ok(Db(Arc::new(Inner { limits, conn: Mutex::new(conn), tables: Default::default(), next: AtomicUsize::new(0), views: Default::default(), sizes: Default::default(), big_bytes: AtomicU64::new(big_table_bytes()), long_range: AtomicUsize::new(LONG_RANGE), base_mb: AtomicUsize::new(base_mb), schema: None })))
    }
    /// Test hook: deleted ranges of at least `n` rows use the inline predicate (default 1 Mi rows).
    #[doc(hidden)]
    pub fn set_overlay_long_range(&self, n: usize) { self.0.long_range.store(n.max(2), Ordering::Relaxed) }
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
        let kind: Option<String> = conn.query_row("SELECT table_type FROM information_schema.tables WHERE table_name = ? AND table_schema = current_schema()", [name], |r| r.get(0)).ok();
        match kind.as_deref() { Some("VIEW") => conn.execute_batch(&format!("DROP VIEW {}", qi(name)))?, Some(_) => conn.execute_batch(&format!("DROP TABLE {}", qi(name)))?, None => {} }
        conn.execute_batch(&format!("DROP TABLE IF EXISTS {0}; DROP TABLE IF EXISTS {1}; DROP TABLE IF EXISTS {2}; DROP TABLE IF EXISTS {3}", qi(&format!("{name}__ov_edits")), qi(&format!("{name}__ov_new")), qi(&format!("{name}__ov_del")), qi(&format!("{name}__ov_ins"))))?;
        let d = table.dialect();
        let enc = table.encoding();
        let dirty = table.is_dirty();
        // an edited file-backed table is patched from core's overlay (edited/deleted/inserted rows), as long as it only has row-level edits
        let long = self.0.long_range.load(Ordering::Relaxed);
        let ov = if dirty { overlay_of(table, cols.len(), long) } else { None };
        let fast = path.filter(|_| {
            (!dirty || ov.is_some()) && !table.is_lossy() && matches!(enc, quoin_core::Encoding::Utf8 | quoin_core::Encoding::Utf8Bom)
                && table.ncols() > 1 /* blank line = 1 empty field for us, skipped by DuckDB */ && d.comment.is_none() && !d.tsv_escapes && table.allow().names().is_empty()
        });
        let how = if let Some(p) = fast {
            let colspec = cols.iter().map(|c| format!("{}: 'VARCHAR'", lit(c))).collect::<Vec<_>>().join(", ");
            let (quote, escape) = match d.quote { None => (String::new(), String::new()), Some(q) => ((q as char).to_string(), if d.backslash { "\\".to_string() } else { (q as char).to_string() }) };
            let size = INITIAL_LINE;
            let scan = format!(
                "read_csv({}, delim={}, quote={}, escape={}, header={}, columns={{{colspec}}}, nullstr={}, auto_detect=false, max_line_size=__SIZE__, parallel=true)",
                lit(&p.to_string_lossy()), lit(&(d.delim as char).to_string()), lit(&quote), lit(&escape), table.header_rows() == 1, lit(NULLSTR));
            // a big clean-enough file: scan its Parquet copy (converted once, see cache.rs) instead of parsing the CSV on every operation
            let file_bytes = std::fs::metadata(p).map_or(0, |m| m.len());
            let (scan, parquet) = if file_bytes > 0 && file_bytes >= self.0.big_bytes.load(Ordering::Relaxed) {
                match self.parquet_copy(&conn, &scan, p, file_bytes) {
                    Some(pq) => (format!("read_parquet({})", lit(&pq.to_string_lossy())), true),
                    None => (scan, false),
                }
            } else { (scan, false) };
            let sql = match &ov {
                None => format!("CREATE VIEW {} AS SELECT * FROM {scan}", qi(name)),
                Some(ov) => ov.create_view(&conn, name, &cols, &scan, table.header_rows(), long)?,
            };
            let sql_now = sql.replace("__SIZE__", &size.to_string());
            conn.execute_batch(&sql_now)?; // a view: the file is streamed on every query, nothing is copied into RAM
            self.0.views.lock().unwrap().insert(name.to_string(), (sql, size));
            let _ = parquet;
            if ov.is_some() { LoadPath::Overlay } else { LoadPath::ReadCsv }
        } else {
            conn.execute_batch(&format!("CREATE TABLE {}({ddl})", qi(name)))?;
            let mut ap = conn.appender_to_db(name, &current_schema(&conn))?;
            for r in table.header_rows()..table.nrows() {
                let n = table.row_len(r);
                let row = (0..cols.len()).map(|c| if c < n { Some(table.get(r, c).into_owned()) } else { None });
                ap.append_row(duckdb::appender_params_from_iter(row))?;
            }
            ap.flush()?;
            LoadPath::Appender
        };
        let bytes = if how == LoadPath::Appender { 0 } else { path.and_then(|p| std::fs::metadata(p).ok()).map_or(0, |m| m.len()) };
        self.0.sizes.lock().unwrap().insert(name.to_string(), bytes);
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
    /// Size of the file behind a registered table (0 when it lives in memory).
    /// Test hook: tables of at least `n` bytes take the spilling plans (default `BIG_TABLE_BYTES`; 0 forces them for every file-backed table).
    #[doc(hidden)]
    pub fn set_big_table_bytes(&self, n: u64) { self.0.big_bytes.store(n, Ordering::Relaxed) }
    /// True when the file behind `name` is big enough for the spilling plans.
    pub fn is_big(&self, name: &str) -> bool { let n = self.0.sizes.lock().unwrap().get(name).copied(); n.is_some_and(|b| b > 0 && b >= self.0.big_bytes.load(Ordering::Relaxed)) || (n.is_some() && self.0.big_bytes.load(Ordering::Relaxed) == 0) }
    pub fn table_bytes(&self, name: &str) -> u64 { self.0.sizes.lock().unwrap().get(name).copied().unwrap_or(0) }
    /// Run statements (no result) with the memory limit lowered to at most `mem_mb` and `preserve_insertion_order` off (spilling plans
    /// do not need file order); both restored after.
    pub(crate) fn exec_spilling(&self, sqls: &[String], mem_mb: usize) -> Result<()> {
        let conn = self.0.conn.lock().unwrap();
        let normal = self.0.limits.memory_limit_mb.clamp(32, MAX_MEMORY_MB);
        let lim = self.budget_mb(mem_mb);
        let _ = conn.execute_batch(&format!("SET memory_limit = '{lim}MB'; SET preserve_insertion_order = false", ));
        let trace = std::env::var_os("QUOIN_SQL_TRACE").is_some();
        let r = (|| { for q in sqls { let t0 = std::time::Instant::now(); let r = self.run_growing(&conn, q); if trace { eprintln!("[sql {:>6.1}s] {} -> {}", t0.elapsed().as_secs_f32(), q.chars().take(110).collect::<String>(), if r.is_ok() { "ok".to_string() } else { "ERR".into() }) } r? } Ok(()) })();
        let _ = conn.execute_batch(&format!("SET memory_limit = '{normal}MB'; SET preserve_insertion_order = true"));
        r
    }
    /// `query_trusted` under a lowered memory limit (see `exec_spilling`).
    pub(crate) fn query_trusted_spilling(&self, sql: &str, mem_mb: usize) -> Result<ResultTable> {
        let conn = self.0.conn.lock().unwrap();
        let normal = self.0.limits.memory_limit_mb.clamp(32, MAX_MEMORY_MB);
        let lim = self.budget_mb(mem_mb);
        let _ = conn.execute_batch(&format!("SET memory_limit = '{lim}MB'; SET preserve_insertion_order = false"));
        let r = self.query_on(&conn, sql, false, None);
        let _ = conn.execute_batch(&format!("SET memory_limit = '{normal}MB'; SET preserve_insertion_order = true"));
        r
    }
    /// The resident memory of the process NOW (what the budget counts: the limit of every query comes from what is left of the 1 GB, read again
    /// before each statement), or the value forced by `set_process_base_mb`.
    pub fn process_base_mb(&self) -> usize { match self.0.base_mb.load(Ordering::Relaxed) { 0 => live_rss_mb(), n => n } }
    /// Test hook: pretend the process is `n` MB resident (0 = read the real size again).
    #[doc(hidden)]
    pub fn set_process_base_mb(&self, n: usize) { self.0.base_mb.store(n, Ordering::Relaxed) }
    /// `budget_limit_mb` with this instance's configured limit and the resident memory now; traced with QUOIN_SQL_TRACE.
    fn budget_mb(&self, want_mb: usize) -> usize {
        let normal = self.0.limits.memory_limit_mb.clamp(32, MAX_MEMORY_MB);
        let rss = self.process_base_mb();
        // QUOIN_SQL_BUDGET=off: the old fixed limits (for before/after measurements only)
        let lim = if std::env::var_os("QUOIN_SQL_BUDGET").is_some_and(|v| v == "off") { want_mb.min(normal) } else { budget_limit_mb(want_mb, normal, rss) };
        if std::env::var_os("QUOIN_SQL_TRACE").is_some() { eprintln!("[sql budget] base {rss} MB (rss now {} MB, allocator free {} MB), wanted {want_mb}, configured {normal} -> memory_limit {lim} MB", current_rss_mb(), allocator_free_mb()) }
        lim
    }
    /// The limit of an ordinary query: the configured one, lowered to what the process budget still allows.
    fn set_normal_limit(&self, conn: &Connection) {
        let normal = self.0.limits.memory_limit_mb.clamp(32, MAX_MEMORY_MB);
        let lim = self.budget_mb(normal);
        if let Err(e) = conn.execute_batch(&format!("SET memory_limit = '{lim}MB'")) { eprintln!("[sql budget] SET memory_limit {lim} MB refused: {e}") }
    }
    pub(crate) fn next_id(&self) -> usize { self.0.next.fetch_add(1, Ordering::Relaxed) }
    pub fn load_path(&self, name: &str) -> Option<LoadPath> { self.0.tables.lock().unwrap().get(name).map(|x| x.1) }
    /// Column names (as DuckDB sees them) of a registered table.
    pub fn columns(&self, name: &str) -> Option<Vec<String>> { self.0.tables.lock().unwrap().get(name).map(|x| x.0.clone()) }

    /// Run a read-only statement and keep its result as a virtual table (paged). Blocks: call from a worker, or use `spawn_query`.
    pub fn query(&self, sql: &str) -> Result<ResultTable> {
        let conn = self.0.conn.lock().unwrap();
        self.set_normal_limit(&conn);
        self.query_on(&conn, sql, true, None)
    }
    /// Like `query`, keeping only the first `limit` rows (the limit is part of the statement: the rest is never materialised).
    pub fn query_limit(&self, sql: &str, limit: usize) -> Result<ResultTable> {
        let conn = self.0.conn.lock().unwrap();
        self.set_normal_limit(&conn);
        self.query_on(&conn, sql, true, Some(limit))
    }
    /// SQL generated by this crate (identifiers quoted, values literal-escaped): no statement-kind guard.
    pub(crate) fn query_trusted(&self, sql: &str) -> Result<ResultTable> {
        let conn = self.0.conn.lock().unwrap();
        self.set_normal_limit(&conn);
        self.query_on(&conn, sql, false, None)
    }
    /// Stream a SELECT built by this crate straight to a file (nothing is materialised): `<path>.part` then rename, with a free-space check
    /// against `need` bytes (plus 64 MB). A failure leaves neither the target nor the `.part`.
    pub fn copy_select_to(&self, select: &str, path: &Path, options: &str, need: u64) -> Result<()> {
        self.copy_select_with(select, path, options, need, EXPORT_MEMORY_MB, true)
    }
    /// `copy_select_to` with the memory it may use and whether the output must keep the scan order (a join does not need it: the setting
    /// makes DuckDB hold less in flight).
    pub(crate) fn copy_select_with(&self, select: &str, path: &Path, options: &str, need: u64, mem_mb: usize, ordered: bool) -> Result<()> {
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
            let _ = conn.execute_batch(&format!("SET memory_limit = '{}MB'", self.budget_mb(mem_mb)));
            if !ordered { let _ = conn.execute_batch("SET preserve_insertion_order = false"); }
            let r = self.run_growing(&conn, &sql);
            if !ordered { let _ = conn.execute_batch("SET preserve_insertion_order = true"); }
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
            if m.contains("INTERRUPT") { QueryError::Cancelled } else { QueryError::from_engine(m) }
        })?;
        let columns = column_names(conn, &name)?;
        let total: usize = conn.query_row(&format!("SELECT count(*) FROM {}", qi(&name)), [], |r| r.get::<_, i64>(0))? as usize;
        Ok(ResultTable { db: self.clone(), name, columns, total })
    }
    /// Run on a worker thread with its own connection; never blocks the caller.
    pub fn spawn_query(&self, sql: String) -> QueryJob {
        let (tx, rx) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let conn = self.0.conn.lock().unwrap().try_clone().and_then(|c| { if let Some(sc) = &self.0.schema { c.execute_batch(&format!("USE memory.{}", qi(sc)))?; } Ok(c) });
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
    /// SQL name of the materialised result (for COPY by quoin-export).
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
        conn.query_row(&format!("SELECT estimated_size * 64 FROM duckdb_tables() WHERE table_name = {} AND schema_name = current_schema()", lit(&self.name)), [], |r| r.get::<_, i64>(0)).map_or(0, |v| v.max(0) as u64)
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
struct Overlay {
    edits: Vec<(usize, Vec<String>)>,
    deleted: Vec<std::ops::Range<usize>>,
    /// inserted rows with the file row they follow (`None` = before the first data row), in grid order; unsorted views only
    anchored: Vec<(Option<usize>, Vec<String>)>,
    /// inserted rows of a sorted view: no anchor, appended after the file rows
    loose: Vec<Vec<String>>,
}
/// Deleted ranges at least this long are an inline predicate (a disjoint set has at most rows / LONG_RANGE of them); shorter ones go through a bucket hash join.
const LONG_RANGE: usize = 1 << 20;
const INLINE_RANGES: usize = 64;
/// The OR-predicate shortcut (the test hook `set_overlay_long_range` turns it off so the map paths are exercised).
fn inline_ok(n: usize, long: usize) -> bool { n <= INLINE_RANGES && long == LONG_RANGE }
const MAX_LONG_RANGES: usize = 4000;
fn overlay_of(t: &Table, ncols: usize, long: usize) -> Option<Overlay> {
    use quoin_core::LayoutPiece;
    let lay = t.overlay_layout()?;
    let h = lay.header_rows;
    let edits: Vec<_> = t.overlay_edits()?.into_iter().filter(|(fr, _)| *fr >= h).collect();
    let deleted: Vec<_> = t.overlay_deleted().ok()?.into_iter().filter_map(|r| { let lo = r.start.max(h); (lo < r.end).then_some(lo..r.end) }).collect();
    let sorted = lay.sorted.is_some();
    let (mut anchored, mut loose) = (vec![], vec![]);
    let mut last: Option<usize> = None;
    for p in lay.pieces {
        match p {
            LayoutPiece::File { file_start, len } => if len > 0 && file_start + len > h { last = Some(file_start + len - 1) },
            LayoutPiece::New(v) => if sorted { loose.push(v) } else { anchored.push((last.filter(|l| *l >= h), v)) },
        }
    }
    if deleted.iter().filter(|r| r.end - r.start >= long).count() > MAX_LONG_RANGES { return None }
    // a column operation changes the width of the rows: not a row-level overlay
    if edits.iter().any(|(_, v)| v.len() != ncols) || anchored.iter().any(|(_, v)| v.len() != ncols) || loose.iter().any(|v| v.len() != ncols) { return None }
    Some(Overlay { edits, deleted, anchored, loose })
}
impl Overlay {
    /// Fills the small aux tables and returns the `CREATE VIEW` text (with `__SIZE__`).
    fn create_view(&self, conn: &Connection, name: &str, cols: &[String], scan: &str, header_rows: usize, long: usize) -> Result<String> {
        let ddl = cols.iter().map(|c| format!("{} VARCHAR", qi(c))).collect::<Vec<_>>().join(", ");
        let (te, tn, tdel, tins) = (qi(&format!("{name}__ov_edits")), qi(&format!("{name}__ov_new")), qi(&format!("{name}__ov_del")), qi(&format!("{name}__ov_ins")));
        conn.execute_batch(&format!("CREATE TABLE {te}(__fr BIGINT, {ddl}); CREATE TABLE {tn}({ddl}); CREATE TABLE {tdel}(bk BIGINT, lo BIGINT, hi BIGINT); CREATE TABLE {tins}(__anchor BIGINT, __k BIGINT, {ddl})"))?;
        {
            let mut ap = conn.appender_to_db(&format!("{name}__ov_edits"), &current_schema(conn))?;
            for (fr, v) in &self.edits {
                let row = std::iter::once(duckdb::types::Value::BigInt(*fr as i64)).chain(v.iter().map(|c| duckdb::types::Value::Text(c.clone())));
                ap.append_row(duckdb::appender_params_from_iter(row))?;
            }
            ap.flush()?;
            let mut ap = conn.appender_to_db(&format!("{name}__ov_new"), &current_schema(conn))?;
            for v in &self.loose { ap.append_row(duckdb::appender_params_from_iter(v.iter().cloned()))?; }
            ap.flush()?;
            let mut ap = conn.appender_to_db(&format!("{name}__ov_del"), &current_schema(conn))?;
            for r in self.deleted.iter().filter(|r| !inline_ok(self.deleted.len(), long) && r.end - r.start < long) {
                // each short range overlaps at most two buckets
                for bk in (r.start / long)..=((r.end - 1) / long) { ap.append_row([bk as i64, r.start as i64, r.end as i64])?; }
            }
            ap.flush()?;
            let mut ap = conn.appender_to_db(&format!("{name}__ov_ins"), &current_schema(conn))?;
            for (k, (anchor, v)) in self.anchored.iter().enumerate().filter(|(_, (a, _))| a.is_some()) {
                let row = [duckdb::types::Value::BigInt(anchor.unwrap() as i64), duckdb::types::Value::BigInt(k as i64)].into_iter().chain(v.iter().map(|c| duckdb::types::Value::Text(c.clone())));
                ap.append_row(duckdb::appender_params_from_iter(row))?;
            }
            ap.flush()?;
        }
        // NO JOIN: a hash join / anti join reorders rows between morsels (measured: order differs run to run). Instead each row looks itself up
        // in constant MAPs built once from the small aux tables (uncorrelated scalar subqueries), which keeps scan order.
        // streaming row numbers: DuckDB keeps scan order with preserve_insertion_order (checked on 142 M rows), file row = rn + header_rows - 1
        let base = format!("SELECT row_number() OVER () + {} AS __fr, * FROM {scan}", header_rows as i64 - 1);
        let rec = |pre: &str| format!("{{{}}}", cols.iter().map(|c| format!("{}: {pre}{}", lit(c), qi(c))).collect::<Vec<_>>().join(", "));
        let has_edits = !self.edits.is_empty();
        let ed = if has_edits { format!(", (SELECT map(list(__fr), list({})) FROM {te})[b.__fr] AS __ed", rec("")) } else { String::new() };
        let pick = cols.iter().map(|c| if has_edits { format!("coalesce(struct_extract(x.__ed, {}), x.{q}) AS {q}", lit(c), q = qi(c)) } else { format!("x.{q}", q = qi(c)) }).collect::<Vec<_>>().join(", ");
        // deleted rows: long ranges are an inline predicate, short ones a lookup of the row's bucket (fr / long) in a constant map of its ranges
        let mut conds = vec![];
        // up to INLINE_RANGES ranges: a plain OR predicate is the cheapest; beyond that, lookups in a constant map
        let inline_all = inline_ok(self.deleted.len(), long);
        let is_long = |r: &std::ops::Range<usize>| inline_all || r.end - r.start >= long;
        let long_conds: Vec<String> = self.deleted.iter().filter(|r| is_long(r)).map(|r| format!("(x.__fr >= {} AND x.__fr < {})", r.start, r.end)).collect();
        if !long_conds.is_empty() { conds.push(format!("NOT ({})", long_conds.join(" OR "))) }
        let short: Vec<&std::ops::Range<usize>> = self.deleted.iter().filter(|r| !is_long(r)).collect();
        if !short.is_empty() {
            let (mapq, key) = if short.iter().all(|r| r.end == r.start + 1) {
                (format!("(SELECT map(list(bk), list(los)) FROM (SELECT bk, list(lo) AS los FROM {tdel} GROUP BY bk))[x.__fr // {long}]"), "list_contains(%, x.__fr)")
            } else {
                (format!("(SELECT map(list(bk), list(rs)) FROM (SELECT bk, list({{'lo': lo, 'hi': hi}}) AS rs FROM {tdel} GROUP BY bk))[x.__fr // {long}]"), "list_bool_or(list_transform(%, lambda r: x.__fr >= r.lo AND x.__fr < r.hi))")
            };
            conds.push(format!("NOT coalesce({}, false)", key.replace('%', &mapq)));
        }
        let del = if conds.is_empty() { String::new() } else { format!(" WHERE {}", conds.join(" AND ")) };
        let has_anchored = self.anchored.iter().any(|(a, _)| a.is_some());
        let rows = format!("SELECT x.__fr, {pick} FROM (SELECT b.*{ed} FROM ({base}) b) x{del}");
        let patched = if has_anchored {
            // every file row carries the inserted rows that follow it: [row] || following, unnested in order
            format!("SELECT s.* FROM (SELECT unnest([{row}] || coalesce((SELECT map(list(__anchor), list(rs)) FROM (SELECT __anchor, list({irow} ORDER BY __k) AS rs FROM {tins} GROUP BY __anchor))[p.__fr], [])) AS s FROM ({rows}) p)",
                row = rec("p."), irow = rec(""))
        } else if has_edits || !conds.is_empty() {
            format!("SELECT {} FROM ({rows}) p", cols.iter().map(|c| format!("p.{}", qi(c))).collect::<Vec<_>>().join(", "))
        } else { format!("SELECT * EXCLUDE (__fr) FROM ({base})") };
        let front: Vec<&Vec<String>> = self.anchored.iter().filter(|(a, _)| a.is_none()).map(|(_, v)| v).collect();
        let mut out = patched;
        if !front.is_empty() {
            let rows = front.iter().map(|v| format!("({})", v.iter().map(|c| lit(c)).collect::<Vec<_>>().join(", "))).collect::<Vec<_>>().join(", ");
            out = format!("SELECT * FROM (VALUES {rows}) AS f({}) UNION ALL {out}", cols.iter().map(|c| qi(c)).collect::<Vec<_>>().join(", "));
        }
        if !self.loose.is_empty() { out = format!("{out} UNION ALL SELECT * FROM {tn}") }
        Ok(format!("CREATE VIEW {} AS {out}", qi(name)))
    }
}

/// Official static DuckDB archives keep the extensions out of libduckdb_static.a: each one exports
/// `duckdb_extension_<name>_describe` and the application registers it once, before the first database is opened.
#[cfg(duckdb_static_ext)]
mod static_ext {
    use std::os::raw::c_void;
    unsafe extern "C" {
        fn duckdb_register_static_extension(describe: *const c_void) -> i32;
        fn duckdb_extension_core_functions_describe(d: *mut c_void) -> i32;
        fn duckdb_extension_parquet_describe(d: *mut c_void) -> i32;
        fn duckdb_extension_json_describe(d: *mut c_void) -> i32;
        fn duckdb_extension_icu_describe(d: *mut c_void) -> i32;
        fn duckdb_extension_autocomplete_describe(d: *mut c_void) -> i32;
    }
    pub fn register() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| unsafe {
            for (name, f) in [("core_functions", duckdb_extension_core_functions_describe as unsafe extern "C" fn(*mut c_void) -> i32), ("parquet", duckdb_extension_parquet_describe), ("json", duckdb_extension_json_describe), ("icu", duckdb_extension_icu_describe), ("autocomplete", duckdb_extension_autocomplete_describe)] {
                let rc = duckdb_register_static_extension(f as *const c_void);
                if rc != 0 { eprintln!("quoin: static DuckDB extension {name} failed to register ({rc})") }
            }
        });
    }
}
