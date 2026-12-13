//! Every id a panel passes to `tp(...)` has a French text (a missing one would show its raw id in the UI).
use csvedit_gui::panels::i18n_panels::tp;

#[test]
fn every_panel_string_id_is_translated() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/panels");
    let re = regex::Regex::new(r#"(?:\btp|\btf)\("([a-z_.]+)""#).unwrap();
    let re2 = regex::Regex::new(r#""((?:type|agg|diff|export|stats|replace|types|settings|groupby|panel|job)\.[a-z_.]+)""#).unwrap();
    let mut missing = vec![];
    let mut n = 0;
    for f in std::fs::read_dir(&dir).unwrap() {
        let p = f.unwrap().path();
        if p.file_name().unwrap() == "i18n_panels.rs" || p.extension().is_none_or(|e| e != "rs") { continue }
        let s = std::fs::read_to_string(&p).unwrap();
        for c in re.captures_iter(&s).chain(re2.captures_iter(&s)) { n += 1; let k = &c[1]; if tp(k) == k { missing.push(format!("{}: {k}", p.file_name().unwrap().to_string_lossy())) } }
    }
    assert!(n > 100, "scanned {n} ids");
    missing.sort();
    missing.dedup();
    assert!(missing.is_empty(), "no French text for: {missing:#?}");
}
