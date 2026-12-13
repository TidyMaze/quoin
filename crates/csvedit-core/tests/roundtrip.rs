use csvedit_core::*;
use proptest::prelude::*;

fn opts(delim: u8) -> OpenOptions {
    OpenOptions { delimiter: Some(delim), allow: Allow::all(), ..OpenOptions::default() }
}
fn rt_with(b: &[u8], o: &OpenOptions) -> Table {
    let t = Table::from_bytes(b.to_vec(), o).unwrap();
    let mut out = Vec::new();
    t.write_to(&mut out).unwrap();
    assert_eq!(out, b, "round trip differs for {:?}", String::from_utf8_lossy(b));
    t
}
fn rt(b: &[u8]) -> Table { rt_with(b, &opts(b',')) }

#[test]
fn corpus_roundtrip() {
    let big = format!("a,\"{}\"\n", "x".repeat(1 << 20));
    let cases: Vec<&[u8]> = vec![
        b"a,b\n1,2\n", b"a,b\r\n\"x\r\ny\",2\r\n", b"a,b\n\"he said \"\"hi\"\"\",2\n",
        b"\xEF\xBB\xBFa,b\n1,2\n", b"a,b\n1\n1,2,3\n", b"a,,c\n,,\n", b"a,b,\n1,2,\n",
        b"a,b\n1,2", b"a,b\r\n1,2\n3,4\r5,6\n", b"a\nb\nc\n", b"\"a,b\",c\n1,2\n",
        b"#c\na,b\n#d\n1,2\n#end\n", b"a,b\n\n1,2\n\n", b"", b"\n", b"a\"b,c\n", b"\"ab\"cd,e\n",
        b"\"unterminated,x\n1,2\n", b"a,b\r1,2\r", big.as_bytes(), b"a,\"b\nc\"", b"\"\"\n\"\"\n",
    ];
    for c in cases { rt(c); }
}

#[test]
fn values() {
    let t = rt(b"h1,h2\n\"a,b\",\"say \"\"x\"\"\"\n\"l1\r\nl2\",\n");
    assert_eq!(t.nrows(), 3);
    assert_eq!(t.get(1, 0), "a,b");
    assert_eq!(t.get(1, 1), "say \"x\"");
    assert_eq!(t.get(2, 0), "l1\r\nl2");
    assert_eq!(t.get(2, 1), "");
    let t = rt(b"a,b\n1\n1,2,3\n");
    assert_eq!(t.ncols(), 3);
    assert_eq!(t.get(1, 2), "");
}

#[test]
fn encodings() {
    let t = rt(b"\xEF\xBB\xBFa,b\n");
    assert_eq!(t.encoding(), Encoding::Utf8Bom);
    for (enc, le) in [(Encoding::Utf16Le, true), (Encoding::Utf16Be, false)] {
        let text = "é,\u{1F600}\nx,y\n";
        let mut b = if le { vec![0xFF, 0xFE] } else { vec![0xFE, 0xFF] };
        for u in text.encode_utf16() { b.extend(if le { u.to_le_bytes() } else { u.to_be_bytes() }); }
        let t = rt(&b);
        assert_eq!(t.encoding(), enc);
        assert_eq!(t.get(0, 1), "\u{1F600}");
    }
}

#[test]
fn tsv_and_escapes() {
    let o = OpenOptions { delimiter: Some(b'\t'), quote: None, tsv_escapes: true, allow: Allow::all(), ..OpenOptions::default() };
    let t = rt_with(b"a\tb\\tc\nx\\ny\t\\\\\n", &o);
    assert_eq!(t.get(0, 1), "b\tc");
    assert_eq!(t.get(1, 0), "x\ny");
    assert_eq!(t.get(1, 1), "\\");
}

#[test]
fn backslash_escape() {
    let o = OpenOptions { delimiter: Some(b','), backslash: true, allow: Allow::all(), ..OpenOptions::default() };
    let t = rt_with(b"\"a\\\"b\",\"c\\\\\"\n", &o);
    assert_eq!(t.get(0, 0), "a\"b");
    assert_eq!(t.get(0, 1), "c\\");
}

#[test]
fn comments() {
    let o = OpenOptions { delimiter: Some(b','), comment: Some(b'#'), allow: Allow::all(), ..OpenOptions::default() };
    let t = rt_with(b"#x\n#y\na,b\n1,2\n#tail\n", &o);
    assert_eq!(t.nrows(), 2);
}

fn arb_input() -> impl Strategy<Value = String> {
    proptest::collection::vec(
        prop_oneof![Just(",".to_string()), Just(";".to_string()), Just("\"".to_string()), Just("\n".to_string()),
            Just("\r\n".to_string()), Just("\r".to_string()), Just("\\".to_string()), Just("#".to_string()),
            Just("\t".to_string()), "[a-zé ]{0,3}"],
        0..40).prop_map(|v| v.concat())
}

proptest! {
    #[test]
    fn parse_write_identical(s in arb_input(), delim in prop_oneof![Just(b','), Just(b';'), Just(b'\t')],
                             bs in any::<bool>(), cm in any::<bool>(), tsv in any::<bool>(), bom in any::<bool>()) {
        let o = OpenOptions { delimiter: Some(delim), backslash: bs && !tsv, comment: if cm {Some(b'#')} else {None},
            quote: if tsv {None} else {Some(b'"')}, tsv_escapes: tsv, allow: Allow::all(), ..OpenOptions::default() };
        let mut b = if bom { vec![0xEF,0xBB,0xBF] } else { vec![] };
        b.extend(s.as_bytes());
        rt_with(&b, &o);
    }
}
