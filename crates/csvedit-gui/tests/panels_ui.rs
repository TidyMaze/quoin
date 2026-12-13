//! Snapshots of the panels (egui_kittest, same renderer as ui_snapshot.rs). Update with UPDATE_SNAPSHOTS=1; images reviewed by eye.
use csvedit_core::OpenOptions;
use csvedit_gui::{keymap::{Config, Theme}, model::Doc, panels::{export::ExportPanel, replace::ReplacePanel, settings::SettingsPanel, stats::StatsPanel, typing::TypesPanel, Panel}, theme::Palette};
use eframe::egui;

fn doc() -> Doc {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("orders.csv");
    let mut s = String::from("id,email,amount,status\n");
    for i in 0..400 { s.push_str(&format!("{i},user{i}@old.com,{}.{},{}\n", i % 90, i % 10, ["paid", "refund", "pending"][i % 3])) }
    std::fs::write(&p, s).unwrap();
    let mut d = Doc::open(&p, &OpenOptions::default()).unwrap();
    std::mem::forget(dir);
    d.goto(0, 2, false);
    d
}
fn shot(name: &str, size: egui::Vec2, mut panel: Box<dyn Panel>, mut d: Doc, steps: usize) {
    let pal = Palette::of(Theme::Dark);
    let mut h = egui_kittest::Harness::builder().with_size(size).build_ui(move |ui| { panel.ui(ui, &pal, Some(&mut d)); });
    for _ in 0..steps { h.run(); std::thread::sleep(std::time::Duration::from_millis(15)) }
    h.snapshot(name);
}

#[test]
fn replace_panel_with_a_preview() {
    let d = doc();
    let mut p = ReplacePanel::new();
    p.prefill("@old", "@new");
    p.start_preview(&d);
    shot("panel_replace", egui::vec2(560.0, 520.0), Box::new(p), d, 12);
}
#[test]
fn types_panel_on_the_amount_column() { shot("panel_types", egui::vec2(420.0, 560.0), Box::new(TypesPanel::new()), doc(), 12) }
#[test]
fn stats_panel_with_a_histogram() { shot("panel_stats", egui::vec2(380.0, 620.0), Box::new(StatsPanel::new()), doc(), 25) }
#[test]
fn export_panel_defaults() { shot("panel_export", egui::vec2(560.0, 520.0), Box::new(ExportPanel::new()), doc(), 5) }
#[test]
fn settings_panel_defaults() { shot("panel_settings", egui::vec2(560.0, 620.0), Box::new(SettingsPanel::new(Config::default())), doc(), 3) }
