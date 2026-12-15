//! T34: a scripted `shot:` that cannot be written must never end in exit code 0.
use quoin_gui::script_shot::{exit_decision, write_png, ExitDecision};
use std::time::Duration;

#[test]
fn exit_waits_for_a_pending_shot_then_fails_after_the_limit() {
    let lim = Duration::from_secs(15);
    assert_eq!(exit_decision(false, None, lim), ExitDecision::Now);
    assert_eq!(exit_decision(true, Some(Duration::from_secs(1)), lim), ExitDecision::Wait);
    assert!(matches!(exit_decision(true, Some(Duration::from_secs(16)), lim), ExitDecision::Fail(m) if m.contains("screenshot") && m.contains("locked")));
    // a shot step never reached (no timestamp) still waits rather than exits 0
    assert_eq!(exit_decision(true, None, lim), ExitDecision::Wait);
}

#[test]
fn write_png_writes_a_png_and_reports_an_unwritable_path() {
    let img = eframe::egui::ColorImage::filled([4, 3], eframe::egui::Color32::RED);
    let d = tempfile::tempdir().unwrap();
    let ok = d.path().join("x.png");
    write_png(ok.to_str().unwrap(), &img).unwrap();
    assert_eq!(&std::fs::read(&ok).unwrap()[1..4], b"PNG");
    let bad = d.path().join("no/such/dir/x.png");
    let e = write_png(bad.to_str().unwrap(), &img).unwrap_err();
    assert!(e.contains("x.png"), "{e}");
}
