//! SQL over an edited, file-backed table without copying it: the overlay view must give the same rows as the copy (Appender) path.
use csvedit_core::*;
use csvedit_query::*;

fn opts() -> OpenOptions { OpenOptions { delimiter: Some(b','), ..OpenOptions::default() } }
fn file(csv: &str) -> (tempfile::TempDir, std::path::PathBuf) { let d = tempfile::tempdir().unwrap(); let p = d.path().join("f.csv"); std::fs::write(&p, csv).unwrap(); (d, p) }
fn dump(db: &Db) -> Vec<Vec<Option<String>>> { let r = db.query("SELECT * FROM t ORDER BY ALL").unwrap(); r.page(0, r.total_rows()).unwrap() }
/// (overlay-path rows, copy-path rows, overlay path used)
fn both(t: &Table, p: &std::path::Path) -> (Vec<Vec<Option<String>>>, Vec<Vec<Option<String>>>, LoadPath) {
    let a = Db::new().unwrap();
    let how = a.register("t", t, Some(p)).unwrap();
    let b = Db::new().unwrap();
    assert_eq!(b.register("t", t, None).unwrap(), LoadPath::Appender);
    (dump(&a), dump(&b), how)
}
const SRC: &str = "id,v\n1,a\n2,b\n3,c\n4,d\n5,e\n6,\"f\ng\"\n";

#[test]
fn edits_deletes_and_inserts_match_the_copy_path() {
    let (_d, p) = file(SRC);
    let mut t = Table::open(&p, &opts()).unwrap();
    t.set_value(2, 1, "B,\"quoted\"\nline").unwrap();
    t.delete_row(4).unwrap();
    t.insert_row(3).unwrap();
    t.set_value(3, 0, "99").unwrap();
    t.set_value(3, 1, "new").unwrap();
    t.set_value(6, 1, "").unwrap(); // an emptied cell stays '' (not NULL)
    assert!(t.is_dirty());
    let (a, b, how) = both(&t, &p);
    assert_eq!(how, LoadPath::Overlay);
    assert_eq!(a, b);
    assert_eq!(a.len(), t.nrows() - 1);
}
#[test]
fn only_inserts_only_deletes_and_header_edit() {
    let (_d, p) = file(SRC);
    let mut t = Table::open(&p, &opts()).unwrap();
    t.insert_row(7).unwrap(); t.set_value(7, 0, "7").unwrap();
    let (a, b, how) = both(&t, &p); assert_eq!((how, &a), (LoadPath::Overlay, &b));
    let mut t = Table::open(&p, &opts()).unwrap();
    t.delete_row(1).unwrap(); t.delete_row(1).unwrap(); t.delete_row(4).unwrap();
    let (a, b, how) = both(&t, &p); assert_eq!((how, &a), (LoadPath::Overlay, &b));
    let mut t = Table::open(&p, &opts()).unwrap();
    t.set_value(0, 1, "renamed").unwrap(); // header cell: the column names come from the table, the data rows are untouched
    let a = Db::new().unwrap();
    assert_eq!(a.register("t", &t, Some(&p)).unwrap(), LoadPath::Overlay);
    assert_eq!(a.columns("t").unwrap(), vec!["id", "renamed"]);
    assert_eq!(dump(&a).len(), 6);
}
#[test]
fn after_a_sort_the_rows_are_the_same_set() {
    let (_d, p) = file(SRC);
    let mut t = Table::open(&p, &opts()).unwrap();
    t.sort_by(0, SortKind::Numeric, true).unwrap();
    t.set_value(1, 1, "top").unwrap();
    t.delete_row(3).unwrap();
    let (a, b, how) = both(&t, &p);
    assert_eq!(how, LoadPath::Overlay);
    assert_eq!(a, b);
}
#[test]
fn a_column_operation_falls_back_to_the_copy_path_and_stays_correct() {
    let (_d, p) = file(SRC);
    let mut t = Table::open(&p, &opts()).unwrap();
    t.insert_col(1).unwrap();
    t.set_value(1, 1, "x").unwrap();
    let (a, b, how) = both(&t, &p);
    assert_eq!(how, LoadPath::Appender);
    assert_eq!(a, b);
}
#[test]
fn the_view_is_not_a_copy_and_a_clean_table_still_uses_read_csv() {
    let (_d, p) = file(SRC);
    let t = Table::open(&p, &opts()).unwrap();
    let a = Db::new().unwrap();
    assert_eq!(a.register("t", &t, Some(&p)).unwrap(), LoadPath::ReadCsv);
    let mut t = Table::open(&p, &opts()).unwrap();
    t.set_value(1, 1, "z").unwrap();
    a.register("t", &t, Some(&p)).unwrap();
    let r = a.query("SELECT table_type FROM information_schema.tables WHERE table_name = 't'").unwrap();
    assert_eq!(r.page(0, 1).unwrap()[0][0].as_deref(), Some("VIEW"));
}

/// Manual, on qa/data/10gb.csv (run with --ignored under /usr/bin/time -l): 142 460 000 data rows, a few edits, deletes and one insert.
#[test]
#[ignore]
fn ten_gb_edited_table_queries_without_a_copy() {
    let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../qa/data/10gb.csv");
    let mut t = Table::open(&p, &opts()).unwrap();
    while t.is_indexing() { std::thread::sleep(std::time::Duration::from_millis(200)) }
    let n = t.nrows();
    t.set_value(5, 1, "EDITED").unwrap();
    t.set_value(100_000_000, 1, "EDITED").unwrap();
    t.delete_row(7).unwrap();
    t.delete_row(70_000_000).unwrap();
    t.insert_row(10).unwrap(); t.set_value(10, 0, "-1").unwrap(); t.set_value(10, 1, "EDITED").unwrap();
    let db = Db::new().unwrap();
    let t0 = std::time::Instant::now();
    assert_eq!(db.register("t", &t, Some(&p)).unwrap(), LoadPath::Overlay);
    let c = db.query("SELECT count(*), count(*) FILTER (WHERE name = 'EDITED') FROM t").unwrap().page(0, 1).unwrap();
    eprintln!("rows in file {} -> count {:?} in {:?}", n - 1, c, t0.elapsed());
    assert_eq!(c[0][0].as_deref(), Some(&(n - 1 - 2 + 1).to_string()[..]));
    assert_eq!(c[0][1].as_deref(), Some("3"));
}
