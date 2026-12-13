use csvedit_core::*;

fn strict() -> OpenOptions { OpenOptions { delimiter: Some(b','), ..OpenOptions::default() } }
fn open(b: &[u8], o: &OpenOptions) -> Table { Table::from_bytes(b.to_vec(), o).unwrap() }
fn first(b: &[u8]) -> ParseError { let t = open(b, &strict()); assert!(!t.errors().is_empty(), "no error for {:?}", String::from_utf8_lossy(b)); t.errors()[0].clone() }
fn lenient(allow: Allow) -> OpenOptions { OpenOptions { allow, ..strict() } }

#[test]
fn clean_file_has_no_errors() {
    let t = open(b"a,b\n1,2\n\"x,y\",\"q\"\"\"\n", &strict());
    assert!(t.errors().is_empty());
    assert_eq!(t.mode_label(), "STRICT");
    assert!(!t.is_read_only());
}

#[test]
fn stray_quote_position() {
    let t = open(b"a,b\nc,d\"e,f\n", &strict());
    let e = t.errors().iter().find(|e| e.kind == ErrorKind::StrayQuote).unwrap().clone();
    assert_eq!((e.line, e.col, e.offset), (Some(2), Some(4), Some(7)));
}

#[test]
fn text_after_quote() {
    let e = first(b"a,b\n\"x\"y,z\n");
    assert_eq!(e.kind, ErrorKind::TextAfterQuote);
    assert_eq!((e.line, e.col), (Some(2), Some(4)));
}

#[test]
fn unterminated_quote() {
    let e = first(b"a,b\n1,\"oops\n3,4\n");
    assert_eq!(e.kind, ErrorKind::UnterminatedQuote);
    assert_eq!((e.line, e.col), (Some(2), Some(3)));
}

#[test]
fn doubled_quote_then_eof_is_unterminated() {
    let e = first(b"a\n\"x\"\"\n");
    assert_eq!(e.kind, ErrorKind::UnterminatedQuote);
}

#[test]
fn ragged_short_long_and_blank() {
    for b in [&b"a,b\n1\n"[..], b"a,b\n1,2,3\n", b"a,b\n1,2\n\n3,4\n"] {
        let e = first(b);
        assert!(matches!(e.kind, ErrorKind::Ragged { .. }), "{:?}", e);
    }
    let e = first(b"a,b\n1,2\n\n3,4\n");
    assert_eq!(e.line, Some(3));
}

#[test]
fn mixed_eol() {
    let e = first(b"a,b\r\n1,2\n");
    assert_eq!(e.kind, ErrorKind::MixedEol);
    assert_eq!((e.line, e.col, e.offset), (Some(2), Some(4), Some(8)));
    let e = first(b"a,b\n1,2\r\n");
    assert_eq!((e.kind, e.line, e.col), (ErrorKind::MixedEol, Some(2), Some(4)));
}

#[test]
fn crlf_inside_quotes_is_not_mixed() {
    assert!(open(b"a,b\n\"x\r\ny\",2\n", &strict()).errors().is_empty());
}

#[test]
fn invalid_utf8() {
    let e = first(b"a,b\n1,\xFF\n");
    assert_eq!(e.kind, ErrorKind::InvalidUtf8);
    assert_eq!((e.line, e.col, e.offset), (Some(2), Some(3), Some(6)));
    let t = open(b"a,b\n1,\xFF\n", &strict());
    assert!(t.is_lossy());
    assert_eq!(t.get(1, 1), "\u{FFFD}");
}

#[test]
fn encoding_mismatch_forced_vs_bom() {
    let o = OpenOptions { encoding: Some(Encoding::Utf16Be), ..strict() };
    let t = open(b"\xFF\xFEa\x00,\x00b\x00\n\x00", &o);
    assert!(t.errors().iter().any(|e| e.kind == ErrorKind::EncodingMismatch));
}

#[test]
fn bad_utf16_is_error() {
    let t = open(b"\xFF\xFEa\x00,\x00b", &strict()); // odd length
    assert!(t.errors().iter().any(|e| e.kind == ErrorKind::EncodingMismatch));
}

