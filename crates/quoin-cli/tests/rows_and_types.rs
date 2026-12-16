//! T31/T32 (v0.1.0 release check): `info` counts data rows, not the header; `query` can see typed columns through `t_typed`.
use std::process::{Command, Output};

fn run(args: &[&str]) -> Output { Command::new(env!("CARGO_BIN_EXE_quoin")).args(args).output().unwrap() }
fn file(content: &[u8]) -> (tempfile::TempDir, String) {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("t.csv");
    std::fs::write(&p, content).unwrap();
    let s = p.to_str().unwrap().to_string();
    (d, s)
}
fn out(o: &Output) -> String { String::from_utf8_lossy(&o.stdout).into_owned() }

#[test]
fn info_rows_excludes_the_header() {
    let (_d, f) = file(b"id,city,price\n1,Turin,2.5\n2,Cork,3\n");
    let t = out(&run(&["info", &f]));
    assert!(t.contains("rows       2\n"), "{t}");
    let v: serde_json::Value = serde_json::from_str(&out(&run(&["info", &f, "--json"]))).unwrap();
    assert_eq!(v["rows"].as_u64(), Some(2));
    let v = out(&run(&["validate", &f]));
    assert!(v.contains("ok, 2 rows x 3 fields"), "{v}");
}

#[test]
fn info_rows_counts_every_line_without_a_header() {
    let (_d, f) = file(b"1,Turin,2.5\n2,Cork,3\n");
    let v: serde_json::Value = serde_json::from_str(&out(&run(&["info", &f, "--json", "--no-header"]))).unwrap();
    assert_eq!(v["rows"].as_u64(), Some(2));
}

#[cfg(feature = "sql")]
#[test]
fn query_sees_inferred_types_in_t_typed_and_t_stays_text() {
    let (_d, f) = file(b"id,city,price\n1,Turin,2.5\n2,Cork,3\n3,Cork,1\n");
    let o = run(&["query", &f, "SELECT city, sum(price) AS s FROM t_typed GROUP BY city ORDER BY city", "--format", "csv"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(out(&o).replace("\r\n", "\n"), "city,s\nCork,4.0\nTurin,2.5\n");
    let o = run(&["query", &f, "SELECT typeof(price) FROM t LIMIT 1", "--format", "csv"]);
    assert!(out(&o).contains("VARCHAR"), "{}", out(&o));
}

#[cfg(feature = "sql")]
#[test]
fn query_hitting_the_spill_cap_says_so_in_french_with_cap_and_folder() {
    let (d, f) = file(b"a,b\n1,2\n3,4\n");
    let tmp = d.path().join("spill");
    let o = Command::new(env!("CARGO_BIN_EXE_quoin")).args(["--lang", "fr", "query", &f, "SELECT s, count(*) AS n FROM (SELECT repeat('x', 200) || i AS s FROM range(1000000) r(i)) GROUP BY s ORDER BY n DESC, s"])
        .env("QUOIN_SQL_MEMORY_MB", "32").env("QUOIN_SQL_MAX_TEMP_MB", "1").env("QUOIN_SQL_TEMP_DIR", &tmp).output().unwrap();
    assert!(!o.status.success());
    let e = String::from_utf8_lossy(&o.stderr);
    assert!(e.contains("Espace disque insuffisant pour les fichiers temporaires"), "{e}");
    assert!(e.contains("plafond 1 Mio") && e.contains("Gio") && e.contains(tmp.to_str().unwrap()), "{e}");
    assert!(!e.contains("failed to offload"), "{e}");
}

/// T38: English is the default language of the CLI messages; `--lang fr` / `QUOIN_LANG=fr` switch to French.
#[cfg(feature = "sql")]
#[test]
fn the_spill_cap_message_is_english_by_default_and_french_with_the_env_var() {
    let (d, f) = file(b"a,b\n1,2\n3,4\n");
    let tmp = d.path().join("spill");
    let q = "SELECT s, count(*) AS n FROM (SELECT repeat('x', 200) || i AS s FROM range(1000000) r(i)) GROUP BY s ORDER BY n DESC, s";
    let run = |lang: Option<&str>| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_quoin"));
        c.args(["query", &f, q]).env("QUOIN_SQL_MEMORY_MB", "32").env("QUOIN_SQL_MAX_TEMP_MB", "1").env("QUOIN_SQL_TEMP_DIR", &tmp).env_remove("QUOIN_LANG");
        if let Some(l) = lang { c.env("QUOIN_LANG", l); }
        String::from_utf8_lossy(&c.output().unwrap().stderr).to_string()
    };
    let en = run(None);
    assert!(en.contains("Not enough disk space for this operation's temporary files") && en.contains("cap of 1 MiB"), "{en}");
    let fr = run(Some("fr"));
    assert!(fr.contains("Espace disque insuffisant") && fr.contains("plafond 1 Mio"), "{fr}");
    let bad = Command::new(env!("CARGO_BIN_EXE_quoin")).args(["--lang", "de", "info", &f]).output().unwrap();
    assert!(!bad.status.success() && String::from_utf8_lossy(&bad.stderr).contains("unknown language"), "{}", String::from_utf8_lossy(&bad.stderr));
}
