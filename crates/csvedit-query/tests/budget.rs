//! The process-memory budget (own test binary: these tests read and move the resident size of the process, so nothing else may run beside them).
use csvedit_query::*;
static MEM: std::sync::Mutex<()> = std::sync::Mutex::new(()); // one at a time

#[test]
fn the_memory_limit_comes_from_what_is_left_of_the_one_gigabyte_process_budget() {
    use csvedit_query::{budget_limit_mb, DUCKDB_OVERHEAD_MB, MIN_MEMORY_MB, PROCESS_BUDGET_MB};
    // a fresh process: the wanted limit is kept
    assert_eq!(budget_limit_mb(300, 600, 100), 300);
    // the more is resident, the less DuckDB gets: 1024 - rss - overhead
    assert_eq!(budget_limit_mb(600, 600, 400), PROCESS_BUDGET_MB - 400 - DUCKDB_OVERHEAD_MB);
    // never above the configured limit, never below the floor, even with the budget spent
    assert_eq!(budget_limit_mb(900, 500, 0), 500);
    assert_eq!(budget_limit_mb(300, 600, 2000), MIN_MEMORY_MB);
    // monotonic: a larger RSS never raises the limit
    let mut last = usize::MAX;
    for rss in (0..1500).step_by(50) { let l = budget_limit_mb(600, 600, rss); assert!(l <= last); last = l }
}



#[test]
fn the_resident_size_of_the_process_is_read() {
    let _g = MEM.lock().unwrap_or_else(|e| e.into_inner());
    let a = csvedit_query::current_rss_mb();
    assert!(a > 0 && a < 4096, "rss {a} MB");
    let mut big = vec![0u8; 200 << 20];
    for i in (0..big.len()).step_by(4096) { big[i] = 1 } // touch every page
    let big = std::hint::black_box(big);
    let b = csvedit_query::current_rss_mb();
    assert!(b >= a + 150, "rss did not grow with 200 MB touched: {a} -> {b}");
    drop(big);
}


#[test]
fn a_query_runs_under_the_limit_the_budget_leaves_after_the_process_has_grown() {
    let _g = MEM.lock().unwrap_or_else(|e| e.into_inner());
    let db = Db::with_limits(Limits::default()).unwrap(); // isolated: other tests move the memory limit of the shared instance
    db.set_process_base_mb(500); // the app holds 500 MB of its own
    db.query("SELECT 1").unwrap();
    let s = db.setting("memory_limit").unwrap(); // e.g. "186.2 MiB"
    let mib: f64 = s.split_whitespace().next().unwrap().parse().unwrap();
    let want = (1024 - 500 - csvedit_query::DUCKDB_OVERHEAD_MB) as f64;
    assert!((mib - want).abs() < 40.0, "memory_limit {s} with an app base of 500 MB, expected about {want} MB");
    db.set_process_base_mb(0);
    db.query("SELECT 1").unwrap();
    let s2 = db.setting("memory_limit").unwrap();
    assert!(s2.split_whitespace().next().unwrap().parse::<f64>().unwrap() > 500.0, "the limit comes back when the app is small again: {s2}");
}
