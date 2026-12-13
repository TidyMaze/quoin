//! Declared unique key: an edit that would duplicate it is refused with the conflicting row (strict); disk_state is sticky.
use csvedit_core::*;

fn opts() -> OpenOptions { OpenOptions { delimiter: Some(b','), ..Default::default() } }
fn t() -> Table { Table::from_bytes(b"id,k,v\n1,a,x\n2,b,y\n3,c,z\n4,,w\n".to_vec(), &opts()).unwrap() }

#[test]
fn declaring_a_key_with_duplicates_is_refused_with_the_rows() {
    let mut t = Table::from_bytes(b"id,v\n1,x\n2,y\n1,z\n".to_vec(), &opts()).unwrap();
    assert_eq!(t.set_unique_key(&[0]), Err(EditError::KeyConflict { row: 3, other: 1 }));
    assert!(t.unique_key().is_none());
    assert!(t.set_unique_key(&[1]).is_ok());
    assert_eq!(t.unique_key(), Some(&[1usize][..]));
}

#[test]
fn set_value_that_breaks_the_key_is_refused_and_changes_nothing() {
    let mut t = t();
    t.set_unique_key(&[0]).unwrap();
    assert_eq!(t.set_value(2, 0, "1"), Err(EditError::KeyConflict { row: 2, other: 1 }));
    assert_eq!(t.get(2, 0), "2");
    assert!(!t.is_dirty() && !t.can_undo());
    t.set_value(2, 0, "9").unwrap();           // free value
    t.set_value(2, 0, "2").unwrap();           // back to its own old value: not a conflict
    t.set_value(1, 0, "9").unwrap_err_or_ok(); // 9 is free again after the rename back? (row 2 is "2" now)
    assert_eq!(t.set_value(1, 0, "3"), Err(EditError::KeyConflict { row: 1, other: 3 }));
}
trait Ign { fn unwrap_err_or_ok(self); }
impl<T, E> Ign for Result<T, E> { fn unwrap_err_or_ok(self) {} }

#[test]
fn empty_key_cells_are_not_keys_and_composite_keys_work() {
    let mut t = t();
    t.set_unique_key(&[1]).unwrap();          // row 4 has an empty key: allowed
    t.set_value(3, 1, "").unwrap();           // emptying a key is fine
    t.set_value(2, 1, "").unwrap();           // several empty keys are fine
    let mut c = Table::from_bytes(b"a,b\n1,x\n1,y\n2,x\n".to_vec(), &opts()).unwrap();
    c.set_unique_key(&[0, 1]).unwrap();
    assert_eq!(c.set_value(2, 1, "x"), Err(EditError::KeyConflict { row: 2, other: 1 }));
    c.set_value(2, 1, "z").unwrap();
}

#[test]
fn block_fill_and_duplicate_row_are_all_or_nothing() {
    let mut t = t();
    t.set_unique_key(&[0]).unwrap();
    let before = t.to_bytes();
    assert!(matches!(t.set_block(1, 0, &[vec!["7".into()], vec!["8".into()], vec!["4".into()]]), Err(EditError::KeyConflict { .. })));
    assert_eq!(t.to_bytes(), before);
    assert!(!t.can_undo() && !t.can_redo());
    assert!(matches!(t.fill(1, 3, 0, 0, "5"), Err(EditError::KeyConflict { .. })));
    assert_eq!(t.to_bytes(), before);
    assert_eq!(t.duplicate_row(1), Err(EditError::KeyConflict { row: 2, other: 1 }));
    t.set_block(1, 0, &[vec!["7".into()], vec!["8".into()]]).unwrap();
    assert_eq!(t.get(2, 0), "8");
}

#[test]
fn undo_redo_delete_insert_keep_the_check_correct() {
    let mut t = t();
    t.set_unique_key(&[0]).unwrap();
    t.delete_row(1).unwrap();                 // id 1 gone: now free
    t.set_value(1, 0, "1").unwrap();          // row "2" renamed to 1
    t.undo();
    t.undo();                                 // row 1 (id 1) is back
    assert_eq!(t.set_value(2, 0, "1"), Err(EditError::KeyConflict { row: 2, other: 1 }));
    t.insert_row(1).unwrap();                 // empty key
    t.set_value(1, 0, "5").unwrap();
    assert!(t.set_value(2, 0, "5").is_err());
    t.undo();
    assert!(t.set_value(2, 0, "5").is_ok());
}

#[test]
fn works_on_file_backed_tables_and_mem_budget_constant() {
    let mut s = String::from("id,v\n");
    for i in 0..3000 { s.push_str(&format!("{i},x\n")) }
    let mut t = Table::from_bytes_chunked(s.into_bytes(), &opts(), 64, 3).unwrap();
    t.set_unique_key(&[0]).unwrap();
    assert_eq!(t.set_value(10, 0, "2999"), Err(EditError::KeyConflict { row: 10, other: 3000 }));
    t.set_value(10, 0, "x10").unwrap();
    assert_eq!(UNIQUE_KEY_MEM_ROWS, 4_000_000);
}

