//! Lazy / parallel index: must equal the sequential (eager) result on every input, at every chunk size.
use csvedit_core::*;
use proptest::prelude::*;
use std::io::Write;

fn summary(t: &Table) -> String {
    let mut s = format!("rows={} cols={} errs={} eol={:?} final_nl={} default={:?} comments={} mode={}\n",
        t.nrows(), t.ncols(), t.error_count(), t.eol_counts(), t.has_final_newline(), t.default_eol(), t.comment_lines(), t.mode_label());
    for e in t.errors() { s.push_str(&format!("{e} | row={:?} field={:?} kind={:?}\n", e.row, e.field, e.kind)) }
    for r in 0..t.nrows() { s.push_str(&format!("{}:", t.row_len(r))); for c in 0..t.row_len(r) { s.push_str(&format!("[{}|{:?}]", t.raw(r, c), t.cell_range(r, c))) } s.push('\n') }
    s.push_str(&String::from_utf8_lossy(&t.to_bytes()));
    s
}

fn check(b: &[u8], o: &OpenOptions, chunk: usize) {
    let eager = Table::from_bytes(b.to_vec(), o).unwrap();
    for k in [1usize, 3, 1024] {
        let lazy = Table::from_bytes_chunked(b.to_vec(), o, chunk, k).unwrap();
        assert_eq!(summary(&eager), summary(&lazy), "chunk={chunk} k={k} input={:?}", String::from_utf8_lossy(b));
        let mut out = Vec::new();
        lazy.write_to(&mut out).unwrap();
        assert_eq!(out, eager.to_bytes());
    }
}

fn opts() -> OpenOptions { OpenOptions { delimiter: Some(b','), ..Default::default() } }

#[test]
fn chunk_boundary_cases() {
    let big_field = format!("a,b\n1,\"{}\"\n2,3\n", "x\n\"\"y\r\n".repeat(5000));
    let alt: String = (0..3000).map(|i| format!("{i},\"l1\r\nl2\",{i},\"q\"\"\r\n\"\n")).collect();
    let cases: Vec<Vec<u8>> = vec![
        b"a,b\n1,2\n".to_vec(), b"a,b\r\n1,2\r\n3,4".to_vec(), big_field.into_bytes(), format!("h1,h2,h3,h4\n{alt}").into_bytes(),
        b"a,b\n\"x\ny\",2\n\"z\",3\n".to_vec(), b"a,b\n1,\"unterminated\n2,3\n4,5\n".to_vec(), b"a\"b,c\nd,e\"f\n\"g\"h,i\n".to_vec(),
        b"#c1\n#c2\na,b\n#c3\n#c4\n1,2\n#tail\n#tail2".to_vec(), b"a,b\r1,2\r3,4\n5,6\r\n".to_vec(), b"".to_vec(), b"\n\n\n".to_vec(),
    ];
    for c in &cases {
        for chunk in [1, 2, 3, 5, 7, 16, 64, 1000] {
            check(c, &opts(), chunk);
            check(c, &OpenOptions { comment: Some(b'#'), ..opts() }, chunk);
            check(c, &OpenOptions { backslash: true, ..opts() }, chunk);
            check(c, &OpenOptions { allow: Allow::all(), ..opts() }, chunk);
            check(c, &OpenOptions { quote: None, delimiter: Some(b'\t'), ..opts() }, chunk);
        }
    }
}

fn arb_input() -> impl Strategy<Value = String> {
    proptest::collection::vec(
        prop_oneof![Just(",".to_string()), Just("\"".to_string()), Just("\"\"".to_string()), Just("\n".to_string()), Just("\r\n".to_string()),
            Just("\r".to_string()), Just("\\".to_string()), Just("#".to_string()), Just("\t".to_string()), "[a-zé ]{0,3}"],
        0..120).prop_map(|v| v.concat())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(600))]
    #[test]
    fn lazy_equals_eager(s in arb_input(), chunk in 1usize..40, bs in any::<bool>(), cm in any::<bool>(), tsv in any::<bool>(),
                         bom in any::<bool>(), lenient in any::<bool>(), header in any::<bool>()) {
        let o = OpenOptions { delimiter: Some(if tsv { b'\t' } else { b',' }), backslash: bs && !tsv, comment: if cm { Some(b'#') } else { None },
            quote: if tsv { None } else { Some(b'"') }, tsv_escapes: tsv, header, allow: if lenient { Allow::all() } else { Allow::default() }, ..Default::default() };
        let mut b = if bom { vec![0xEF, 0xBB, 0xBF] } else { vec![] };
        b.extend(s.as_bytes());
        check(&b, &o, chunk);
    }
}

fn write_tmp(bytes: &[u8]) -> tempfile::NamedTempFile {
    let mut f = tempfile::Builder::new().suffix(".csv").tempfile().unwrap();
    f.write_all(bytes).unwrap();
    f.flush().unwrap();
    f
}

