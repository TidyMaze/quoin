//! T41: whole-app snapshots, headless (egui_kittest + wgpu offscreen). Update with UPDATE_SNAPSHOTS=1.
#[path = "support/headless.rs"]
mod headless;
use quoin_gui::keymap::Theme;
use std::time::Duration;

const CSV: &str = "order_id,customer,city,product,quantity,unit_price\n1000,Ada Almeida,Lyon,Desk lamp,2,19.90\n1001,Bruno Bernard,Porto,Ceramic mug,1,8.50\n1002,Chloé Castro,Gdansk,Wool scarf,3,24.00\n1003,Dmitri Dubois,Bergen,Brass compass,1,42.10\n";

fn whole_app(theme: Theme, name: &str) {
    quoin_core::lang::set_lang(quoin_core::lang::Lang::En);
    let dir = tempfile::tempdir().unwrap();
    let f = headless::data_file(dir.path(), "orders.csv", CSV);
    let mut h = headless::app(&[f], 1200.0, 520.0, 1.0, theme);
    headless::drive(&mut h, "wait:10;down;right;wait:10", Duration::from_secs(60)).unwrap();
    h.snapshot(name);
}

#[test]
fn the_whole_app_renders_headless_in_dark() { whole_app(Theme::Dark, "app_whole_dark") }
#[test]
fn the_whole_app_renders_headless_in_light() { whole_app(Theme::Light, "app_whole_light") }

#[test]
fn a_script_shot_step_writes_a_png_headless() {
    let dir = tempfile::tempdir().unwrap();
    let f = headless::data_file(dir.path(), "orders.csv", CSV);
    let png = dir.path().join("shot.png");
    let mut h = headless::app(&[f], 800.0, 400.0, 2.0, Theme::Dark);
    headless::drive(&mut h, &format!("down;wait:5;shot:{};exit:", png.display()), Duration::from_secs(60)).unwrap();
    let d = std::fs::read(&png).unwrap();
    let (w, hh) = (u32::from_be_bytes(d[16..20].try_into().unwrap()), u32::from_be_bytes(d[20..24].try_into().unwrap()));
    assert_eq!((w, hh), (1600, 800));
}

#[test]
fn a_script_click_is_a_click_headless() {
    // press and release must land within egui's click time (0.8 s of input time), like in the real window at 60 frames a second
    let dir = tempfile::tempdir().unwrap();
    let f = headless::data_file(dir.path(), "orders.csv", CSV);
    let mut h = headless::app(&[f], 1200.0, 520.0, 1.0, Theme::Dark);
    headless::drive(&mut h, "wait:10;click:264,18;wait:5;release:264,18;wait:10", Duration::from_secs(60)).unwrap();
    assert!(eframe::egui::Popup::is_any_open(&h.ctx), "the File menu did not open");
}

#[test]
fn the_status_bar_keeps_its_height_whatever_came_before() {
    // a taller first frame (no file yet, a spinner) used to leave the status bar taller for good: horizontal_centered fills last frame's height
    use egui_kittest::kittest::{NodeT, Queryable};
    let mut centres = vec![];
    for _ in 0..8 {
        let dir = tempfile::tempdir().unwrap();
        let f = headless::data_file(dir.path(), "orders.csv", CSV);
        let mut h = headless::app(&[f], 1200.0, 520.0, 1.0, Theme::Dark);
        headless::drive(&mut h, "wait:10", Duration::from_secs(60)).unwrap();
        let b = h.get_all_by_value("Saved").next().unwrap().accesskit_node().bounding_box().unwrap();
        centres.push((b.y0 + b.y1) / 2.0);
    }
    let want = 520.0 - quoin_gui::theme::layout::STATUS_H as f64 / 2.0;
    assert!(centres.iter().all(|c| (c - want).abs() <= 1.5), "status text centres {centres:?}, want {want}");
}
