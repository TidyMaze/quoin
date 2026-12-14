//! The sql-only paths run for real on DuckDB (feature `sql`): group-by preview and result tab, pivot preview/totals/Top 50, Parquet for a view or a selection, SQL diff and join.
#![cfg(feature = "sql")]
use csvedit_core::{OpenOptions, Table};
use csvedit_gui::panels::{diff::*, export::*, groupby::*};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, RwLock};

fn tbl(s: &str) -> Table { Table::from_bytes(s.as_bytes().to_vec(), &OpenOptions { delimiter: Some(b','), ..Default::default() }).unwrap() }
fn orders() -> Arc<RwLock<Table>> { Arc::new(RwLock::new(tbl("country,status,amount\nFR,paid,10\nFR,paid,5\nFR,refund,2\nDE,paid,7\nDE,,1\nDE,late,4\n"))) }
fn cell(r: &PreviewRows, row: usize, col: &str) -> Option<String> { let c = r.columns.iter().position(|x| x == col).unwrap_or_else(|| panic!("no column {col} in {:?}", r.columns)); r.rows[row][c].clone() }
fn m(kind: AggKind, col: &str) -> Measure { Measure { kind, col: Some(col.into()) } }
fn spec() -> PivotSpec { PivotSpec { table: "orders".into(), rows: vec!["country".into()], column: "status".into(), value: m(AggKind::Sum, "amount") } }

#[test]
fn group_by_preview_runs_the_shown_sql() {
    let sql = "SELECT \"country\", sum(TRY_CAST(\"amount\" AS DOUBLE)) AS \"sum_amount\" FROM \"orders\" GROUP BY \"country\" ORDER BY \"country\"".to_string();
    let r = run_preview(orders(), None, "orders".into(), sql).unwrap();
    assert_eq!(r.total, 2);
    assert_eq!((cell(&r, 0, "country").as_deref(), cell(&r, 0, "sum_amount").as_deref()), (Some("DE"), Some("12.0")));
    assert_eq!(cell(&r, 1, "sum_amount").as_deref(), Some("17.0"));
}

#[test]
fn group_by_result_goes_to_a_csv_for_a_new_tab_and_the_source_is_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("sub").join("group_orders.csv");
    let t = orders();
    let before = t.read().unwrap().to_bytes();
    let sql = "SELECT \"country\", count(*) AS \"count\" FROM \"orders\" GROUP BY \"country\" ORDER BY \"country\"".to_string();
    let p = write_result(t.clone(), None, "orders".into(), sql, out.clone()).unwrap();
    assert_eq!(std::fs::read_to_string(&p).unwrap().replace("\r\n", "\n"), "country,count\nDE,3\nFR,3\n");
    assert_eq!(t.read().unwrap().to_bytes(), before);
}

#[test]
fn pivot_preview_totals_equal_the_group_by_totals() {
    let r = preview_pivot(orders(), None, spec(), vec![], true, true, true).unwrap();
    assert_eq!(r.columns, ["country", "(vide)", "late", "paid", "refund", "Total"].map(String::from).to_vec(), "values sorted, the empty one first");
    assert_eq!(r.rows.len(), 3, "DE, FR, Total");
    let last = r.rows.len() - 1;
    assert_eq!(cell(&r, last, "country").as_deref(), Some("Total"), "the Total row sorts last");
    assert_eq!(cell(&r, last, "Total").as_deref(), Some("29.0"));
    assert_eq!(cell(&r, 0, "Total").as_deref(), Some("12.0"));
    assert_eq!(cell(&r, 1, "Total").as_deref(), Some("17.0"));
    assert_eq!(cell(&r, 1, "refund").as_deref(), Some("2.0"));
    assert_eq!(cell(&r, 1, "late"), None, "an empty combination is NULL, not 0");
    assert_eq!(cell(&r, 0, "(vide)").as_deref(), Some("1.0"));
}

#[test]
fn pivot_with_three_values_and_counts_shows_null_for_empty_combinations() {
    let extra = vec![Measure { kind: AggKind::CountRows, col: None }, m(AggKind::Median, "amount")];
    let r = preview_pivot(orders(), None, spec(), extra, false, false, true).unwrap();
    assert_eq!(cell(&r, 1, "refund \u{b7} count").as_deref(), Some("1"));
    assert_eq!(cell(&r, 1, "late \u{b7} count"), None);
    assert_eq!(cell(&r, 1, "paid \u{b7} median_amount").as_deref(), Some("7.5"));
}

#[test]
fn pivot_over_50_values_keeps_the_top_50_and_sums_the_rest_into_autres() {
    let mut s = String::from("k,v,n\n");
    for i in 0..60 { for _ in 0..(60 - i) { s.push_str(&format!("a,v{i:02},1\n")) } }
    let t = Arc::new(RwLock::new(tbl(&s)));
    let sp = PivotSpec { table: "orders".into(), rows: vec!["k".into()], column: "v".into(), value: m(AggKind::Sum, "n") };
    let r = preview_pivot(t.clone(), None, sp.clone(), vec![], true, false, true).unwrap();
    assert_eq!(r.columns.len(), 1 + 50 + 1 + 1, "key + 50 + Autres + Total");
    let rest: i64 = (50..60).map(|i| 60 - i as i64).sum();
    assert_eq!(cell(&r, 0, "Autres").as_deref(), Some(format!("{rest}.0").as_str()));
    assert_eq!(cell(&r, 0, "Total").as_deref(), Some(format!("{}.0", (1..=60).sum::<i64>()).as_str()));
    let e = preview_pivot(t, None, sp, vec![], false, false, false).unwrap_err();
    assert!(e.contains("60") && e.contains("50"), "refusal names the counts: {e}");
}

