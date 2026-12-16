//! Column typing panel (design/types-stats.md section 3-4): override draft, sidecar persistence, type-error list, unique key declaration.
use quoin_core::{ColType, DateFmt, EditError, NumLocale, OpenOptions, Sidecar, Table, TypeSpec};
use quoin_gui::panels::typing::*;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, RwLock};

fn tbl(s: &str) -> Table { Table::from_bytes(s.as_bytes().to_vec(), &OpenOptions { delimiter: Some(b','), ..Default::default() }).unwrap() }
fn no() -> AtomicBool { AtomicBool::new(false) }

#[test]
fn locale_decimal_equals_thousands_is_rejected() {
    let mut d = TypeDraft::new("amount", Choice::Float);
    d.locale = LocalePick::Custom { decimal: ',', thousands: Some(',') };
    assert!(d.validate().unwrap_err().contains("differ"));
    d.locale = LocalePick::Custom { decimal: ',', thousands: Some(' ') };
    assert!(d.validate().is_ok());
}

#[test]
fn decimal_comma_parses_1_234_50_with_fr_locale_and_is_an_error_under_en() {
    let t = tbl("amount\n\"1 234,50\"\n\"12,5\"\n\"3 000,00\"\n");
    let mut d = TypeDraft::new("amount", Choice::Float);
    d.locale = LocalePick::Fr;
    assert_eq!(d.preview("1 234,50").as_deref(), Some("1234.5"));
    let fr = count_type_errors(&t, 0, &d.validate().unwrap(), &no(), &mut |_, _| {}).unwrap();
    assert_eq!(fr, 0);
    d.locale = LocalePick::En;
    assert_eq!(d.preview("1 234,50"), None);
    let en = count_type_errors(&t, 0, &d.validate().unwrap(), &no(), &mut |_, _| {}).unwrap();
    assert_eq!(en, 3);
}

#[test]
fn ambiguous_date_needs_a_format_before_apply() {
    let mut d = TypeDraft::new("d", Choice::Date);
    d.date_unresolved = true;
    assert!(d.validate().unwrap_err().contains("format"));
    d.date = DatePick::Dmy;
    let s = d.validate().unwrap();
    assert_eq!((s.ty, s.date), (ColType::Date, DateFmt::Dmy));
    d.date = DatePick::Custom("%d.%m.%Y".into());
    assert_eq!(d.validate().unwrap().date, DateFmt::Custom("%d.%m.%Y".into()));
    d.date = DatePick::Custom(String::new());
    assert!(d.validate().is_err());
}

#[test]
fn auto_choice_clears_the_override() {
    let d = TypeDraft::new("a", Choice::Auto);
    assert_eq!(d.to_override(), Ok(None));
    assert!(d.validate().is_err());
    assert_eq!(TypeDraft::new("a", Choice::Int).to_override().unwrap().unwrap().ty, ColType::Int);
}

#[test]
fn override_survives_background_detection() {
    let mut st = TypeStore::default();
    st.apply("n", Some(TypeSpec::auto(ColType::Int)), false);
    assert_eq!(st.effective("n", ColType::Float).ty, ColType::Int);
    assert_eq!(st.effective("other", ColType::Float).ty, ColType::Float);
}

#[test]
fn apply_is_one_undo_step_and_undo_restores_the_previous_override() {
    let mut st = TypeStore::default();
    st.apply("n", Some(TypeSpec::auto(ColType::Int)), false);
    st.apply("n", Some(TypeSpec::auto(ColType::Text)), false);
    assert_eq!(st.get("n").unwrap().ty, ColType::Text);
    assert!(st.undo());
    assert_eq!(st.get("n").unwrap().ty, ColType::Int);
    assert!(st.undo());
    assert!(st.get("n").is_none());
    assert!(!st.undo());
    assert!(st.redo());
    assert_eq!(st.get("n").unwrap().ty, ColType::Int);
}

