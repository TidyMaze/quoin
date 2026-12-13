use csvedit_core::*;
use csvedit_query::*;
use std::path::PathBuf;

fn corpus(name: &str) -> PathBuf { PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../qa/corpus").join(name) }
fn opts() -> OpenOptions { OpenOptions { delimiter: Some(b','), ..OpenOptions::default() } }
fn open(name: &str) -> Table { Table::open(&corpus(name), &opts()).unwrap() }
fn all(rt: &ResultTable) -> Vec<Vec<Option<String>>> { rt.page(0, rt.total_rows()).unwrap() }
fn s(v: &str) -> Option<String> { Some(v.to_string()) }

#[test]
fn count_on_basic() {
    let t = open("ok_basic.csv");
    let db = Db::open(&t, Some(&corpus("ok_basic.csv"))).unwrap();
    let r = db.query("SELECT count(*) AS n FROM t").unwrap();
    assert_eq!(r.columns(), ["n"]);
    assert_eq!(all(&r), vec![vec![s(&(t.nrows() - 1).to_string())]]);
}

/// Every valid corpus file: DuckDB sees exactly the cells our own parser sees (CRLF in quotes, doubled quotes, 1 MB field...).
#[test]
fn every_ok_corpus_file_matches_core_cells() {
    let mut n = 0;
    for e in std::fs::read_dir(corpus("")).unwrap() {
        let p = e.unwrap().path();
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        if !(name.starts_with("ok_") && name.ends_with(".csv")) { continue }
        let t = match Table::open(&p, &opts()) { Ok(t) => t, Err(_) => continue };
        if t.is_read_only() || t.ncols() == 0 { continue }
        let db = Db::open(&t, Some(&p)).unwrap_or_else(|e| panic!("{name}: {e}"));
        let r = db.query("SELECT * FROM t").unwrap();
        let got = all(&r);
        let h = t.header_rows();
        assert_eq!(got.len(), t.nrows() - h, "{name}");
        for (i, row) in got.iter().enumerate() {
            for c in 0..t.ncols() { assert_eq!(row[c].as_deref(), Some(t.get(i + h, c).as_ref()), "{name} r{i} c{c}") }
        }
        assert_eq!(db.load_path("t"), Some(if t.ncols() > 1 { LoadPath::ReadCsv } else { LoadPath::Appender }), "{name}");
        n += 1;
    }
    assert!(n >= 15, "only {n} files");
}

#[test]
fn strict_refusal_on_bad_file() {
    for f in ["bad_ragged_short.csv", "bad_stray_quote.csv", "bad_unterminated_quote.csv", "dup_header.csv"] {
        let t = open(f);
        match Db::open(&t, Some(&corpus(f))) { Err(QueryError::Invalid { errors, .. }) => assert!(errors > 0), Ok(_) => panic!("{f} accepted"), Err(e) => panic!("{f}: {e}") }
    }
}

#[test]
fn lenient_ragged_pads_with_null_through_appender() {
    let o = OpenOptions { allow: Allow::all(), ..opts() };
    let t = Table::from_bytes(b"a,b,c\n1,2,3\n4,5\n".to_vec(), &o).unwrap();
    let db = Db::open(&t, None).unwrap();
    assert_eq!(db.load_path("t"), Some(LoadPath::Appender));
    let r = db.query("SELECT * FROM t").unwrap();
    assert_eq!(all(&r), vec![vec![s("1"), s("2"), s("3")], vec![s("4"), s("5"), None]]);
}

#[test]
fn edited_unsaved_table_is_what_the_query_sees() {
    let mut t = open("ok_basic.csv");
    t.set_value(1, 0, "EDITED".into()).unwrap();
    assert!(t.is_dirty());
    let db = Db::open(&t, Some(&corpus("ok_basic.csv"))).unwrap();
    assert_eq!(db.load_path("t"), Some(LoadPath::Overlay), "an edited file-backed table is patched, not copied");
    let r = db.query("SELECT * FROM t WHERE a = 'EDITED'").unwrap();
    assert_eq!(r.total_rows(), 1);
    // without the source path the cells are copied
    let db = Db::open(&t, None).unwrap();
    assert_eq!(db.load_path("t"), Some(LoadPath::Appender));
    assert_eq!(all(&db.query("SELECT * FROM t LIMIT 1").unwrap())[0][0], s("EDITED"));
}

#[test]
fn empty_string_stays_empty_not_null() {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("e.csv");
    std::fs::write(&f, "a,b\n1,\n,\"\"\n").unwrap();
    let t = Table::open(&f, &opts()).unwrap();
    for (path, how) in [(None, LoadPath::Appender), (Some(f.clone()), LoadPath::ReadCsv)] {
        let db = Db::open(&t, path.as_deref()).unwrap();
        assert_eq!(db.load_path("t"), Some(how));
        let r = db.query("SELECT * FROM t").unwrap();
        assert_eq!(all(&r), vec![vec![s("1"), s("")], vec![s(""), s("")]]);
    }
}

#[test]
fn only_read_only_selects_are_accepted() {
    let t = open("ok_basic.csv");
    let db = Db::open(&t, Some(&corpus("ok_basic.csv"))).unwrap();
    for q in ["DROP TABLE t", "DELETE FROM t", "COPY t TO '/tmp/x.csv'", "SELECT 1; DROP TABLE t", "SELECT 1) ; DROP TABLE t; --", "INSERT INTO t VALUES ('a')",
              "ATTACH '/tmp/x.db'", "SET enable_external_access=true", "CREATE TABLE z AS SELECT 1", "-- c\nDROP TABLE t"] {
        assert!(matches!(db.query(q), Err(QueryError::NotSelect(_)) | Err(QueryError::Duck(_))), "accepted: {q}");
    }
    assert_eq!(all(&db.query("SELECT count(*) FROM t").unwrap()).len(), 1, "t survived");
    assert!(db.query("-- c\n/* x */ WITH x AS (SELECT 1 AS a) SELECT * FROM x").is_ok());
}

#[test]
fn paging_and_unusual_headers() {
    let t = Table::from_bytes(b"na\"me,select,na\"me\n1,2,3\n4,5,6\n7,8,9\n".to_vec(), &OpenOptions { allow: Allow::all(), ..opts() }).unwrap();
    let db = Db::open(&t, None).unwrap();
    let r = db.query("SELECT * FROM t").unwrap();
    assert_eq!(r.total_rows(), 3);
    assert_eq!(r.columns().len(), 3);
    assert_eq!(r.page(1, 1).unwrap(), vec![vec![s("4"), s("5"), s("6")]]);
    assert_eq!(r.page(2, 10).unwrap().len(), 1);
    assert!(r.page(5, 10).unwrap().is_empty());
    assert_eq!(db.columns("t").unwrap(), vec!["na\"me", "select", "na\"me_2"]);
}

#[test]
fn query_runs_off_thread_and_can_be_cancelled() {
    let t = open("ok_basic.csv");
    let db = Db::open(&t, Some(&corpus("ok_basic.csv"))).unwrap();
    let job = db.spawn_query("SELECT count(*) FROM t".into());
    assert_eq!(all(&job.wait().unwrap()).len(), 1);
    let slow = db.spawn_query("SELECT count(*) FROM range(300000) a, range(300000) b WHERE (a.range * b.range) % 7 = 1".into());
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(slow.try_result().is_none());
    slow.cancel();
    assert!(matches!(slow.wait(), Err(QueryError::Cancelled)));
    assert!(db.query("SELECT 1").is_ok(), "db usable after cancel");
}
