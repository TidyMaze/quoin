//! Palette from design/tokens.toml (v1). Status is never colour alone: callers add an icon and a word.
use crate::keymap::Theme;
use eframe::egui::{self, Color32, Visuals};

#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: Color32, pub bg_alt: Color32, pub bg_panel: Color32, pub bg_raised: Color32, pub bg_hover: Color32,
    pub text: Color32, pub dim: Color32, pub grid: Color32, pub border: Color32,
    pub header_bg: Color32, pub header_text: Color32, pub gutter_bg: Color32,
    pub sel_fill: Color32, pub cursor: Color32, pub accent: Color32, pub on_accent: Color32,
    pub error: Color32, pub error_bg: Color32, pub ok: Color32, pub ok_bg: Color32, pub warn: Color32, pub warn_bg: Color32, pub info: Color32, pub info_bg: Color32,
    pub match_fill: Color32,
    // tokens v2 (redesign B+C, ADR 0032)
    pub chip_bg: Color32, pub bottom_bg: Color32, pub border_subtle: Color32, pub accent_bg: Color32,
    pub accent_strong: Color32, pub on_accent_strong: Color32, pub error_line: Color32,
    pub syn_keyword: Color32, pub syn_function: Color32, pub syn_string: Color32, pub syn_comment: Color32,
}
fn h(s: u32) -> Color32 { Color32::from_rgb((s >> 16) as u8, (s >> 8) as u8, s as u8) }
impl Palette {
    /// Values of design/tokens.toml v2 (tests/theme_tokens.rs checks every one).
    pub fn of(t: Theme) -> Palette {
        match t {
            Theme::Dark => Palette {
                bg: h(0x191919), bg_alt: h(0x1d1d1d), bg_panel: h(0x202020), bg_raised: h(0x252525), bg_hover: h(0x2c2c2c),
                text: h(0xe6e6e3), dim: h(0x9b9a97), grid: h(0x2a2a2a), border: h(0x73726e),
                header_bg: h(0x191919), header_text: h(0x9b9a97), gutter_bg: h(0x191919),
                sel_fill: Color32::from_rgba_unmultiplied(0x2f, 0x6f, 0xd0, 90), cursor: h(0x4a9eff), accent: h(0x4a9eff), on_accent: h(0x191919),
                error: h(0xff9b9b), error_bg: h(0x3d1f1f), ok: h(0x6fd39f), ok_bg: h(0x1d3b2c), warn: h(0xf0c45a), warn_bg: h(0x3b3016), info: h(0x8fbfff), info_bg: h(0x1c2f45),
                match_fill: Color32::from_rgba_unmultiplied(0xf0, 0xc4, 0x5a, 60),
                chip_bg: h(0x2a2a2a), bottom_bg: h(0x1d1d1d), border_subtle: h(0x2f2f2f), accent_bg: h(0x1f2a38),
                accent_strong: h(0x2f6fd0), on_accent_strong: h(0xffffff), error_line: h(0xff7b7b),
                syn_keyword: h(0xc39bf0), syn_function: h(0x4a9eff), syn_string: h(0x6fd39f), syn_comment: h(0x9b9a97),
            },
            Theme::Light => Palette {
                bg: h(0xffffff), bg_alt: h(0xfbfbfa), bg_panel: h(0xf7f6f3), bg_raised: h(0xffffff), bg_hover: h(0xeceae7),
                text: h(0x37352f), dim: h(0x6b6a66), grid: h(0xf1f1ef), border: h(0x8a8884),
                header_bg: h(0xffffff), header_text: h(0x6b6a66), gutter_bg: h(0xffffff),
                sel_fill: Color32::from_rgba_unmultiplied(0x1f, 0x6f, 0xc5, 40), cursor: h(0x1d6abf), accent: h(0x1d6abf), on_accent: h(0xffffff),
                error: h(0xa32020), error_bg: h(0xfde8e8), ok: h(0x1d6b45), ok_bg: h(0xdff3e8), warn: h(0x7a5200), warn_bg: h(0xfbf0d9), info: h(0x14508f), info_bg: h(0xe7f0fb),
                match_fill: Color32::from_rgba_unmultiplied(0xff, 0xd0, 0x40, 110),
                chip_bg: h(0xf1f1ef), bottom_bg: h(0xfbfbfa), border_subtle: h(0xe9e9e7), accent_bg: h(0xf2f7fd),
                accent_strong: h(0x1f6fc5), on_accent_strong: h(0xffffff), error_line: h(0xc42b2b),
                syn_keyword: h(0x7a3fb0), syn_function: h(0x1f6fc5), syn_string: h(0x1d6b45), syn_comment: h(0x6b6a66),
            },
        }
    }
    pub fn visuals(t: Theme) -> Visuals {
        let mut v = match t { Theme::Dark => Visuals::dark(), Theme::Light => Visuals::light() };
        let p = Palette::of(t);
        v.panel_fill = p.bg_panel; v.window_fill = p.bg_raised; v.extreme_bg_color = p.bg;
        v.override_text_color = Some(p.text);
        v.selection.bg_fill = p.sel_fill; v.selection.stroke.color = p.accent;
        v.widgets.inactive.bg_fill = p.bg_raised; v.widgets.hovered.bg_fill = p.bg_hover; v.widgets.hovered.weak_bg_fill = p.bg_hover;
        v.widgets.inactive.weak_bg_fill = p.bg_raised;
        // Unchecked checkbox boxes and secondary buttons are drawn with the inactive fill + bg_stroke: give them a 1 px border outline (3:1).
        v.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, p.border);
        v
    }
}

