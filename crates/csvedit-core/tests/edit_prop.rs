use csvedit_core::*;
use proptest::prelude::*;

fn tok() -> impl Strategy<Value = String> {
    prop_oneof![Just(",".to_string()), Just("\"".to_string()), Just("\n".to_string()), Just("\r\n".to_string()), Just("\\".to_string()),
        Just("#".to_string()), Just(";".to_string()), "[a-zé ]{0,3}"]
}
fn arb() -> impl Strategy<Value = String> { proptest::collection::vec(tok(), 0..30).prop_map(|v| v.concat()) }
fn values(t: &Table) -> Vec<Vec<String>> {
    (0..t.nrows()).map(|r| (0..t.row_len(r)).map(|c| t.get(r, c).into_owned()).collect()).collect()
}

proptest! {
    #[test]
    fn edit_save_parse_yields_edited_table(src in arb(), val in arb(), r in 0usize..6, c in 0usize..4,
                                           bs in any::<bool>(), cm in any::<bool>(), always in any::<bool>(), tsv in any::<bool>()) {
        let o = OpenOptions { delimiter: Some(if tsv { b'\t' } else { b',' }), backslash: bs && !tsv, comment: if cm && !tsv { Some(b'#') } else { None },
            quote: if tsv { None } else { Some(b'"') }, tsv_escapes: tsv, allow: Allow::all(), ..OpenOptions::default() };
        let mut t = Table::from_bytes(src.into_bytes(), &o).unwrap();
        if t.nrows() == 0 { return Ok(()); }
        let (r, c) = (r % t.nrows(), c % t.row_len(r % t.nrows()).max(1));
        let mut want = values(&t);
        if c >= want[r].len() { want[r].resize(c + 1, String::new()) }
        want[r][c] = val.clone();
        t.set_value(r, c, &val).unwrap();
        if always { let mut d = t.dialect().clone(); d.always_quote = true; t.set_dialect(d).unwrap(); want = values(&t); }
        let bytes = t.to_bytes();
        let t2 = Table::from_bytes(bytes, &o_with(&o, t.dialect().always_quote)).unwrap();
        prop_assert_eq!(values(&t2), want);
        // undo restores the original bytes exactly
    }
}
fn o_with(o: &OpenOptions, _a: bool) -> OpenOptions { o.clone() }

proptest! {
    #[test]
    fn undo_all_restores_bytes(src in arb(), val in arb(), r in 0usize..6, c in 0usize..4) {
        let o = OpenOptions { delimiter: Some(b','), allow: Allow::all(), ..OpenOptions::default() };
        let mut t = Table::from_bytes(src.clone().into_bytes(), &o).unwrap();
        if t.nrows() == 0 { return Ok(()); }
        let (r, c) = (r % t.nrows(), c % t.row_len(r % t.nrows()).max(1));
        t.set_value(r, c, &val).unwrap();
        let _ = t.insert_row(0);
        let _ = t.sort_by(0, SortKind::Text, true);
        while t.undo() {}
        prop_assert_eq!(t.to_bytes(), src.into_bytes());
    }
}
