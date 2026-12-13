//! The sql-only paths on a big file (ignored; run by hand, ONE operation per process so /usr/bin/time -l gives its own peak):
//!   QUOIN_OP=join QUOIN_FILE=200mb.csv /usr/bin/time -l <test binary> --ignored --nocapture
//! QUOIN_OP: open (only open + index), group, pivot_prev, pivot_csv, pq_sel, pq_all, diff, join, all (default). QUOIN_FILE: a name under qa/data.
#![cfg(feature = "sql")]
use csvedit_core::{OpenOptions, Table};
use csvedit_gui::panels::{diff::*, export::*, groupby::*};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, RwLock};
use std::time::Instant;

#[test]
#[ignore]
fn two_hundred_mb_through_duckdb() {
    let file = std::env::var("QUOIN_FILE").unwrap_or("200mb.csv".into());
    let op = std::env::var("QUOIN_OP").unwrap_or("all".into());
    let want = |o: &str| op == "all" || op == o;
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
    let t0 = Instant::now();
    let r = run_preview(a.clone(), Some(path.clone()), name.clone(), "SELECT \"name\", count(*) AS \"count\", median(TRY_CAST(\"amount\" AS DOUBLE)) AS \"median_amount\" FROM \"t\" GROUP BY \"name\" ORDER BY \"name\"".into()).unwrap();
    println!("group-by preview: {:.2} s, {} groups, first {:?}", t0.elapsed().as_secs_f64(), r.total, r.rows.first());
    }

    let sp = PivotSpec { table: name.clone(), rows: vec!["active".into()], column: "name".into(), value: Measure { kind: AggKind::Sum, col: Some("amount".into()) } };
    if want("pivot_prev") {
    let t0 = Instant::now();
    let r = preview_pivot(a.clone(), Some(path.clone()), sp.clone(), vec![Measure { kind: AggKind::CountRows, col: None }], true, true, true).unwrap();
    println!("pivot preview (2 values, totals): {:.2} s, {} rows x {} columns", t0.elapsed().as_secs_f64(), r.rows.len(), r.columns.len());
    }
    if want("pivot_csv") {
    let t0 = Instant::now();
    let p = write_pivot(a.clone(), Some(path.clone()), sp, vec![], true, true, true, out.join("pivot.csv")).unwrap();
    println!("pivot to csv: {:.2} s, {} bytes", t0.elapsed().as_secs_f64(), std::fs::metadata(&p).unwrap().len());
    }

    std::fs::create_dir_all(&out).unwrap();
    let mut s = ExportSpec::new(Format::Parquet, out.join("sel.parquet"));
    s.scope = Scope::Selection; s.sel_rows = (1, 1_000_000); s.sel_cols = vec![0, 1, 2];
    s.from = Some(path.clone());
    if want("pq_sel") {
    let t0 = Instant::now();
    let d = run_export(&a.read().unwrap(), &s, &AtomicBool::new(false), &mut |_, _| {}).unwrap();
    println!("parquet of a 1 000 000-row selection: {:.2} s, rows {}, {} bytes", t0.elapsed().as_secs_f64(), d.rows, std::fs::metadata(&s.path).unwrap().len());
    }
    let mut w = ExportSpec::new(Format::Parquet, out.join("all.parquet"));
    w.from = Some(path.clone());
    if want("pq_all") {
    let t0 = Instant::now();
    let d = run_export(&a.read().unwrap(), &w, &AtomicBool::new(false), &mut |_, _| {}).unwrap();
    println!("parquet whole file: {:.2} s, rows {}, {} bytes", t0.elapsed().as_secs_f64(), d.rows, std::fs::metadata(&w.path).unwrap().len());
    }

    let keys = vec!["id".to_string()];
    if want("diff") {
    let t0 = Instant::now();
    let p = sql_diff_to_csv(a.clone(), Some(path.clone()), b.clone(), Some(path.clone()), &keys, out.join("diff.csv")).unwrap();
    println!("sql diff of the file with itself: {:.2} s, output {} bytes (no differences expected)", t0.elapsed().as_secs_f64(), std::fs::metadata(&p).unwrap().len());
    }
    if want("join") {
    let t0 = Instant::now();
    let p = sql_join_to_csv(a, Some(path.clone()), b, Some(path), &JoinSpec { a: "a".into(), b: "b".into(), keys, kind: JoinMode::Inner }, out.join("join.csv")).unwrap();
    println!("sql join (inner, id) of the file with itself: {:.2} s, {} bytes", t0.elapsed().as_secs_f64(), std::fs::metadata(&p).unwrap().len());
    }
    let _ = std::fs::remove_dir_all(&out);
}
