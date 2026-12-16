//! T41: one scripted run of the whole app, headless, for qa/readme-shots.sh (never opens a window, never takes focus).
//! `QUOIN_HEADLESS_FILE=/abs/file.csv QUOIN_SIZE=1200x520 QUOIN_SCRIPT='down;shot:/abs/out.png' [QUOIN_THEME=light] [QUOIN_PPP=2]
//!  cargo test -p quoin-gui --test readme_shots -- --ignored --exact scripted_run`
#[path = "support/headless.rs"]
mod headless;
use quoin_gui::keymap::Theme;
use std::time::Duration;

#[test]
#[ignore = "driven by qa/readme-shots.sh through environment variables"]
fn scripted_run() {
    let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    let file = var("QUOIN_HEADLESS_FILE").expect("QUOIN_HEADLESS_FILE");
    let (w, h) = var("QUOIN_SIZE").and_then(|v| { let (w, h) = v.split_once('x')?; Some((w.parse().ok()?, h.parse().ok()?)) }).unwrap_or((1200.0, 520.0));
    let ppp = var("QUOIN_PPP").and_then(|v| v.parse().ok()).unwrap_or(2.0);
    let theme = if var("QUOIN_THEME").as_deref() == Some("light") { Theme::Light } else { Theme::Dark };
    let limit = var("QUOIN_LIMIT").and_then(|v| v.parse().ok()).unwrap_or(280);
    let mut harness = headless::app(&[file.into()], w, h, ppp, theme);
    headless::drive(&mut harness, &var("QUOIN_SCRIPT").expect("QUOIN_SCRIPT"), Duration::from_secs(limit)).unwrap();
}