/// A checkbox whose box is always visible (1 px `border` outline): egui's default draws an unchecked box as flat fill, which vanishes on a dark panel.
pub fn check(ui: &mut egui::Ui, on: &mut bool, label: impl Into<egui::WidgetText>) -> egui::Response {
    let border = Palette::of(if ui.visuals().dark_mode { Theme::Dark } else { Theme::Light }).border;
    ui.scope(|ui| {
        let w = &mut ui.visuals_mut().widgets;
        w.inactive.bg_stroke = egui::Stroke::new(1.0, border);
        ui.checkbox(on, label)
    }).inner
}

/// An icon followed by a label. The icon is drawn from the icons-only family: Inter and Plex Mono also have glyphs at some of its private-use
/// codepoints, and the text fonts come first (the SQL menu icon turned into a double arrow).
pub fn icon_label(icon: &str, text: &str) -> egui::text::LayoutJob {
    use egui::{text::{LayoutJob, TextFormat}, Color32, FontFamily, FontId};
    let mut j = LayoutJob::default();
    j.append(icon, 0.0, TextFormat { font_id: FontId::new(13.0, FontFamily::Name("icons".into())), color: Color32::PLACEHOLDER, ..Default::default() });
    j.append(&format!("  {text}"), 0.0, TextFormat { font_id: FontId::proportional(13.0), color: Color32::PLACEHOLDER, ..Default::default() });
    j
}

/// `primary` when `main` is true (it is the panel's one main action right now), else the plain secondary button.
pub fn button_if<'a>(main: bool, label: impl Into<String>, p: &Palette) -> egui::Button<'a> {
    if main { primary(label, p) } else { egui::Button::new(label.into()) }
}

/// The one primary action of a dialog or panel (design/pass-1.md item 5): accent fill, no stroke, strong text. Everything else stays the secondary style.
pub fn primary<'a>(label: impl Into<String>, p: &Palette) -> egui::Button<'a> {
    egui::Button::new(egui::RichText::new(label.into()).color(p.on_accent_strong).strong()).fill(p.accent_strong).stroke(egui::Stroke::NONE).corner_radius(6.0).min_size(egui::vec2(0.0, 28.0))
}

/// Type scale of design/pass-1.md: Small 11, Body 13, Button 13, Heading 16, Monospace 13.
pub fn set_text_styles(style: &mut egui::Style) {
    use egui::{FontFamily as F, FontId, TextStyle as T};
    for (t, size, f) in [(T::Small, 11.0, F::Proportional), (T::Body, 13.0, F::Proportional), (T::Button, 13.0, F::Proportional), (T::Heading, 16.0, F::Proportional), (T::Monospace, 13.0, F::Monospace)] {
        style.text_styles.insert(t, FontId::new(size, f));
    }
}

/// Layout sizes of the redesign B+C (design/tokens.toml [layout] v2, ADR 0032), logical px.
pub mod layout {
    pub const TAB_H: f32 = 34.0;
    pub const STATUS_H: f32 = 28.0;
    pub const SIDEBAR_W: f32 = 240.0;
    /// Below this window width the side bar folds away (design review item 4): the grid keeps the room; files stay in the tabs.
    pub const SIDEBAR_FOLD_W: f32 = 720.0;
    /// Below this width the file header puts Filter / Group / Stats on their own row instead of the right end.
    pub const HEADER_WRAP_W: f32 = 760.0;
    pub const SIDEBAR_ITEM_H: f32 = 30.0;
    pub const SIDEBAR_COL_H: f32 = 26.0;
    pub const HEADER_TITLE: f32 = 24.0;
    pub const CHIP_H: f32 = 24.0;
    pub const BOTTOM_PANEL_H: f32 = 280.0;
    pub const BOTTOM_TAB_H: f32 = 36.0;
}
