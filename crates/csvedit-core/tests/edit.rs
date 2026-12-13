use csvedit_core::*;
use regex::Regex;

fn open(b: &[u8]) -> Table { Table::from_bytes(b.to_vec(), &OpenOptions { delimiter: Some(b','), ..OpenOptions::default() }).unwrap() }
fn out(t: &Table) -> String { String::from_utf8(t.to_bytes()).unwrap() }

#[test]
fn edit_cell_minimal_quoting_and_undo_redo() {
    let mut t = open(b"a,b\n1,2\n");
    assert!(!t.is_dirty());
    t.set_value(1, 0, "x,y").unwrap();
    t.set_value(1, 1, "say \"hi\"").unwrap();
    assert!(t.is_dirty());
    assert_eq!(out(&t), "a,b\n\"x,y\",\"say \"\"hi\"\"\"\n");
    t.undo(); t.undo();
    assert_eq!(out(&t), "a,b\n1,2\n");
    assert!(!t.is_dirty());
    t.redo();
    assert_eq!(t.get(1, 0), "x,y");
    assert!(!t.undo() || t.can_redo());
}

#[test]
fn unmodified_cells_keep_raw_quoting() {
    let mut t = open(b"a,b\r\n\"1\",\"two\"\r\n3,4\r\n");
    t.set_value(2, 0, "9").unwrap();
    assert_eq!(out(&t), "a,b\r\n\"1\",\"two\"\r\n9,4\r\n");
}

#[test]
fn multiline_cell_and_trailing_newline_preserved() {
    let mut t = open(b"a,b\n1,2");
    t.set_value(1, 1, "l1\nl2").unwrap();
    assert_eq!(out(&t), "a,b\n1,\"l1\nl2\"");
}

#[test]
fn row_and_col_ops_undo() {
    let orig = "h1,h2\n1,2\n3,4\n";
    let mut t = open(orig.as_bytes());
    t.insert_row(2).unwrap(); assert_eq!(t.nrows(), 4);
    t.delete_row(1).unwrap();
    t.duplicate_row(1).unwrap();
    t.move_row(1, 2).unwrap();
    t.insert_col(1).unwrap();
    t.duplicate_col(0).unwrap();
    t.move_col(0, 2).unwrap();
    t.delete_col(1).unwrap();
    assert!(t.is_dirty());
    while t.undo() {}
    assert_eq!(out(&t), orig);
    assert!(!t.is_dirty());
    while t.redo() {}
    assert_eq!(t.ncols(), 3);
}

#[test]
fn append_row_without_trailing_newline_keeps_style() {
    let mut t = open(b"a\n1");
    t.insert_row(2).unwrap();
    t.set_value(2, 0, "2").unwrap();
    assert_eq!(out(&t), "a\n1\n2");
}

#[test]
fn single_column_empty_value_is_quoted() {
    let mut t = open(b"a\n1\n2\n");
    t.set_value(1, 0, "").unwrap();
    assert_eq!(out(&t), "a\n\"\"\n2\n");
}

#[test]
fn cannot_delete_last_column() {
    let mut t = open(b"a\n1\n");
    assert_eq!(t.delete_col(0), Err(EditError::LastColumn));
}

#[test]
fn block_paste_and_fill_are_one_undo_step() {
    let mut t = open(b"a,b,c\n1,2,3\n4,5,6\n");
    t.set_block(1, 0, &[vec!["x".into(), "y".into()], vec!["z".into(), "w".into()]]).unwrap();
    assert_eq!(out(&t), "a,b,c\nx,y,3\nz,w,6\n");
    t.undo();
    assert_eq!(out(&t), "a,b,c\n1,2,3\n4,5,6\n");
    t.fill(1, 2, 1, 2, "0").unwrap();
    assert_eq!(out(&t), "a,b,c\n1,0,0\n4,0,0\n");
    t.undo();
    assert!(!t.can_undo());
}

#[test]
fn dialect_change_rewrites_everything() {
    let mut t = open(b"a,b\n\"x;y\",2\n");
    let mut d = t.dialect().clone();
    d.delim = b';';
    t.set_dialect(d).unwrap();
    assert_eq!(out(&t), "a;b\n\"x;y\";2\n");
    t.undo();
    assert_eq!(out(&t), "a,b\n\"x;y\",2\n");
    let mut d = t.dialect().clone();
    d.always_quote = true;
    t.set_dialect(d).unwrap();
    assert_eq!(out(&t), "\"a\",\"b\"\n\"x;y\",\"2\"\n");
}