#[test]
fn header_names() {
    assert_eq!(first(b"a,b,a\n1,2,3\n").kind, ErrorKind::DuplicateHeader);
    let e = first(b"a,b,a\n1,2,3\n");
    assert_eq!((e.line, e.col), (Some(1), Some(5)));
    let e = first(b"a,,c\n1,2,3\n");
    assert_eq!((e.kind, e.line, e.col), (ErrorKind::EmptyHeader, Some(1), Some(3)));
    let o = OpenOptions { header: false, ..strict() };
    assert!(open(b"a,a\n1,2\n", &o).errors().is_empty());
}

#[test]
fn every_class_allowed_by_its_flag() {
    let cases: Vec<(&[u8], Allow)> = vec![
        (b"a,b\nc,d\"e\n", Allow { stray_quotes: true, ..Allow::default() }),
        (b"a,b\n\"x\"y,z\n", Allow { text_after_quote: true, ..Allow::default() }),
        (b"a,b\n1,\"oops\n", Allow { unterminated: true, ..Allow::default() }),
        (b"a,b\n1\n", Allow { ragged: true, ..Allow::default() }),
        (b"a,b\r\n1,2\n", Allow { mixed_eol: true, ..Allow::default() }),
        (b"a,b\n1,\xFF\n", Allow { lossy_utf8: true, ..Allow::default() }),
        (b"a,a\n1,2\n", Allow { header_names: true, ..Allow::default() }),
    ];
    for (b, a) in cases {
        assert!(!open(b, &strict()).errors().is_empty());
        let t = open(b, &lenient(a));
        assert!(t.errors().is_empty(), "{:?} still errors {:?}", String::from_utf8_lossy(b), t.errors());
        assert!(t.mode_label().starts_with("LENIENT("));
    }
}

#[test]
fn delimiter_never_guessed_in_strict() {
    let r = Table::from_bytes(b"a;b\n1;2\n".to_vec(), &OpenOptions::default());
    match r { Err(OpenError::DelimiterUnconfirmed { proposed }) => assert_eq!(proposed, b';'), _ => panic!("expected DelimiterUnconfirmed") }
    let t = Table::from_bytes(b"a;b\n1;2\n".to_vec(), &OpenOptions { sniff: true, ..OpenOptions::default() }).unwrap();
    assert_eq!(t.dialect().delim, b';');
}

#[test]
fn read_only_and_save_refused_until_repaired() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("x.csv");
    std::fs::write(&p, b"a,b\n1\n3,4\n").unwrap();
    let mut t = Table::open(&p, &OpenOptions::default()).unwrap(); // .csv => comma
    assert!(t.is_read_only());
    assert_eq!(t.set_value(1, 0, "z"), Err(EditError::ReadOnly(1)));
    assert!(matches!(t.save(&p), Err(SaveError::Errors(1))));
    assert_eq!(std::fs::read(&p).unwrap(), b"a,b\n1\n3,4\n");
    assert_eq!(t.repair(Repair::PadRagged), 1);
    assert!(t.errors().is_empty());
    t.save(&p).unwrap();
    assert_eq!(std::fs::read(&p).unwrap(), b"a,b\n1,\n3,4\n");
    assert!(t.undo()); // repair is undoable: errors come back
    assert!(t.is_read_only());
}

#[test]
fn repairs() {
    let mut t = open(b"a,b\r\n1,2\n3,4\n", &strict());
    t.repair(Repair::NormalizeEol(Eol::CrLf));
    assert_eq!(t.to_bytes(), b"a,b\r\n1,2\r\n3,4\r\n");
    let mut t = open(b"a,b\nc,d\"e\n\"x\"y,z\n", &strict());
    assert_eq!(t.repair(Repair::FixQuotes), 2);
    assert!(t.errors().is_empty());
    assert_eq!(t.get(1, 1), "d\"e");
    assert_eq!(t.get(2, 0), "xy");
    let mut t = open(b"a,,a\n1,2,3\n", &strict());
    t.repair(Repair::RenameHeaders);
    assert!(t.errors().is_empty());
    assert_eq!(t.get(0, 1), "col2");
    assert_eq!(t.get(0, 2), "a_2");
    let mut t = open(b"a,b\n1,\xFF\n", &strict());
    t.repair(Repair::AcceptLossy);
    assert!(t.errors().is_empty());
    assert!(t.mode_label().contains("lossy-utf8"));
}

