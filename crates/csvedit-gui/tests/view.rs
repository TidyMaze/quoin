use csvedit_core::OpenOptions;
use csvedit_gui::model::*;

fn doc(dir: &std::path::Path) -> Doc {
    let p = dir.join("v.csv");
    std::fs::write(&p, "a,b,c,d\n1,2,3,4\n5,6,7,8\n").unwrap();
    Doc::open(&p, &OpenOptions::default()).unwrap()
}

#[test]
fn view_info_reports_frozen_hidden_and_order_by_name() {
    let t = tempfile::tempdir().unwrap();
    let mut d = doc(t.path());
    d.set_frozen(1);
    d.hide_col(2); // c
    d.move_col_view(0, 1); // b a d
    let v = d.view_info();
    assert_eq!(v.frozen, 1);
    assert_eq!(v.hidden, vec!["c"]);
    assert_eq!(v.order, vec!["b", "a", "d"]);
}

#[test]
fn apply_view_sets_state_by_name_and_refuses_unknown_or_all_hidden() {
    let t = tempfile::tempdir().unwrap();
    let mut d = doc(t.path());
    d.apply_view(Some(2), Some(vec!["b".into()]), Some(vec!["d".into(), "a".into()]), None).unwrap();
    let v = d.view_info();
    assert_eq!((v.frozen, v.hidden.clone(), v.order.clone()), (2, vec!["b".to_string()], vec!["d".to_string(), "a".into(), "c".into()]));
    assert!(d.apply_view(None, Some(vec!["zz".into()]), None, None).unwrap_err().contains("zz"));
    assert!(d.apply_view(None, Some(vec!["a".into(), "b".into(), "c".into(), "d".into()]), None, None).is_err());
    assert_eq!(d.view_info().order, vec!["d", "a", "c"]); // refused: nothing changed
}

#[test]
fn groups_span_contiguous_columns_collapse_to_a_narrow_stub_and_split_when_columns_move() {
    let t = tempfile::tempdir().unwrap();
    let mut d = doc(t.path());
    d.apply_view(None, None, None, Some(vec![("ab".into(), vec!["a".into(), "b".into()])])).unwrap();
    let s = d.group_spans();
    assert_eq!(s.len(), 1);
    assert_eq!((s[0].name.as_str(), s[0].j0, s[0].j1, s[0].collapsed), ("ab", 0, 1, false));
    let wide = d.col_width(0);
    d.toggle_group(0);
    assert!(d.col_width(0) < wide && d.col_width(1) < wide && d.col_width(2) == wide);
    assert!(d.group_spans()[0].collapsed);
    d.toggle_group(0);
    d.move_col_view(1, 3); // a c d b: the group is split in two runs
    assert_eq!(d.group_spans().len(), 2);
}

#[test]
fn grouping_the_selected_columns_and_ungrouping() {
    let t = tempfile::tempdir().unwrap();
    let mut d = doc(t.path());
    d.select_col(1);
    d.move_cursor(0, 1, true);
    d.group_selection("bc");
    assert_eq!(d.view_info().groups, vec![("bc".to_string(), vec!["b".to_string(), "c".to_string()])]);
    d.ungroup(0);
    assert!(d.view_info().groups.is_empty());
}

#[test]
fn the_view_is_saved_in_the_sidecar_and_restored_on_reopen() {
    let t = tempfile::tempdir().unwrap();
    let mut d = doc(t.path());
    d.set_frozen(1);
    d.hide_col(3);
    d.apply_view(None, None, None, Some(vec![("g".into(), vec!["b".into(), "c".into()])])).unwrap();
    d.persist_view().unwrap();
    assert!(t.path().join("v.csv.csvedit.json").exists());
    let d2 = Doc::open(&t.path().join("v.csv"), &OpenOptions::default()).unwrap();
    let v = d2.view_info();
    assert_eq!((v.frozen, v.hidden, v.groups.len()), (1, vec!["d".to_string()], 1));
    // back to the default view removes the file again
    let mut d3 = d2;
    d3.show_all_cols(); d3.set_frozen(0); d3.ungroup(0);
    d3.persist_view().unwrap();
    assert!(!t.path().join("v.csv.csvedit.json").exists());
}

#[test]
fn the_sidecar_unique_key_is_applied_on_open_and_a_duplicate_edit_is_refused_with_a_message() {
    let t = tempfile::tempdir().unwrap();
    let p = t.path().join("k.csv");
    std::fs::write(&p, "id,v\n1,a\n2,b\n3,c\n").unwrap();
    std::fs::write(t.path().join("k.csv.csvedit.json"), r#"{"version":1,"unique_key":["id"]}"#).unwrap();
    let mut d = Doc::open(&p, &OpenOptions::default()).unwrap();
    d.goto(1, 0, false);
    d.begin_edit(Some("3".into())).unwrap();
    let e = d.commit_edit().unwrap_err();
    assert!(e.to_string().contains("unique") && e.to_string().contains("3"), "{e}");
    assert_eq!(d.value(1, 0), "2"); // refused: nothing changed
}
#[test]
fn a_sidecar_key_the_data_already_breaks_is_not_applied_and_says_why() {
    let t = tempfile::tempdir().unwrap();
    let p = t.path().join("k.csv");
    std::fs::write(&p, "id,v\n1,a\n1,b\n").unwrap();
    std::fs::write(t.path().join("k.csv.csvedit.json"), r#"{"version":1,"unique_key":["id"]}"#).unwrap();
    let d = Doc::open(&p, &OpenOptions::default()).unwrap();
    assert!(d.status().contains("unique"), "{}", d.status());
}
#[test]
fn a_file_truncated_under_the_mapping_is_reported() {
    let t = tempfile::tempdir().unwrap();
    let mut d = doc(t.path());
    assert!(d.disk_changed().is_none());
    std::fs::write(t.path().join("v.csv"), "a,b\n").unwrap();
    assert!(d.disk_changed().is_some());
    let _ = &mut d;
}

#[test]
fn the_sidecar_key_on_a_lazily_opened_file_is_built_by_a_background_job_once_indexed() {
    let t = tempfile::tempdir().unwrap();
    let p = t.path().join("k.csv");
    std::fs::write(&p, "id,v\n1,a\n2,b\n3,c\n").unwrap();
    std::fs::write(t.path().join("k.csv.csvedit.json"), r#"{"version":1,"unique_key":["id"]}"#).unwrap();
    let mut d = Doc::open_lazy(&p, &OpenOptions::default()).unwrap();
    let t0 = std::time::Instant::now();
    while (d.is_indexing() || d.is_busy() || d.table().unique_key().is_none()) && t0.elapsed().as_secs() < 20 {
        d.poll_index(); d.poll_jobs(); std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(d.table().unique_key().is_some(), "key never installed: {}", d.status());
    d.goto(1, 0, false);
    d.begin_edit(Some("3".into())).unwrap();
    let e = d.commit_edit().unwrap_err();
    assert!(e.to_string().contains("unique key"), "{e}");
}
