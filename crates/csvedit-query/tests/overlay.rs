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
    let r = a.query("SELECT table_type FROM information_schema.tables WHERE table_name = 't' AND table_schema = current_schema()").unwrap();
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
    let mut deleted = 2;
    for k in 1..=3000usize { t.delete_row(1000 + 40_000 * (3000 - k)).unwrap(); deleted += 1 } // 3000 scattered single-row ranges
    t.insert_row(10).unwrap(); t.set_value(10, 0, "-1").unwrap(); t.set_value(10, 1, "EDITED").unwrap();
    t.insert_row(90_000_000).unwrap(); t.set_value(90_000_000, 1, "EDITED").unwrap();
    let db = Db::new().unwrap();
    let t0 = std::time::Instant::now();
    assert_eq!(db.register("t", &t, Some(&p)).unwrap(), LoadPath::Overlay);
    let c = db.query("SELECT count(*), count(*) FILTER (WHERE name = 'EDITED') FROM t").unwrap().page(0, 1).unwrap();
    eprintln!("rows in file {} -> count {:?} in {:?}", n - 1, c, t0.elapsed());
    assert_eq!(c[0][0].as_deref(), Some(&(n - 1 - deleted + 2).to_string()[..]));
    assert_eq!(c[0][1].as_deref(), Some("4"));
    let first = db.query_limit("SELECT id FROM t", 12).unwrap().page(0, 12).unwrap();
    eprintln!("first rows {:?}", first.iter().map(|r| r[0].clone().unwrap()).collect::<Vec<_>>());
}

fn grid(t: &Table) -> Vec<Vec<Option<String>>> { (t.header_rows()..t.nrows()).map(|r| (0..t.ncols()).map(|c| Some(t.get(r, c).into_owned())).collect()).collect() }
fn raw(db: &Db) -> Vec<Vec<Option<String>>> { let r = db.query("SELECT * FROM t").unwrap(); r.page(0, r.total_rows()).unwrap() }

#[test]
fn select_star_follows_the_grid_order_with_inserted_and_deleted_rows() {
    let (_d, p) = file(SRC);
    let mut t = Table::open(&p, &opts()).unwrap();
    t.insert_row(1).unwrap(); t.set_value(1, 0, "first").unwrap();      // before every file row
    t.insert_row(4).unwrap(); t.set_value(4, 0, "mid").unwrap();         // between file rows
    t.insert_row(5).unwrap(); t.set_value(5, 0, "mid2").unwrap();        // two in a row
    t.delete_row(7).unwrap();
    t.set_value(3, 1, "ED").unwrap();
    t.insert_row(t.nrows()).unwrap(); t.set_value(t.nrows() - 1, 0, "last").unwrap();
    let db = Db::new().unwrap();
    assert_eq!(db.register("t", &t, Some(&p)).unwrap(), LoadPath::Overlay);
    assert_eq!(raw(&db), grid(&t));
}
#[test]
fn many_deleted_ranges_stream_and_match_the_copy_path() {
    let mut s = String::from("id,v\n");
    for i in 0..30_000 { s.push_str(&format!("{i},x{}\n", i % 7)) }
    let (_d, p) = file(&s);
    let mut t = Table::open(&p, &opts()).unwrap();
    // delete every other row of the first 24 000 (12 000 single-row ranges) and one long run
    for k in (1..=12_000).rev() { t.delete_row(2 * k).unwrap() }
    for _ in 0..3000 { t.delete_row(14_000).unwrap() }
    let (a, b, how) = both(&t, &p);
    assert_eq!(how, LoadPath::Overlay);
    assert_eq!(a, b);
}

#[test]
fn long_deleted_ranges_use_the_inline_predicate_and_short_ones_the_bucket_join() {
    let mut s = String::from("id,v\n");
    for i in 0..5000 { s.push_str(&format!("{i},x{}\n", i % 7)) }
    let (_d, p) = file(&s);
    let mut t = Table::open(&p, &opts()).unwrap();
    for _ in 0..400 { t.delete_row(1000).unwrap() }     // one long run (400 rows)
    for k in (1..=50).rev() { t.delete_row(3 * k).unwrap() } // short, spread over several buckets
    t.delete_row(t.nrows() - 1).unwrap();
    for long in [2usize, 7, 100, 1 << 20] {
        let a = Db::new().unwrap();
        a.set_overlay_long_range(long);
        assert_eq!(a.register("t", &t, Some(&p)).unwrap(), LoadPath::Overlay);
        let b = Db::new().unwrap();
        b.register("t", &t, None).unwrap();
        assert_eq!(dump(&a), dump(&b), "long_range {long}");
        let (r, g) = (raw(&a), grid(&t));
        eprintln!("long_range {long}: same order = {}; first diff {:?}", r == g, r.iter().zip(&g).position(|(x, y)| x != y).map(|i| (i, r[i].clone(), g[i].clone())));
        assert!(r == g, "order, long_range {long}");
    }
}
