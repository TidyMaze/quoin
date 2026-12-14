#![cfg(feature = "sql")]
use csvedit_core::{Dialect, Table};
use csvedit_gui::sql_session::*;
use std::sync::{Arc, RwLock};
use std::time::Duration;

fn table(rows: &[&[&str]]) -> SqlTable {
    let d = Dialect { delim: b',', quote: Some(b'"'), backslash: false, tsv_escapes: false, comment: None, header: true, always_quote: false };
    let r = rows.iter().map(|r| r.iter().map(|s| s.to_string()).collect()).collect();
    SqlTable { name: "t".into(), table: Arc::new(RwLock::new(Table::from_rows(r, d))), path: None, version: 1 }
}
fn wait(s: &mut SqlSession) { for _ in 0..1000 { s.poll(); if !s.is_running() { return } std::thread::sleep(Duration::from_millis(5)) } panic!("query did not finish") }

#[test]
fn table_names_are_safe_sql_identifiers() {
    assert_eq!(table_name("My File-1"), "my_file_1");
    assert_eq!(table_name("2024 data"), "t_2024_data");
    assert_eq!(table_name("日本"), "t");
}
#[test]
fn run_is_async_and_pages_come_back() {
    let mut s = SqlSession::new().unwrap();
    let t = table(&[&["id", "v"], &["1", "a"], &["2", "b"], &["3", "a"]]);
    s.run("SELECT v, count(*) AS n FROM t GROUP BY v ORDER BY v", vec![t]).unwrap();
    assert!(s.is_running());
    wait(&mut s);
    let SqlState::Done { columns, total } = s.state() else { panic!("{:?}", s.state()) };
    assert_eq!((columns.as_slice(), *total), (&["v".to_string(), "n".to_string()][..], 2));
    assert_eq!(s.page(0, 10).unwrap(), vec![vec![Some("a".into()), Some("2".into())], vec![Some("b".into()), Some("1".into())]]);
}
#[test]
fn non_select_is_refused_and_a_syntax_error_is_reported() {
    let mut s = SqlSession::new().unwrap();
    let t = table(&[&["id"], &["1"]]);
    s.run("DROP TABLE t", vec![t.clone()]).unwrap(); wait(&mut s);
    assert!(matches!(s.state(), SqlState::Failed(_)));
    s.run("SELEC id FROM t", vec![t]).unwrap(); wait(&mut s);
    assert!(matches!(s.state(), SqlState::Failed(_)));
}
#[test]
fn a_table_with_strict_errors_is_not_queryable() {
    let mut s = SqlSession::new().unwrap();
    let o = csvedit_core::OpenOptions { delimiter: Some(b','), ..Default::default() };
    let t = Table::from_bytes(b"a,b\n1,2,3\n".to_vec(), &o).unwrap();
    assert!(t.is_read_only());
    let st = SqlTable { name: "t".into(), table: Arc::new(RwLock::new(t)), path: None, version: 1 };
    s.run("SELECT * FROM t", vec![st]).unwrap(); wait(&mut s);
    assert!(matches!(s.state(), SqlState::Failed(m) if m.to_lowercase().contains("error") || m.contains("erreur")), "{:?}", s.state());
}
#[test]
fn a_second_run_after_an_edit_sees_the_new_version() {
    let mut s = SqlSession::new().unwrap();
    let t = table(&[&["id"], &["1"]]);
    s.run("SELECT count(*) FROM t", vec![t.clone()]).unwrap(); wait(&mut s);
    assert_eq!(s.page(0, 1).unwrap()[0][0].as_deref(), Some("1"));
    t.table.write().unwrap().insert_row(1).unwrap();
    let t2 = SqlTable { version: 2, ..t };
    s.run("SELECT count(*) FROM t", vec![t2]).unwrap(); wait(&mut s);
    assert_eq!(s.page(0, 1).unwrap()[0][0].as_deref(), Some("2"));
}

#[test]
fn a_result_column_is_numeric_when_every_value_on_the_page_is_a_number() {
    let p = |v: &[Option<&str>]| -> Vec<Vec<Option<String>>> { v.iter().map(|x| vec![x.map(|s| s.to_string())]).collect() };
    use csvedit_gui::sql_panel::column_is_numeric;
    assert!(column_is_numeric(&p(&[Some("11474074.7"), Some("11741428.87"), None, Some("-3"), Some("1e5")]), 0));
    assert!(!column_is_numeric(&p(&[Some("12"), Some("abc")]), 0));
    assert!(!column_is_numeric(&p(&[Some("")]), 0), "an empty text is not a number");
    assert!(!column_is_numeric(&p(&[None, None]), 0), "all NULL: no evidence, stays left");
    assert!(!column_is_numeric(&[], 0));
    assert!(!column_is_numeric(&p(&[Some("007x")]), 0));
}
