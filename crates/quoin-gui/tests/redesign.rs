//! Redesign B+C (T39, ADR 0032): the data the new layout shows.
use quoin_core::OpenOptions;
use quoin_gui::model::Doc;

fn open(text: &str) -> (tempfile::TempDir, Doc) {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("t.csv");
    std::fs::write(&p, text).unwrap();
    let d = Doc::open(&p, &OpenOptions::default()).unwrap();
    (dir, d)
}

/// The grid marks a bad row: its number in the error colour, and the bad field underlined when the error names one.
#[test]
fn row_marks_name_the_bad_rows_in_view_and_their_field() {
    let (_d, doc) = open("a,b\n1,2\n3,4,5\n6,7\n");
    let marks = doc.error_marks(0, doc.nrows());
    assert!(!marks.is_empty(), "the 3-field row is an error");
    assert!(marks.iter().all(|(i, _)| *i == 1), "only view row 1 (the '3,4,5' record) is marked: {marks:?}");
    let (_d, ok) = open("a,b\n1,2\n");
    assert!(ok.error_marks(0, ok.nrows()).is_empty());
}

/// Review item 1 (ui-judge): a ragged row names no field, yet the mockup underlines a value on it.
/// The underline goes on the row's last field: the first extra one when it has too many, the last one present when too few.
#[test]
fn a_ragged_row_underlines_its_last_field() {
    let (_d, doc) = open("a,b\n1,2\n3,4,5\n6,7\n");
    let marks = doc.error_marks(0, doc.nrows());
    assert_eq!(marks, vec![(1, Some(2))], "the 3-field row underlines field 3 (view column 2)");
    let (_d, short) = open("a,b,c\n1,2,3\n4\n");
    assert_eq!(short.error_marks(0, short.nrows()), vec![(1, Some(0))], "a 1-field row underlines its only field");
}

/// Review item 1: the wavy line runs under the bad value (mockup: text-decoration on the value), not across the whole cell.
#[test]
fn the_wavy_line_spans_the_value_not_the_cell() {
    use quoin_gui::grid::wavy_span;
    assert_eq!(wavy_span(100.0, 200.0, 40.0, false), (112.0, 152.0), "plain text starts 12 px in (cell padding)");
    assert_eq!(wavy_span(100.0, 200.0, 40.0, true), (112.0, 168.0), "a pill: its 8 px padding on both sides");
    assert_eq!(wavy_span(100.0, 50.0, 400.0, false), (112.0, 138.0), "never past the cell (12 px inset)");
}

/// Round 2 item 4 follow-up: a fitted column shows its widest value whole (no "…" from rounding the width down).
#[test]
fn a_fitted_width_holds_its_widest_value() {
    use quoin_gui::{grid::max_chars, model::fit_width};
    for cw in [7.0f32, 7.3, 7.8, 8.4] { for n in 4..40usize {
        let w = fit_width(0.0, 0.0, n, cw);
        if w < 320.0 { assert!(max_chars(w, cw) >= n, "{n} chars at {cw} px: width {w} shows only {}", max_chars(w, cw)) }
    } }
}

/// The side bar lists the open file's folder: CSV/TSV files only, sorted, the open file included.
#[test]
fn folder_files_lists_csv_and_tsv_siblings_sorted() {
    let dir = tempfile::tempdir().unwrap();
    for n in ["b.tsv", "a.csv", "notes.txt", "c.CSV"] { std::fs::write(dir.path().join(n), "x\n1\n").unwrap() }
    std::fs::create_dir(dir.path().join("sub.csv")).unwrap();
    let names: Vec<String> = quoin_gui::sidebar::folder_files(&dir.path().join("a.csv")).iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
    assert_eq!(names, ["a.csv", "b.tsv", "c.CSV"]);
}

