//! Every id a panel passes to `tp(...)` has a French text (a missing one would show its raw id in the UI).
use quoin_gui::i18n::{lookup, Lang};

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
        for c in re.captures_iter(&s).chain(re2.captures_iter(&s)) { n += 1; let k = &c[1]; if lookup(Lang::Fr, k).is_none() || lookup(Lang::En, k).is_none() { missing.push(format!("{}: {k}", p.file_name().unwrap().to_string_lossy())) } }
    }
    assert!(n > 100, "scanned {n} ids");
    missing.sort();
    missing.dedup();
    assert!(missing.is_empty(), "no French text for: {missing:#?}");
}

/// A user-facing sentence written straight into an error `Display` (`write!(f, "two words ...")`) bypasses `tp()`, so the first test cannot see it
/// (the English "rows is above the in-memory limit" reached the French UI that way). Panel sources must build such texts with tp/tf.
fn english_display_literals(src: &str) -> Vec<String> {
    let re = regex::Regex::new(r#"write!\(f, "([^"{}]*[a-z]+ [a-z]+[^"]*)""#).unwrap();
    re.captures_iter(src).map(|c| c[1].to_string()).collect()
}

#[test]
fn the_scan_flags_a_literal_sentence_in_a_display() {
    assert_eq!(english_display_literals(r#"x => write!(f, "pick at least one key column"),"#), vec!["pick at least one key column"]);
    assert!(english_display_literals(r#"x => write!(f, "{}", tp("diff.err.nokey")),"#).is_empty());
}

#[test]
fn no_panel_display_writes_a_literal_sentence() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/panels");
    let mut bad = vec![];
    for f in std::fs::read_dir(&dir).unwrap() {
        let p = f.unwrap().path();
        if p.extension().is_none_or(|e| e != "rs") { continue }
        for t in english_display_literals(&std::fs::read_to_string(&p).unwrap()) { bad.push(format!("{}: {t}", p.file_name().unwrap().to_string_lossy())) }
    }
    assert!(bad.is_empty(), "untranslated Display texts: {bad:#?}");
}

#[test]
fn every_action_has_a_french_label_that_differs_from_the_english_one() {
    use quoin_gui::keymap::Action;
    quoin_core::lang::set_thread_lang(Some(Lang::Fr));
    let bad: Vec<_> = Action::ALL.iter().chain([&Action::None]).filter(|a| a.label() == a.label_en() || a.label().is_empty()).map(|a| a.name()).collect();
    assert!(bad.is_empty(), "actions still labelled in English: {bad:?}");
}

#[test]
fn no_panel_passes_a_raw_count_to_a_french_text() {
    // counts are written with `i18n::int` (groups of three, narrow no-break space), never `n.to_string()`
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/panels");
    let mut bad = vec![];
    for f in std::fs::read_dir(&dir).unwrap() {
        let p = f.unwrap().path();
        if p.extension().is_none_or(|e| e != "rs") { continue }
        for (i, l) in std::fs::read_to_string(&p).unwrap().lines().enumerate() {
            if l.contains("(\"n\", ") && l.contains(".to_string())") && !l.contains("i18n::int") { bad.push(format!("{}:{}", p.file_name().unwrap().to_string_lossy(), i + 1)) }
        }
    }
    assert!(bad.is_empty(), "raw counts in French texts: {bad:?}");
}

#[test]
fn status_bar_messages_are_french() {
    quoin_core::lang::set_thread_lang(Some(Lang::Fr));
    // no English literal goes to the status bar from the app shell
    let src = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/app.rs")).unwrap();
    let re = regex::Regex::new(r#"set_status\("([^"]*)"\)"#).unwrap();
    let en = regex::Regex::new(r"\b(the|is|to|on|my|will|nothing|changed|missing|kept|saving|overwrite|undo|redo)\b").unwrap();
    let english: Vec<_> = re.captures_iter(&src).map(|c| c[1].to_string()).filter(|s| en.is_match(s)).collect();
    assert!(english.is_empty(), "English status literals: {english:?}");
    // and every error shown in the status bar has a French text
    use quoin_gui::model::GuiError;
    for e in [GuiError::NeedPath, GuiError::Filtered, GuiError::Busy, GuiError::Regex("x".into()), GuiError::Edit(quoin_core::EditError::ReadOnly(0)), GuiError::Edit(quoin_core::EditError::ReadOnly(3)), GuiError::Edit(quoin_core::EditError::DiskChanged)] {
        assert_ne!(e.text(), e.to_string(), "{e:?} has no French text");
    }
}
