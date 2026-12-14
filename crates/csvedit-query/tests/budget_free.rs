//! Own test binary, one test, fresh process: what the allocator keeps free depends on what ran before.
use csvedit_query::*;
static MEM: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn memory_the_allocator_keeps_free_after_an_operation_does_not_squeeze_the_next_one() {
    let _g = MEM.lock().unwrap_or_else(|e| e.into_inner());
    {
        let db = Db::with_limits(Limits::default()).unwrap();
        let r = db.query("SELECT i, repeat('x', 100) || i AS s FROM range(3000000) r(i)").unwrap();
        assert!(r.total_rows() > 0 && csvedit_query::current_rss_mb() > 300, "the first operation made the process big");
    }
    let rss = csvedit_query::current_rss_mb();
    assert!(rss > 300, "the allocator keeps the pages ({rss} MB)");
    let db = Db::with_limits(Limits::default()).unwrap();
    db.query("SELECT 1").unwrap();
    let mib: f64 = db.setting("memory_limit").unwrap().split_whitespace().next().unwrap().parse().unwrap();
    assert!(mib > 400.0, "memory_limit {mib} MiB with the process at {rss} MB of which most is free in the allocator: the next operation may reuse it");
}