/// A column's icon in the side bar follows its type (mockup: # integer, 1.2 decimal, D date, Aa text).
#[test]
fn column_type_icons() {
    use quoin_gui::sidebar::type_icon;
    let (_d, mut doc) = open("id,price,day,name,ok\n1,2.5,2026-01-02,Ann,true\n2,3.0,2026-01-03,Bob,false\n");
    let icons: Vec<&str> = (0..doc.ncols()).map(|j| type_icon(doc.col_kind(j))).collect();
    assert_eq!(icons, ["#", "1.2", "D", "Aa", "T/F"]);
}

/// The bottom strip keeps the mockup order whatever the opening order: SQL, Problems, Stats, Compare, then the other panels.
#[test]
fn bottom_tabs_follow_the_mockup_order() {
    use quoin_gui::dock::{Dock, DockTab};
    let mut d = Dock::new();
    for t in [DockTab::Panel("replace"), DockTab::Panel("diff"), DockTab::Errors, DockTab::Panel("stats"), DockTab::Sql] { d.open(t) }
    assert_eq!(d.tabs(), vec![DockTab::Grid, DockTab::Sql, DockTab::Errors, DockTab::Panel("stats"), DockTab::Panel("diff"), DockTab::Panel("replace")]);
}

/// Status-like columns (enumerations) show their values as labelled pills; other columns stay plain text.
#[test]
fn enumeration_cells_are_pills() {
    // T52 (owner 2026-12-16): pills only on columns the user marks; none by default, whatever the type
    let mut body = "id,status\n".to_string();
    for i in 0..300 { body.push_str(&format!("{i},{}\n", ["paid", "pending", "refunded"][i % 3])) }
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("t.csv");
    std::fs::write(&p, &body).unwrap();
    let mut doc = Doc::open(&p, &OpenOptions::default()).unwrap();
    assert_eq!(doc.col_kind(1), quoin_core::ColType::Enum);
    assert!(!doc.is_label_col(0) && !doc.is_label_col(1), "no column is shown as labels by default, not even an enumeration");
    doc.toggle_label_col(1);
    assert!(doc.is_label_col(1) && !doc.is_label_col(0));
    assert!(doc.take_view_dirty(), "the mark is a view change (saved like the other column settings)");
    doc.persist_view().unwrap();
    let again = Doc::open(&p, &OpenOptions::default()).unwrap();
    assert!(again.is_label_col(1), "the mark survives a reopen (sidecar)");
    let mut doc = again;
    doc.toggle_label_col(1);
    assert!(!doc.is_label_col(1));
    doc.persist_view().unwrap();
    assert!(!Doc::open(&p, &OpenOptions::default()).unwrap().is_label_col(1), "unmarking is saved too");
}

/// T44: a column without a header name (a ragged row's extra field, or an empty name) is labelled, never blank.
#[test]
fn a_column_without_a_name_gets_a_label() {
    use quoin_core::lang::{set_thread_lang, Lang};
    let (_d, doc) = open("a,,c\n1,2,3\n4,5,6,7\n");
    set_thread_lang(Some(Lang::En));
    let en: Vec<String> = (0..doc.ncols()).map(|j| doc.header_label(j)).collect();
    set_thread_lang(Some(Lang::Fr));
    let fr: Vec<String> = (0..doc.ncols()).map(|j| doc.header_label(j)).collect();
    set_thread_lang(None);
    assert_eq!(en, ["a", "(field 2, no name)", "c", "(field 4, no name)"]);
    assert_eq!(fr, ["a", "(champ 2, sans nom)", "c", "(champ 4, sans nom)"]);
    assert_eq!(doc.header(1), "", "the cell itself stays empty: only the label is filled in");
}

/// T54 (owner 2026-12-16): the window cannot be made smaller than 900 x 600.
#[test]
fn the_window_has_a_900_by_600_minimum() {
    let v = quoin_gui::app::base_viewport();
    assert_eq!(v.min_inner_size, Some(eframe::egui::vec2(900.0, 600.0)));
    assert_eq!(quoin_gui::theme::layout::MIN_WINDOW, (900.0, 600.0));
}
