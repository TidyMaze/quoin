//! convert, filter, info --stats (core-side subcommands).
use std::process::{Command, Output};

fn run(args: &[&str]) -> Output { Command::new(env!("CARGO_BIN_EXE_csvedit")).args(args).output().unwrap() }
fn file(content: &[u8]) -> (tempfile::TempDir, String) {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("a.csv");
    std::fs::write(&p, content).unwrap();
    let s = p.to_str().unwrap().to_string();
    (d, s)
}
fn out(o: &Output) -> String { String::from_utf8_lossy(&o.stdout).into_owned() }

const DATA: &[u8] = b"id,name,note\n1,foo,\"a,b\"\n2,bar,plain\n3,food,\"x\ny\"\n";

#[test]
fn convert_without_to_is_byte_identical() {
    let (_d, f) = file(DATA);
    let o = run(&["convert", &f]);
    assert!(o.status.success());
    assert_eq!(o.stdout, DATA);
}

#[test]
fn convert_to_tsv_json_jsonl_md_and_unknown() {
    let (_d, f) = file(b"a,b\n1,\"x,y\"\n2,z|w\n");
    assert_eq!(out(&run(&["convert", &f, "--to", "tsv"])), "a\tb\n1\tx,y\n2\tz|w\n");
    assert_eq!(out(&run(&["convert", &f, "--to", "json"])), "[{\"a\":\"1\",\"b\":\"x,y\"},{\"a\":\"2\",\"b\":\"z|w\"}]\n");
    assert_eq!(out(&run(&["convert", &f, "--to", "jsonl"])), "{\"a\":\"1\",\"b\":\"x,y\"}\n{\"a\":\"2\",\"b\":\"z|w\"}\n");
    assert_eq!(out(&run(&["convert", &f, "--to", "md"])), "| a | b |\n|---|---|\n| 1 | x,y |\n| 2 | z\\|w |\n");
    assert_eq!(out(&run(&["convert", &f, "--to", "csv", "--out-delim", ";"])), "a;b\n1;x,y\n2;z|w\n");
    let o = run(&["convert", &f, "--to", "yaml"]);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("unknown format"));
}

#[test]
fn convert_refuses_a_file_with_errors() {
    let (_d, f) = file(b"a,b\n1\n");
    assert!(!run(&["convert", &f, "--to", "json"]).status.success());
}

#[test]
fn filter_by_regex_column_and_invert_keep_header_and_raw_bytes() {
    let (_d, f) = file(DATA);
    assert_eq!(out(&run(&["filter", &f, "--regex", "^foo"])), "id,name,note\n1,foo,\"a,b\"\n3,food,\"x\ny\"\n");
    assert_eq!(out(&run(&["filter", &f, "-c", "name", "--regex", "^foo$"])), "id,name,note\n1,foo,\"a,b\"\n");
    assert_eq!(out(&run(&["filter", &f, "-c", "name", "--regex", "^foo", "--invert"])), "id,name,note\n2,bar,plain\n");
    assert_eq!(out(&run(&["filter", &f, "--regex", "zzz"])), "id,name,note\n");
    assert!(!run(&["filter", &f, "-c", "nope", "--regex", "x"]).status.success());
    assert!(!run(&["filter", &f, "--regex", "("]).status.success());
}

#[test]
fn info_stats_json_has_types_and_numbers() {
    let (_d, f) = file(b"i,f,d,b,t\n1,1.5,2024-01-02,true,hello\n2,2,2024-02-03,false,x\n3,3.25,2024-03-04,TRUE,hello\n");
    let o = run(&["info", &f, "--json", "--stats"]);
    assert!(o.status.success());
    let v: serde_json::Value = serde_json::from_str(&out(&o)).unwrap();
    assert_eq!((v["rows"].as_u64(), v["fields"].as_u64(), v["errors"].as_u64()), (Some(4), Some(5), Some(0)));
    let cols = v["columns"].as_array().unwrap();
    let ty: Vec<&str> = cols.iter().map(|c| c["type"].as_str().unwrap()).collect();
    assert_eq!(ty, ["int", "float", "date", "bool", "text"]);
    assert_eq!((cols[0]["mean"].as_f64(), cols[0]["min"].as_str(), cols[0]["max"].as_str(), cols[0]["distinct"].as_u64()), (Some(2.0), Some("1"), Some("3"), Some(3)));
    assert_eq!(cols[4]["distinct"].as_u64(), Some(2));
}

#[test]
fn info_stats_text_lists_each_column_and_without_stats_has_none() {
    let (_d, f) = file(b"i,t\n1,a\n2,b\n");
    let t = out(&run(&["info", &f, "--stats"]));
    assert!(t.contains("rows       3") && t.contains("int") && t.contains("n=2"), "{t}");
    let v: serde_json::Value = serde_json::from_str(&out(&run(&["info", &f, "--json"]))).unwrap();
    assert!(v.get("columns").is_none());
}
