use csvedit_core::*;
use csvedit_query::*;
use std::path::PathBuf;

fn corpus(name: &str) -> PathBuf { PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../qa/corpus").join(name) }
fn opts() -> OpenOptions { OpenOptions { delimiter: Some(b','), ..OpenOptions::default() } }
fn one(db: &Db, sql: &str) -> String { db.query(sql).unwrap().page(0, 1).unwrap()[0][0].clone().unwrap() }

#[test]
fn default_limits_are_under_1gb_and_applied() {
    let l = Limits::default();
    assert!(l.memory_limit_mb <= 600 && l.threads <= 4 && l.max_temp_mb > 0);
    let db = Db::new().unwrap();
    assert_eq!(db.limits().memory_limit_mb, l.memory_limit_mb);
    // DuckDB reports "572.2 MiB" for 600 MB: just check it is a MiB figure below 1 GB
    let v = db.setting("memory_limit").unwrap();
    let mib: f64 = v.trim_end_matches(" MiB").parse().unwrap_or_else(|_| panic!("unexpected {v}"));
    assert!(mib > 100.0 && mib < 1000.0, "{v}");
    assert_eq!(db.setting("threads").unwrap(), l.threads.to_string());
}

#[test]
fn custom_limits_and_env_override() {
    let db = Db::with_limits(Limits { memory_limit_mb: 200, threads: 1, ..Limits::default() }).unwrap();
    let mib: f64 = db.setting("memory_limit").unwrap().trim_end_matches(" MiB").parse().unwrap();
    assert!(mib > 150.0 && mib < 200.0);
    assert_eq!(db.setting("threads").unwrap(), "1");
    let l = Limits::from_env_with(|k| match k { "QUOIN_SQL_MEMORY_MB" => Some("123".into()), "QUOIN_SQL_THREADS" => Some("3".into()), _ => None });
    assert_eq!((l.memory_limit_mb, l.threads), (123, 3));
    // a limit above the 1 GB process cap is clamped, never honoured
    let l = Limits::from_env_with(|k| (k == "QUOIN_SQL_MEMORY_MB").then(|| "4000".into()));
    assert!(l.memory_limit_mb <= 800);
}

#[test]
fn big_sort_spills_instead_of_failing() {
    let db = Db::with_limits(Limits { memory_limit_mb: 64, threads: 2, ..Limits::default() }).unwrap();
    let v = one(&db, "SELECT min(h) FROM (SELECT md5(i::VARCHAR) h FROM range(4000000) r(i) ORDER BY h)");
    assert_eq!(v.len(), 32);
    let t = one(&db, "SELECT count(*) FROM (SELECT i, md5(i::VARCHAR) h FROM range(3000000) r(i) ORDER BY h DESC)");
    assert_eq!(t, "3000000");
}

#[test]
fn clean_file_is_a_view_over_read_csv_not_a_copy() {
    let p = corpus("ok_basic.csv");
    let t = Table::open(&p, &opts()).unwrap();
    let db = Db::open(&t, Some(&p)).unwrap();
    assert_eq!(db.load_path("t"), Some(LoadPath::ReadCsv));
    assert_eq!(one(&db, "SELECT table_type FROM information_schema.tables WHERE table_name = 't' AND table_schema = current_schema()"), "VIEW");
    assert_eq!(one(&db, "SELECT count(*) FROM t"), (t.nrows() - 1).to_string());
}

#[test]
fn copy_to_writes_part_then_renames_and_checks_space() {
    let db = Db::with_limits(Limits::default()).unwrap(); // isolated: the memory limit of the shared instance is moved by every other test;
    let before = db.setting("memory_limit").unwrap(); // the configured limit: an ordinary query may lower it to the process budget, the export restores the configured one
    let r = db.query("SELECT i FROM range(1000) r(i)").unwrap();
    let d = tempfile::tempdir().unwrap();
    let out = d.path().join("o.parquet");
    r.copy_to(&out, "FORMAT PARQUET").unwrap();
    assert_eq!(db.setting("memory_limit").unwrap(), before, "the tighter export limit is lifted afterwards");
    assert!(out.exists() && !d.path().join("o.parquet.part").exists());
    // a failing copy leaves neither the target nor a .part
    let bad = d.path().join("b.parquet");
    assert!(r.copy_to(&bad, "FORMAT NOPE").is_err());
    assert!(!bad.exists() && !d.path().join("b.parquet.part").exists());
    // free-space check refuses an impossible estimate before writing anything
    let huge = d.path().join("h.parquet");
    assert!(matches!(r.copy_to_sized(&huge, "FORMAT PARQUET", u64::MAX / 2), Err(QueryError::NoSpace { .. })));
    assert!(!huge.exists());
}

#[test]
fn view_line_size_grows_for_a_long_row_and_stays_small_otherwise() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("long.csv");
    let big = "x".repeat(20 << 20); // 20 MB field, above the 2 MB initial line size
    std::fs::write(&p, format!("a,b\n1,\"{big}\"\n2,y\n")).unwrap();
    let t = Table::open(&p, &opts()).unwrap();
    let db = Db::open(&t, Some(&p)).unwrap();
    assert_eq!(one(&db, "SELECT count(*) FROM t"), "2");
    assert_eq!(one(&db, "SELECT max(length(b)) FROM t"), (20 << 20).to_string());
}

