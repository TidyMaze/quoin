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

/// Like `run` but without the accessibility assertion (the test above lists every offender at once).
pub fn run_unchecked(theme: Theme, w: f32, h: f32, script: &str) -> (egui_kittest::Harness<'static, quoin_gui::app::App>, tempfile::TempDir) {
    quoin_core::lang::set_lang(quoin_core::lang::Lang::En);
    let dir = tempfile::tempdir().unwrap();
    let f = headless::data_file(dir.path(), "orders.csv", &body());
    let mut hh = headless::app(&[f], w, h, 1.0, theme);
    headless::drive_unchecked(&mut hh, script, Duration::from_secs(120)).unwrap();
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
/// Review item 4 (amended to 1024 x 700, desktop): the header keeps one row when it fits, Filter / Group / Stats on the title's row.
#[test]
fn at_1024_the_header_keeps_one_row() {
    use egui_kittest::kittest::{NodeT, Queryable};
    let (hh, _d) = run(Theme::Light, 1024.0, 700.0, "wait:10");
    let bbox = |n: egui_kittest::Node<'_>| n.accesskit_node().bounding_box().unwrap();
    let chip = hh.query_all(egui_kittest::kittest::by().predicate(|n| n.value().is_some_and(|v| v.contains("409 rows")))).map(|n| bbox(n)).next().expect("rows chip");
    let filter = hh.query_all_by_label("Filter").map(|n| bbox(n)).find(|r| r.y0 > 60.0).expect("Filter button");
    let (cy, fy) = ((chip.y0 + chip.y1) / 2.0, (filter.y0 + filter.y1) / 2.0);
    assert!((cy - fy).abs() < 4.0, "Filter (y {fy}) is not on the chips' row (y {cy})");
    assert!(filter.x0 > chip.x1, "Filter sits left of the chips");
}
#[test]
fn review_1024_light() { shot(Theme::Light, 1024.0, 700.0, SQL_SCRIPT, "review_1024_light") }
#[test]
fn review_900x600_light() { shot(Theme::Light, 900.0, 600.0, SQL_SCRIPT, "review_900x600_light") } // T54 minimum window
/// Bad row in view, cursor on it, SQL tab open next to Problems with a group-by result.
const SQL_SCRIPT: &str = "wait:10;down;down;right;sql:SELECT city, count(*) AS orders, sum(TRY_CAST(amount AS DOUBLE)) AS total FROM orders GROUP BY city ORDER BY total DESC;sleep:1500;wait:60";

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

/// Round 2 item 2: the Problems panel has no lone "x" button (the tab's own close does that job, with its tooltip).
#[test]
fn the_problems_panel_has_no_lone_x_button() {
    use egui_kittest::kittest::Queryable;
    let (hh, _d) = run(Theme::Light, 1440.0, 900.0, "wait:10");
    assert_eq!(hh.query_all_by_label("x").count(), 0, "a lone x button is still in the Problems panel");
}

/// Round 2 item 3: with no file the main area is one flat surface: no empty tab row line, no lighter strip left of the content.
#[test]
fn the_empty_state_is_flat() {
    quoin_core::lang::set_lang(quoin_core::lang::Lang::En);
    let mut hh = headless::app(&[], 1440.0, 900.0, 1.0, Theme::Light);
    for _ in 0..20 { hh.step() }
    let img = hh.render().unwrap();
    let px = |x: u32, y: u32| img.get_pixel(x, y).0;
    let flat = px(900, 300);
    for (x, y, what) in [(252, 400, "strip left of the content"), (252, 200, "strip left of the content"), (900, 53, "tab row line"), (900, 54, "tab row line"), (900, 52, "tab row line")] {
        assert_eq!(px(x, y), flat, "empty state: {what} at ({x},{y})");
    }
}

/// T52: the column menu (right click on a header) toggles "Show as labels"; the mark goes to the sidecar with the column view.
#[test]
fn the_column_menu_marks_a_column_as_labels() {
    use egui_kittest::kittest::Queryable;
    use eframe::egui;
    quoin_core::lang::set_lang(quoin_core::lang::Lang::En);
    let dir = tempfile::tempdir().unwrap();
    let f = headless::data_file(dir.path(), "orders.csv", &body());
    let mut hh = headless::app(&[f.clone()], 1440.0, 900.0, 1.0, Theme::Light);
    headless::drive(&mut hh, "wait:10", Duration::from_secs(60)).unwrap();
    assert!(hh.query_by_label("Show as labels").is_none());
    // the status header (review_bad_row_light.png: "status" at x 804-843, y 188)
    let at = egui::pos2(820.0, 195.0);
    hh.input_mut().events.push(egui::Event::PointerMoved(at));
    hh.step();
    hh.input_mut().events.push(egui::Event::PointerButton { pos: at, button: egui::PointerButton::Secondary, pressed: true, modifiers: egui::Modifiers::NONE });
    hh.step();
    hh.input_mut().events.push(egui::Event::PointerButton { pos: at, button: egui::PointerButton::Secondary, pressed: false, modifiers: egui::Modifiers::NONE });
    for _ in 0..5 { hh.step() }
    hh.get_by_label("Show as labels").click();
    for _ in 0..10 { hh.step() }
    let sc = std::fs::read_to_string(format!("{}.quoin.json", f.display())).expect("sidecar written");
    assert!(sc.contains("\"labels\"") && sc.contains("\"status\""), "sidecar has no labels mark: {sc}");
    hh.snapshot("review_labels_marked_light");
}

/// T53 (owner 2026-12-16): kittest's accessibility check is back on; only egui_dock's splitter (third-party, no name API) is exempt.
/// Every panel state the app shows is checked here; `headless::drive` checks every scripted run too.
#[test]
fn every_input_widget_has_an_accessible_name() {
    let mut bad = vec![];
    for s in [SQL_SCRIPT, "wait:10;panel:stats;wait:20", "wait:10;panel:diff;wait:20", "wait:10;panel:groupby;wait:20", "wait:10;panel:replace;wait:20",
              "wait:10;panel:export;wait:20", "wait:10;panel:settings;wait:20", "wait:10;panel:types;wait:20"] {
        let (hh, _d) = run_unchecked(Theme::Light, 1440.0, 900.0, s);
        for w in headless::unnamed(&hh) { bad.push(format!("{s}: {w}")) }
    }
    // the cell editor open: needs a file without errors (a file with a strict error is read-only)
    quoin_core::lang::set_lang(quoin_core::lang::Lang::En);
    let dir = tempfile::tempdir().unwrap();
    let f = headless::data_file(dir.path(), "orders.csv", &body().replace(",refunded,extra\n", ",refunded\n"));
    let mut hh = headless::app(&[f], 1440.0, 900.0, 1.0, Theme::Light);
    headless::drive_unchecked(&mut hh, "wait:10;down;right;right;right;text:Pa;wait:10", Duration::from_secs(60)).unwrap();
    for w in headless::unnamed(&hh) { bad.push(format!("cell editor: {w}")) }
    assert!(bad.is_empty(), "{} unnamed input widget(s):\n{}", bad.len(), bad.join("\n"));
}

/// T55: the cell editor's text starts exactly where the cell's text was (same 12 px padding, same line): no jump on edit.
#[test]
fn editing_a_cell_does_not_move_its_text() {
    quoin_core::lang::set_lang(quoin_core::lang::Lang::En);
    let dir = tempfile::tempdir().unwrap();
    let f = headless::data_file(dir.path(), "orders.csv", &body().replace(",refunded,extra\n", ",refunded\n"));
    let mut hh = headless::app(&[f], 1440.0, 900.0, 1.0, Theme::Light);
    // cursor on row 1, customer ("Camille Durand"); clean file, no banner: the cell spans x 492-626, y 172-204 (review_cell_editor_light.png)
    headless::drive(&mut hh, "wait:10;right;right;wait:10", Duration::from_secs(60)).unwrap();
    // text pixels: dark and neutral (the accent outline is blue, the caret only appears at the end of the text)
    let ink = |hh: &mut egui_kittest::Harness<'static, quoin_gui::app::App>, xs: std::ops::Range<u32>| {
        let img = hh.render().unwrap();
        let mut pts = vec![];
        for y in 175..202u32 { for x in xs.clone() { let c = img.get_pixel(x, y).0; if c[0] < 120 && c[1] < 120 && c[2] < 120 && c[0].abs_diff(c[2]) < 30 { pts.push((x, y)) } } }
        let x0 = pts.iter().map(|p| p.0).min().expect("no text in the cell");
        // vertical centre of the first letter's columns (away from the caret)
        let ys: Vec<u32> = pts.iter().filter(|p| p.0 < x0 + 6).map(|p| p.1).collect();
        (x0, (ys.iter().min().unwrap() + ys.iter().max().unwrap()) / 2)
    };
    let before = ink(&mut hh, 495..620);
    headless::drive(&mut hh, "f2;wait:10", Duration::from_secs(60)).unwrap();
    let after = ink(&mut hh, 495..620);
    assert!(before.0.abs_diff(after.0) <= 1 && before.1.abs_diff(after.1) <= 1, "text moved on edit: cell (x {}, y {}) -> editor (x {}, y {})", before.0, before.1, after.0, after.1);
    hh.snapshot("review_cell_editor_light");
    // a numeric cell is right-aligned: its editor keeps the text on the right ("129.90", amount spans x 712-792)
    headless::drive(&mut hh, "escape;right;right;wait:10", Duration::from_secs(60)).unwrap();
    let before = ink(&mut hh, 700..800);
    headless::drive(&mut hh, "f2;wait:10", Duration::from_secs(60)).unwrap();
    let after = ink(&mut hh, 700..800);
    assert!(before.0.abs_diff(after.0) <= 1 && before.1.abs_diff(after.1) <= 1, "numeric text moved on edit: cell (x {}, y {}) -> editor (x {}, y {})", before.0, before.1, after.0, after.1);
}