fn big_csv(rows: usize) -> Vec<u8> {
    let mut s = String::from("id,name,note\n");
    for i in 0..rows { s.push_str(&format!("{i},name{i},\"multi\nline {i}, with comma\"\n")) }
    s.into_bytes()
}

#[test]
fn first_rows_then_background_index_same_as_eager() {
    let b = big_csv(300_000); // ~12 MB: several background waves
    let f = write_tmp(&b);
    let mut lazy = Table::open_lazy(f.path(), &opts()).unwrap();
    assert!(lazy.nrows() >= 100, "first screen must be available right after open_lazy, got {}", lazy.nrows());
    assert_eq!(lazy.get(0, 1), "name");
    assert_eq!(lazy.get(99, 1), "name98");
    lazy.wait_indexed();
    assert!(!lazy.is_indexing());
    let p = lazy.index_progress();
    assert!(p.done && p.bytes_done == p.bytes_total && p.rows == lazy.nrows());
    let eager = Table::from_bytes(b.clone(), &opts()).unwrap();
    assert_eq!(lazy.nrows(), 300_001);
    assert_eq!(summary(&lazy), summary(&eager));
}

#[test]
fn errors_streamed_while_indexing_and_edits_refused() {
    let mut s = String::from("a,b\n");
    for i in 0..200_000 { s.push_str(&format!("{i},x\n")) }
    s.push_str("1,2,3\n\"bad\"x,1\n");
    let f = write_tmp(s.as_bytes());
    let mut t = Table::open_lazy(f.path(), &opts()).unwrap();
    // structural edits are refused while indexing; cell edits of indexed rows are allowed (overlay), see overlay.rs
    if t.is_indexing() { assert!(t.is_read_only()); assert!(t.insert_row(1).is_err()) }
    t.wait_indexed();
    assert_eq!(t.error_count(), 2);
    assert!(t.errors()[0].to_string().contains("ragged") && t.errors()[1].to_string().contains("text_after_quote"));
}

#[test]
fn invalid_utf8_late_in_file_falls_back_to_lossy_like_eager() {
    let mut b = big_csv(200_000);
    let at = b.len() - 100;
    b[at] = 0xFF;
    let f = write_tmp(&b);
    let mut lazy = Table::open_lazy(f.path(), &opts()).unwrap();
    lazy.wait_indexed();
    let eager = Table::from_bytes(b, &opts()).unwrap();
    assert_eq!(summary(&lazy), summary(&eager));
    assert!(lazy.errors().iter().any(|e| e.to_string().contains("invalid_utf8")));
}

#[test]
fn edit_after_lazy_open_matches_eager() {
    let b = big_csv(50_000);
    let f = write_tmp(&b);
    let mut lazy = Table::open_lazy(f.path(), &opts()).unwrap();
    lazy.wait_indexed();
    let mut eager = Table::from_bytes(b, &opts()).unwrap();
    for t in [&mut lazy, &mut eager] { t.set_value(5, 1, "EDIT").unwrap(); t.delete_row(7).unwrap(); t.sort_by(1, SortKind::Text, true).unwrap(); }
    assert_eq!(summary(&lazy), summary(&eager));
    lazy.undo(); eager.undo();
    assert_eq!(summary(&lazy), summary(&eager));
}

#[test]
fn table_is_send_and_sync() { fn ok<T: Send + Sync>() {} ok::<Table>(); }

#[test]
fn big_crlf_inside_quotes_every_other_field_real_chunks_equal_eager() {
    // ~25 MB, 1 MB real chunks: roughly half the chunk starts fall inside a quoted field (hypothesis B), the rest outside (A).
    let mut s = String::from("id,a,b,c,d\r\n");
    for n in 0..380_000 { s.push_str(&format!("{n},\"line one\r\nline two \"\"q\"\"\",{},\"x\r\ny\r\nz\",plain{n}\r\n", n * 2)) }
    let f = write_tmp(s.as_bytes());
    let mut lazy = Table::open_lazy(f.path(), &opts()).unwrap();
    lazy.wait_indexed();
    let eager = Table::from_bytes(s.into_bytes(), &opts()).unwrap();
    assert_eq!(lazy.nrows(), 380_001);
    assert_eq!(summary(&lazy), summary(&eager));
}

#[test]
fn one_huge_quoted_field_spanning_many_chunks_equal_eager() {
    let s = format!("a,b\n1,\"{}\"\n2,3\n", "line of text, with \"\"escaped\"\" quotes\r\n".repeat(120_000)); // ~4.6 MB field, 1 MB chunks
    let f = write_tmp(s.as_bytes());
    let mut lazy = Table::open_lazy(f.path(), &opts()).unwrap();
    lazy.wait_indexed();
    let eager = Table::from_bytes(s.into_bytes(), &opts()).unwrap();
    assert_eq!(lazy.nrows(), 3);
    assert_eq!(summary(&lazy), summary(&eager));
}
