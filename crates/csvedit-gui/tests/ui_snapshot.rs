//! UI snapshot of the grid with column groups (egui_kittest, software-free wgpu render). Update with UPDATE_SNAPSHOTS=1.
use csvedit_core::OpenOptions;
use csvedit_gui::{grid, keymap::Theme, model::Doc, theme::Palette};

fn show(collapsed: bool, name: &str) {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("p.csv");
    std::fs::write(&p, "id,name,city,zip,age\n1,Ann,Paris,75001,30\n2,Bob,Lyon,69001,41\n").unwrap();
    let mut doc = Doc::open(&p, &OpenOptions::default()).unwrap();
    doc.apply_view(Some(1), None, None, Some(vec![("Adresse".into(), vec!["city".into(), "zip".into()])])).unwrap();
    if collapsed { doc.toggle_group(0) }
    let pal = Palette::of(Theme::Dark);
    let mut h = egui_kittest::Harness::builder().with_context_setup(|c| c.set_fonts(csvedit_gui::fonts::definitions(false))).with_size(eframe::egui::vec2(720.0, 200.0)).build_ui(move |ui| {
        let mut out = grid::GridOut::default();
        grid::show(ui, &mut doc, &pal, 8.0, &mut out);
    });
    h.run();
    h.snapshot(name);
}
#[test]
fn grid_with_a_group_band_and_a_frozen_column() { show(false, "grid_group_band") }
#[test]
fn a_collapsed_group_shrinks_to_stubs() { show(true, "grid_group_collapsed") }
