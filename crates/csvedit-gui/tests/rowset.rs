use csvedit_gui::rowset::RowSet;

#[test]
fn get_returns_the_ith_member_in_order() {
    let rows = [3usize, 4, 63, 64, 65, 500, 511, 512, 513, 100_000, 100_001];
    let s = RowSet::from_sorted(&rows);
    assert_eq!(s.len(), rows.len());
    for (i, r) in rows.iter().enumerate() { assert_eq!(s.get(i), Some(*r), "i={i}") }
    assert_eq!(s.get(rows.len()), None);
    assert_eq!(s.iter().collect::<Vec<_>>(), rows);
}
#[test]
fn empty_and_full() {
    let e = RowSet::from_sorted(&[]);
    assert_eq!((e.len(), e.get(0)), (0, None));
    let all: Vec<usize> = (0..5000).collect();
    let f = RowSet::from_sorted(&all);
    assert_eq!(f.len(), 5000);
    assert_eq!(f.get(4999), Some(4999));
}
#[test]
fn matches_a_plain_vec_on_pseudo_random_sets() {
    let mut x = 12345u64;
    let mut rows = vec![];
    for r in 0..20_000usize { x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); if (x >> 33) % 3 == 0 { rows.push(r) } }
    let s = RowSet::from_sorted(&rows);
    for i in (0..rows.len()).step_by(7) { assert_eq!(s.get(i), Some(rows[i])) }
    assert_eq!(s.len(), rows.len());
}
#[test]
fn memory_is_about_one_bit_per_row() {
    let s = RowSet::from_sorted(&(0..1_000_000usize).step_by(2).collect::<Vec<_>>());
    assert!(s.heap_bytes() < 1_000_000 / 8 + 1_000_000 / 8 / 4, "{}", s.heap_bytes());
}
#[test]
fn builder_from_word_chunks_equals_from_sorted() {
    // two workers, each owning a 64-aligned range of table rows
    let a = RowSet::words_for_range(0, 128, |r| r % 5 == 0);
    let b = RowSet::words_for_range(128, 200, |r| r % 5 == 0);
    let s = RowSet::from_words(vec![a, b].concat(), 200);
    let want: Vec<usize> = (0..200).filter(|r| r % 5 == 0).collect();
    assert_eq!(s.iter().collect::<Vec<_>>(), want);
}
