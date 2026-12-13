use std::process::Command;

#[test]
fn edit_sets_cells_and_keeps_other_bytes() {
    let d = tempfile::tempdir().unwrap();
    let (i, o) = (d.path().join("a.csv"), d.path().join("b.csv"));
    std::fs::write(&i, b"h1,h2\r\n\"1\",\"two\"\r\n3,4\r\n").unwrap();
    let st = Command::new(env!("CARGO_BIN_EXE_csvedit")).args(["edit", i.to_str().unwrap(), "-o", o.to_str().unwrap(), "--set", "2:0=x,y", "--set", "0:1=H=2"]).status().unwrap();
    assert!(st.success());
    assert_eq!(std::fs::read(&o).unwrap(), b"h1,H=2\r\n\"1\",\"two\"\r\n\"x,y\",4\r\n");
}

#[test]
fn edit_refuses_bad_spec_and_errors() {
    let d = tempfile::tempdir().unwrap();
    let i = d.path().join("a.csv");
    std::fs::write(&i, b"a,b\n1,2\n").unwrap();
    let st = Command::new(env!("CARGO_BIN_EXE_csvedit")).args(["edit", i.to_str().unwrap(), "--set", "9:0=x"]).output().unwrap();
    assert_eq!(st.status.code(), Some(2));
}

#[test]
fn convert_output_goes_through_part_and_leaves_no_part() {
    let d = tempfile::tempdir().unwrap();
    let src = d.path().join("a.csv");
    std::fs::write(&src, "a,b\n1,2\n").unwrap();
    let out = d.path().join("o.csv");
    let r = std::process::Command::new(env!("CARGO_BIN_EXE_csvedit")).args(["convert", src.to_str().unwrap(), "-o", out.to_str().unwrap()]).output().unwrap();
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    assert_eq!(std::fs::read_to_string(&out).unwrap(), "a,b\n1,2\n");
    assert!(!d.path().join("o.csv.part").exists());
}
