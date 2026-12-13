use csvedit_core::*;

fn dir() -> tempfile::TempDir { tempfile::tempdir().unwrap() }

#[test]
fn path_is_next_to_the_csv() {
    assert_eq!(Sidecar::path_for(std::path::Path::new("/x/a.csv")), std::path::PathBuf::from("/x/a.csv.csvedit.json"));
}

#[test]
fn absent_is_none_and_empty_is_never_written() {
    let d = dir();
    let csv = d.path().join("a.csv");
    std::fs::write(&csv, b"a\n1\n").unwrap();
    assert!(Sidecar::load(&csv).unwrap().is_none());
    Sidecar::default().save(&csv).unwrap();
    assert!(!Sidecar::path_for(&csv).exists());
    assert_eq!(std::fs::read(&csv).unwrap(), b"a\n1\n");
}

#[test]
fn roundtrip_types_locale_key_view_settings() {
    let d = dir();
    let csv = d.path().join("a.csv");
    std::fs::write(&csv, b"amount,ts\n1,2\n").unwrap();
    let mut s = Sidecar::default();
    s.set_type("amount", &TypeSpec { ty: ColType::Float, locale: NumLocale::FR, date: DateFmt::Auto });
    s.set_type("ts", &TypeSpec { ty: ColType::Date, locale: NumLocale::PLAIN, date: DateFmt::Custom("%d.%m.%Y".into()) });
    s.unique_key = vec!["amount".into()];
    s.frozen_cols = 1;
    s.hidden = vec!["ts".into()];
    s.order = vec!["ts".into(), "amount".into()];
    s.groups = vec![ColGroup { name: "money".into(), columns: vec!["amount".into()] }];
    s.save(&csv).unwrap();
    let back = Sidecar::load(&csv).unwrap().unwrap();
    assert_eq!(back, s);
    assert_eq!(back.type_of("amount").unwrap().unwrap().locale, NumLocale::FR);
    assert_eq!(back.type_of("ts").unwrap().unwrap().date, DateFmt::Custom("%d.%m.%Y".into()));
    assert!(back.type_of("nope").is_none());
    assert_eq!(std::fs::read(&csv).unwrap(), b"amount,ts\n1,2\n", "the CSV is never touched");
    assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 2, "no temp file left");
}

#[test]
fn strict_parse_reports_errors_and_the_csv_still_opens() {
    let d = dir();
    let csv = d.path().join("a.csv");
    std::fs::write(&csv, b"a\n1\n").unwrap();
    for bad in ["{", "{\"version\":99}", "{\"version\":1,\"surprise\":1}", "{\"version\":1,\"columns\":[{\"name\":\"a\",\"type\":\"complex\"}]}",
        "{\"version\":1,\"columns\":[{\"name\":\"a\",\"type\":\"float\",\"decimal\":\",\",\"thousands\":\",\"}]}"] {
        std::fs::write(Sidecar::path_for(&csv), bad).unwrap();
        let s = Sidecar::load(&csv);
        let t = Table::open(&csv, &OpenOptions::default());
        assert!(t.is_ok());
        match s { Err(e) => assert!(!e.to_string().is_empty()), Ok(s) => assert!(s.unwrap().type_of("a").unwrap().is_err(), "{bad}") }
    }
}

#[test]
fn clearing_everything_removes_the_file() {
    let d = dir();
    let csv = d.path().join("a.csv");
    std::fs::write(&csv, b"a\n1\n").unwrap();
    let mut s = Sidecar::default();
    s.frozen_cols = 2;
    s.save(&csv).unwrap();
    assert!(Sidecar::path_for(&csv).exists());
    s.frozen_cols = 0;
    s.save(&csv).unwrap();
    assert!(!Sidecar::path_for(&csv).exists());
}
