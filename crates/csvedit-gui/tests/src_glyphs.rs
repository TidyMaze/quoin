//! egui 0.38 panics on a character no installed font has, and the app installs only Inter, IBM Plex Mono, Noto Emoji and the system CJK fonts:
//! every non-Latin-1 character written in any source file (raw or as a \u{..} escape) must have a glyph in both families, or the UI can panic.
use eframe::egui;

fn collect(dir: &std::path::Path, out: &mut std::collections::BTreeSet<char>) {
    for f in std::fs::read_dir(dir).unwrap() {
        let p = f.unwrap().path();
        if p.is_dir() { collect(&p, out); continue }
        if p.extension().is_none_or(|e| e != "rs") { continue }
        for line in std::fs::read_to_string(&p).unwrap().lines() {
            let t = line.trim_start();
            if t.starts_with("//") { continue }
            let code = line.split(" // ").next().unwrap_or(line);
            for c in code.chars() { if (c as u32) > 0xFF { out.insert(c); } }
            let mut rest = code;
            while let Some(i) = rest.find("\\u{") {
                rest = &rest[i + 3..];
                if let Some(j) = rest.find('}') { if let Some(c) = u32::from_str_radix(&rest[..j], 16).ok().and_then(char::from_u32) { if (c as u32) > 0xFF { out.insert(c); } } }
            }
        }
    }
}

#[test]
fn every_special_character_in_the_sources_has_a_glyph_in_both_families() {
    let mut chars = std::collections::BTreeSet::new();
    collect(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut chars);
    // Private-use characters are Phosphor icons, drawn from the icons family.
    chars.retain(|c| !(0xE000..=0xF8FF).contains(&(*c as u32)));
    let ctx = egui::Context::default();
    ctx.set_fonts(csvedit_gui::fonts::definitions(false));
    let mut out = ctx.run_ui(Default::default(), |_| {});
    out.textures_delta.clear();
    let bad: Vec<String> = chars.iter().filter(|c| [egui::FontId::proportional(13.0), egui::FontId::monospace(13.0)].iter().any(|id| !ctx.fonts_mut(|f| f.has_glyph(id, **c)))).map(|c| format!("{c} U+{:04X}", *c as u32)).collect();
    assert!(bad.is_empty(), "no glyph: {bad:?}");
}