#[test]
fn remembered_types_go_to_the_sidecar_and_never_touch_the_csv() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("f.csv");
    std::fs::write(&p, "n,m\n1,2\n").unwrap();
    let bytes = std::fs::read(&p).unwrap();
    let mut st = TypeStore::default();
    let spec = TypeSpec { ty: ColType::Float, locale: NumLocale::FR, date: DateFmt::Auto };
    st.apply("n", Some(spec.clone()), true);
    st.save_sidecar(&p).unwrap();
    assert_eq!(std::fs::read(&p).unwrap(), bytes);
    let back = TypeStore::load_sidecar(&p).unwrap();
    assert_eq!(back.get("n"), Some(&spec));
    // not remembered: stays in the session only
    let mut s2 = TypeStore::default();
    s2.apply("m", Some(TypeSpec::auto(ColType::Int)), false);
    s2.save_sidecar(&p).unwrap();
    assert_eq!(TypeStore::load_sidecar(&p).unwrap().get("m"), None);
    assert_eq!(TypeStore::load_sidecar(&p).unwrap().get("n"), Some(&spec), "the earlier remembered type is kept");
}

#[test]
fn clearing_the_last_remembered_type_removes_the_sidecar() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("f.csv");
    std::fs::write(&p, "n\n1\n").unwrap();
    let mut st = TypeStore::default();
    st.apply("n", Some(TypeSpec::auto(ColType::Int)), true);
    st.save_sidecar(&p).unwrap();
    assert!(Sidecar::path_for(&p).exists());
    st.apply("n", None, true);
    st.save_sidecar(&p).unwrap();
    assert!(!Sidecar::path_for(&p).exists());
}

#[test]
fn type_error_list_keeps_the_cell_untouched_and_the_table_editable() {
    let t = tbl("n\n1\n\"12,5€\"\n\"3\"\nabc\n");
    assert!(!t.is_read_only());
    let before = t.to_bytes();
    let l = TypeErrorList::compute(&t, 0, &TypeSpec::auto(ColType::Int), 100, &no(), &mut |_, _| {}).unwrap();
    assert_eq!(l.total(), 2);
    assert_eq!(l.items()[0].value, "12,5€");
    assert_eq!(t.to_bytes(), before);
    assert!(!t.is_read_only());
    assert!(!t.is_dirty());
}

#[test]
fn next_type_error_wraps_and_prev_goes_back() {
    let t = tbl("n\n1\nx\n2\ny\n3\nz\n");
    let l = TypeErrorList::compute(&t, 0, &TypeSpec::auto(ColType::Int), 100, &no(), &mut |_, _| {}).unwrap();
    let rows: Vec<usize> = l.items().iter().map(|e| e.row).collect();
    assert_eq!(rows, vec![2, 4, 6]);
    assert_eq!(l.next_after(2), Some(4));
    assert_eq!(l.next_after(6), Some(2), "wraps");
    assert_eq!(l.next_after(0), Some(2));
    assert_eq!(l.prev_before(2), Some(6), "wraps");
    assert_eq!(l.prev_before(5), Some(4));
}

#[test]
fn copy_list_and_find_replace_offer_for_a_shared_suffix() {
    let t = tbl("p\n1\n\"12,5€\"\n\"7€\"\n");
    let l = TypeErrorList::compute(&t, 0, &TypeSpec::auto(ColType::Int), 100, &no(), &mut |_, _| {}).unwrap();
    assert_eq!(l.copy_text(), "2\t12,5€\texpected int\n3\t7€\texpected int\n");
    assert_eq!(l.suggest_pattern().as_deref(), Some("€$"));
    let t = tbl("p\nx1\ny2\n");
    let l = TypeErrorList::compute(&t, 0, &TypeSpec::auto(ColType::Int), 100, &no(), &mut |_, _| {}).unwrap();
    assert_eq!(l.suggest_pattern(), None, "no shared non-digit affix");
    let t = tbl("p\n$1\n$2\nabc\n");
    let l = TypeErrorList::compute(&t, 0, &TypeSpec::auto(ColType::Int), 100, &no(), &mut |_, _| {}).unwrap();
    assert_eq!(l.suggest_pattern(), None, "abc breaks the shared prefix");
    let t = tbl("p\n$1\n$2\n");
    let l = TypeErrorList::compute(&t, 0, &TypeSpec::auto(ColType::Int), 100, &no(), &mut |_, _| {}).unwrap();
    assert_eq!(l.suggest_pattern().as_deref(), Some(r"^\$"));
}

#[test]
fn type_error_scan_is_cancellable() {
    let t = tbl("n\nx\n");
    let c = AtomicBool::new(true);
    assert!(TypeErrorList::compute(&t, 0, &TypeSpec::auto(ColType::Int), 10, &c, &mut |_, _| {}).is_err());
}

