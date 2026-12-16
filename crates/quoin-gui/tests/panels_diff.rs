//! Diff / join of two files (design/sql-join.md section 5): added / removed / changed rows by key, strict inputs, caps. Core path (no DuckDB).
use quoin_core::{OpenOptions, Table};
use quoin_gui::panels::diff::*;
use std::sync::atomic::AtomicBool;

fn tbl(s: &str) -> Table { Table::from_bytes(s.as_bytes().to_vec(), &OpenOptions { delimiter: Some(b','), ..Default::default() }).unwrap() }
fn no() -> AtomicBool { AtomicBool::new(false) }
fn keys(k: &[&str]) -> Vec<String> { k.iter().map(|s| s.to_string()).collect() }
fn a() -> Table { tbl("id,name,city\n1,Ann,Paris\n2,Bob,Lyon\n3,Cid,Nice\n") }
fn b() -> Table { tbl("id,name,city\n2,Bob,Lille\n3,Cid,Nice\n4,Dan,Brest\n") }

#[test]
fn added_removed_changed_with_the_columns_that_differ() {
    let r = diff_tables(&a(), &b(), &keys(&["id"]), &DiffOpts::default(), &no(), &mut |_, _| {}).unwrap();
    assert_eq!((r.added, r.removed, r.changed, r.same), (1, 1, 1, 1));
    let e: Vec<_> = r.entries.iter().map(|e| (e.status, e.key.clone(), e.changed_cols.clone())).collect();
    assert_eq!(e, vec![(Status::Removed, keys(&["1"]), vec![]), (Status::Changed, keys(&["2"]), keys(&["city"])), (Status::Added, keys(&["4"]), vec![])]);
    assert_eq!((r.entries[1].a_row, r.entries[1].b_row), (Some(2), Some(1)));
    assert!(!r.truncated);
}

#[test]
fn columns_may_come_in_another_order() {
    let b2 = tbl("city,id,name\nLille,2,Bob\n");
    let r = diff_tables(&a(), &b2, &keys(&["id"]), &DiffOpts::default(), &no(), &mut |_, _| {}).unwrap();
    assert_eq!(r.changed, 1);
    assert_eq!(r.entries.iter().find(|e| e.status == Status::Changed).unwrap().changed_cols, keys(&["city"]));
}

#[test]
fn composite_key_and_identical_files() {
    let x = tbl("a,b,v\n1,x,1\n1,y,2\n");
    let r = diff_tables(&x, &x, &keys(&["a", "b"]), &DiffOpts::default(), &no(), &mut |_, _| {}).unwrap();
    assert_eq!((r.added, r.removed, r.changed, r.same, r.entries.len()), (0, 0, 0, 2, 0));
}

#[test]
fn errors_are_named_not_guessed() {
    let o = DiffOpts::default();
    assert_eq!(diff_tables(&a(), &b(), &[], &o, &no(), &mut |_, _| {}).unwrap_err(), DiffError::NoKey);
    assert_eq!(diff_tables(&a(), &b(), &keys(&["zz"]), &o, &no(), &mut |_, _| {}).unwrap_err(), DiffError::UnknownKey("zz".into()));
    let other = tbl("id,name\n1,Ann\n");
    assert_eq!(diff_tables(&a(), &other, &keys(&["id"]), &o, &no(), &mut |_, _| {}).unwrap_err(), DiffError::ColumnsDiffer);
    let dup = tbl("id,name,city\n1,a,b\n1,c,d\n");
    assert_eq!(diff_tables(&dup, &b(), &keys(&["id"]), &o, &no(), &mut |_, _| {}).unwrap_err(), DiffError::DuplicateKey { side: Side::A, key: "1".into() });
    assert_eq!(diff_tables(&a(), &dup, &keys(&["id"]), &o, &no(), &mut |_, _| {}).unwrap_err(), DiffError::DuplicateKey { side: Side::B, key: "1".into() });
}

