//! Export dialog logic (design/files.md section 7, tests 28-34): scopes, per-format options, `.part` then rename, cancel removes the `.part`.
use quoin_core::{ColType, OpenOptions, Table};
use quoin_gui::panels::export::*;
use std::sync::atomic::AtomicBool;

fn tbl(s: &str) -> Table { Table::from_bytes(s.as_bytes().to_vec(), &OpenOptions { delimiter: Some(b','), ..Default::default() }).unwrap() }
fn no() -> AtomicBool { AtomicBool::new(false) }
fn data() -> Table { tbl("id,name,note\n1,Ana,\"a,b\"\n2,Bob,it's\n3,Cid,x\n") }
fn spec(f: Format, path: &std::path::Path) -> ExportSpec { ExportSpec::new(f, path.to_path_buf()) }

#[test]
fn export_default_scope_is_view_when_a_filter_is_active_else_all() {
    assert_eq!(default_scope(true, true), Scope::View);
    assert_eq!(default_scope(false, true), Scope::All);
    assert_eq!(default_scope(false, false), Scope::All);
    assert!(!scope_available(Scope::Selection, false, false), "selection is greyed when empty");
    assert!(scope_available(Scope::Selection, false, true));
    assert!(!scope_available(Scope::View, false, true), "no view without a filter");
}

#[test]
fn every_format_has_a_name_and_an_extension() {
    let ext: Vec<_> = Format::ALL.iter().map(|f| f.ext()).collect();
    assert_eq!(ext, vec!["csv", "tsv", "json", "jsonl", "md", "sql", "xlsx", "parquet"]);
}

#[test]
fn csv_all_is_byte_identical_and_goes_through_part_then_rename() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("o.csv");
    let t = data();
    let r = run_export(&t, &spec(Format::Csv, &out), &no(), &mut |_, _| {}).unwrap();
    assert_eq!(std::fs::read(&out).unwrap(), t.to_bytes());
    assert_eq!(r.rows, 3);
    assert!(!part_path(&out).exists());
}

#[test]
fn tsv_converts_the_dialect() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("o.tsv");
    run_export(&data(), &spec(Format::Tsv, &out), &no(), &mut |_, _| {}).unwrap();
    assert_eq!(std::fs::read_to_string(&out).unwrap(), "id\tname\tnote\n1\tAna\ta,b\n2\tBob\tit's\n3\tCid\tx\n");
}

#[test]
fn json_jsonl_markdown_sql_shapes() {
    let dir = tempfile::tempdir().unwrap();
    let t = tbl("id,name\n1,Ana\n2,\"B|o\"\n");
    let p = dir.path().join("o.json");
    run_export(&t, &spec(Format::Json, &p), &no(), &mut |_, _| {}).unwrap();
    let text = std::fs::read_to_string(&p).unwrap();
    assert!(text.contains("\"name\"") && text.contains("\"Ana\"") && text.trim_start().starts_with('['), "{text}");
    let mut s = spec(Format::Json, &p);
    s.json_objects = false;
    run_export(&t, &s, &no(), &mut |_, _| {}).unwrap();
    let text = std::fs::read_to_string(&p).unwrap();
    assert!(!text.contains("\"name\":"), "arrays have no keys: {text}");
    let p = dir.path().join("o.jsonl");
    run_export(&t, &spec(Format::Jsonl, &p), &no(), &mut |_, _| {}).unwrap();
    assert_eq!(std::fs::read_to_string(&p).unwrap().lines().count(), 2);
    let p = dir.path().join("o.md");
    run_export(&t, &spec(Format::Markdown, &p), &no(), &mut |_, _| {}).unwrap();
    assert!(std::fs::read_to_string(&p).unwrap().contains("B\\|o"));
    let p = dir.path().join("o.sql");
    let mut s = spec(Format::SqlInsert, &p);
    s.sql_table = "my table!".into();
    s.sql_create = true;
    run_export(&t, &s, &no(), &mut |_, _| {}).unwrap();
    let text = std::fs::read_to_string(&p).unwrap();
    assert!(text.contains("CREATE TABLE \"my_table\"") && text.contains("INSERT INTO \"my_table\""), "{text}");
}

