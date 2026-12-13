//! WCAG contrast of every palette colour the panels use for text (dim, ok, warn, error, accent, text) on every surface
//! they sit on. Thresholds are those of design/check_contrast.py (text 4.5). A failure is reported, never loosened.
use csvedit_gui::{keymap::Theme, theme::Palette};
use eframe::egui::Color32;

fn lin(c: u8) -> f64 { let x = c as f64 / 255.0; if x <= 0.03928 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) } }
fn lum(c: Color32) -> f64 { 0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b()) }
fn ratio(a: Color32, b: Color32) -> f64 { let (x, y) = (lum(a), lum(b)); let (hi, lo) = if x > y { (x, y) } else { (y, x) }; (hi + 0.05) / (lo + 0.05) }

#[test]
fn panel_text_colours_reach_4_5_on_every_panel_surface() {
    let mut bad = vec![];
    for (tn, t) in [("dark", Theme::Dark), ("light", Theme::Light)] {
        let p = Palette::of(t);
        let fg = [("text", p.text), ("dim", p.dim), ("ok", p.ok), ("warn", p.warn), ("error", p.error), ("accent", p.accent)];
        let bgs = [("bg", p.bg), ("bg_panel", p.bg_panel), ("bg_raised", p.bg_raised), ("bg_hover", p.bg_hover)];
        for (fname, f) in fg { for (bname, b) in bgs { let r = ratio(f, b); if r < 4.5 { bad.push(format!("{tn} {fname} on {bname}: {r:.2}")) } } }
        for (fname, f, bname, b) in [("error", p.error, "error_bg", p.error_bg), ("ok", p.ok, "ok_bg", p.ok_bg), ("warn", p.warn, "warn_bg", p.warn_bg), ("on_accent", p.on_accent, "accent", p.accent)] {
            let r = ratio(f, b); if r < 4.5 { bad.push(format!("{tn} {fname} on {bname}: {r:.2}")) }
        }
        let r = ratio(p.border, p.bg_panel); if r < 3.0 { bad.push(format!("{tn} border on bg_panel: {r:.2} (ui 3.0)")) }
    }
    assert!(bad.is_empty(), "contrast failures: {bad:#?}");
}

/// The histogram bars are filled with the accent colour on the plot background (egui's `extreme_bg_color`): a graphic needs 3.0 (design/check_contrast.py "ui").
#[test]
fn histogram_bars_reach_3_on_the_plot_background_and_on_the_panel() {
    let mut bad = vec![];
    for (tn, t) in [("dark", Theme::Dark), ("light", Theme::Light)] {
        let p = Palette::of(t);
        let plot_bg = Palette::visuals(t).extreme_bg_color;
        for (bname, b) in [("plot background", plot_bg), ("bg_panel", p.bg_panel)] {
            let r = ratio(p.accent, b);
            if r < 3.0 { bad.push(format!("{tn} bar (accent) on {bname}: {r:.2}")) }
        }
    }
    assert!(bad.is_empty(), "contrast failures: {bad:#?}");
}

/// Unchecked checkboxes and secondary buttons draw their box / frame with `widgets.inactive` (fill + bg_stroke): the outline must be a visible
/// 1 px line at 3:1 against the panel and the window, otherwise they vanish (seen on the dark theme).
#[test]
fn inactive_widget_outline_is_visible_at_3_to_1_in_both_themes() {
    let mut bad = vec![];
    for (tn, t) in [("dark", Theme::Dark), ("light", Theme::Light)] {
        let v = Palette::visuals(t);
        let s = v.widgets.inactive.bg_stroke;
        if s.width < 1.0 { bad.push(format!("{tn}: inactive bg_stroke width {}", s.width)); continue }
        for (bname, b) in [("panel", v.panel_fill), ("window", v.window_fill)] {
            let r = ratio(s.color, b); if r < 3.0 { bad.push(format!("{tn} outline on {bname}: {r:.2}")) }
        }
    }
    assert!(bad.is_empty(), "outline failures: {bad:#?}");
}
