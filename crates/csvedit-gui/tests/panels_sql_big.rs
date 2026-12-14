//! The sql-only paths on a big file (ignored; run by hand, ONE operation per process so /usr/bin/time -l gives its own peak):
//!   QUOIN_OP=join QUOIN_FILE=200mb.csv /usr/bin/time -l <test binary> --ignored --nocapture
//! QUOIN_OP: open (only open + index), group, pivot_prev, pivot_csv, pq_sel, pq_all, diff, join, a comma list of them, or all (default; every op in ONE process, join excluded).
//! After each op the current and peak RSS are printed; with QUOIN_MAX_RSS_MB set the run fails when the peak is above it (T22: 1024 for `all`). QUOIN_FILE: a name under qa/data.
#![cfg(feature = "sql")]
use csvedit_core::{OpenOptions, Table};
use csvedit_gui::panels::{diff::*, export::*, groupby::*};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, RwLock};
use std::time::Instant;

fn rss_mb() -> (f64, f64) {
    let cur = std::process::Command::new("ps").args(["-o", "rss=", "-p", &std::process::id().to_string()]).output().ok()
        .and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse::<f64>().ok()).unwrap_or(0.0) / 1024.0;
    // SAFETY: zeroed rusage filled by getrusage; ru_maxrss is bytes on macOS, KiB on Linux.
    let peak = unsafe { let mut u: libc::rusage = std::mem::zeroed(); libc::getrusage(libc::RUSAGE_SELF, &mut u); if cfg!(target_os = "macos") { u.ru_maxrss as f64 / 1048576.0 } else { u.ru_maxrss as f64 / 1024.0 } };
    (cur, peak)
}
fn mark(what: &str) { let (c, p) = rss_mb(); println!("RSS after {what}: current {c:.0} MB, peak {p:.0} MB") }

