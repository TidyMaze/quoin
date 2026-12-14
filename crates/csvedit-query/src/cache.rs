//! Parquet cache of big CSV files (T29, ADR 0030). The first SQL operation on a file of 256 MiB or more converts it ONCE to Parquet in the
//! app cache directory (never next to the user's file); every later operation scans the Parquet instead of parsing the CSV again.
//! The Parquet keeps the CSV's row order and holds the data rows only, so the row numbering of the overlay (`row_number() OVER ()` over the
//! scan) is the same over either source. A cache entry is named `<hash of the path>-<size>-<mtime>.parquet`: a changed file has a new name and
//! the old entry is deleted. The directory is capped (LRU by modification time, touched on every use).
use super::*;
use std::sync::atomic::AtomicBool;

/// Total size of the cache directory above which the least recently used entries are deleted (MB; `QUOIN_CACHE_MAX_MB`).
pub const CACHE_MAX_MB: u64 = 10 * 1024;
/// A Parquet is about this fraction of its CSV (measured: 1 GB -> 197 MB, 10 GB -> 1.95 GB); used to size the free-space check.
const PARQUET_RATIO: f64 = 0.25;

/// What the cache did for the last registration (for the status bar and the tests).
#[derive(Clone, Debug, PartialEq)]
pub enum CacheEvent { Hit, Converted { secs: f64, bytes: u64 }, RefusedSpace { need: u64, free: u64 }, Failed(String) }
static LAST: Mutex<Option<CacheEvent>> = Mutex::new(None);
pub fn last_cache_event() -> Option<CacheEvent> { LAST.lock().unwrap().clone() }
fn note(e: CacheEvent) { *LAST.lock().unwrap() = Some(e) }

static CONVERTING: AtomicBool = AtomicBool::new(false);
static DONE: AtomicU64 = AtomicU64::new(0);
static TOTAL: AtomicU64 = AtomicU64::new(0);
/// `(bytes written, estimated total)` while a conversion runs, else `None`: the status bar shows "Préparation de la copie rapide... N %".
pub fn cache_progress() -> Option<(u64, u64)> { CONVERTING.load(Ordering::Relaxed).then(|| (DONE.load(Ordering::Relaxed), TOTAL.load(Ordering::Relaxed))) }

/// `QUOIN_CACHE_DIR`, else `~/Library/Caches/quoin` (macOS) or `$XDG_CACHE_HOME/quoin` / `~/.cache/quoin`.
pub fn cache_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("QUOIN_CACHE_DIR") { return PathBuf::from(d) }
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    if cfg!(target_os = "macos") { home.join("Library/Caches/quoin") }
    else { std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".cache")).join("quoin") }
}
fn enabled() -> bool { !std::env::var_os("QUOIN_PARQUET_CACHE").is_some_and(|v| v == "off") }
fn fnv(s: &str) -> u64 { s.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3)) }
/// The cache entry of this file in its current state.
pub fn entry_path(file: &Path) -> Option<PathBuf> {
    let m = std::fs::metadata(file).ok()?;
    let canon = file.canonicalize().unwrap_or_else(|_| file.to_path_buf());
    let mtime = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
    Some(cache_dir().join(format!("{:016x}-{}-{}.parquet", fnv(&canon.to_string_lossy()), m.len(), mtime)))
}
fn max_bytes() -> u64 { std::env::var("QUOIN_CACHE_MAX_MB").ok().and_then(|v| v.parse::<u64>().ok()).unwrap_or(CACHE_MAX_MB) << 20 }

