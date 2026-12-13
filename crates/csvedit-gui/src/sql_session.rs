//! SQL session behind the SQL panel (feature `sql`): one DuckDB per window, tables registered lazily on the worker thread,
//! queries run on a worker with cancel, results stay inside DuckDB and are fetched in pages. Rendering-free; the UI thread never
//! waits on DuckDB (design/sql-join.md section 0.4). A table with strict errors is refused by `Db::register` (our validator decides).
use csvedit_core::Table;
use csvedit_query::{Db, QueryError, ResultTable};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex, RwLock};

/// One open document as the SQL layer sees it.
#[derive(Clone)]
pub struct SqlTable { pub name: String, pub table: Arc<RwLock<Table>>, pub path: Option<PathBuf>, /// bumps when the document changed (re-register)
    pub version: u64 }

/// File stem made usable as an SQL name (`my file.csv` -> `my_file`; empty -> `t`).
pub fn table_name(stem: &str) -> String {
    let s: String = stem.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c.to_ascii_lowercase() } else { '_' }).collect();
    let s = s.trim_matches('_').to_string();
    if s.is_empty() { "t".into() } else if s.starts_with(|c: char| c.is_ascii_digit()) { format!("t_{s}") } else { s }
}

#[derive(Debug)]
pub enum SqlState { Idle, Running, Done { columns: Vec<String>, total: usize }, Failed(String), Cancelled }

type Outcome = Result<ResultTable, QueryError>;
pub struct SqlSession {
    db: Db,
    registered: Arc<Mutex<HashMap<String, u64>>>,
    state: SqlState,
    rx: Option<Receiver<Outcome>>,
    cancel: Arc<AtomicBool>,
    result: Option<ResultTable>,
}

impl SqlSession {
    pub fn new() -> Result<SqlSession, QueryError> {
        Ok(SqlSession { db: Db::new()?, registered: Arc::default(), state: SqlState::Idle, rx: None, cancel: Arc::new(AtomicBool::new(false)), result: None })
    }
    pub fn db(&self) -> &Db { &self.db }
    pub fn state(&self) -> &SqlState { &self.state }
    pub fn is_running(&self) -> bool { matches!(self.state, SqlState::Running) }

    /// Start a query. Returns at once; tables are (re)registered on the worker when their version changed.
    pub fn run(&mut self, sql: &str, tables: Vec<SqlTable>) -> Result<(), String> {
        if self.is_running() { return Err("une requête est déjà en cours".into()) }
        self.result = None;
        let (tx, rx) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let (db, reg, sql, c2) = (self.db.clone(), self.registered.clone(), sql.to_string(), cancel.clone());
        std::thread::spawn(move || {
            let prep = (|| -> Result<(), QueryError> {
                for t in &tables {
                    if reg.lock().unwrap().get(&t.name) == Some(&t.version) { continue }
                    let g = t.table.read().unwrap();
                    db.register(&t.name, &g, t.path.as_deref())?;
                    reg.lock().unwrap().insert(t.name.clone(), t.version);
                }
                Ok(())
            })();
            if let Err(e) = prep { let _ = tx.send(Err(e)); return }
            let job = db.spawn_query(sql);
            loop {
                if c2.load(Ordering::SeqCst) { job.cancel() }
                if let Some(r) = job.try_result() { let _ = tx.send(r); return }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        });
        self.rx = Some(rx);
        self.cancel = cancel;
        self.state = SqlState::Running;
        Ok(())
    }
    pub fn cancel(&mut self) { self.cancel.store(true, Ordering::SeqCst) }
    /// Collect the outcome if it arrived. True when the state changed.
    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.rx else { return false };
        let out = match rx.try_recv() { Ok(o) => o, Err(std::sync::mpsc::TryRecvError::Empty) => return false, Err(_) => Err(QueryError::Cancelled) };
        self.rx = None;
        self.state = match out {
            Ok(r) => { let s = SqlState::Done { columns: r.columns().to_vec(), total: r.total_rows() }; self.result = Some(r); s }
            Err(QueryError::Cancelled) => SqlState::Cancelled,
            Err(e) => SqlState::Failed(e.to_string()),
        };
        true
    }
    /// A page of the result (NULL = None). Small, called from the UI thread for the visible window only.
    pub fn page(&self, offset: usize, limit: usize) -> Result<Vec<Vec<Option<String>>>, String> {
        self.result.as_ref().ok_or("no result".to_string())?.page(offset, limit).map_err(|e| e.to_string())
    }
}
