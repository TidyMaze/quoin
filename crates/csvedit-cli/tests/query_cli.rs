#![cfg(feature = "sql")]
use std::process::{Command, Output};

fn run(args: &[&str]) -> Output { Command::new(env!("CARGO_BIN_EXE_csvedit")).args(args).output().unwrap() }
fn corpus(n: &str) -> String { format!("{}/../../qa/corpus/{n}", env!("CARGO_MANIFEST_DIR")) }
fn out(o: &Output) -> String { String::from_utf8_lossy(&o.stdout).to_string() }

#[test]
fn query_select_and_formats() {
    let o = run(&["query", &corpus("ok_basic.csv"), "SELECT count(*) AS n FROM t", "--format", "json"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let v: serde_json::Value = serde_json::from_str(&out(&o)).unwrap();
    assert!(v[0]["n"].is_string());
    let o = run(&["query", &corpus("ok_basic.csv"), "SELECT * FROM t", "--format", "md", "--limit", "1"]);
    assert!(out(&o).starts_with("| "));
    assert_eq!(out(&o).lines().count(), 3);
}

#[test]
fn query_refuses_bad_file_and_non_select() {
    let o = run(&["query", &corpus("bad_ragged_short.csv"), "SELECT 1"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&o.stderr).contains("error"));
    let o = run(&["query", &corpus("ok_basic.csv"), "DROP TABLE t"]);
    assert_eq!(o.status.code(), Some(2));
}

#[test]
fn group_by_stats_and_exports() {
    let d = tempfile::tempdir().unwrap();
    let f = d.path().join("s.csv");
    std::fs::write(&f, "r,q\nEU,1\nEU,2\nUS,5\n").unwrap();
    let f = f.to_str().unwrap();
    let o = run(&["query", f, "--group-by", "r", "--agg", "count:*,sum:q"]);
    assert_eq!(out(&o), "r,count_star,sum_q\nEU,2,3.0\nUS,1,5.0\n");
    assert!(out(&run(&["query", f, "--stats"])).contains("median"));
    let o = run(&["export", f, "--to", "sql", "--table", "x", "--create-table"]);
    assert_eq!(out(&o), "CREATE TABLE \"x\" (\"r\" TEXT, \"q\" TEXT);\nINSERT INTO \"x\" (\"r\", \"q\") VALUES ('EU', '1');\nINSERT INTO \"x\" (\"r\", \"q\") VALUES ('EU', '2');\nINSERT INTO \"x\" (\"r\", \"q\") VALUES ('US', '5');\n");
    let p = d.path().join("o.parquet");
    assert!(run(&["export", f, "--to", "parquet", "-o", p.to_str().unwrap()]).status.success());
    let o = run(&["query", p.to_str().unwrap(), "SELECT 1"]);
    assert_eq!(o.status.code(), Some(2), "parquet is not csv input");
    let x = d.path().join("o.xlsx");
    assert!(run(&["export", f, "--to", "xlsx", "-o", x.to_str().unwrap()]).status.success());
    assert!(std::fs::metadata(&x).unwrap().len() > 100);
    assert_eq!(run(&["export", &corpus("bad_stray_quote.csv"), "--to", "json"]).status.code(), Some(2));
}

#[test]
fn join_and_diff_exit_codes() {
    let d = tempfile::tempdir().unwrap();
    let (a, b) = (d.path().join("a.csv"), d.path().join("b.csv"));
    std::fs::write(&a, "id,v\n1,x\n2,y\n").unwrap();
    std::fs::write(&b, "id,v\n2,y\n3,z\n").unwrap();
    let (a, b) = (a.to_str().unwrap(), b.to_str().unwrap());
    assert_eq!(out(&run(&["join", a, "--with", b, "-k", "id", "--format", "csv"])), "id,v,b.v\n2,y,y\n");
    let o = run(&["diff", a, "--with", b, "-k", "id"]);
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(out(&o), "status,id,changed,v (a),v (b)\nremoved,1,,x,\nadded,3,,,z\n");
    assert_eq!(run(&["diff", a, "--with", a, "-k", "id"]).status.code(), Some(0));
}
