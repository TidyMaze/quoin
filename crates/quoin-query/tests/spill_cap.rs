//! T36: when DuckDB hits the spill cap (`max_temp_directory_size`) the user gets a clear French message with the cap, the free disk and the folder,
//! not the engine's "Out of Memory Error: failed to offload ...". Tiny memory limit + tiny cap on a generated table: no big file.
use quoin_query::{Db, Limits, QueryError};
use std::path::PathBuf;

fn tiny() -> (Db, PathBuf) {
    let dir = std::env::temp_dir().join(format!("quoin-spillcap-{}", std::process::id()));
    let t = quoin_core::Table::from_bytes(b"a,b\n1,2\n3,4\n".to_vec(), &quoin_core::OpenOptions { delimiter: Some(b','), ..Default::default() }).unwrap();
    let l = Limits { memory_limit_mb: 32, threads: 1, temp_dir: dir.clone(), max_temp_mb: 1 };
    let db = Db::with_limits(l).unwrap();
    db.register("t", &t, None).unwrap();
    (db, dir)
}
/// The language is one process-wide setting: the tests of this file take turns and each sets the one it checks.
static LANG: std::sync::Mutex<()> = std::sync::Mutex::new(());
fn lang(l: quoin_core::lang::Lang) -> std::sync::MutexGuard<'static, ()> { let g = LANG.lock().unwrap_or_else(|e| e.into_inner()); quoin_core::lang::set_lang(l); g }
use quoin_core::lang::Lang;

const BIG_SORT: &str = "SELECT s, count(*) AS n FROM (SELECT repeat('x', 200) || i AS s FROM range(1000000) r(i)) GROUP BY s ORDER BY n DESC, s";

#[test]
fn hitting_the_spill_cap_gives_a_clear_french_message_with_cap_free_and_folder() {
    let _g = lang(Lang::Fr);
    let (db, dir) = tiny();
    let e = match db.query(BIG_SORT) { Err(e) => e, Ok(_) => panic!("the sort should have needed more than the 1 MiB cap") };
    let m = e.to_string();
    assert!(!m.contains("failed to offload") && !m.contains("max_temp_directory_size"), "raw engine text leaked: {m}");
    assert!(m.starts_with("Espace disque insuffisant pour les fichiers temporaires"), "{m}");
    assert!(m.contains("plafond 1 Mio"), "cap missing: {m}");
    assert!(m.contains("libre") && m.contains("Gio"), "free disk missing: {m}");
    assert!(!m.contains("toujours gardés"), "the cap here was set by the user, not by free disk minus 10 GiB: {m}");
    assert!(m.contains(&dir.to_string_lossy().to_string()), "folder missing: {m}");
    assert!(matches!(e, QueryError::NoTempSpace { .. }));
}

#[test]
fn other_engine_errors_pass_through_unchanged() {
    let _g = lang(Lang::Fr);
    let (db, _) = tiny();
    let m = db.query("SELECT nope FROM t").err().unwrap().to_string();
    assert!(m.contains("nope") && !m.contains("Espace disque"), "{m}");
}

#[test]
fn the_ten_gib_reserve_is_mentioned_only_when_it_set_the_cap_and_unknown_free_disk_is_not_zero() {
    let _g = lang(Lang::Fr);
    let from_disk = QueryError::NoTempSpace { cap_mb: 13_414, free_mb: Some(25_000), from_disk: true, dir: "/x".into() }.to_string();
    assert!(from_disk.contains("dont 10 Gio sont toujours gardés") && from_disk.contains("24.4 Gio"), "{from_disk}");
    let user = QueryError::NoTempSpace { cap_mb: 1, free_mb: Some(25_000), from_disk: false, dir: "/x".into() }.to_string();
    assert!(!user.contains("toujours gardés") && user.contains("24.4 Gio"), "{user}");
    let unknown = QueryError::NoTempSpace { cap_mb: 1, free_mb: None, from_disk: false, dir: "/x".into() }.to_string();
    assert!(!unknown.contains("0 Mio") && !unknown.contains("libre au départ"), "{unknown}");
}

#[test]
fn the_message_is_english_by_default_and_has_the_same_facts() {
    let _g = lang(Lang::En);
    let from_disk = QueryError::NoTempSpace { cap_mb: 13_414, free_mb: Some(25_000), from_disk: true, dir: "/x".into() }.to_string();
    assert!(from_disk.starts_with("Not enough disk space for this operation's temporary files"), "{from_disk}");
    assert!(from_disk.contains("of which 10 GiB are always kept") && from_disk.contains("24.4 GiB") && from_disk.contains("cap of 13.1 GiB") && from_disk.contains("Folder: /x"), "{from_disk}");
    let user = QueryError::NoTempSpace { cap_mb: 1, free_mb: Some(25_000), from_disk: false, dir: "/x".into() }.to_string();
    assert!(user.contains("cap of 1 MiB") && !user.contains("always kept"), "{user}");
    let unknown = QueryError::NoTempSpace { cap_mb: 1, free_mb: None, from_disk: false, dir: "/x".into() }.to_string();
    assert!(!unknown.contains("free space at start"), "{unknown}");
    assert!(!from_disk.contains("Espace") && !from_disk.contains("Gio"), "French leaked: {from_disk}");
}