#[test]
#[ignore]
fn two_hundred_mb_through_duckdb() {
    let file = std::env::var("QUOIN_FILE").unwrap_or("200mb.csv".into());
    let op = std::env::var("QUOIN_OP").unwrap_or("all".into());
    let want = |o: &str| (op == "all" && o != "join" && o != "group_sql" && o != "group_panel") || op == o || op.split(',').any(|x| x == o);
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../qa/data").join(&file);
    let mut t = Table::open_lazy(&path, &OpenOptions { delimiter: Some(b','), ..Default::default() }).unwrap();
    t.wait_indexed();
    let n = t.nrows();
    println!("rows {n}");
    let a = Arc::new(RwLock::new(t));
    if op == "open" { return }
    let b = if want("diff") || want("join") { let mut b = Table::open_lazy(&path, &OpenOptions { delimiter: Some(b','), ..Default::default() }).unwrap(); b.wait_indexed(); Arc::new(b) } else { Arc::new(Table::from_bytes(b"x\n".to_vec(), &OpenOptions { delimiter: Some(b','), ..Default::default() }).unwrap()) };
    let out = std::env::temp_dir().join(format!("quoin-big-{}", std::process::id()));
    let name = "t".to_string();

    if want("group") {
    // the spilling exact-median plan (what the CLI and the control server run); the panel's raw SQL is `group_sql`
    let t0 = Instant::now();
    let db = csvedit_query::Db::new().unwrap();
    db.register(&name, &a.read().unwrap(), Some(path.as_path())).unwrap();
    let r = db.group_by(&name, &["active"], &[(csvedit_query::Agg::Count, "*"), (csvedit_query::Agg::Median, "amount")]).unwrap();
    println!("group-by active, count + exact median: {:.2} s, {} groups, first {:?}", t0.elapsed().as_secs_f64(), r.total_rows(), r.page(0, 1).unwrap().first());
    drop(r); drop(db);
    mark("group");
    }
    if want("group_panel") {
    // what the group-by panel runs now: its own spec through run_preview_spec (a median on a big file takes the spilling plan)
    let spec = GroupBySpec { table: name.clone(), keys: vec!["active".into()], measures: vec![Measure { kind: AggKind::CountRows, col: None }, Measure { kind: AggKind::Median, col: Some("amount".into()) }], sort: None, limit: 0 };
    let sql = format!("SELECT \"active\", count(*) AS \"count\", median(TRY_CAST(\"amount\" AS DOUBLE)) AS \"median_amount\" FROM \"t\" GROUP BY \"active\"");
    let t0 = Instant::now();
    let r = run_preview_spec(a.clone(), Some(path.clone()), name.clone(), sql, Some(spec)).unwrap();
    println!("group-by panel (count + median): {:.2} s, {} groups, columns {:?}, first {:?}", t0.elapsed().as_secs_f64(), r.total, r.columns, r.rows.first());
    mark("group_panel");
    }
    if want("group_sql") {
    let t0 = Instant::now();
    let r = run_preview(a.clone(), Some(path.clone()), name.clone(), "SELECT \"name\", count(*) AS \"count\", median(TRY_CAST(\"amount\" AS DOUBLE)) AS \"median_amount\" FROM \"t\" GROUP BY \"name\" ORDER BY \"name\"".into()).unwrap();
    println!("group-by preview: {:.2} s, {} groups, first {:?}", t0.elapsed().as_secs_f64(), r.total, r.rows.first());
    mark("group_sql");
    }

    let sp = PivotSpec { table: name.clone(), rows: vec!["active".into()], column: "name".into(), value: Measure { kind: AggKind::Sum, col: Some("amount".into()) } };
    if want("pivot_prev") {
    let t0 = Instant::now();
    let r = preview_pivot(a.clone(), Some(path.clone()), sp.clone(), vec![Measure { kind: AggKind::CountRows, col: None }], true, true, true).unwrap();
    println!("pivot preview (2 values, totals): {:.2} s, {} rows x {} columns", t0.elapsed().as_secs_f64(), r.rows.len(), r.columns.len());
    mark("pivot_prev");
    }
    if want("pivot_csv") {
    let t0 = Instant::now();
    let p = write_pivot(a.clone(), Some(path.clone()), sp, vec![], true, true, true, out.join("pivot.csv")).unwrap();
    println!("pivot to csv: {:.2} s, {} bytes", t0.elapsed().as_secs_f64(), std::fs::metadata(&p).unwrap().len());
    mark("pivot_csv");
    }

    std::fs::create_dir_all(&out).unwrap();
    let mut s = ExportSpec::new(Format::Parquet, out.join("sel.parquet"));
    s.scope = Scope::Selection; s.sel_rows = (1, 1_000_000); s.sel_cols = vec![0, 1, 2];
    s.from = Some(path.clone());
    if want("pq_sel") {
    let t0 = Instant::now();
    let d = run_export(&a.read().unwrap(), &s, &AtomicBool::new(false), &mut |_, _| {}).unwrap();
    println!("parquet of a 1 000 000-row selection: {:.2} s, rows {}, {} bytes", t0.elapsed().as_secs_f64(), d.rows, std::fs::metadata(&s.path).unwrap().len());
    mark("pq_sel");
    }
    let mut w = ExportSpec::new(Format::Parquet, out.join("all.parquet"));
    w.from = Some(path.clone());
    if want("pq_all") {
    let t0 = Instant::now();
    let d = run_export(&a.read().unwrap(), &w, &AtomicBool::new(false), &mut |_, _| {}).unwrap();
    println!("parquet whole file: {:.2} s, rows {}, {} bytes", t0.elapsed().as_secs_f64(), d.rows, std::fs::metadata(&w.path).unwrap().len());
    mark("pq_all");
    }

    let keys = vec!["id".to_string()];
    if want("diff") {
    let t0 = Instant::now();
    let p = sql_diff_to_csv(a.clone(), Some(path.clone()), b.clone(), Some(path.clone()), &keys, out.join("diff.csv")).unwrap();
    println!("sql diff of the file with itself: {:.2} s, output {} bytes (no differences expected)", t0.elapsed().as_secs_f64(), std::fs::metadata(&p).unwrap().len());
    mark("diff");
    }
    if want("join") {
    let t0 = Instant::now();
    let p = sql_join_to_csv(a, Some(path.clone()), b, Some(path), &JoinSpec { a: "a".into(), b: "b".into(), keys, kind: JoinMode::Inner, keep_a: Some(vec!["name".into(), "amount".into()]), keep_b: Some(vec!["score".into()]) }, out.join("join.csv")).unwrap();
    println!("sql join (inner, key id + name, amount from A + score from B) of the file with itself: {:.2} s, {} bytes", t0.elapsed().as_secs_f64(), std::fs::metadata(&p).unwrap().len());
    { use std::io::BufRead; let n = std::io::BufReader::new(std::fs::File::open(&p).unwrap()).split(b'\n').count(); println!("join output: {n} lines (header + rows; the table has {} rows including the header)", n); }
    mark("join");
    }
    let _ = std::fs::remove_dir_all(&out);
    if let Some(max) = std::env::var("QUOIN_MAX_RSS_MB").ok().and_then(|v| v.parse::<f64>().ok()) { let (_, peak) = rss_mb(); assert!(peak < max, "peak RSS {peak:.0} MB is not under {max} MB") }
}