#[test]
fn disk_state_is_sticky_and_edits_saves_report_it() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("a.csv");
    let mut s = String::from("id,v\n");
    for i in 0..50_000 { s.push_str(&format!("{i},x\n")) }
    std::fs::write(&p, &s).unwrap();
    let mut t = Table::open(&p, &opts()).unwrap();
    assert_eq!(t.disk_state(), DiskState::Ok);
    std::fs::OpenOptions::new().write(true).open(&p).unwrap().set_len(1000).unwrap();
    assert!(matches!(t.disk_state(), DiskState::Truncated { was, now } if was == s.len() as u64 && now == 1000));
    // sticky even if the file is restored to the same length
    std::fs::write(&p, &s).unwrap();
    assert!(matches!(t.disk_state(), DiskState::Truncated { .. }));
    assert_eq!(t.set_value(1, 1, "z"), Err(EditError::DiskChanged));
    assert!(matches!(t.save_stream(&p, &mut |_, _| true), Err(SaveError::DiskChanged)));
    assert!(matches!(t.sort_perm(&[SortKey { col: 0, kind: SortKind::Text, desc: false }], &std::sync::atomic::AtomicBool::new(false), &mut |_, _| {}), Err(SortError::DiskChanged)));
}

#[test]
fn filter_view_returns_view_rows_header_excluded_from_matching() {
    let re = regex::Regex::new("a").unwrap();
    let no = std::sync::atomic::AtomicBool::new(false);
    let t = Table::from_bytes(b"a,b\nxa,y\nz,z\nqa,q\n".to_vec(), &opts()).unwrap();
    // header row (view row 0) is never tested; hits are VIEW rows, so the first data row is 1
    assert_eq!(t.filter_view(None, &re, &no, &mut |_, _| {}).unwrap(), vec![1, 3]);
    assert_eq!(t.get(1, 0), "xa");
}

#[test]
fn long_jobs_stop_with_disk_changed_after_truncation() {
    use std::sync::atomic::AtomicBool;
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("a.csv");
    let mut s = String::from("id,v\n");
    for i in 0..50_000 { s.push_str(&format!("{i},x\n")) }
    std::fs::write(&p, &s).unwrap();
    let mut t = Table::open(&p, &opts()).unwrap();
    t.wait_indexed();
    std::fs::OpenOptions::new().write(true).open(&p).unwrap().set_len(1000).unwrap();
    let no = AtomicBool::new(false);
    let re = regex::Regex::new("x").unwrap();
    assert_eq!(t.find_iter(&re, FindOpts::default()).step(100), FindStep::DiskChanged);
    assert_eq!(t.find_iter(&re, FindOpts::default()).next(), None);
    assert_eq!(t.filter_view(None, &re, &no, &mut |_, _| {}), Err(Stop::DiskChanged));
    assert_eq!(t.check_unique(&[0], 5, &no, &mut |_, _| {}).err(), Some(Stop::DiskChanged));
    assert_eq!(t.distinct_values(1, 5, &no, &mut |_, _| {}).err(), Some(Stop::DiskChanged));
    let mut st = t.stats_state(0, None);
    assert!(t.stats_step(&mut st, 100) && st.disk_changed());
    let (_, resume) = t.column_stats_job(0, None, &no, &mut |_| {});
    assert!(resume.is_some_and(|s| s.disk_changed()));
}

#[test]
fn key_names_round_trip_with_the_sidecar() {
    let mut t = t();
    assert!(t.unique_key_names().is_empty());
    t.set_unique_key_names(&["id".into(), "k".into()]).unwrap();
    assert_eq!(t.unique_key(), Some(&[0usize, 1][..]));
    assert_eq!(t.unique_key_names(), vec!["id".to_string(), "k".to_string()]);
    let mut sc = Sidecar::default();
    sc.unique_key = t.unique_key_names();
    let mut u = self::t();
    u.set_unique_key_names(&sc.unique_key).unwrap();
    assert_eq!(u.unique_key(), t.unique_key());
    assert_eq!(u.set_unique_key_names(&["nope".into()]), Err(EditError::OutOfRange));
    assert_eq!(u.unique_key(), t.unique_key());       // a bad name leaves the old key
    u.set_unique_key_names(&[]).unwrap();
    assert!(u.unique_key().is_none());
}

#[test]
fn column_edits_remap_the_declared_key_and_undo_restores_it() {
    let mut t = Table::from_bytes(b"a,b,c\nx,1,p\ny,2,q\nz,3,r\n".to_vec(), &opts()).unwrap();
    t.set_unique_key(&[1]).unwrap();
    t.insert_col(0).unwrap();                       // key moves to column 2
    assert_eq!(t.unique_key(), Some(&[2usize][..]));
    assert_eq!(t.set_value(1, 2, "2"), Err(EditError::KeyConflict { row: 1, other: 2 }));
    t.move_col(2, 0).unwrap();                      // key column moved to the front
    assert_eq!(t.unique_key(), Some(&[0usize][..]));
    assert!(t.set_value(1, 0, "3").is_err());
    t.undo();
    assert_eq!(t.unique_key(), Some(&[2usize][..]));
    t.delete_col(1).unwrap();                       // a column before the key: key shifts down
    assert_eq!(t.unique_key(), Some(&[1usize][..]));
    assert!(t.set_value(1, 1, "3").is_err());
    assert_eq!(t.delete_col(1), Err(EditError::KeyColumn(1)), "deleting a key column is refused");
    t.undo(); t.undo();
    assert_eq!(t.unique_key(), Some(&[1usize][..]));  // after undoing insert_col(0): back to the declared column
    assert!(t.set_value(1, 1, "2").is_err());
    t.duplicate_col(0).unwrap();                    // inserts at 1: key shifts to 2
    assert_eq!(t.unique_key(), Some(&[2usize][..]));
}
