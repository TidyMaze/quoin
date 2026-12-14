//! No tofu: every character of the demo corpus (qa/data columns: accents, Cyrillic, emoji) has a glyph, with the bundled fonts only.
use eframe::egui;

fn missing(system: bool, text: &str) -> Vec<char> {
    let ctx = egui::Context::default();
    ctx.set_fonts(csvedit_gui::fonts::definitions(system));
    let mut out = ctx.run_ui(Default::default(), |_| {});
    out.textures_delta.clear(); // epaint 0.38 panics on a dropped, unapplied TexturesDelta
    let mut bad = vec![];
    for c in text.chars().filter(|c| !c.is_whitespace()) {
        for id in [egui::FontId::monospace(13.0), egui::FontId::proportional(13.0)] {
            if !ctx.fonts_mut(|f| f.has_glyph(&id, c)) { bad.push(c); break }
        }
    }
    bad
}

const CORPUS: &str = "O'Brien Müller Zoë Chloé Ángel Иван plain a,b he said \"hi\", \u{1F600} smile \u{1F44D} \u{2764} é ß ñ";

#[test]
fn bundled_fonts_cover_latin_cyrillic_and_emoji() {
    assert_eq!(missing(false, CORPUS), Vec::<char>::new());
}

/// The real demo file, when it is on disk: every character of its first 64 KB renders (CJK needs the system fonts, so without one only the rest is checked).
#[test]
fn demo_corpus_has_no_tofu() {
    use std::io::Read;
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../qa/data/200mb.csv");
    let Ok(mut f) = std::fs::File::open(p) else { return };
    let mut buf = vec![0u8; 65536];
    let n = f.read(&mut buf).unwrap();
    let text = String::from_utf8_lossy(&buf[..n]).into_owned();
    let have_cjk = ["/System/Library/Fonts/Supplemental/Arial Unicode.ttf", "/System/Library/Fonts/STHeiti Medium.ttc", "/System/Library/Fonts/PingFang.ttc"].iter().any(|p| std::path::Path::new(p).exists());
    let text: String = if have_cjk { text } else { text.chars().filter(|c| (*c as u32) < 0x2E80).collect() };
    let bad: std::collections::BTreeSet<char> = missing(true, &text).into_iter().collect();
    assert!(bad.is_empty(), "tofu for {bad:?}");
}