#[test]
fn encoding_and_eol_change() {
    let mut t = open(b"a,b\n1,2\n");
    t.set_eol(Eol::CrLf).unwrap();
    assert_eq!(out(&t), "a,b\r\n1,2\r\n");
    t.set_encoding(Encoding::Utf16Le).unwrap();
    assert_eq!(&t.to_bytes()[..2], &[0xFF, 0xFE]);
    t.set_encoding(Encoding::Utf8Bom).unwrap();
    assert_eq!(&t.to_bytes()[..3], &[0xEF, 0xBB, 0xBF]);
}

#[test]
fn sort_kinds_and_undo() {
    let orig = "n\n10\n9\nx\n2\n";
    let mut t = open(orig.as_bytes());
    t.sort_by(0, SortKind::Numeric, false).unwrap();
    assert_eq!(out(&t), "n\n2\n9\n10\nx\n");
    t.sort_by(0, SortKind::Numeric, true).unwrap();
    assert_eq!(out(&t), "n\n10\n9\n2\nx\n");
    t.sort_by(0, SortKind::Text, false).unwrap();
    assert_eq!(out(&t), "n\n10\n2\n9\nx\n");
    while t.undo() {}
    assert_eq!(out(&t), orig);
    let mut t = open(b"f\nfile10\nFile2\nfile1\n");
    t.sort_by(0, SortKind::Natural, false).unwrap();
    assert_eq!(out(&t), "f\nfile1\nFile2\nfile10\n");
}

#[test]
fn sort_moves_comment_prefix_with_row() {
    let o = OpenOptions { delimiter: Some(b','), comment: Some(b'#'), ..OpenOptions::default() };
    let mut t = Table::from_bytes(b"h\n#two\n2\n1\n".to_vec(), &o).unwrap();
    t.sort_by(0, SortKind::Text, false).unwrap();
    assert_eq!(out(&t), "h\n1\n#two\n2\n");
}

#[test]
fn filter_and_find() {
    let t = open(b"a,b\nfoo,1\nbar,2\nfood,3\n");
    let re = Regex::new("^foo").unwrap();
    assert_eq!(t.filter_rows(Some(0), &re), vec![1, 3]);
    assert_eq!(t.filter_rows(Some(1), &re), Vec::<usize>::new());
    assert_eq!(t.filter_rows(None, &Regex::new("^2$").unwrap()), vec![2]);
    assert_eq!(t.find_next(&re, (1, 0), true, None), Some((3, 0)));
    assert_eq!(t.find_next(&re, (3, 0), true, None), Some((1, 0)));
    assert_eq!(t.find_next(&re, (1, 0), false, None), Some((3, 0)));
}

#[test]
fn stats_and_types() {
    let t = open(b"i,f,d,b,t,e\n1,1.5,2024-01-02,true,hello,\n2,2,2024-02-03,false,x,\n3,3.25,2024-03-04,TRUE,hello,\n");
    let s = t.column_stats();
    let ty: Vec<_> = s.iter().map(|c| c.ty).collect();
    assert_eq!(ty, vec![ColType::Int, ColType::Float, ColType::Date, ColType::Bool, ColType::Text, ColType::Empty]);
    assert_eq!(s[0].mean, Some(2.0));
    assert_eq!((s[0].min.as_deref(), s[0].max.as_deref()), (Some("1"), Some("3")));
    assert_eq!(s[4].distinct, 2);
    assert_eq!(s[5].empty, 3);
}

#[test]
fn atomic_save_roundtrip_and_clean_flag() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("a.csv");
    std::fs::write(&p, b"a,b\n1,2\n").unwrap();
    let mut t = Table::open(&p, &OpenOptions::default()).unwrap();
    t.set_value(1, 1, "9").unwrap();
    assert!(t.is_dirty());
    t.save(&p).unwrap();
    assert!(!t.is_dirty());
    assert_eq!(std::fs::read(&p).unwrap(), b"a,b\n1,9\n");
    let leftovers: Vec<_> = std::fs::read_dir(dir.path()).unwrap().collect();
    assert_eq!(leftovers.len(), 1);
    t.undo();
    assert!(t.is_dirty());
}

#[test]
fn tsv_extension_means_iana_tsv() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("a.tsv");
    std::fs::write(&p, b"a\tb\n\"x\t\n").unwrap();
    let t = Table::open(&p, &OpenOptions::default()).unwrap();
    assert!(t.dialect().quote.is_none());
    assert_eq!(t.get(1, 0), "\"x");
    assert!(t.errors().is_empty());
}