/// Delete the entries of the same file with another size or mtime, then the least recently used ones until the directory fits the cap.
fn tidy(dir: &Path, keep: &Path) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let prefix = keep.file_name().and_then(|n| n.to_str()).and_then(|n| n.split('-').next()).unwrap_or("").to_string();
    let mut all: Vec<(PathBuf, u64, std::time::SystemTime)> = vec![];
    for e in rd.flatten() {
        let p = e.path();
        let Some(name) = p.file_name().and_then(|n| n.to_str()).map(String::from) else { continue };
        if name.ends_with(".part") && p != keep.with_extension("parquet.part") { let _ = std::fs::remove_file(&p); continue } // a crashed conversion
        if !name.ends_with(".parquet") { continue }
        if p != keep && name.starts_with(&prefix) { let _ = std::fs::remove_file(&p); continue }
        if let Ok(m) = e.metadata() { all.push((p, m.len(), m.modified().unwrap_or(std::time::UNIX_EPOCH))) }
    }
    let mut total: u64 = all.iter().map(|a| a.1).sum();
    all.sort_by_key(|a| a.2);
    for (p, len, _) in all { if total <= max_bytes() { break } if p == keep { continue } if std::fs::remove_file(&p).is_ok() { total -= len } }
}
fn touch(p: &Path) { if let Ok(f) = std::fs::OpenOptions::new().append(true).open(p) { let _ = f.set_modified(std::time::SystemTime::now()); } }

impl Db {
    /// The Parquet copy of `file` (converted now when missing). `scan_tpl` is the registration's `read_csv(...)` with `__SIZE__` for the line
    /// size. `None` = no cache (off, no space, failure): the caller reads the CSV as before, and `last_cache_event` says why.
    pub(crate) fn parquet_copy(&self, conn: &Connection, scan_tpl: &str, file: &Path, size_bytes: u64) -> Option<PathBuf> {
        if !enabled() { return None }
        let target = entry_path(file)?;
        let dir = target.parent()?.to_path_buf();
        if target.exists() { touch(&target); note(CacheEvent::Hit); return Some(target) }
        let est = (size_bytes as f64 * PARQUET_RATIO) as u64;
        let need = est.saturating_mul(2);
        if std::fs::create_dir_all(&dir).is_err() { note(CacheEvent::Failed(format!("cannot create {}", dir.display()))); return None }
        let free = std::env::var("QUOIN_CACHE_FAKE_FREE_MB").ok().and_then(|v| v.parse::<u64>().ok()).map(|m| m << 20).or_else(|| free_space(&dir)); // the variable is a test hook
        if let Some(free) = free { if free < need { note(CacheEvent::RefusedSpace { need, free }); return None } }
        let part = target.with_extension("parquet.part");
        let t0 = std::time::Instant::now();
        TOTAL.store(est.max(1), Ordering::Relaxed); DONE.store(0, Ordering::Relaxed); CONVERTING.store(true, Ordering::Relaxed);
        let normal = self.0.limits.memory_limit_mb.clamp(32, MAX_MEMORY_MB);
        let _ = conn.execute_batch(&format!("SET memory_limit = '{}MB'", self.budget_mb(EXPORT_MEMORY_MB)));
        let stop = AtomicBool::new(false);
        let r = std::thread::scope(|s| {
            s.spawn(|| { while !stop.load(Ordering::Relaxed) { if let Ok(m) = std::fs::metadata(&part) { DONE.store(m.len(), Ordering::Relaxed) } std::thread::sleep(std::time::Duration::from_millis(250)) } });
            let mut size = INITIAL_LINE;
            let cap = (normal << 20) / 3;
            let r = loop {
                let sql = format!("COPY (SELECT * FROM {}) TO {} (FORMAT PARQUET)", scan_tpl.replace("__SIZE__", &size.to_string()), lit(&part.to_string_lossy()));
                match conn.execute_batch(&sql) {
                    Ok(()) => break Ok(()),
                    Err(e) if e.to_string().contains("Maximum line size") && size < cap => { size = (size * 8).min(cap); let _ = std::fs::remove_file(&part); }
                    Err(e) => break Err(e.to_string()),
                }
            };
            stop.store(true, Ordering::Relaxed);
            r
        });
        let _ = conn.execute_batch(&format!("SET memory_limit = '{normal}MB'"));
        CONVERTING.store(false, Ordering::Relaxed);
        match r.and_then(|_| std::fs::rename(&part, &target).map_err(|e| e.to_string())) {
            Ok(()) => {
                let bytes = std::fs::metadata(&target).map_or(0, |m| m.len());
                tidy(&dir, &target);
                note(CacheEvent::Converted { secs: t0.elapsed().as_secs_f64(), bytes });
                Some(target)
            }
            Err(e) => { let _ = std::fs::remove_file(&part); note(CacheEvent::Failed(e)); None }
        }
    }
}
