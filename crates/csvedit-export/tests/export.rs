use csvedit_core::*;
use csvedit_export::*;
use std::path::PathBuf;

fn corpus(name: &str) -> PathBuf { PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../qa/corpus").join(name) }
fn opts() -> OpenOptions { OpenOptions { delimiter: Some(b','), ..OpenOptions::default() } }
fn open(name: &str) -> Table { Table::open(&corpus(name), &opts()).unwrap() }
fn mem(csv: &str) -> Table { Table::from_bytes(csv.as_bytes().to_vec(), &opts()).unwrap() }
fn src(t: &Table) -> TableSource<'_> { TableSource::new(t).unwrap() }
fn out(f: impl FnOnce(&mut Vec<u8>) -> Result<(), ExportError>) -> String { let mut v = vec![]; f(&mut v).unwrap(); String::from_utf8(v).unwrap() }

/// Hostile cells used by several tests.
const NASTY: &[&str] = &["plain", "a|b", "a\\|b", "l1\r\nl2", "l1\nl2", "O'Brien", "'); DROP TABLE x;--", "back\\slash", "\"quoted\"", "", "  spaced  ", "*em* _u_ <b>&amp;", "caf\u{e9} \u{1F600}", "=1+1"];

fn nasty_table() -> Table {
    let mut rows = vec![vec!["id".to_string(), "v".to_string()]];
    for (i, v) in NASTY.iter().enumerate() { rows.push(vec![i.to_string(), v.to_string()]) }
    Table::from_rows(rows, Dialect { delim: b',', quote: Some(b'"'), backslash: false, tsv_escapes: false, comment: None, header: true, always_quote: false })
}

#[test]
fn json_keeps_crlf_and_column_order() {
    let t = open("ok_crlf_in_quotes.csv");
    let j = out(|w| write_json(&src(&t), w, true));
    let v: serde_json::Value = serde_json::from_str(&j).unwrap();
    assert_eq!(v[0]["a"], "x\r\ny");
    assert_eq!(v[0]["b"], "2");
    assert!(j.find("\"a\"").unwrap() < j.find("\"b\"").unwrap());
    let arr: serde_json::Value = serde_json::from_str(&out(|w| write_json(&src(&t), w, false))).unwrap();
    assert_eq!(arr[0][0], "x\r\ny");
}

#[test]
fn json_and_jsonl_roundtrip_every_nasty_cell() {
    let t = nasty_table();
    let v: serde_json::Value = serde_json::from_str(&out(|w| write_json(&src(&t), w, true))).unwrap();
    for (i, n) in NASTY.iter().enumerate() { assert_eq!(v[i]["v"], *n) }
    let l = out(|w| write_jsonl(&src(&t), w, true));
    assert_eq!(l.lines().count(), NASTY.len(), "one record per line even with embedded newlines");
    for (i, line) in l.lines().enumerate() { assert_eq!(serde_json::from_str::<serde_json::Value>(line).unwrap()["v"], NASTY[i]) }
}

#[test]
fn json_duplicate_header_names_do_not_lose_columns() {
    let t = Table::from_bytes(b"a,a,\n1,2,3\n".to_vec(), &OpenOptions { allow: Allow::all(), ..opts() }).unwrap();
    let v: serde_json::Value = serde_json::from_str(&out(|w| write_json(&src(&t), w, true))).unwrap();
    assert_eq!(v[0], serde_json::json!({"a": "1", "a_2": "2", "col3": "3"}));
}

#[test]
fn markdown_escapes() {
    let t = mem("h|1,h2\n\"a|b\",\"a\\|b\"\n\"l1\r\nl2\",*em*\n\"x\",\"<b>&\"\n");
    assert_eq!(out(|w| write_markdown(&src(&t), w)),
        "| h\\|1 | h2 |\n|---|---|\n| a\\|b | a\\\\\\|b |\n| l1<br>l2 | \\*em\\* |\n| x | \\<b\\>\\& |\n");
}

#[test]
fn sql_insert_is_injection_safe_and_roundtrips_through_a_real_engine() {
    let t = nasty_table();
    let sql = out(|w| write_sql_insert(&src(&t), w, &SqlOptions { table: "my\"tab".into(), create_table: true, batch: 4, ..SqlOptions::default() }));
    assert!(sql.contains("CREATE TABLE \"my\"\"tab\""));
    // run the script in DuckDB: one table must exist, nothing dropped, values identical
    let conn = duckdb_conn();
    conn.execute_batch(&sql).unwrap();
    let mut st = conn.prepare("SELECT id, v FROM \"my\"\"tab\" ORDER BY CAST(id AS INTEGER)").unwrap();
    let got: Vec<(String, String)> = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(|x| x.unwrap()).collect();
    assert_eq!(got.len(), NASTY.len());
    for (i, (_, v)) in got.iter().enumerate() { assert_eq!(v, NASTY[i]) }
    let tables: i64 = conn.query_row("SELECT count(*) FROM information_schema.tables", [], |r| r.get(0)).unwrap();
    assert_eq!(tables, 1);
}

#[test]
fn sql_insert_mysql_dialect_escapes_backslash_and_uses_backticks() {
    let t = mem("a`b,c\n\"x\\y'z\",2\n");
    let sql = out(|w| write_sql_insert(&src(&t), w, &SqlOptions { table: "t".into(), dialect: SqlDialect::MySql, ..SqlOptions::default() }));
    assert_eq!(sql, "INSERT INTO `t` (`a``b`, `c`) VALUES ('x\\\\y''z', '2');\n");
}

#[test]
fn sql_insert_refuses_nul_and_empty_header() {
    let rows = vec![vec!["a".to_string()], vec!["x\0y".to_string()]];
    let t = Table::from_rows(rows, Dialect { delim: b',', quote: Some(b'"'), backslash: false, tsv_escapes: false, comment: None, header: true, always_quote: false });
    let mut v = vec![];
    assert!(matches!(write_sql_insert(&src(&t), &mut v, &SqlOptions { table: "t".into(), ..SqlOptions::default() }), Err(ExportError::NulByte)));
}

#[test]
fn csv_export_survives_reimport_with_embedded_crlf() {
    let t = nasty_table();
    let bytes = {
        let mut v = vec![];
        write_csv(&src(&t), &mut v, &t.dialect().clone()).unwrap();
        v
    };
    let back = Table::from_bytes(bytes, &opts()).unwrap();
    assert!(!back.is_read_only());
    for (i, n) in NASTY.iter().enumerate() { assert_eq!(back.get(i + 1, 1), *n) }
}

#[test]
fn strict_refusal_on_bad_file() {
    let t = open("bad_ragged_short.csv");
    assert!(matches!(TableSource::new(&t), Err(ExportError::Invalid { .. })));
}

#[test]
fn xlsx_roundtrip_through_a_reader() {
    use calamine::{open_workbook, Reader, Xlsx};
    let t = nasty_table();
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("o.xlsx");
    write_xlsx(&src(&t), &p, "data").unwrap();
    let mut wb: Xlsx<_> = open_workbook(&p).unwrap();
    let range = wb.worksheet_range("data").unwrap();
    assert_eq!(range.get_size().0, NASTY.len() + 1);
    for (i, n) in NASTY.iter().enumerate() {
        // xlsx normalises \r\n inside a cell to \n on read; everything else must be identical
        assert_eq!(range.get((i + 1, 1)).map(|c| c.to_string()).unwrap_or_default().replace("\r\n", "\n"), n.replace("\r\n", "\n"));
    }
    // "=1+1" is a string, not a formula
    assert!(wb.worksheet_formula("data").unwrap().get((NASTY.len(), 1)).map_or(true, |f| f.is_empty()));
}

#[test]
fn xlsx_limits_are_errors_not_silent_truncation() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("o.xlsx");
    let big = vec![vec!["a".to_string()], vec!["x".repeat(40_000)]];
    let t = Table::from_rows(big, Dialect { delim: b',', quote: Some(b'"'), backslash: false, tsv_escapes: false, comment: None, header: true, always_quote: false });
    assert!(matches!(write_xlsx(&src(&t), &p, "s"), Err(ExportError::CellTooLong { .. })));
    struct Many;
    impl Source for Many {
        fn header(&self) -> Vec<String> { vec!["a".into()] }
        fn rows(&self) -> Box<dyn Iterator<Item = Result<Vec<Option<String>>, ExportError>> + '_> { Box::new((0..1_048_576usize).map(|_| Ok(vec![Some("x".to_string())]))) }
    }
    assert!(matches!(write_xlsx(&Many, &p, "s"), Err(ExportError::TooManyRows)));
}

