//! Design review (ui-judge, 2026-12-16): headless shots of the states the mockups show, light and dark.
//! Snapshots in tests/snapshots/review_*.png; update with UPDATE_SNAPSHOTS=1. Never opens a window.
#[path = "support/headless.rs"]
mod headless;
use quoin_gui::keymap::Theme;
use std::time::Duration;

/// Mockup-like orders with the bad row (an unquoted comma: 7 fields) in data row 3, so it is on screen.
pub const ORDERS_BAD3: &str = "order_id,date,customer,city,amount,status\n\
10241,2026-11-02,Camille Durand,Lyon,129.90,paid\n10242,2026-11-02,Hugo Martin,Nantes,54.00,paid\n10243,2026-11-03,Léa Bernard,Paris,310.25,refunded,extra\n\
10244,2026-11-03,Nora Petit,Lille,18.50,paid\n10245,2026-11-04,Yanis Robert,Bordeaux,1284.50,pending\n10246,2026-11-04,Inès Richard,Lyon,72.10,paid\n\
10247,2026-11-05,Paul Moreau,Rennes,45.00,paid\n10248,2026-11-05,Sarah Simon,Paris,260.00,pending\n10249,2026-11-06,Adam Laurent,Toulouse,99.99,paid\n";

fn body() -> String {
    let mut body = ORDERS_BAD3.to_string();
    let (cities, status) = (["Lyon", "Paris", "Nantes", "Lille", "Nice"], ["paid", "pending", "refunded"]);
    for i in 0..400 { body.push_str(&format!("{},2026-11-{:02},Client {i},{},{}.{:02},{}\n", 10250 + i, 8 + i % 20, cities[i % 5], 10 + i % 90, i % 100, status[(i * 7) % 3])) }
    body
}

/// Run `script` on the orders file at `w` x `h` and return the harness (caller snapshots or queries it).
pub fn run(theme: Theme, w: f32, h: f32, script: &str) -> (egui_kittest::Harness<'static, quoin_gui::app::App>, tempfile::TempDir) {
    quoin_core::lang::set_lang(quoin_core::lang::Lang::En);
    let dir = tempfile::tempdir().unwrap();
    let f = headless::data_file(dir.path(), "orders.csv", &body());
    headless::data_file(dir.path(), "customers.tsv", "id\tname\n1\tAnn\n");
    let mut hh = headless::app(&[f], w, h, 1.0, theme);
    headless::drive(&mut hh, script, Duration::from_secs(120)).unwrap();
    (hh, dir)
}

fn shot(theme: Theme, w: f32, h: f32, script: &str, name: &str) {
    let (mut hh, _d) = run(theme, w, h, script);
    hh.snapshot(name);
}

#[test]
fn review_bad_row_light() { shot(Theme::Light, 1440.0, 900.0, "wait:10;down;down;right;wait:10", "review_bad_row_light") }
#[test]
fn review_bad_row_dark() { shot(Theme::Dark, 1440.0, 900.0, "wait:10;down;down;right;wait:10", "review_bad_row_dark") }
#[test]
fn review_stats_dark() { shot(Theme::Dark, 1440.0, 900.0, "wait:10;down;right;right;right;right;panel:stats;wait:30", "review_stats_dark") }
#[test]
fn review_compare_dark() { shot(Theme::Dark, 1440.0, 900.0, "wait:10;panel:diff;wait:30", "review_compare_dark") }
#[test]
fn review_narrow_360_light() { shot(Theme::Light, 360.0, 780.0, "wait:10;down;wait:10", "review_narrow_360_light") }
#[test]
fn review_narrow_375_light() { shot(Theme::Light, 375.0, 812.0, "wait:10;down;wait:10", "review_narrow_375_light") }

/// Review item 4: at phone widths nothing covers the grid or the status bar, the side bar folds away,
/// and Filter / Group / Stats stay on screen.
fn narrow_layout_holds(w: f32, h: f32) {
    use egui_kittest::kittest::{by, NodeT, Queryable};
    let (hh, _d) = run(Theme::Light, w, h, "wait:10;down;wait:10");
    let bbox = |n: egui_kittest::Node<'_>| n.accesskit_node().bounding_box().unwrap();
    assert!(hh.query_by_label("Columns").is_none() && hh.query_by_value("Columns").is_none(), "{w} px: the side bar should fold away");
    for b in ["Filter", "Group", "Stats"] {
        // the menu bar also has a "Group" menu: the header button is the one below the menu and tab rows
        let r = hh.query_all_by_label(b).map(|n| bbox(n)).find(|r| r.y0 > 60.0).unwrap_or_else(|| panic!("{w} px: no {b} button in the file header"));
        assert!(r.x0 >= 0.0 && r.x1 <= w as f64, "{w} px: {b} is off screen at {r:?}");
    }
    // every menu stays reachable: the menu bar wraps instead of running off the right edge
    for m in ["File", "SQL", "Help"] {
        let r = hh.query_all(by().predicate(|n| n.label().is_some_and(|l| l.ends_with(m)) || n.value().is_some_and(|l| l.ends_with(m)))).map(|n| bbox(n)).find(|r| r.y0 < 120.0).unwrap_or_else(|| panic!("{w} px: no {m} menu"));
        assert!(r.x1 <= w as f64, "{w} px: the {m} menu is off screen at {r:?}");
    }
    // chips keep their text on one line (they move to the next row rather than squeeze to one letter per line)
    let chip = hh.query_all(by().predicate(|n| n.value().is_some_and(|v| v.contains("utf-8")) || n.label().is_some_and(|v| v.contains("utf-8")))).map(|n| bbox(n)).next().expect("encoding chip");
    assert!(chip.y1 - chip.y0 < 30.0, "{w} px: the encoding chip wraps: {chip:?}");
    assert!(chip.x1 <= w as f64, "{w} px: the encoding chip runs off screen: {chip:?}");
    // status bar texts never overlap one another
    let status_top = (h - quoin_gui::theme::layout::STATUS_H) as f64;
    let mut boxes: Vec<_> = hh.query_all(by().predicate(|n| n.bounding_box().is_some_and(|b| b.y0 >= status_top - 1.0) && n.role() == eframe::egui::accesskit::Role::Label))
        .map(|n| bbox(n)).collect();
    boxes.sort_by(|a, b| a.x0.total_cmp(&b.x0));
    boxes.dedup_by(|a, b| (a.x0 - b.x0).abs() < 1.0 && (a.x1 - b.x1).abs() < 1.0); // a label and its text node share one box
    assert!(boxes.len() >= 2, "{w} px: status bar texts not found");
    for p in boxes.windows(2) { assert!(p[0].x1 <= p[1].x0 + 0.5, "{w} px: status bar texts overlap: {:?} and {:?}", p[0], p[1]) }
    assert!(boxes.iter().all(|b| b.x1 <= w as f64), "{w} px: a status text runs off screen: {boxes:?}");
}
#[test]
fn narrow_360_keeps_grid_header_and_status_readable() { narrow_layout_holds(360.0, 780.0) }
#[test]
fn narrow_375_keeps_grid_header_and_status_readable() { narrow_layout_holds(375.0, 812.0) }

