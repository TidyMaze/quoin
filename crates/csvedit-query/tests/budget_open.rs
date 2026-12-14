//! Own test binary, one test, fresh process: the precondition depends on what the allocator holds free, so no sibling test may run before it.
use csvedit_query::*;
static MEM: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn the_limit_follows_the_resident_size_of_the_process_now_not_the_size_at_open() {
    let _g = MEM.lock().unwrap_or_else(|e| e.into_inner());
    let db = Db::with_limits(Limits::default()).unwrap(); // isolated: other tests move the memory limit of the shared instance
    db.query("SELECT 1").unwrap();
    let open_limit: f64 = db.setting("memory_limit").unwrap().split_whitespace().next().unwrap().parse().unwrap();
    // the process grows AFTER the database was opened (the app opens a big file, a result stays resident)
    let mut big = vec![0u8; 650 << 20];
    std::hint::black_box(big.as_mut_ptr());
    for i in (0..big.len()).step_by(4096) { big[i] = 1 }
    let rss = csvedit_query::current_rss_mb();
    assert!(rss >= 650);
    db.query("SELECT 1").unwrap();
    let mib: f64 = db.setting("memory_limit").unwrap().split_whitespace().next().unwrap().parse().unwrap();
    let want = (1024usize.saturating_sub(rss).saturating_sub(csvedit_query::DUCKDB_OVERHEAD_MB)).max(csvedit_query::MIN_MEMORY_MB) as f64;
    assert!(open_limit > 500.0, "{open_limit}");
    assert!((mib - want).abs() < 60.0 && mib < 200.0, "memory_limit {mib} MiB with the process at {rss} MB (it was {open_limit} MiB at open), expected about {want} MB");
    drop(std::hint::black_box(big));
}