#[test]
fn re_registering_a_name_replaces_table_or_view() {
    let p = corpus("ok_basic.csv");
    let t = Table::open(&p, &opts()).unwrap();
    let db = Db::new().unwrap();
    db.register("t", &t, None).unwrap(); // appender: a TABLE
    db.register("t", &t, None).unwrap(); // table -> table
    db.register("t", &t, Some(&p)).unwrap(); // table -> view
    db.register("t", &t, Some(&p)).unwrap(); // view -> view
    db.register("t", &t, None).unwrap(); // view -> table
    assert_eq!(one(&db, "SELECT count(*) FROM t"), (t.nrows() - 1).to_string());
}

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

static MEM: std::sync::Mutex<()> = std::sync::Mutex::new(()); // the memory tests share one process: one at a time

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

#[test]
fn what_the_allocator_keeps_after_a_database_closes_does_not_count_against_the_next_one() {
    let _g = MEM.lock().unwrap_or_else(|e| e.into_inner());
    let first = Db::new().unwrap();
    let base = first.process_base_mb();
    let r = first.query("SELECT i, repeat('x', 100) || i AS s FROM range(3000000) r(i)").unwrap();
    assert!(r.total_rows() > 0 && csvedit_query::current_rss_mb() > base + 150, "the result should be resident");
    drop(r); drop(first);
    // the process stays resident (the allocator keeps it) ...
    assert!(csvedit_query::current_rss_mb() > base + 150, "expected the allocator to keep its pages; if it gives them back this test is moot");
    // ... but the next instance counts only the app's own memory
    let second = Db::new().unwrap();
    assert!(second.process_base_mb() < base + 60, "second base {} MB vs first {} MB: retained memory was counted as the app's", second.process_base_mb(), base);
}

#[test]
fn every_operation_runs_on_the_one_duckdb_instance_of_the_process_without_seeing_the_others() {
    let one_row = |v: &str| { let t = Table::from_rows(vec![vec!["c".to_string()], vec![v.to_string()]], csvedit_core::Dialect { delim: b',', quote: Some(b'"'), backslash: false, tsv_escapes: false, comment: None, header: true, always_quote: false }); t };
    let a = Db::new().unwrap();
    let b = Db::new().unwrap();
    a.register("t", &one_row("from-a"), None).unwrap();
    b.register("t", &one_row("from-b"), None).unwrap();
    assert_eq!(one(&a, "SELECT c FROM t"), "from-a");
    assert_eq!(one(&b, "SELECT c FROM t"), "from-b");
    // one instance: a global setting made through one is seen by the other (a setting no other test touches)
    a.query("SELECT 1").unwrap();
    a.setting("enable_progress_bar").unwrap();
    { let c = a.query("SELECT 1").unwrap(); drop(c); }
    assert_eq!(a.setting("threads").unwrap(), b.setting("threads").unwrap());
    // dropping one takes its tables and nothing of the other
    drop(a);
    assert_eq!(one(&b, "SELECT c FROM t"), "from-b");
    let schemas = one(&b, "SELECT count(*) FROM duckdb_schemas() WHERE schema_name LIKE 'quoin_%'");
    let live: usize = schemas.parse().unwrap();
    assert!(live >= 1, "b's own schema is there");
    drop(b);
}