#[test]
fn a_file_with_parse_errors_is_refused() {
    let bad = tbl("id,name,city\n1,a\n");
    assert!(bad.is_read_only());
    assert_eq!(diff_tables(&bad, &b(), &keys(&["id"]), &DiffOpts::default(), &no(), &mut |_, _| {}).unwrap_err(), DiffError::ReadOnly(Side::A));
}

#[test]
fn big_inputs_are_refused_with_the_engine_hint_and_the_entry_list_is_capped_not_the_counts() {
    let o = DiffOpts { max_rows: 3, entry_cap: 2 };
    let e = diff_tables(&tbl("id\n1\n2\n3\n4\n"), &tbl("id\n1\n"), &keys(&["id"]), &o, &no(), &mut |_, _| {}).unwrap_err();
    assert_eq!(e, DiffError::TooLarge { rows: 4, limit: 3 });
    assert!(e.to_string().contains("DuckDB"));
    let o = DiffOpts { max_rows: 100, entry_cap: 2 };
    let r = diff_tables(&tbl("id\n1\n2\n3\n4\n"), &tbl("id\n9\n"), &keys(&["id"]), &o, &no(), &mut |_, _| {}).unwrap();
    assert_eq!((r.removed, r.added, r.entries.len(), r.truncated), (4, 1, 2, true));
}

#[test]
fn cancel_stops_the_diff() {
    let c = AtomicBool::new(true);
    assert_eq!(diff_tables(&a(), &b(), &keys(&["id"]), &DiffOpts::default(), &c, &mut |_, _| {}).unwrap_err(), DiffError::Cancelled);
}

#[test]
fn view_paging_filter_and_next_prev_navigation() {
    let r = diff_tables(&a(), &b(), &keys(&["id"]), &DiffOpts::default(), &no(), &mut |_, _| {}).unwrap();
    let mut v = DiffView::new(r);
    assert_eq!(v.len(), 3);
    v.set_filter(Some(Status::Added));
    assert_eq!(v.len(), 1);
    assert_eq!(v.page(0, 10)[0].key, keys(&["4"]));
    v.set_filter(None);
    assert_eq!(v.next_after(None), Some(0));
    assert_eq!(v.next_after(Some(0)), Some(1));
    assert_eq!(v.next_after(Some(2)), Some(0), "wraps");
    assert_eq!(v.prev_before(Some(0)), Some(2));
    assert_eq!(v.page(1, 1).len(), 1);
}

#[test]
fn join_spec_validation_and_sql_text() {
    let ca = keys(&["id", "name"]);
    let cb = keys(&["id", "city"]);
    let j = JoinSpec { a: "a".into(), b: "b".into(), keys: keys(&["id"]), kind: JoinMode::Left, keep_a: None, keep_b: None };
    assert!(j.validate(&ca, &cb).is_ok());
    assert!(JoinSpec { keys: vec![], ..j.clone() }.validate(&ca, &cb).is_err());
    assert!(JoinSpec { keys: keys(&["name"]), ..j.clone() }.validate(&ca, &cb).unwrap_err().contains("name"));
    assert!(j.sql(&ca, &cb).contains("LEFT JOIN \"b\" y ON x.\"id\" = y.\"id\""));
    assert!(j.sql(&ca, &cb).contains("y.\"city\" AS \"b.city\""));
}

#[test]
fn the_differences_export_as_a_strict_csv_for_a_new_tab() {
    let r = diff_tables(&a(), &b(), &keys(&["id"]), &DiffOpts::default(), &no(), &mut |_, _| {}).unwrap();
    let csv = r.to_csv();
    assert_eq!(csv, "status,id,changed,row_a,row_b\nremoved,1,,1,\nchanged,2,city,2,1\nadded,4,,,3\n");
    let t = tbl(&csv);
    assert!(!t.is_read_only());
    let tricky = diff_tables(&tbl("k,v\n\"a,b\",1\n"), &tbl("k,v\n\"a,b\",2\n"), &keys(&["k"]), &DiffOpts::default(), &no(), &mut |_, _| {}).unwrap();
    let t = tbl(&tricky.to_csv());
    assert!(!t.is_read_only());
    assert_eq!(t.get(1, 1), "a,b");
}

