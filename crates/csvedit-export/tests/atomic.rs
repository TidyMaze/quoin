use csvedit_export::*;
use std::io::Write;

#[test]
fn stream_goes_through_part_then_renames() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("o.csv");
    std::fs::write(&p, "old").unwrap();
    write_atomic_stream(&p, 0, |w| { w.write_all(b"new")?; assert!(d.path().join("o.csv.part").exists()); assert_eq!(std::fs::read_to_string(&p).unwrap(), "old"); Ok(()) }).unwrap();
    assert_eq!(std::fs::read_to_string(&p).unwrap(), "new");
    assert!(!d.path().join("o.csv.part").exists());
}
#[test]
fn failure_leaves_the_target_untouched_and_no_part() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("o.csv");
    std::fs::write(&p, "old").unwrap();
    let e = write_atomic_stream(&p, 0, |w| { w.write_all(b"half")?; Err(std::io::Error::other("boom")) });
    assert!(e.is_err());
    assert_eq!(std::fs::read_to_string(&p).unwrap(), "old");
    assert!(!d.path().join("o.csv.part").exists());
}
#[test]
fn impossible_size_is_refused_before_writing() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("o.xlsx");
    let r: Result<(), ExportError> = write_atomic(&p, u64::MAX / 2, |_| panic!("must not run"));
    assert!(matches!(r, Err(ExportError::NoSpace { .. })));
    assert!(free_space(d.path()).unwrap() > 0);
}
#[test]
fn xlsx_export_is_atomic_too() {
    struct S;
    impl Source for S { fn header(&self) -> Vec<String> { vec!["a".into()] } fn rows(&self) -> Box<dyn Iterator<Item = Result<Row, ExportError>> + '_> { Box::new(std::iter::once(Ok(vec![Some("1".to_string())]))) } }
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("o.xlsx");
    write_xlsx(&S, &p, "s").unwrap();
    assert!(p.exists() && !d.path().join("o.xlsx.part").exists());
}
