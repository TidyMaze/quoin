//! Disk-backed unique-key index (mem_rows = 0 forces it on a file-backed table): same contract as the memory mode,
//! checked against a brute-force oracle through edits, inserts, deletes, duplicates, sorts and undo/redo.
use csvedit_core::*;
use proptest::prelude::*;

fn opts() -> OpenOptions { OpenOptions { delimiter: Some(b','), ..Default::default() } }
fn make(n: usize, chunk: usize, k: usize) -> Table {
    let mut s = String::from("id,v\n");
    for i in 0..n { s.push_str(&format!("{},x{}\n", i, i % 3)) }
    Table::from_bytes_chunked(s.into_bytes(), &opts(), chunk, k).unwrap()
}

#[test]
fn declare_detects_duplicates_and_enforces_on_edit() {
    let mut s = String::from("id,v\n");
    for i in 0..200 { s.push_str(&format!("{},x\n", i)) }
    s.push_str("7,dup\n");
    let mut t = Table::from_bytes_chunked(s.into_bytes(), &opts(), 64, 3).unwrap();
    assert_eq!(t.set_unique_key_with(&[0], 0), Err(EditError::KeyConflict { row: 201, other: 8 }));
    assert!(t.unique_key().is_none());
    t.set_unique_key_with(&[1], 0).unwrap_err();
    let mut t = make(200, 64, 3);
    t.set_unique_key_with(&[0], 0).unwrap();
    assert_eq!(t.set_value(5, 0, "100"), Err(EditError::KeyConflict { row: 5, other: 101 }));
    t.set_value(5, 0, "5000").unwrap();
    t.set_value(101, 0, "100").unwrap();       // its own value: not a conflict
    assert_eq!(t.set_value(6, 0, "5"), Ok(()));  // 5 was vacated by the edit above
    assert_eq!(t.set_value(7, 0, "5"), Err(EditError::KeyConflict { row: 7, other: 6 }));
    t.undo(); t.undo();
    assert_eq!(t.get(5, 0), "4");
    t.set_value(5, 0, "4").unwrap();
}

#[test]
fn deleted_and_inserted_rows_move_keys_and_undo_restores_them() {
    let mut t = make(300, 64, 3);
    t.set_unique_key_with(&[0], 0).unwrap();
    t.delete_row(11).unwrap();              // key "10" is free
    t.set_value(1, 0, "10").unwrap();
    assert!(t.set_value(2, 0, "10").is_err());
    t.undo();                               // key 10 free again
    t.insert_row(3).unwrap();
    t.set_value(3, 0, "10").unwrap();
    assert_eq!(t.set_value(4, 0, "10"), Err(EditError::KeyConflict { row: 4, other: 3 }));
    t.undo(); t.undo(); t.undo();           // row 11 (key 10) back
    assert_eq!(t.set_value(2, 0, "10"), Err(EditError::KeyConflict { row: 2, other: 11 }));
}

#[test]
fn sorted_view_reports_view_rows() {
    let mut t = make(300, 64, 3);
    t.set_unique_key_with(&[0], 0).unwrap();
    t.sort_by(0, SortKind::Text, true).unwrap();
    let top = t.get(1, 0).into_owned();
    let other = t.get(2, 0).into_owned();
    assert_eq!(t.set_value(2, 0, &top), Err(EditError::KeyConflict { row: 2, other: 1 }));
    t.set_value(2, 0, "zzz").unwrap();
    t.set_value(1, 0, &other).unwrap();
}

#[derive(Clone, Debug)]
enum Op { Set(usize, u8), Ins(usize), Del(usize), Dup(usize), Undo, Redo, Sort(bool) }
fn arb_op() -> impl Strategy<Value = Op> {
    prop_oneof![
        6 => (0usize..40, 0u8..14).prop_map(|(r, v)| Op::Set(r, v)),
        2 => (0usize..40).prop_map(Op::Ins), 2 => (0usize..40).prop_map(Op::Del), 1 => (0usize..40).prop_map(Op::Dup),
        2 => Just(Op::Undo), 2 => Just(Op::Redo), 1 => any::<bool>().prop_map(Op::Sort),
    ]
}
fn keys(t: &Table) -> Vec<String> { (1..t.nrows()).map(|r| t.get(r, 0).into_owned()).collect() }