#[test]
fn view_and_selection_scopes_write_only_those_rows_and_columns() {
    let dir = tempfile::tempdir().unwrap();
    let t = data();
    let p = dir.path().join("v.csv");
    let mut s = spec(Format::Csv, &p);
    s.scope = Scope::View;
    s.view_rows = Some(vec![3, 1]);
    run_export(&t, &s, &no(), &mut |_, _| {}).unwrap();
    assert_eq!(std::fs::read_to_string(&p).unwrap(), "id,name,note\n3,Cid,x\n1,Ana,\"a,b\"\n");
    let p = dir.path().join("s.json");
    let mut s = spec(Format::Json, &p);
    s.scope = Scope::Selection;
    s.sel_rows = (2, 3);
    s.sel_cols = vec![1];
    run_export(&t, &s, &no(), &mut |_, _| {}).unwrap();
    let text = std::fs::read_to_string(&p).unwrap();
    assert!(text.contains("Bob") && text.contains("Cid") && !text.contains("Ana") && !text.contains("\"id\"") && !text.contains("note"), "{text}");
}

#[test]
fn cancel_removes_the_part_and_creates_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("c.json");
    let c = AtomicBool::new(true);
    let e = run_export(&data(), &spec(Format::Json, &out), &c, &mut |_, _| {}).unwrap_err();
    assert_eq!(e, "cancelled");
    assert!(!out.exists() && !part_path(&out).exists());
}

#[test]
fn an_existing_file_is_kept_when_the_export_fails() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("keep.xlsx");
    std::fs::write(&out, b"precious").unwrap();
    let mut s = spec(Format::Xlsx, &out);
    s.sheet = "bad:name".into();
    assert!(run_export(&data(), &s, &no(), &mut |_, _| {}).is_err());
    assert_eq!(std::fs::read(&out).unwrap(), b"precious");
}

#[test]
fn a_table_with_parse_errors_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let t = tbl("a,b\n1\n");
    let e = run_export(&t, &spec(Format::Json, &dir.path().join("x.json")), &no(), &mut |_, _| {}).unwrap_err();
    assert!(e.contains("parse error") || e.contains("read-only"), "{e}");
}

#[test]
fn xlsx_sheet_name_validation() {
    assert_eq!(validate_sheet("Data").unwrap(), "Data");
    assert!(validate_sheet("").is_err());
    assert!(validate_sheet(&"x".repeat(32)).is_err());
    for bad in ["a[b", "a]b", "a:b", "a*b", "a?b", "a/b", "a\\b"] { assert!(validate_sheet(bad).is_err(), "{bad}") }
    assert_eq!(default_sheet(std::path::Path::new("/x/orders_2026.csv")), "orders_2026");
    assert_eq!(default_sheet(std::path::Path::new(&format!("/x/{}.csv", "n".repeat(40)))).chars().count(), 31);
}

#[test]
fn xlsx_over_the_row_limit_offers_a_limit_never_truncates() {
    quoin_core::lang::set_thread_lang(Some(quoin_core::lang::Lang::Fr));
    assert!(xlsx_rows_ok(1_048_575));
    let m = xlsx_rows_message(2_000_000).unwrap();
    assert!(m.contains("1\u{202f}048\u{202f}575") && m.contains("2\u{202f}000\u{202f}000"), "{m}");
    assert_eq!(xlsx_rows_message(10), None);
}

#[test]
fn xlsx_round_trip_writes_a_file() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("o.xlsx");
    run_export(&data(), &spec(Format::Xlsx, &p), &no(), &mut |_, _| {}).unwrap();
    assert!(std::fs::metadata(&p).unwrap().len() > 100);
}

#[test]
fn sql_table_name_is_sanitised_and_dialect_quotes() {
    assert_eq!(sanitize_table("my table!"), "my_table");
    assert_eq!(sanitize_table("2024 sales"), "t_2024_sales");
    assert_eq!(sanitize_table("!!!"), "data");
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("m.sql");
    let mut s = spec(Format::SqlInsert, &p);
    s.sql_mysql = true;
    run_export(&data(), &s, &no(), &mut |_, _| {}).unwrap();
    assert!(std::fs::read_to_string(&p).unwrap().contains("INSERT INTO `data`"));
}

#[test]
fn json_with_duplicate_headers_is_refused_and_the_rename_is_shown() {
    let t = Table::from_bytes(b"a,a,b\n1,2,3\n".to_vec(), &OpenOptions { delimiter: Some(b','), allow: quoin_core::Allow { header_names: true, ..Default::default() }, ..Default::default() }).unwrap();
    assert!(!t.is_read_only(), "tolerant header names");
    assert_eq!(duplicate_headers(&t.header_names()), vec!["a".to_string()]);
    assert_eq!(rename_suggestion(&t.header_names()), vec!["a", "a_2", "b"]);
    let dir = tempfile::tempdir().unwrap();
    let e = run_export(&t, &spec(Format::Json, &dir.path().join("d.json")), &no(), &mut |_, _| {}).unwrap_err();
    assert!(e.contains("duplicate"), "{e}");
}

