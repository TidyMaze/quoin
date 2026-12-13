use csvedit_core::*;

fn tbl() -> Table {
    Table::from_bytes(b"a,b\n1,2\n3,4\n5,6\n".to_vec(), &OpenOptions { delimiter: Some(b','), ..Default::default() }).unwrap()
}

#[test]
fn group_is_one_undo_step_with_exact_bytes() {
    let mut t = tbl();
    let orig = t.to_bytes();
    t.set_value(1, 0, "x").unwrap();
    let after_one = t.to_bytes();
    t.group(|t| {
        t.set_value(2, 1, "y").unwrap();
        t.delete_row(3).unwrap();
        t.insert_col(1).unwrap();
        t.fill(0, 1, 0, 0, "z").unwrap();
    });
    let grouped = t.to_bytes();
    assert_ne!(grouped, after_one);
    assert!(t.undo());
    assert_eq!(t.to_bytes(), after_one);
    assert!(t.redo());
    assert_eq!(t.to_bytes(), grouped);
    assert!(t.undo() && t.undo());
    assert_eq!(t.to_bytes(), orig);
    assert!(!t.can_undo());
}

#[test]
fn nested_groups_flatten_into_one_step() {
    let mut t = tbl();
    let orig = t.to_bytes();
    let r = t.group(|t| {
        t.set_value(1, 0, "a").unwrap();
        t.group(|t| { t.set_value(2, 0, "b").unwrap(); t.set_value(3, 0, "c").unwrap(); });
        t.set_value(1, 1, "d").unwrap();
        7
    });
    assert_eq!(r, 7);
    assert!(t.undo());
    assert_eq!(t.to_bytes(), orig);
    assert!(!t.can_undo());
}

#[test]
fn empty_group_records_nothing_and_keeps_redo() {
    let mut t = tbl();
    t.set_value(1, 0, "x").unwrap();
    t.undo();
    assert!(t.can_redo());
    t.group(|_| {});
    assert!(!t.can_undo() && t.can_redo());
    // no-op edits inside also record nothing
    t.group(|t| { t.set_value(1, 0, "1").unwrap(); });
    assert!(!t.can_undo());
}

#[test]
fn group_clears_redo_and_tracks_dirty() {
    let mut t = tbl();
    t.set_value(1, 0, "x").unwrap();
    t.undo();
    assert!(!t.is_dirty());
    t.group(|t| { t.set_value(1, 0, "p").unwrap(); t.set_value(2, 0, "q").unwrap(); });
    assert!(t.is_dirty() && !t.can_redo());
    t.undo();
    assert!(!t.is_dirty());
}