proptest! {
    #![proptest_config(ProptestConfig::with_cases(600))]
    #[test]
    fn disk_key_equals_bruteforce(n in 3usize..25, chunk in 1usize..200, k in 1usize..5, ops in proptest::collection::vec(arb_op(), 1..30)) {
        let mut s = String::from("id,v\n");
        for i in 0..n { s.push_str(&format!("{},y\n", i + 100)) }
        let mut t = Table::from_bytes_chunked(s.into_bytes(), &opts(), chunk, k).unwrap();
        t.set_unique_key_with(&[0], 0).unwrap();
        for op in ops {
            let before = keys(&t);
            match op {
                Op::Set(r, v) => {
                    let r = 1 + r % (t.nrows() - 1).max(1);
                    if r >= t.nrows() { continue }
                    let val = if v == 13 { String::new() } else { format!("{}", v + 100) };
                    let dup = !val.is_empty() && before.iter().enumerate().any(|(i, k)| i + 1 != r && *k == val);
                    let res = t.set_value(r, 0, &val);
                    prop_assert_eq!(res.is_err(), dup, "set r={} v={} before={:?}", r, val, before);
                    if let Err(EditError::KeyConflict { row, other }) = res { prop_assert!(row == r && other != r && before[other - 1] == val); }
                }
                Op::Ins(r) => { let r = 1 + r % t.nrows(); let _ = t.insert_row(r.min(t.nrows())); }
                Op::Del(r) => { if t.nrows() > 2 { let _ = t.delete_row(1 + r % (t.nrows() - 1)); } }
                Op::Dup(r) => { if t.nrows() > 1 { let r = 1 + r % (t.nrows() - 1); let had = !t.get(r, 0).is_empty(); let res = t.duplicate_row(r); prop_assert_eq!(res.is_err(), had); } }
                Op::Undo => { t.undo(); }
                Op::Redo => { t.redo(); }
                Op::Sort(d) => { let _ = t.sort_by(0, SortKind::Text, d); }
            }
            let ks: Vec<String> = keys(&t).into_iter().filter(|k| !k.is_empty()).collect();
            let mut u = ks.clone(); u.sort(); u.dedup();
            prop_assert_eq!(u.len(), ks.len(), "duplicate key after op: {:?}", ks);
        }
    }
}

#[test]
fn build_under_a_shared_borrow_then_install_with_cancel_progress_and_stale_check() {
    use std::sync::atomic::AtomicBool;
    let t0 = make(5000, 64, 3);
    let no = AtomicBool::new(false);
    let mut seen: Vec<(u64, u64)> = vec![];
    let ticket = t0.build_unique_key(&[0], 0, &no, &mut |d, n| seen.push((d, n))).unwrap();
    assert!(seen.len() > 2 && seen.windows(2).all(|w| w[0].0 <= w[1].0) && seen.last().unwrap().0 == seen.last().unwrap().1, "{seen:?}");
    let mut t = t0;
    t.install_unique_key(ticket).unwrap();
    assert_eq!(t.unique_key(), Some(&[0usize][..]));
    assert!(t.set_value(2, 0, "10").is_err());
    // cancel
    let yes = AtomicBool::new(true);
    assert!(matches!(t.build_unique_key(&[1], 0, &yes, &mut |_, _| {}), Err(EditError::Cancelled)));
    // an edit between build and install makes the ticket stale
    let ticket = t.build_unique_key(&[1], 0, &no, &mut |_, _| {}).err();
    assert!(matches!(ticket, Some(EditError::KeyConflict { .. })), "column v repeats"); // x0,x1,x2 repeat
    let ticket = t.build_unique_key(&[0], 0, &no, &mut |_, _| {}).unwrap();
    t.set_value(3, 1, "other").unwrap();
    assert_eq!(t.install_unique_key(ticket), Err(EditError::Stale));
    // duplicates are reported by the build, not the install
    let mut d = make(100, 64, 3);
    d.set_value(5, 0, "7").unwrap();
    assert!(matches!(d.build_unique_key(&[0], 0, &no, &mut |_, _| {}), Err(EditError::KeyConflict { .. })));
}
