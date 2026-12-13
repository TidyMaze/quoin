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
            let mut h = egui_kittest::Harness::builder().with_accessibility_check(false).build_ui(move |ui| { ui.label(format!("a{c}b")); ui.label(egui::RichText::new(format!("a{c}b")).monospace()); ui.label(egui::RichText::new(format!("a{c}b")).strong()); });
            h.run();
        });
        if r.is_err() { bad.push(c) }
    }
    assert!(bad.is_empty(), "no glyph for {bad:?}");
}