#[test]
fn pivot_result_goes_to_a_csv_for_a_new_tab() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("pivot_orders.csv");
    let p = write_pivot(orders(), None, spec(), vec![], true, true, true, out).unwrap();
    let text = std::fs::read_to_string(p).unwrap().replace("\r\n", "\n");
    assert!(text.starts_with("country,"), "{text}");
    assert!(text.trim_end().lines().last().unwrap().starts_with("Total,"), "{text}");
}

#[test]
fn parquet_of_a_selection_and_of_a_view_holds_only_those_rows() {
    let dir = tempfile::tempdir().unwrap();
    let t = tbl("id,name\n1,a\n2,b\n3,c\n4,d\n");
    // selection: table rows 2..=3 (header is row 0), column "name" only
    let mut s = ExportSpec::new(Format::Parquet, dir.path().join("sel.parquet"));
    s.scope = Scope::Selection; s.sel_rows = (2, 3); s.sel_cols = vec![1];
    let done = run_export(&t, &s, &AtomicBool::new(false), &mut |_, _| {}).unwrap();
    assert_eq!(done.rows, 2);
    assert!(!part_path(&s.path).exists());
    assert!(std::fs::read_dir(dir.path()).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().contains("subset")), "the temp CSV is removed");
    let q = csvedit_query::Db::new().unwrap();
    let r = q.query(&format!("SELECT * FROM read_parquet('{}')", s.path.display())).unwrap();
    assert_eq!(r.columns(), &["name".to_string()]);
    assert_eq!(r.page(0, 10).unwrap(), vec![vec![Some("b".to_string())], vec![Some("c".to_string())]]);
    // view: rows 4 then 1 (a sort + filter order)
    let mut v = ExportSpec::new(Format::Parquet, dir.path().join("view.parquet"));
    v.scope = Scope::View; v.view_rows = Some(vec![4, 1]);
    run_export(&t, &v, &AtomicBool::new(false), &mut |_, _| {}).unwrap();
    let r = q.query(&format!("SELECT id FROM read_parquet('{}')", v.path.display())).unwrap();
    assert_eq!(r.page(0, 10).unwrap(), vec![vec![Some("4".to_string())], vec![Some("1".to_string())]], "view order kept");
}

#[test]
fn sql_diff_and_join_run_on_two_registered_tables() {
    let q = csvedit_query::Db::new().unwrap();
    q.register("a", &tbl("id,city\n1,Paris\n2,Lyon\n3,Nice\n"), None).unwrap();
    q.register("b", &tbl("id,city\n2,Lyon\n3,Nantes\n4,Lille\n"), None).unwrap();
    let d = run_sql_diff(&q, "a", "b", &["id".to_string()]).unwrap();
    let rows = d.page(0, 20).unwrap();
    let txt: Vec<String> = rows.iter().map(|r| r.iter().map(|c| c.clone().unwrap_or_default()).collect::<Vec<_>>().join("|")).collect();
    assert_eq!(rows.len(), 3, "removed 1, changed 3, added 4: {txt:?}");
    let j = run_sql_join(&q, &JoinSpec { a: "a".into(), b: "b".into(), keys: vec!["id".into()], kind: JoinMode::Left, keep_a: None, keep_b: None }).unwrap();
    assert_eq!(j.total_rows(), 3);
}

#[test]
fn sql_diff_and_join_results_go_to_csv_files_for_new_tabs() {
    let dir = tempfile::tempdir().unwrap();
    let a = Arc::new(RwLock::new(tbl("id,city\n1,Paris\n2,Lyon\n3,Nice\n")));
    let b = Arc::new(tbl("id,city\n2,Lyon\n3,Nantes\n4,Lille\n"));
    let keys = vec!["id".to_string()];
    let d = sql_diff_to_csv(a.clone(), None, b.clone(), None, &keys, dir.path().join("d").join("diff.csv")).unwrap();
    let text = std::fs::read_to_string(&d).unwrap();
    assert_eq!(text.lines().count(), 4, "header + removed 1 + changed 3 + added 4: {text}");
    assert!(text.contains("Nantes") && text.contains("Lille") && text.contains("Paris"), "{text}");
    let spec = JoinSpec { a: "a".into(), b: "b".into(), keys, kind: JoinMode::Inner, keep_a: None, keep_b: None };
    let j = sql_join_to_csv(a, None, b, None, &spec, dir.path().join("join.csv")).unwrap();
    assert_eq!(std::fs::read_to_string(&j).unwrap().lines().count(), 3, "header + ids 2 and 3");
}

#[test]
fn a_join_with_chosen_columns_streams_only_those_to_the_csv() {
    let dir = tempfile::tempdir().unwrap();
    let a = Arc::new(RwLock::new(tbl("id,city,note\n1,Paris,x\n2,Lyon,y\n3,Nice,z\n")));
    let b = Arc::new(tbl("id,city,note\n2,Lyon,u\n3,Nantes,v\n4,Lille,w\n"));
    let spec = JoinSpec { a: "a".into(), b: "b".into(), keys: vec!["id".into()], kind: JoinMode::Inner, keep_a: Some(vec!["city".into()]), keep_b: Some(vec![]) };
    let j = sql_join_to_csv(a, None, b, None, &spec, dir.path().join("j").join("join.csv")).unwrap();
    let text = std::fs::read_to_string(&j).unwrap();
    assert_eq!(text.lines().next().unwrap(), "id,city");
    assert_eq!(text.lines().count(), 3, "header + ids 2 and 3: {text}");
    assert!(!text.contains("note") && !text.contains("Nantes"), "{text}");
}
