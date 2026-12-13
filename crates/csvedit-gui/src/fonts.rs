use eframe::egui;

/// Every font the app uses: egui defaults, system CJK fallbacks (macOS, when `system`), Phosphor icons.
pub fn definitions(system: bool) -> egui::FontDefinitions {
    let mut fonts = egui::FontDefinitions::default();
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
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    fonts
}