#[test]
fn preview_shows_at_most_5_rows_and_never_writes() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = String::from("id\n");
    for i in 0..100 { s.push_str(&format!("{i}\n")) }
    let t = tbl(&s);
    let sp = spec(Format::Jsonl, &dir.path().join("p.jsonl"));
    let text = preview(&t, &sp, 5).unwrap();
    assert_eq!(text.lines().count(), 5);
    assert!(std::fs::read_dir(dir.path()).unwrap().next().is_none());
}

#[test]
fn estimate_scales_with_the_scope() {
    let t = data();
    let all = estimate_bytes(&t, &ExportSpec::new(Format::Csv, "/x/a.csv".into()), 1000);
    assert_eq!(all, 1000);
    let mut s = ExportSpec::new(Format::Csv, "/x/a.csv".into());
    s.scope = Scope::View;
    s.view_rows = Some(vec![1]);
    assert_eq!(estimate_bytes(&t, &s, 900), 300);
}

#[test]
fn parquet_without_the_sql_build_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let r = run_export(&data(), &spec(Format::Parquet, &dir.path().join("o.parquet")), &no(), &mut |_, _| {});
    if cfg!(feature = "sql") { assert!(r.is_ok(), "{r:?}") } else { assert!(r.unwrap_err().contains("sql")) }
}

// ---- options: CSV line ending and BOM, JSON typed values ----
fn bytes_of(t: &Table, s: &ExportSpec) -> Vec<u8> { run_export(t, s, &no(), &mut |_, _| {}).unwrap(); std::fs::read(&s.path).unwrap() }

#[test]
fn csv_eol_option_changes_record_ends_but_never_a_newline_inside_a_quoted_cell() {
    let dir = tempfile::tempdir().unwrap();
    let t = tbl("id,note\n1,\"two\nlines\"\n2,x\n");
    for (raw, eol, want) in [
        (true, EolOpt::CrLf, "id,note\r\n1,\"two\nlines\"\r\n2,x\r\n"),
        (false, EolOpt::CrLf, "id,note\r\n1,\"two\nlines\"\r\n2,x\r\n"),
        (true, EolOpt::Lf, "id,note\n1,\"two\nlines\"\n2,x\n"),
    ] {
        let mut s = spec(Format::Csv, &dir.path().join(format!("o{raw}{eol:?}.csv")));
        s.raw = raw; s.eol = eol;
        assert_eq!(String::from_utf8(bytes_of(&t, &s)).unwrap(), want, "raw {raw} {eol:?}");
    }
    let mut s = spec(Format::Csv, &dir.path().join("keep.csv"));
    assert_eq!(s.eol, EolOpt::Keep);
    assert_eq!(bytes_of(&t, &s), t.to_bytes(), "Keep is byte-identical");
    s.eol = EolOpt::CrLf; s.format = Format::Tsv; s.path = dir.path().join("o.tsv");
    assert!(String::from_utf8(bytes_of(&t, &s)).unwrap().starts_with("id\tnote\r\n"));
}

#[test]
fn eol_and_bom_do_not_apply_to_json() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = spec(Format::Json, &dir.path().join("o.json"));
    s.eol = EolOpt::CrLf; s.bom = BomOpt::Add;
    let b = bytes_of(&data(), &s);
    assert!(b.starts_with(b"["), "no BOM, no CRLF in JSON");
    assert!(!b.windows(2).any(|w| w == b"\r\n"));
}

#[test]
fn bom_option_adds_removes_or_keeps_never_doubles() {
    let dir = tempfile::tempdir().unwrap();
    let plain = tbl("a,b\n1,2\n");
    let with = Table::from_bytes(b"\xEF\xBB\xBFa,b\n1,2\n".to_vec(), &OpenOptions { delimiter: Some(b','), ..Default::default() }).unwrap();
    let bom = [0xEF, 0xBB, 0xBF];
    for (t, opt, has) in [(&plain, BomOpt::Keep, false), (&plain, BomOpt::Add, true), (&plain, BomOpt::Remove, false), (&with, BomOpt::Keep, true), (&with, BomOpt::Add, true), (&with, BomOpt::Remove, false)] {
        for raw in [true, false] {
            let mut s = spec(Format::Csv, &dir.path().join(format!("b{has}{opt:?}{raw}.csv")));
            s.raw = raw; s.bom = opt;
            let b = bytes_of(t, &s);
            assert_eq!(b.starts_with(&bom), has, "{opt:?} raw {raw}");
            assert!(!b.starts_with(&[0xEF, 0xBB, 0xBF, 0xEF, 0xBB, 0xBF]), "never doubled");
            assert_eq!(&b[if has { 3 } else { 0 }..], b"a,b\n1,2\n");
        }
    }
}

