use quoin_core::{Dialect, OpenOptions, SortKind, Table};
use quoin_gui::model::*;

fn rows(v: &[&[&str]]) -> Vec<Vec<String>> { v.iter().map(|r| r.iter().map(|s| s.to_string()).collect()).collect() }
fn doc() -> Doc {
    let d = Dialect { delim: b',', quote: Some(b'"'), backslash: false, tsv_escapes: false, comment: None, header: true, always_quote: false };
    Doc::new(Table::from_rows(rows(&[&["id", "name", "n"], &["1", "bob", "10"], &["2", "alice", "9"], &["3", "carol", "100"]]), d), None)
}
fn val(d: &Doc, i: usize, j: usize) -> String { d.value(i, j) }

#[test]
fn cursor_moves_and_clamps() {
    let mut d = doc();
    assert_eq!((d.nrows(), d.ncols()), (3, 3));
    d.move_cursor(1, 0, false); assert_eq!(d.cursor(), (1, 0));
    d.move_cursor(10, 10, false); assert_eq!(d.cursor(), (2, 2));
    d.move_cursor(-10, -10, false); assert_eq!(d.cursor(), (0, 0));
}
#[test]
fn rectangular_selection() {
    let mut d = doc();
    d.move_cursor(1, 1, false);
    d.move_cursor(1, 1, true);
    assert_eq!(d.selection(), ((1, 1), (2, 2)));
    d.move_cursor(0, 1, false);
    assert_eq!(d.selection(), ((2, 2), (2, 2)));
}
#[test]
fn edit_commit_cancel_and_undo() {
    let mut d = doc();
    d.begin_edit(None).unwrap();
    assert_eq!(d.edit_text(), Some("1"));
    d.set_edit_text("one\nline2".into());
    d.commit_edit().unwrap();
    assert_eq!(val(&d, 0, 0), "one\nline2");
    assert!(d.is_dirty());
    d.begin_edit(None).unwrap(); d.set_edit_text("zzz".into()); d.cancel_edit();
    assert_eq!(val(&d, 0, 0), "one\nline2");
    d.undo(); assert_eq!(val(&d, 0, 0), "1"); assert!(!d.is_dirty());
    d.redo(); assert_eq!(val(&d, 0, 0), "one\nline2");
}
#[test]
fn type_to_replace_starts_edit_with_char() {
    let mut d = doc();
    d.begin_edit(Some("x".into())).unwrap();
    assert_eq!(d.edit_text(), Some("x"));
}
#[test]
fn delete_selection_clears_one_undo_step() {
    let mut d = doc();
    d.move_cursor(0, 0, false); d.move_cursor(1, 1, true);
    d.clear_selection().unwrap();
    assert_eq!(val(&d, 0, 0), ""); assert_eq!(val(&d, 1, 1), "");
    assert_eq!(val(&d, 2, 2), "100");
    d.undo(); assert_eq!(val(&d, 0, 0), "1"); assert_eq!(val(&d, 1, 1), "alice");
}
#[test]
fn copy_paste_roundtrip_with_quoting() {
    let mut d = doc();
    d.move_cursor(0, 1, false); d.move_cursor(1, 1, true);
    let s = d.copy_selection();
    assert_eq!(s, "bob\t10\nalice\t9");
    d.goto(2, 0, false);
    d.paste("x\ty\nignored\tz").unwrap();
    assert_eq!(val(&d, 2, 0), "x"); assert_eq!(val(&d, 2, 1), "y");
    d.undo(); assert_eq!(val(&d, 2, 0), "3");
    d.set_cell(0, 0, "a\tb\n\"q\"");
    d.move_cursor(-9, -9, false);
    let s = d.copy_selection();
    assert_eq!(s, "\"a\tb\n\"\"q\"\"\"");
    let parsed = parse_tsv(&s);
    assert_eq!(parsed, vec![vec!["a\tb\n\"q\"".to_string()]]);
}
#[test]
fn paste_single_value_fills_selection_and_truncates_overflow() {
    let mut d = doc();
    d.move_cursor(0, 0, false); d.move_cursor(2, 0, true);
    d.paste("Z").unwrap();
    assert_eq!((val(&d, 0, 0), val(&d, 1, 0), val(&d, 2, 0)), ("Z".into(), "Z".into(), "Z".into()));
    d.move_cursor(2, 2, false);
    d.paste("a\tb\nc\td").unwrap();
    assert_eq!(val(&d, 2, 2), "a");
    assert!(d.status().contains("truncated"));
}
#[test]
fn row_and_col_ops() {
    let mut d = doc();
    d.move_cursor(1, 0, false);
    d.insert_row(true).unwrap();
    assert_eq!(d.nrows(), 4); assert_eq!(val(&d, 2, 1), "");
    d.undo(); assert_eq!(d.nrows(), 3);
    d.goto(1, 0, false);
    d.delete_rows().unwrap(); assert_eq!(d.nrows(), 2); assert_eq!(val(&d, 1, 1), "carol");
    d.undo();
    d.goto(1, 0, false);
    d.duplicate_row().unwrap(); assert_eq!(val(&d, 2, 1), "alice");
    d.undo();
    d.goto(1, 0, false);
    d.move_row(1).unwrap(); assert_eq!(val(&d, 2, 1), "alice"); assert_eq!(d.cursor().0, 2);
    d.undo();
    d.goto(0, 1, false);
    d.insert_col(true).unwrap(); assert_eq!(d.ncols(), 4); assert_eq!(d.header(2), "col3");
    d.undo(); assert_eq!(d.ncols(), 3);
    d.goto(0, 1, false);
    d.delete_col().unwrap(); assert_eq!(d.ncols(), 2); assert_eq!(d.header(1), "n");
    d.undo(); assert_eq!(d.ncols(), 3);
}
#[test]
fn view_columns_hide_reorder_freeze_resize() {
    let mut d = doc();
    d.hide_col(1);
    assert_eq!(d.ncols(), 2); assert_eq!(d.header(1), "n");
    d.show_all_cols(); assert_eq!(d.ncols(), 3);
    d.move_col_view(0, 2);
    assert_eq!(d.header(0), "name"); assert_eq!(d.header(2), "id");
    assert_eq!(val(&d, 0, 2), "1");
    d.set_frozen(1); assert_eq!(d.frozen(), 1);
    d.set_col_width(0, 7.0); assert_eq!(d.col_width(0), MIN_COL_W);
    d.set_col_width(0, 200.0); assert_eq!(d.col_width(0), 200.0);
    d.move_cursor(0, 0, false);
    assert_eq!(val(&d, 0, 0), "bob");
}
#[test]
fn sort_and_filter_and_search() {
    let mut d = doc();
    d.sort(2, SortKind::Numeric, false).unwrap();
    assert_eq!((val(&d, 0, 1), val(&d, 2, 1)), ("alice".into(), "carol".into()));
    d.undo(); assert_eq!(val(&d, 0, 1), "bob");
    let n = d.set_filter("^[ab]", None).unwrap();
    assert_eq!(n, 2); assert_eq!(d.nrows(), 2); assert_eq!(val(&d, 1, 1), "alice");
    assert!(d.set_filter("(", None).is_err());
    assert_eq!(d.nrows(), 2);
    d.clear_filter(); assert_eq!(d.nrows(), 3);
    d.move_cursor(0, 0, false);
    assert!(d.search("car", true).unwrap());
    assert_eq!(d.cursor(), (2, 1));
    assert!(d.search("bob", true).unwrap()); // wraps
    assert_eq!(d.cursor(), (0, 1));
    assert!(!d.search("nothing", true).unwrap());
}
#[test]
fn filter_on_one_column_and_edit_in_filtered_view() {
    let mut d = doc();
    let n = d.set_filter("^1..", Some(2)).unwrap();
    assert_eq!(n, 1); assert_eq!(val(&d, 0, 1), "carol");
    d.goto(0, 1, false);
    d.begin_edit(None).unwrap(); d.set_edit_text("CAROL".into()); d.commit_edit().unwrap();
    d.clear_filter(); assert_eq!(val(&d, 2, 1), "CAROL");
}
#[test]
fn dialect_header_and_encoding_switch() {
    let mut d = doc();
    d.set_delimiter(b';').unwrap();
    assert_eq!(d.table().dialect().delim, b';');
    assert!(String::from_utf8(d.table().to_bytes()).unwrap().starts_with("id;name;n"));
    d.undo();
    d.set_header(false).unwrap(); assert_eq!(d.nrows(), 4); assert_eq!(d.header(0), "col1");
    d.undo(); assert_eq!(d.nrows(), 3);
}
#[test]
fn save_save_as_and_dirty() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("a.csv");
    std::fs::write(&p, "a,b\n1,2\n3,4\n").unwrap();
    let mut d = Doc::open(&p, &OpenOptions::default()).unwrap();
    assert_eq!(d.nrows(), 2); assert!(!d.is_dirty());
    assert_eq!(d.mode_label(), "STRICT");
    d.set_cell(0, 0, "9");
    assert!(d.is_dirty());
    d.save().unwrap();
    assert!(!d.is_dirty());
    assert_eq!(std::fs::read_to_string(&p).unwrap(), "a,b\n9,2\n3,4\n");
    let q = dir.path().join("b.csv");
    d.save_as(&q).unwrap();
    assert_eq!(d.path(), Some(q.as_path()));
    assert!(q.exists());
    let mut n = doc();
    assert!(matches!(n.save(), Err(GuiError::NeedPath)));
}
#[test]
fn strict_errors_make_table_read_only_with_jump_and_repair() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("bad.csv");
    std::fs::write(&p, "a,b\n1,2\n3\n4,5\n").unwrap();
    let mut d = Doc::open(&p, &OpenOptions::default()).unwrap();
    assert!(d.is_read_only());
    assert_eq!(d.errors().len(), 1);
    assert!(d.begin_edit(None).is_err());
    assert!(d.save().is_err());
    d.jump_to_error(0);
    assert_eq!(d.cursor().0, 1);
    d.repair(quoin_core::Repair::PadRagged);
    assert!(!d.is_read_only());
    d.begin_edit(None).unwrap();
}
#[test]
fn unsaved_guard_on_close() {
    let mut w = Workspace::default();
    w.add(doc());
    w.add(doc());
    assert_eq!(w.active, 1);
    assert_eq!(w.request_close(1), CloseOutcome::Closed);
    assert_eq!(w.docs.len(), 1);
    w.docs[0].set_cell(0, 0, "x");
    assert_eq!(w.request_close(0), CloseOutcome::NeedsConfirm);
    assert_eq!(w.docs.len(), 1);
    w.close_forced(0);
    assert!(w.docs.is_empty());
}
#[test]
fn workspace_dedupes_same_path() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("a.csv");
    std::fs::write(&p, "a,b\n1,2\n").unwrap();
    let mut w = Workspace::default();
    w.open_path(&p, &OpenOptions::default()).unwrap();
    w.add(doc());
    w.open_path(&p, &OpenOptions::default()).unwrap();
    assert_eq!(w.docs.len(), 2); assert_eq!(w.active, 0);
}
#[test]
fn disk_change_detection_and_reload() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("a.csv");
    std::fs::write(&p, "a,b\n1,2\n").unwrap();
    let mut d = Doc::open(&p, &OpenOptions::default()).unwrap();
    assert_eq!(d.check_disk(), DiskState::Same);
    std::thread::sleep(std::time::Duration::from_millis(20));
    std::fs::write(&p, "a,b\n1,2\n5,6\n").unwrap();
    assert_eq!(d.check_disk(), DiskState::Changed);
    d.reload().unwrap();
    assert_eq!(d.nrows(), 2);
    assert_eq!(d.check_disk(), DiskState::Same);
    d.save().unwrap(); // own save is not a conflict
    assert_eq!(d.check_disk(), DiskState::Same);
}

