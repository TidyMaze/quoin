//! Overlay API for SQL over an edited file-backed table: rebuild the view from (original file rows, layout, edits) and compare
//! it with a fully materialized table that got the same edits.
use csvedit_core::*;
use proptest::prelude::*;

fn opts() -> OpenOptions { OpenOptions { delimiter: Some(b','), ..Default::default() } }
fn orig_text(n: usize) -> String {
    let mut s = String::from("id,v\n");
    for i in 0..n { s.push_str(&format!("{i},x{}\n", i % 4)) }
    s
}
fn rows_of(t: &Table) -> Vec<Vec<String>> { (0..t.nrows()).map(|r| (0..t.row_len(r)).map(|c| t.get(r, c).into_owned()).collect()).collect() }

/// The view as SQL would rebuild it from the overlay API and the untouched source rows.
fn rebuild(t: &Table, src: &Table) -> Vec<Vec<String>> {
    let lay = t.overlay_layout().expect("file-backed");
    let edits: std::collections::HashMap<usize, Vec<String>> = t.overlay_edits().unwrap().into_iter().collect();
    let h = lay.header_rows;
    let file_row = |pos: usize| match &lay.sorted { Some(p) if pos >= h => h + p.get(pos - h) as usize, _ => pos };
    let mut out = vec![];
    for p in &lay.pieces {
        match p {
            LayoutPiece::File { file_start, len } => for pos in *file_start..*file_start + *len {
                let fr = file_row(pos);
                out.push(edits.get(&fr).cloned().unwrap_or_else(|| (0..src.row_len(fr)).map(|c| src.get(fr, c).into_owned()).collect()));
            },
            LayoutPiece::New(cells) => out.push(cells.clone()),
        }
    }
    out
}

#[test]
fn layout_edits_and_deleted_describe_the_view() {
    let s = orig_text(300);
    let src = Table::from_bytes(s.clone().into_bytes(), &opts()).unwrap();
    let mut t = Table::from_bytes_chunked(s.into_bytes(), &opts(), 64, 3).unwrap();
    assert_eq!(rebuild(&t, &src), rows_of(&t));                       // untouched
    assert!(t.overlay_edits().unwrap().is_empty());
    assert!(t.overlay_deleted().unwrap().is_empty());
    t.set_value(5, 1, "EDIT").unwrap();
    t.set_value(0, 0, "HDR").unwrap();                                // header counts as file row 0
    t.delete_row(10).unwrap(); t.delete_row(10).unwrap();             // file rows 10, 11
    t.insert_row(3).unwrap(); t.set_value(3, 0, "new").unwrap();
    let e = t.overlay_edits().unwrap();
    assert_eq!(e.iter().map(|x| x.0).collect::<Vec<_>>(), vec![0, 5], "ascending, header = file row 0");
    assert_eq!(e[1].1, vec!["4".to_string(), "EDIT".to_string()]);
    assert_eq!(t.overlay_deleted().unwrap(), vec![10..12]);
    assert_eq!(t.view_to_file_row(5), Some(FileRow::File(4)));
    assert_eq!(t.view_to_file_row(3), Some(FileRow::New(1)));        // piece index (File, New, File...)
    assert!(t.file_row_offset(0) == Some(0) && t.file_row_offset(1) == Some(5));
    assert_eq!(rebuild(&t, &src), rows_of(&t));
}

#[derive(Clone, Debug)]
enum Op { Set(usize, u8), Ins(usize), Del(usize), Dup(usize), Mov(usize, usize), Undo, Redo, Sort(bool) }
fn arb_op() -> impl Strategy<Value = Op> {
    prop_oneof![
        5 => (0usize..40, any::<u8>()).prop_map(|(r, v)| Op::Set(r, v)),
        2 => (0usize..40).prop_map(Op::Ins), 3 => (0usize..40).prop_map(Op::Del), 1 => (0usize..40).prop_map(Op::Dup),
        1 => (0usize..40, 0usize..40).prop_map(|(a, b)| Op::Mov(a, b)),
        2 => Just(Op::Undo), 2 => Just(Op::Redo), 1 => any::<bool>().prop_map(Op::Sort),
    ]
}
fn apply(t: &mut Table, op: &Op) {
    let n = t.nrows().max(1);
    match *op {
        Op::Set(r, v) => { let _ = t.set_value(r % n, 1, &format!("v{v}")); }
        Op::Ins(r) => { let _ = t.insert_row(r % (n + 1)); }
        Op::Del(r) => { if t.nrows() > 1 { let _ = t.delete_row(r % n); } }
        Op::Dup(r) => { let _ = t.duplicate_row(r % n); }
        Op::Mov(a, b) => { let _ = t.move_row(a % n, b % n); }
        Op::Undo => { t.undo(); }
        Op::Redo => { t.redo(); }
        Op::Sort(d) => { let _ = t.sort_by(1, SortKind::Text, d); }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(800))]
    #[test]
    fn overlay_api_equals_materialized(n in 1usize..30, chunk in 1usize..200, k in 1usize..5, ops in proptest::collection::vec(arb_op(), 0..30)) {
        let s = orig_text(n);
        let src = Table::from_bytes(s.clone().into_bytes(), &opts()).unwrap();
        let mut t = Table::from_bytes_chunked(s.clone().into_bytes(), &opts(), chunk, k).unwrap();
        let mut m = Table::from_bytes(s.into_bytes(), &opts()).unwrap();
        for op in &ops { apply(&mut t, op); apply(&mut m, op); }
        prop_assert_eq!(rows_of(&t), rows_of(&m));
        if t.overlay_layout().is_some() {
            prop_assert_eq!(rebuild(&t, &src), rows_of(&t));
            // deleted ranges + kept file rows partition the file; sorted or not
            let del: usize = t.overlay_deleted().unwrap().iter().map(|r| r.len()).sum();
            let kept = (0..t.nrows()).filter(|&v| matches!(t.view_to_file_row(v), Some(FileRow::File(_)))).count();
            prop_assert_eq!(del + kept, n + 1, "file rows = deleted + still shown");
            for v in 0..t.nrows() {
                if let Some(FileRow::File(fr)) = t.view_to_file_row(v) {
                    prop_assert!(!t.overlay_deleted().unwrap().iter().any(|r| r.contains(&fr)));
                }
            }
        }
    }
}