#[test]
fn json_typed_values_follow_the_column_types_and_keep_doubtful_cells_as_strings() {
    let dir = tempfile::tempdir().unwrap();
    let t = tbl("id,price,ok,code,name\n1,2.50,true,007,\"a\"\"b\"\n2,,false,12,x\n3,1e3,maybe,5,y\n");
    let mut s = spec(Format::Jsonl, &dir.path().join("o.jsonl"));
    s.json_types = Some(vec![ColType::Int, ColType::Float, ColType::Bool, ColType::Int, ColType::Text]);
    let out = String::from_utf8(bytes_of(&t, &s)).unwrap();
    let l: Vec<&str> = out.lines().collect();
    assert_eq!(l[0], r#"{"id":1,"price":2.50,"ok":true,"code":"007","name":"a\"b"}"#, "leading zeros stay text; 2.50 written as in the file");
    assert_eq!(l[1], r#"{"id":2,"price":null,"ok":false,"code":12,"name":"x"}"#, "an empty typed cell is null");
    assert_eq!(l[2], r#"{"id":3,"price":1e3,"ok":"maybe","code":5,"name":"y"}"#, "not a bool stays a string");
    // default: everything is a string
    s.json_types = None; s.path = dir.path().join("p.jsonl");
    assert!(String::from_utf8(bytes_of(&t, &s)).unwrap().starts_with(r#"{"id":"1","price":"2.50""#));
    // arrays and a JSON array file too
    s.json_types = Some(vec![ColType::Int, ColType::Text, ColType::Text, ColType::Text, ColType::Text]); s.json_objects = false; s.format = Format::Json; s.path = dir.path().join("q.json");
    assert!(String::from_utf8(bytes_of(&t, &s)).unwrap().starts_with("[[1,\"2.50\",\"true\",\"007\""));
}

#[test]
fn json_number_grammar_is_strict() {
    assert!(json_number("0") && json_number("-12") && json_number("3.5") && json_number("-0.5e-3") && json_number("1E+3"));
    for bad in ["", "007", "+1", ".5", "5.", "1,5", "NaN", "inf", "0x10", "1e", "-", " 1"] { assert!(!json_number(bad), "{bad}") }
}

// ---- data safety: the export never lands on the file it reads, nor on its sidecar ----
#[test]
fn the_default_target_is_never_the_source() {
    let p = default_export_path(Some(std::path::Path::new("/data/orders.csv")), Format::Csv);
    assert_eq!(p, std::path::PathBuf::from("/data/orders-export.csv"));
    assert_eq!(default_export_path(Some(std::path::Path::new("/data/orders.csv")), Format::Parquet), std::path::PathBuf::from("/data/orders-export.parquet"));
    assert_eq!(default_export_path(None, Format::Json), std::path::PathBuf::from("export.json"));
    for f in Format::ALL { assert_ne!(default_export_path(Some(std::path::Path::new("/d/a.tsv")), f), std::path::PathBuf::from("/d/a.tsv")) }
}

#[test]
fn exporting_onto_the_source_or_its_sidecar_is_refused_and_nothing_is_touched() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("orders.csv");
    std::fs::write(&src, "id,name\n1,a\n").unwrap();
    let side = quoin_core::Sidecar::path_for(&src);
    std::fs::write(&side, "{}").unwrap();
    let t = Table::open(&src, &OpenOptions { delimiter: Some(b','), ..Default::default() }).unwrap();
    let before = std::fs::read(&src).unwrap();
    // the same file by another spelling: ./ and a symlink
    let link = dir.path().join("link.csv");
    std::os::unix::fs::symlink(&src, &link).unwrap();
    let dotted = dir.path().join(".").join("orders.csv");
    for target in [src.clone(), dotted, link, side.clone()] {
        let mut s = spec(Format::Csv, &target);
        s.from = Some(src.clone());
        let e = run_export(&t, &s, &no(), &mut |_, _| {}).unwrap_err();
        assert!(e.contains("fichier source") || e.contains("source"), "{e}");
        assert_eq!(std::fs::read(&src).unwrap(), before, "source untouched via {}", target.display());
        assert_eq!(std::fs::read(&side).unwrap(), b"{}", "sidecar untouched");
        assert!(!part_path(&target).exists(), "no .part left");
    }
    // a different name still works
    let mut s = spec(Format::Csv, &dir.path().join("orders-export.csv"));
    s.from = Some(src.clone());
    assert!(run_export(&t, &s, &no(), &mut |_, _| {}).is_ok());
}
