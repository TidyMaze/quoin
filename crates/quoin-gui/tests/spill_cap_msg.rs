//! T36: the SQL panel path shows the clear French spill-cap message (own test binary: the env limits are read once, when the shared DuckDB starts).
#![cfg(feature = "sql")]
use quoin_gui::panels::{diff::join_error, groupby::{friendly_error, run_preview}};
use std::sync::{Arc, RwLock};

#[test]
fn the_panel_error_for_a_spill_cap_hit_is_the_clear_french_message() {
    quoin_core::lang::set_thread_lang(Some(quoin_core::lang::Lang::Fr));
    let tmp = std::env::temp_dir().join(format!("quoin-gui-spill-{}", std::process::id()));
    // SAFETY: first and only test of this binary, set before any thread reads them.
    unsafe { std::env::set_var("QUOIN_SQL_MEMORY_MB", "32"); std::env::set_var("QUOIN_SQL_MAX_TEMP_MB", "1"); std::env::set_var("QUOIN_SQL_TEMP_DIR", &tmp); std::env::set_var("QUOIN_PARQUET_CACHE", "off") }
    let t = quoin_core::Table::from_bytes(b"a,b\n1,2\n3,4\n".to_vec(), &quoin_core::OpenOptions { delimiter: Some(b','), ..Default::default() }).unwrap();
    let e = match run_preview(Arc::new(RwLock::new(t)), None, "t".into(), "SELECT s, count(*) AS n FROM (SELECT repeat('x', 200) || i AS s FROM range(1000000) r(i)) GROUP BY s ORDER BY n DESC, s".into()) { Err(e) => e, Ok(_) => panic!("should hit the cap") };
    let shown = friendly_error(&e);
    assert!(shown.starts_with("Espace disque insuffisant pour les fichiers temporaires"), "{shown}");
    assert!(shown.contains("plafond 1 Mio") && shown.contains("Gio") && shown.contains(tmp.to_str().unwrap()), "{shown}");
    assert_eq!(join_error(&e), e, "the join panel shows it unchanged too");
}