fn empty(theme: Theme, name: &str) {
    quoin_core::lang::set_lang(quoin_core::lang::Lang::En);
    let mut hh = headless::app(&[], 1440.0, 900.0, 1.0, theme);
    for _ in 0..20 { hh.step() }
    hh.snapshot(name);
}
#[test]
fn review_empty_light() { empty(Theme::Light, "review_empty_light") }
#[test]
fn review_empty_dark() { empty(Theme::Dark, "review_empty_dark") }

/// Review item 5: Tab reaches the file header's Filter button, and the focused control shows a 2 px accent ring.
#[test]
fn tab_reaches_filter_and_shows_a_focus_ring() {
    use egui_kittest::kittest::{by, NodeT, Queryable};
    let (mut hh, _d) = run(Theme::Light, 1440.0, 900.0, "wait:10");
    let focused = |hh: &egui_kittest::Harness<'static, quoin_gui::app::App>| hh.query_all(by().predicate(|n| n.is_focused())).next().map(|n| (n.accesskit_node().label().unwrap_or_default(), n.accesskit_node().bounding_box().unwrap()));
    let mut at = None;
    for _ in 0..60 {
        hh.key_press(eframe::egui::Key::Tab); hh.step(); hh.step();
        if let Some((l, r)) = focused(&hh) { if l == "Filter" && r.y0 > 60.0 { at = Some(r); break } }
    }
    let r = at.expect("Tab never reaches the header's Filter button");
    let img = hh.render().unwrap();
    let accent = quoin_gui::theme::Palette::of(Theme::Light).accent;
    // a ring: accent pixels on the line just above the button and none there when it is not focused
    let ring = |img: &eframe::egui::ColorImage| ((r.x0 as usize)..(r.x1 as usize)).filter(|&x| (1..=4).any(|d| { let c = img[(x, r.y0 as usize - d)]; c.r().abs_diff(accent.r()) < 24 && c.g().abs_diff(accent.g()) < 24 && c.b().abs_diff(accent.b()) < 24 })).count();
    let n = ring(&eframe::egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw()));
    assert!(n as f64 >= (r.x1 - r.x0) * 0.6, "no focus ring above the focused Filter button ({n} accent pixels over {} px)", r.x1 - r.x0);
    hh.snapshot("review_focus_filter_light");
}

/// Review item 3: the Problems tab lists the problem with its count badge; a click on it brings the bad row into view.
fn problems_jump(theme: Theme, name: &str) {
    use egui_kittest::kittest::Queryable;
    quoin_core::lang::set_lang(quoin_core::lang::Lang::En);
    let dir = tempfile::tempdir().unwrap();
    // the bad row far below the first screen: data row 300
    let mut lines: Vec<String> = body().replace(",refunded,extra\n", ",refunded\n").lines().map(str::to_string).collect();
    lines[300].push_str(",extra");
    let f = headless::data_file(dir.path(), "orders.csv", &(lines.join("\n") + "\n"));
    let mut hh = headless::app(&[f], 1440.0, 900.0, 1.0, theme);
    headless::drive(&mut hh, "wait:10", Duration::from_secs(60)).unwrap();
    assert!(hh.query_all_by_value("Row 300 · order_id").next().is_none(), "the cursor starts on the first row");
    let line = hh.query_all(egui_kittest::kittest::by().predicate(|n| n.value().is_some_and(|v| v.starts_with("301:1: ragged:")))).next().expect("the problem line for row 301 (data row 300)");
    line.click();
    headless::drive(&mut hh, "wait:20", Duration::from_secs(60)).unwrap();
    assert!(hh.query_all_by_value("Row 300 · order_id").next().is_some(), "the click did not move the cursor to the bad row");
    hh.snapshot(name);
}
#[test]
fn review_problems_jump_light() { problems_jump(Theme::Light, "review_problems_jump_light") }
#[test]
fn review_problems_jump_dark() { problems_jump(Theme::Dark, "review_problems_jump_dark") }
