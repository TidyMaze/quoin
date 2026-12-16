//! T39 redesign B+C, whole app headless (light and dark), compared by eye with design/redesign/Hybrid*.dc.html. Update with UPDATE_SNAPSHOTS=1.
#[path = "support/headless.rs"]
mod headless;
use quoin_gui::keymap::Theme;
use std::time::Duration;

/// Mockup data: an enumeration status column (pills), a decimal amount, and one bad row (10: an unquoted comma gives 7 fields).
pub const ORDERS: &str = "order_id,date,customer,city,amount,status\n\
10241,2026-11-02,Camille Durand,Lyon,129.90,paid\n10242,2026-11-02,Hugo Martin,Nantes,54.00,paid\n10243,2026-11-03,Léa Bernard,Paris,310.25,refunded\n\
10244,2026-11-03,Nora Petit,Lille,18.50,paid\n10245,2026-11-04,Yanis Robert,Bordeaux,1284.50,pending\n10246,2026-11-04,Inès Richard,Lyon,72.10,paid\n\
10247,2026-11-05,Paul Moreau,Rennes,45.00,paid\n10248,2026-11-05,Sarah Simon,Paris,260.00,pending\n10249,2026-11-06,Adam Laurent,Toulouse,99.99,paid\n\
10250,2026-11-06,Jade Michel,Nice,12.40,paid,extra\n10251,2026-11-07,Louis Garcia,Lyon,530.00,refunded\n";

fn redesign(theme: Theme, name: &str) {
    quoin_core::lang::set_lang(quoin_core::lang::Lang::En);
    let dir = tempfile::tempdir().unwrap();
    // 400 more rows so that status (3 values) is an enumeration (distinct x 100 <= rows) and shows as pills
    let mut body = ORDERS.to_string();
    let (cities, status) = (["Lyon", "Paris", "Nantes", "Lille", "Nice"], ["paid", "pending", "refunded"]);
    for i in 0..400 { body.push_str(&format!("{},2026-11-{:02},Client {i},{},{}.{:02},{}\n", 10252 + i, 8 + i % 20, cities[i % 5], 10 + i % 90, i % 100, status[(i * 7) % 3])) }
    let f = headless::data_file(dir.path(), "orders.csv", &body);
    headless::data_file(dir.path(), "customers.tsv", "id\tname\n1\tAnn\n");
    let mut h = headless::app(&[f], 1440.0, 900.0, 1.0, theme);
    let script = "wait:10;down;down;down;down;right;right;right;right;sql:SELECT city, count(*) AS orders, sum(TRY_CAST(amount AS DOUBLE)) AS total FROM orders GROUP BY city ORDER BY total DESC;sleep:1500;wait:60";
    headless::drive(&mut h, script, Duration::from_secs(120)).unwrap();
    h.snapshot(name);
}

#[test]
fn redesign_whole_app_dark() { redesign(Theme::Dark, "redesign_dark") }
#[test]
fn redesign_whole_app_light() { redesign(Theme::Light, "redesign_light") }