/// The UI is French: every refusal text is French (the "DuckDB" name stays), none is the old English sentence.
#[test]
fn diff_errors_are_french() {
    quoin_core::lang::set_thread_lang(Some(quoin_core::lang::Lang::Fr));
    for (e, word) in [(DiffError::NoKey, "clé"), (DiffError::UnknownKey("zz".into()), "clé"), (DiffError::ColumnsDiffer, "colonnes"),
        (DiffError::DuplicateKey { side: Side::A, key: "1".into() }, "plusieurs fois"), (DiffError::ReadOnly(Side::B), "erreurs"),
        (DiffError::TooLarge { rows: 2_920_000, limit: 2_000_000 }, "lignes"), (DiffError::Cancelled, "annulé")] {
        let t = e.to_string();
        assert!(t.contains(word), "{e:?} -> {t}");
        assert!(!t.contains(" is ") && !t.contains("rows") && !t.contains("pick "), "{t}");
    }
    assert!(DiffError::TooLarge { rows: 2_920_000, limit: 2_000_000 }.to_string().contains("DuckDB"));
}

/// Switching to another tab (e.g. the SQL result tab) changes the column list: the keys already picked stay picked when the column is still there.
#[test]
fn picked_keys_survive_a_change_of_column_list() {
    let old = keys(&["id", "name", "amount"]);
    assert_eq!(carry_keys(&old, &[true, false, true], &keys(&["id", "amount"])), vec![true, true]);
    assert_eq!(carry_keys(&old, &[true, false, true], &keys(&["id", "zz"])), vec![true, false]);
    assert_eq!(carry_keys(&[], &[], &keys(&["id"])), vec![false]);
}

#[test]
fn above_256_mib_the_join_asks_for_columns_and_the_sql_keeps_only_the_chosen_ones() {
    assert!(!join_needs_column_picker(Some(256 * 1024 * 1024 - 1), None));
    assert!(join_needs_column_picker(Some(256 * 1024 * 1024), None));
    assert!(join_needs_column_picker(None, Some(10 << 30)), "either side");
    assert!(!join_needs_column_picker(None, None), "no file behind the table: it is in memory");
    let ca = keys(&["id", "name", "note"]);
    let cb = keys(&["id", "city", "note"]);
    let j = JoinSpec { a: "a".into(), b: "b".into(), keys: keys(&["id"]), kind: JoinMode::Inner, keep_a: Some(keys(&["name"])), keep_b: Some(vec![]) };
    assert!(j.validate(&ca, &cb).is_ok());
    let sql = j.sql(&ca, &cb);
    assert!(sql.contains("x.\"name\" AS \"name\"") && !sql.contains("note") && !sql.contains("city"), "{sql}");
    // a kept column that is not there is named
    let bad = JoinSpec { keep_a: Some(keys(&["nope"])), ..j.clone() };
    assert!(bad.validate(&ca, &cb).unwrap_err().contains("nope"));
    // None keeps everything
    let all = JoinSpec { keep_a: None, keep_b: None, ..j };
    assert!(all.sql(&ca, &cb).contains("y.\"city\" AS \"b.city\""));
}

#[test]
fn a_join_that_runs_out_of_memory_says_so_in_french_and_names_the_way_out() {
    quoin_core::lang::set_thread_lang(Some(quoin_core::lang::Lang::Fr));
    let m = join_error("Out of Memory Error: failed to pin block of size 256.0 KiB (572.0 MiB/572.2 MiB used)");
    assert!(m.contains("Mémoire insuffisante") && m.contains("colonnes"), "{m}");
    assert!(!m.contains("Out of Memory") && !m.contains("pin block"), "{m}");
    let d = join_error("No space left on device (max_temp_directory_size exceeded)");
    assert!(d.contains("disque"), "{d}");
    assert_eq!(join_error("pick at least one key column"), "pick at least one key column", "other errors pass through");
}
