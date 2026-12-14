//! The Parquet cache of big CSV files (T29). Every test uses its own QUOIN_CACHE_DIR in a temp dir that is deleted at the end, and a zero
//! "big" threshold so a small file counts as big; the tests run one at a time because the cache settings are environment variables.
use csvedit_core::*;
use csvedit_query::cache::*;
use csvedit_query::*;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

static ONE: Mutex<()> = Mutex::new(());
struct Env { _g: std::sync::MutexGuard<'static, ()>, dir: tempfile::TempDir }
fn env() -> Env {
    let g = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    unsafe {
        std::env::set_var("QUOIN_CACHE_DIR", dir.path().join("cache"));
        for k in ["QUOIN_CACHE_FAKE_FREE_MB", "QUOIN_CACHE_MAX_MB", "QUOIN_PARQUET_CACHE"] { std::env::remove_var(k) }
    }
    Env { _g: g, dir }
}
fn opts() -> OpenOptions { OpenOptions { delimiter: Some(b','), ..OpenOptions::default() } }
fn csv(dir: &Path, name: &str, body: &str) -> PathBuf { let p = dir.join(name); std::fs::write(&p, body).unwrap(); p }
fn big_db() -> Db { let db = Db::new().unwrap(); db.set_big_table_bytes(0); db }
fn entries() -> Vec<PathBuf> { let d = cache_dir(); let mut v: Vec<PathBuf> = std::fs::read_dir(d).map(|r| r.flatten().map(|e| e.path()).collect()).unwrap_or_default(); v.sort(); v }
fn rows(db: &Db) -> Vec<Vec<Option<String>>> { let r = db.query("SELECT * FROM t ORDER BY ALL").unwrap(); r.page(0, r.total_rows()).unwrap() }
const SRC: &str = "id,v\n1,a\n2,b\n3,c\n4,\"d\ne\"\n5,\n";

#[test]
fn the_first_operation_converts_once_into_the_cache_dir_and_later_ones_reuse_it() {
    let e = env();
    let p = csv(e.dir.path(), "f.csv", SRC);
    let t = Table::open(&p, &opts()).unwrap();
    let plain = { let db = Db::new().unwrap(); db.register("t", &t, Some(&p)).unwrap(); rows(&db) }; // below the threshold: the CSV is read
    assert!(entries().is_empty(), "a small file is not cached");
    let db = big_db();
    db.register("t", &t, Some(&p)).unwrap();
    assert!(matches!(last_cache_event(), Some(CacheEvent::Converted { .. })), "{:?}", last_cache_event());
    let es = entries();
    assert_eq!(es.len(), 1, "{es:?}");
    assert!(es[0].extension().unwrap() == "parquet" && es[0].starts_with(cache_dir()), "{es:?}");
    assert!(!p.parent().unwrap().read_dir().unwrap().flatten().any(|x| x.path().extension().is_some_and(|e| e == "parquet")), "nothing next to the user's file");
    assert_eq!(rows(&db), plain, "same rows through the Parquet (multi-line cell and empty cell included)");
    assert_eq!(db.load_path("t"), Some(LoadPath::ReadCsv));
    let again = big_db();
    again.register("t", &t, Some(&p)).unwrap();
    assert_eq!(last_cache_event(), Some(CacheEvent::Hit));
    assert_eq!(entries().len(), 1);
    assert_eq!(cache_progress(), None, "no conversion running");
}

#[test]
fn a_changed_file_gets_a_new_entry_and_the_old_one_is_deleted() {
    let e = env();
    let p = csv(e.dir.path(), "f.csv", SRC);
    big_db().register("t", &Table::open(&p, &opts()).unwrap(), Some(&p)).unwrap();
    let first = entries();
    std::thread::sleep(std::time::Duration::from_millis(20));
    std::fs::write(&p, "id,v\n9,z\n").unwrap();
    let db = big_db();
    db.register("t", &Table::open(&p, &opts()).unwrap(), Some(&p)).unwrap();
    assert!(matches!(last_cache_event(), Some(CacheEvent::Converted { .. })));
    let now = entries();
    assert_eq!(now.len(), 1, "the stale entry is gone: {now:?}");
    assert_ne!(now, first);
    assert_eq!(rows(&db), vec![vec![Some("9".to_string()), Some("z".to_string())]], "the new content, not the cached old one");
}

#[test]
fn the_cache_is_capped_and_drops_the_least_recently_used_files() {
    let e = env();
    let (a, b) = (csv(e.dir.path(), "a.csv", SRC), csv(e.dir.path(), "b.csv", &SRC.replace('a', "q")));
    big_db().register("t", &Table::open(&a, &opts()).unwrap(), Some(&a)).unwrap();
    assert_eq!(entries().len(), 1);
    unsafe { std::env::set_var("QUOIN_CACHE_MAX_MB", "0") }
    big_db().register("t", &Table::open(&b, &opts()).unwrap(), Some(&b)).unwrap();
    let es = entries();
    assert_eq!(es.len(), 1, "the older entry was evicted, the one just made is kept: {es:?}");
    assert_eq!(es[0], entry_path(&b).unwrap());
}

#[test]
fn without_room_for_twice_the_estimate_no_cache_is_made_and_the_csv_is_read() {
    let e = env();
    let p = csv(e.dir.path(), "f.csv", &"id,v\n1,a\n".repeat(1)); 
    unsafe { std::env::set_var("QUOIN_CACHE_FAKE_FREE_MB", "0") }
    let db = big_db();
    db.register("t", &Table::open(&p, &opts()).unwrap(), Some(&p)).unwrap();
    assert!(matches!(last_cache_event(), Some(CacheEvent::RefusedSpace { .. })), "{:?}", last_cache_event());
    assert!(entries().is_empty());
    assert_eq!(rows(&db).len(), 1, "the CSV still answers");
}

#[test]
fn the_switch_turns_the_cache_off() {
    let e = env();
    let p = csv(e.dir.path(), "f.csv", SRC);
    unsafe { std::env::set_var("QUOIN_PARQUET_CACHE", "off") }
    let db = big_db();
    db.register("t", &Table::open(&p, &opts()).unwrap(), Some(&p)).unwrap();
    assert!(entries().is_empty());
}

#[test]
fn pending_edits_are_applied_on_top_of_the_parquet() {
    let e = env();
    let p = csv(e.dir.path(), "f.csv", SRC);
    let mut t = Table::open(&p, &opts()).unwrap();
    t.set_value(2, 1, "EDITED").unwrap();
    t.delete_row(4).unwrap();
    t.insert_row(1).unwrap();
    t.set_value(1, 0, "99").unwrap();
    let cached = big_db();
    assert_eq!(cached.register("t", &t, Some(&p)).unwrap(), LoadPath::Overlay);
    assert!(matches!(last_cache_event(), Some(CacheEvent::Converted { .. })));
    let copy = Db::new().unwrap();
    assert_eq!(copy.register("t", &t, None).unwrap(), LoadPath::Appender);
    assert_eq!(rows(&cached), rows(&copy), "overlay over the Parquet == the in-memory copy");
}
