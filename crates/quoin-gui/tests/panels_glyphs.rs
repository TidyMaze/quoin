//! egui 0.38 panics on a character no installed font has: every non-Latin-1 character the panels write must render.
use eframe::egui;

#[test]
fn every_special_character_in_the_panels_has_a_glyph() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/panels");
    let mut chars = std::collections::BTreeSet::new();
    for f in std::fs::read_dir(&dir).unwrap() {
        let p = f.unwrap().path();
        if p.extension().is_none_or(|e| e != "rs") { continue }
        for line in std::fs::read_to_string(&p).unwrap().lines() {
            if line.trim_start().starts_with("//") { continue }
            for c in line.chars() { if (c as u32) > 0xFF { chars.insert(c); } }
        }
    }
    let mut bad = vec![];
    for c in chars {
        let r = std::panic::catch_unwind(|| {
            let mut h = egui_kittest::Harness::builder().with_context_setup(|c| c.set_fonts(quoin_gui::fonts::definitions(false))).with_accessibility_check(false).build_ui(move |ui| { ui.label(format!("a{c}b")); ui.label(egui::RichText::new(format!("a{c}b")).monospace()); ui.label(egui::RichText::new(format!("a{c}b")).strong()); });
            h.run();
        });
        if r.is_err() { bad.push(c) }
    }
    assert!(bad.is_empty(), "no glyph for {bad:?}");
}

#[test]
fn french_thousands_separator_has_a_glyph_and_groups_by_three() {
    use quoin_core::lang::Lang;
    let fr_int = |n: u64| Lang::Fr.int(n);
    assert_eq!(fr_int(0), "0");
    assert_eq!(fr_int(999), "999");
    assert_eq!(fr_int(1000), "1\u{202f}000");
    assert_eq!(fr_int(142_460_000), "142\u{202f}460\u{202f}000");
    let s = fr_int(1_234_567);
    let r = std::panic::catch_unwind(|| {
        let mut h = egui_kittest::Harness::builder().with_context_setup(|c| c.set_fonts(quoin_gui::fonts::definitions(false))).with_accessibility_check(false).build_ui(move |ui| { ui.label(s.clone()); ui.label(egui::RichText::new(s.clone()).monospace()); ui.label(egui::RichText::new(s.clone()).strong()); });
        h.run();
    });
    assert!(r.is_ok(), "U+202F has no glyph in the fonts: use U+00A0");
}
