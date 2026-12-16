//! The GUI palette (theme.rs) is design/tokens.toml: every palette colour equals its token, light and dark (T39, ADR 0032).
//! A token change without the matching theme.rs change (or the reverse) fails here.
use eframe::egui::Color32;
use quoin_gui::{keymap::Theme, theme::Palette};

fn hex(c: Color32) -> String { format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b()) }

#[test]
fn every_palette_colour_is_its_token_in_both_themes() {
    let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../design/tokens.toml")).unwrap();
    let doc: toml::Table = src.parse().unwrap();
    let mut bad = vec![];
    for (name, th) in [("dark", Theme::Dark), ("light", Theme::Light)] {
        let tok = doc["color"][name].as_table().unwrap();
        let p = Palette::of(th);
        let pairs = [
            ("bg_app", p.bg), ("bg_row_alt", p.bg_alt), ("bg_panel", p.bg_panel), ("bg_raised", p.bg_raised), ("bg_hover", p.bg_hover),
            ("bg_chip", p.chip_bg), ("bg_bottom", p.bottom_bg), ("grid_line", p.grid), ("border", p.border), ("border_subtle", p.border_subtle),
            ("fg", p.text), ("fg_muted", p.dim), ("accent", p.accent), ("accent", p.cursor), ("accent_bg", p.accent_bg), ("on_accent", p.on_accent),
            ("accent_strong", p.accent_strong), ("on_accent_strong", p.on_accent_strong),
            ("strict", p.ok), ("strict_bg", p.ok_bg), ("warning", p.warn), ("warning_bg", p.warn_bg), ("error", p.error), ("error_bg", p.error_bg),
            ("error_line", p.error_line), ("info", p.info), ("info_bg", p.info_bg),
            ("syntax_keyword", p.syn_keyword), ("syntax_function", p.syn_function), ("syntax_string", p.syn_string), ("syntax_comment", p.syn_comment),
        ];
        for (k, c) in pairs {
            let want = tok.get(k).and_then(|v| v.as_str()).unwrap_or("missing");
            if hex(c) != want { bad.push(format!("{name} {k}: theme.rs {} != tokens {want}", hex(c))) }
        }
    }
    assert!(bad.is_empty(), "palette drifted from tokens.toml: {bad:#?}");
}

/// Sizes of the redesign layout come from tokens.toml [layout] v2 (ADR 0032).
#[test]
fn layout_sizes_are_the_layout_tokens() {
    use quoin_gui::theme::layout as l;
    let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../design/tokens.toml")).unwrap();
    let doc: toml::Table = src.parse().unwrap();
    let t = doc["layout"].as_table().unwrap();
    let n = |k: &str| t[k].as_integer().unwrap() as f32;
    assert_eq!(quoin_gui::grid::ROW_H, n("grid_row_v2"), "32 px rows (owner approved the mockup)");
    for (k, v) in [("tab_h", l::TAB_H), ("status_h", l::STATUS_H), ("sidebar_w", l::SIDEBAR_W), ("sidebar_item_h", l::SIDEBAR_ITEM_H), ("sidebar_col_h", l::SIDEBAR_COL_H),
                   ("header_title", l::HEADER_TITLE), ("chip_h", l::CHIP_H), ("bottom_panel_h", l::BOTTOM_PANEL_H), ("bottom_tab_h", l::BOTTOM_TAB_H)] {
        assert_eq!(v, n(k), "{k}");
    }
}
