use eframe::egui;

/// Every font the app uses: egui defaults, system CJK fallbacks (macOS, when `system`), Phosphor icons.
pub fn definitions(system: bool) -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
    // egui's own fonts (Ubuntu-Light, Hack, its emoji fonts) are not used: Inter, IBM Plex Mono and Noto Emoji cover the UI (and the build leaves them out).
    fonts.font_data.clear();
    for v in fonts.families.values_mut() { v.clear() }
    let cands = ["/System/Library/Fonts/Supplemental/Arial Unicode.ttf", "/Library/Fonts/Arial Unicode.ttf", "/System/Library/Fonts/STHeiti Medium.ttc", "/System/Library/Fonts/Hiragino Sans GB.ttc", "/System/Library/Fonts/PingFang.ttc"];
    for (n, p) in cands.iter().enumerate().filter(|_| system) {
        if let Ok(b) = std::fs::read(p) {
            let name = format!("fallback{n}");
            fonts.font_data.insert(name.clone(), std::sync::Arc::new(egui::FontData::from_owned(b)));
            for f in [egui::FontFamily::Monospace, egui::FontFamily::Proportional] { fonts.families.get_mut(&f).unwrap().push(name.clone()) }
        }
    }
    // Noto Emoji (monochrome, SIL OFL, assets/fonts/NotoEmoji-OFL.txt): egui 0.38 ships no emoji font, so an emoji cell would be a tofu box.
    fonts.font_data.insert("noto-emoji".into(), std::sync::Arc::new(egui::FontData::from_static(include_bytes!("../assets/fonts/NotoEmoji-Regular.ttf"))));
    for f in [egui::FontFamily::Monospace, egui::FontFamily::Proportional] { fonts.families.get_mut(&f).unwrap().push("noto-emoji".into()) }
    // Inter (proportional) and IBM Plex Mono (monospace), SIL OFL, assets/fonts/OFL-*.txt: first in their family, the fallbacks and emoji after them.
    fonts.font_data.insert("inter".into(), std::sync::Arc::new(egui::FontData::from_static(include_bytes!("../assets/fonts/Inter-var.ttf"))));
    fonts.font_data.insert("plex-mono".into(), std::sync::Arc::new(egui::FontData::from_static(include_bytes!("../assets/fonts/IBMPlexMono-Regular.ttf"))));
    fonts.families.get_mut(&egui::FontFamily::Proportional).unwrap().insert(0, "inter".into());
    fonts.families.get_mut(&egui::FontFamily::Monospace).unwrap().insert(0, "plex-mono".into());
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    // "icons": Phosphor alone. The text fonts come first in every other family and Inter has glyphs at some of Phosphor's private-use codepoints.
    fonts.families.insert(egui::FontFamily::Name("icons".into()), vec!["phosphor".into()]);
    fonts
}