#[test]
fn error_list_capped_but_counted() {
    let mut s = String::from("a,b\n");
    for _ in 0..3000 { s.push_str("1\n") }
    let t = open(s.as_bytes(), &strict());
    assert_eq!(t.errors().len(), 1000);
    assert_eq!(t.error_count(), 3000);
}

#[test]
fn display_has_line_col() {
    let e = first(b"a,b\nc,d\"e\n");
    assert!(e.to_string().starts_with("2:4: stray_quote"), "{e}");
}

// ---- owner verdicts ----
#[test]
fn empty_file_valid_and_editable() {
    let mut t = open(b"", &strict());
    assert!(t.errors().is_empty());
    assert_eq!(t.nrows(), 0);
    t.insert_row(0).unwrap();
    t.set_value(0, 0, "x").unwrap();
    assert_eq!(t.to_bytes(), b"x");
}

#[test]
fn tsv_quote_is_ordinary() {
    let o = OpenOptions { delimiter: Some(b'\t'), quote: None, ..OpenOptions::default() };
    let t = open(b"a\tb\"c\n\"x\ty\n", &o);
    assert!(t.errors().is_empty());
    assert_eq!(t.get(0, 1), "b\"c");
    assert_eq!(t.get(1, 0), "\"x");
}

#[test]
fn blank_line_is_one_empty_field_record() {
    // single column: valid
    let t = open(b"a\n\nb\n", &strict());
    assert!(t.errors().is_empty());
    assert_eq!(t.nrows(), 3);
    // multi column: error at LINE:1 expected N found 1
    let e = first(b"a,b\n1,2\n\n3,4\n");
    assert_eq!((e.line, e.col), (Some(3), Some(1)));
    assert_eq!(e.kind, ErrorKind::Ragged { expected: 2, found: 1 });
    assert!(e.message.contains("expected 2") && e.message.contains("1"), "{}", e.message);
    // final CRLF is the optional trailing break, not a blank record
    assert_eq!(open(b"a,b\r\n1,2\r\n", &strict()).nrows(), 2);
    // an extra blank line after it is a one-empty-field record
    assert_eq!(open(b"a,b\r\n1,2\r\n\r\n", &strict()).nrows(), 3);
    assert!(matches!(first(b"a,b\r\n1,2\r\n\r\n").kind, ErrorKind::Ragged { .. }));
}

#[test]
fn utf16_bom_is_error_unless_explicit() {
    let mut b = vec![0xFF, 0xFE];
    for u in "a,b\n1,2\n".encode_utf16() { b.extend(u.to_le_bytes()) }
    let t = open(&b, &strict());
    let e = &t.errors()[0];
    assert_eq!(e.kind, ErrorKind::Utf16Bom);
    assert!(e.message.contains("UTF-16 BOM, encoding not UTF-8"));
    assert_eq!((e.line, e.col, e.offset), (Some(1), Some(1), Some(0)));
    assert!(t.is_read_only());
    let t = open(&b, &OpenOptions { encoding: Some(Encoding::Utf16Le), ..strict() });
    assert!(t.errors().is_empty());
    assert_eq!(t.to_bytes(), b);
    let mut t = open(&b, &strict());
    t.repair(Repair::AcceptEncoding);
    assert!(t.errors().is_empty());
    assert_eq!(t.to_bytes(), b);
}

#[test]
fn sniff_hint_is_available_but_not_applied() {
    let t = open(b"a;b\n1;2\n3;4\n", &strict());
    assert_eq!(t.dialect().delim, b',');
    assert_eq!(t.sniff_delimiter(), b';');
}
