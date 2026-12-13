use csvedit_core::OpenOptions;
use csvedit_gui::model::*;

fn open(content: &str) -> (tempfile::TempDir, Doc) {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("t.csv");
    std::fs::write(&p, content).unwrap();
    (dir, Doc::open(&p, &OpenOptions::default()).unwrap())
}

#[test]
fn badge_states() {
    let (_d, d) = open("a,b\n1,2\n");
    assert_eq!(d.badge(), Badge::Strict);
    let (_d, d) = open("a,b\n1,2\n3\n4\n");
    assert_eq!(d.badge(), Badge::StrictErrors(2));
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("l.csv");
    std::fs::write(&p, "a,b\n1,2\n3\n").unwrap();
    let o = OpenOptions { allow: csvedit_core::Allow::all(), ..Default::default() };
    let d = Doc::open(&p, &o).unwrap();
    assert!(matches!(d.badge(), Badge::Lenient(ref s) if s.contains("ragged")));
}
#[test]
fn classes_present_group_errors_and_only_those_offer_repairs() {
    let (_d, d) = open("a,a\n1,2\n3\n4,5,6\n");
    let g = d.error_groups();
    let names: Vec<&str> = g.iter().map(|g| g.class).collect();
    assert!(names.contains(&"ragged") && names.contains(&"duplicate_header"));
    assert!(!names.contains(&"stray_quote"));
    let rag = g.iter().find(|g| g.class == "ragged").unwrap();
    assert_eq!(rag.count, 2);
    assert_eq!(rag.indices.len(), 2);
    assert!(rag.repair.is_some());
    assert!(g.iter().all(|g| g.repair.is_some() || g.class == "utf16_bom"));
}
#[test]
fn repair_preview_ragged_shows_before_after_without_changing_the_table() {
    let (_d, d) = open("a,b,c\n1,2,3\n4\n");
    let rows = d.repair_preview("ragged");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].before, "4");
    assert_eq!(rows[0].after, "4,,");
    assert!(d.is_read_only());
}
#[test]
fn repair_preview_headers_rename_duplicates() {
    let (_d, d) = open("name,name\n1,2\n");
    let rows = d.repair_preview("duplicate_header");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].before, "name");
    assert_eq!(rows[0].after, "name_2");
}
#[test]
fn applying_a_repair_is_one_undo_step() {
    let (_d, mut d) = open("a,b,c\n1,2,3\n4\n5,6\n");
    assert_eq!(d.error_count(), 2);
    let n = d.apply_repair("ragged");
    assert_eq!(n, 2);
    assert!(!d.is_read_only());
    assert_eq!(d.badge(), Badge::Strict);
    assert!(d.undo());
    assert!(d.is_read_only());
    assert_eq!(d.error_count(), 2);
}
#[test]
fn edit_while_indexing_is_refused_with_reason() {
    let (_d, mut d) = open("a,b\n1,2\n3\n");
    let e = d.begin_edit(None).unwrap_err().to_string();
    assert!(e.contains("read-only"));
}
