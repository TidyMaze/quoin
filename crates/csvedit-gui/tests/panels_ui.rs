//! Snapshots of the panels (egui_kittest, same renderer as ui_snapshot.rs). Update with UPDATE_SNAPSHOTS=1; images reviewed by eye.
use csvedit_core::OpenOptions;
use csvedit_gui::{keymap::{Config, Theme}, model::Doc, panels::{diff::DiffPanel, export::ExportPanel, replace::ReplacePanel, settings::SettingsPanel, stats::StatsPanel, typing::TypesPanel, Panel}, theme::Palette};
use eframe::egui;

fn doc(tag: &str) -> Doc {
    // a fixed path: the export panel shows it, a random temp dir would change the snapshot on every run
    let dir = std::path::PathBuf::from(format!("/tmp/quoin_panels_ui_{tag}"));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join("orders.csv");
    let mut s = String::from("id,email,amount,status\n");
    for i in 0..400 { s.push_str(&format!("{i},user{i}@old.com,{}.{},{}\n", i % 90, i % 10, ["paid", "refund", "pending"][i % 3])) }
    std::fs::write(&p, s).unwrap();
    let mut d = Doc::open(&p, &OpenOptions::default()).unwrap();
    d.goto(0, 2, false);
    d
}
fn shot(name: &str, size: egui::Vec2, mut panel: Box<dyn Panel>, mut d: Doc, steps: usize) {
    let pal = Palette::of(Theme::Dark);
    let mut h = egui_kittest::Harness::builder().with_context_setup(|c| c.set_fonts(csvedit_gui::fonts::definitions(false))).with_size(size).build_ui(move |ui| { panel.ui(ui, &pal, Some(&mut d)); });
    for _ in 0..steps { h.run_steps(4); std::thread::sleep(std::time::Duration::from_millis(15)) }
    h.snapshot(name);
}

#[test]
fn replace_panel_with_a_preview() {
    let d = doc("replace");
    let mut p = ReplacePanel::new();
    p.prefill("@old", "@new");
    p.start_preview(&d);
    shot("panel_replace", egui::vec2(560.0, 520.0), Box::new(p), d, 12);
}
#[test]
fn types_panel_on_the_amount_column() { shot("panel_types", egui::vec2(420.0, 560.0), Box::new(TypesPanel::new()), doc("types"), 12) }
#[test]
fn stats_panel_with_a_histogram() { shot("panel_stats", egui::vec2(380.0, 620.0), Box::new(StatsPanel::new()), doc("stats"), 25) }
#[test]
fn export_panel_defaults() { shot("panel_export", egui::vec2(560.0, 520.0), Box::new(ExportPanel::new()), doc("export"), 5) }
#[test]
fn settings_panel_defaults() { shot("panel_settings", egui::vec2(560.0, 620.0), Box::new(SettingsPanel::new(Config::default())), doc("settings"), 3) }

#[test]
fn a_key_pressed_to_bind_an_action_does_not_reach_the_grid() {
    // found in the real app: capturing "down" for an action also moved the grid cursor (the event stayed in the frame's input)
    use std::{cell::Cell, rc::Rc};
    let pal = Palette::of(Theme::Dark);
    let mut panel = SettingsPanel::new(Config::default());
    panel.state_mut().begin_capture(csvedit_gui::keymap::Action::Find);
    let leaked = Rc::new(Cell::new(false));
    let l = leaked.clone();
    let mut d = doc("capture");
    let mut h = egui_kittest::Harness::builder().with_context_setup(|c| c.set_fonts(csvedit_gui::fonts::definitions(false))).with_size(egui::vec2(560.0, 620.0)).build_ui(move |ui| {
        panel.ui(ui, &pal, Some(&mut d));
        if ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Key { pressed: true, .. }))) { l.set(true) }
    });
    h.run_steps(2);
    h.key_press(egui::Key::ArrowDown);
    h.run_steps(2);
    assert!(!leaked.get(), "the captured key was left in the input for the grid");
}

#[test]
fn the_settings_buttons_stay_in_view_in_a_short_panel() {
    use egui_kittest::kittest::Queryable;
    let pal = Palette::of(Theme::Dark);
    let mut panel = SettingsPanel::new(Config::default());
    panel.state_mut().set_theme(Theme::Light); // dirty: both buttons are enabled
    let mut d = doc("settings_short");
    let mut h = egui_kittest::Harness::builder().with_context_setup(|c| c.set_fonts(csvedit_gui::fonts::definitions(false))).with_size(egui::vec2(560.0, 360.0)).build_ui(move |ui| { panel.ui(ui, &pal, Some(&mut d)); });
    h.run_steps(4);
    for label in ["Enregistrer les réglages", "Annuler les changements"] {
        let r = h.get_by_label(label).rect();
        assert!(r.max.y <= 360.0 && r.min.y >= 0.0, "{label} is out of the panel: {r:?}");
    }
}

#[test]
fn the_key_table_shows_at_least_eight_rows_in_a_short_panel() {
    use egui_kittest::kittest::Queryable;
    let pal = Palette::of(Theme::Dark);
    let mut panel = SettingsPanel::new(Config::default());
    let mut d = doc("settings_rows");
    let mut h = egui_kittest::Harness::builder().with_context_setup(|c| c.set_fonts(csvedit_gui::fonts::definitions(false))).with_size(egui::vec2(900.0, 312.0)).build_ui(move |ui| { panel.ui(ui, &pal, Some(&mut d)); });
    h.run_steps(4);
    // the 8th row of the global context
    let r = h.get_by_label("shift+right").rect();
    assert!(r.max.y <= 312.0 - 30.0, "8th key row at {r:?} is hidden or under the button bar");
}

#[test]
fn the_join_panel_asks_for_columns_on_a_big_file() {
    // the 256 MiB threshold lowered so the small fixture counts as big
    unsafe { std::env::set_var("QUOIN_JOIN_PICKER_BYTES", "1") }
    let d = doc("join");
    let mut panel = DiffPanel::new();
    panel.open_join_for_test(d.path().unwrap().to_path_buf(), &["id"]);
    shot("panel_join_picker", egui::vec2(760.0, 460.0), Box::new(panel), d, 8);
    unsafe { std::env::remove_var("QUOIN_JOIN_PICKER_BYTES") }
}