#[test]
fn data_version_moves_on_edits_only() {
    let mut d = doc();
    let (v0, g0) = (d.data_version, d.version);
    assert!(!d.poll_index()); // nothing to pull: neither counter moves
    assert_eq!((d.data_version, d.version), (v0, g0));
    d.set_cell(0, 1, "zed");
    assert!(d.data_version > v0 && d.version > g0);
}

#[test]
fn a_column_header_names_its_type_in_french_from_a_sample_and_follows_an_override() {
    quoin_core::lang::set_thread_lang(Some(quoin_core::lang::Lang::Fr));
    let mut d = doc();
    assert_eq!(d.type_label(0), "entier");
    assert_eq!(d.type_label(1), "texte");
    assert_eq!(d.type_label(2), "entier");
    d.apply_type("n", Some(quoin_core::TypeSpec::auto(quoin_core::ColType::Text)), false).unwrap();
    assert_eq!(d.type_label(2), "texte", "a type chosen by the user wins over the detected one");
    assert!(d.is_numeric_col(0) && !d.is_numeric_col(1));
}

#[test]
fn column_widths_fit_the_content_within_64_and_320_and_a_user_resize_wins() {
    assert_eq!(fit_width(40.0, 30.0, 4, 8.0), 64.0, "short content: the floor");
    // design review round 2 item 4: 12 px padding on each side of a cell (mockup td padding 0 12px), so values never touch
    assert_eq!(fit_width(40.0, 30.0, 10, 8.0), 104.0, "10 chars x 8 + 2 x 12");
    assert_eq!(fit_width(100.0, 30.0, 2, 8.0), 124.0, "the header name decides");
    assert_eq!(fit_width(40.0, 100.0, 2, 8.0), 132.0, "the type line + 8 decides");
    assert_eq!(quoin_gui::grid::CELL_PAD, 12.0);
    assert_eq!(fit_width(40.0, 30.0, 500, 8.0), 320.0, "the ceiling");
    let mut d = doc();
    let tw = |s: &str, size: f32| s.chars().count() as f32 * size * 0.5;
    d.set_col_width(1, 200.0); // the user resized "name"
    d.fit_columns(0..3, 8.0, &tw);
    assert_ne!(d.col_width(0), DEFAULT_COL_W, "a default width is fitted");
    assert_eq!(d.col_width(1), 200.0, "a user width stays");
    let w = d.col_width(2);
    d.fit_columns(0..3, 8.0, &|_, _| 500.0);
    assert_eq!(d.col_width(2), w, "no recompute until a type changes");
    d.apply_type("n", Some(quoin_core::TypeSpec::auto(quoin_core::ColType::Text)), false).unwrap();
    d.fit_columns(0..3, 8.0, &|_, _| 500.0);
    assert_eq!(d.col_width(2), 320.0, "refitted after the type change, from its previous fitted width");
}

#[test]
fn one_helper_gives_the_french_type_words_for_the_header_and_the_stats_panel() {
    quoin_core::lang::set_thread_lang(Some(quoin_core::lang::Lang::Fr));
    use quoin_core::ColType::*;
    let w = quoin_gui::panels::typing::Choice::word;
    assert_eq!([w(Int), w(Float), w(Text), w(Empty), w(Date), w(Bool)], ["entier", "décimal", "texte", "texte", "date", "booléen"]);
    let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/panels/stats.rs")).unwrap();
    assert!(!src.contains("s.ty.name()"), "the stats panel must not show the English type names");
}