#[test]
fn unique_key_declare_ok_persists_names_and_conflict_is_shown() {
    let mut t = tbl("id,v\n1,a\n2,b\n3,c\n");
    assert!(declare_key(&mut t, &["id".into()]).is_ok());
    assert_eq!(t.unique_key_names(), vec!["id".to_string()]);
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("f.csv");
    std::fs::write(&p, "id,v\n1,a\n").unwrap();
    save_key_to_sidecar(&p, &["id".into()]).unwrap();
    assert_eq!(Sidecar::load(&p).unwrap().unwrap().unique_key, vec!["id".to_string()]);
    save_key_to_sidecar(&p, &[]).unwrap();
    assert!(!Sidecar::path_for(&p).exists());

    let mut d = tbl("id,v\n1,a\n2,b\n1,c\n");
    let e = declare_key(&mut d, &["id".into()]).unwrap_err();
    assert_eq!(e, KeyProblem::Conflict { row: 3, other: 1 });
    assert!(e.text().contains("3") && e.text().contains("1"));
    assert!(d.unique_key().is_none(), "a conflicting declare keeps no key");
    assert_eq!(declare_key(&mut d, &["nope".into()]).unwrap_err(), KeyProblem::UnknownColumn);
}

#[test]
fn declared_key_refuses_a_duplicating_edit() {
    quoin_core::lang::set_thread_lang(Some(quoin_core::lang::Lang::Fr));
    let mut t = tbl("id,v\n1,a\n2,b\n");
    declare_key(&mut t, &["id".into()]).unwrap();
    assert!(matches!(t.set_value(2, 0, "1"), Err(EditError::KeyConflict { .. })));
    assert_eq!(key_edit_message(&t.set_value(2, 0, "1").unwrap_err()).unwrap().contains("clé unique"), true);
}

#[test]
fn background_declare_on_a_shared_table() {
    let table = Arc::new(RwLock::new(tbl("id\n1\n2\n3\n")));
    let r = spawn_declare_key(table.clone(), vec!["id".into()]).wait().unwrap();
    assert!(r.is_ok());
    assert_eq!(table.read().unwrap().unique_key_names(), vec!["id".to_string()]);
}

#[test]
fn a_type_change_is_an_undo_step_in_order_with_cell_edits() {
    use quoin_gui::model::Doc;
    let mut d = Doc::new(tbl("n,m\n1,2\n3,4\n"), None);
    d.set_cell(0, 0, "9");
    d.apply_type("n", Some(TypeSpec::auto(ColType::Int)), false);
    assert_eq!(d.types.get("n").unwrap().ty, ColType::Int);
    assert!(d.undo(), "the type change is undone first");
    assert!(d.types.get("n").is_none());
    assert_eq!(&*d.table().get(d.trow(0), d.tcol(0)), "9", "the earlier cell edit is still there");
    assert!(d.undo());
    assert_eq!(&*d.table().get(d.trow(0), d.tcol(0)), "1");
    assert!(d.redo());
    assert!(d.types.get("n").is_none(), "the cell edit comes back before the type");
    assert!(d.redo());
    assert_eq!(d.types.get("n").unwrap().ty, ColType::Int);
    assert!(!d.redo());
}

#[test]
fn undo_and_redo_of_a_type_say_what_happened_and_the_sidecar_follows() {
    quoin_core::lang::set_thread_lang(Some(quoin_core::lang::Lang::Fr));
    use quoin_gui::model::Doc;
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("f.csv");
    std::fs::write(&p, "n,m\n1,2\n3,4\n").unwrap();
    let mut d = Doc::open(&p, &OpenOptions::default()).unwrap();
    // a remembered type: the sidecar has it
    d.apply_type("n", Some(TypeSpec::auto(ColType::Int)), true).unwrap();
    assert_eq!(Sidecar::load(&p).unwrap().unwrap().type_of("n").unwrap().unwrap().ty, ColType::Int);
    assert!(d.can_undo());
    assert!(d.undo());
    assert!(d.status().contains("Type annulé") && d.status().contains("int") && d.status().contains("Auto"), "status: {}", d.status());
    assert!(Sidecar::load(&p).unwrap().map_or(true, |s| s.type_of("n").is_none()), "the entry is gone from the sidecar: the previous state was not remembered");
    assert!(d.redo());
    assert!(d.status().contains("Type rétabli"), "status: {}", d.status());
    assert_eq!(Sidecar::load(&p).unwrap().unwrap().type_of("n").unwrap().unwrap().ty, ColType::Int);
    assert!(d.can_undo() && !d.can_redo());
}