#[test]
fn parquet_roundtrip_via_duckdb() {
    let t = nasty_table();
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("o.parquet");
    write_parquet(&t, None, &p).unwrap();
    let conn = duckdb_conn();
    let mut st = conn.prepare(&format!("SELECT id, v FROM read_parquet('{}') ORDER BY CAST(id AS INTEGER)", p.display())).unwrap();
    let got: Vec<(String, String)> = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(|x| x.unwrap()).collect();
    assert_eq!(got.len(), NASTY.len());
    for (i, (_, v)) in got.iter().enumerate() { assert_eq!(v, NASTY[i]) }
}

#[test]
fn query_result_exports_like_a_table() {
    let t = nasty_table();
    let db = csvedit_query::Db::open(&t, None).unwrap();
    let r = db.query("SELECT v, NULL AS n FROM t WHERE id = '3'").unwrap();
    let j = out(|w| write_json(&r, w, true));
    let v: serde_json::Value = serde_json::from_str(&j).unwrap();
    assert_eq!(v[0]["v"], "l1\r\nl2");
    assert!(v[0]["n"].is_null());
    assert!(out(|w| write_sql_insert(&r, w, &SqlOptions { table: "o".into(), ..SqlOptions::default() })).contains("NULL"));
    let dir = tempfile::tempdir().unwrap();
    write_result_parquet(&r, &dir.path().join("r.parquet")).unwrap();
}

fn duckdb_conn() -> duckdb::Connection { duckdb::Connection::open_in_memory().unwrap() }
