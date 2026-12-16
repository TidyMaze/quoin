//! T41: the whole app in an egui_kittest Harness (wgpu offscreen): no window, no focus, works with the screen locked.
//! Driven by the same steps as QUOIN_SCRIPT (click:x,y, keys, text:, wait:, sleep:, panel:, sql:, shot:path.png). `exit:` ends the run.
//! Trap (ADR 0033): frames step at 1/60 s. kittest's default step_dt is 1/4 s, which puts a scripted press and release
//! more than egui's 0.8 s click limit apart. Clicks are then silently lost: menus and combo boxes never open, with no error.
//! Guarded by app_headless `a_script_click_is_a_click_headless`.
#![allow(dead_code)]
use eframe::egui;
use egui_kittest::Harness;
use quoin_gui::{app::App, keymap::{Config, Theme}};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The full app on `files`, logical size `w` x `h`, `ppp` pixels per point (2.0 = README shots).
pub fn app(files: &[PathBuf], w: f32, h: f32, ppp: f32, theme: Theme) -> Harness<'static, App> {
    let mut cfg = Config::default();
    cfg.theme = theme;
    let files = files.to_vec();
    Harness::builder().with_size(egui::vec2(w, h)).with_pixels_per_point(ppp).with_step_dt(1.0 / 60.0).wgpu()
        // kittest's built-in check cannot exempt a node and egui_dock's Splitter has no name API: the same check runs in `drive` / `unnamed`
        // with only that splitter exempt (T53, owner 2026-12-16)
        .with_accessibility_check(false)
        // no mouse arrow in the image: a real window shot (screencapture) never shows it
        .with_render_cursor(false)
        .with_theme(if theme == Theme::Dark { egui::Theme::Dark } else { egui::Theme::Light })
        .build_eframe(move |cc| App::new(cc, files, cfg, None, Instant::now()))
}

/// Input widgets with no accessible name (kittest's own check), egui_dock's splitter excepted: third-party, it offers no way to name it (T53).
pub fn unnamed(h: &Harness<'static, App>) -> Vec<String> {
    h.unnamed_widgets().into_iter().filter(|w| !w.starts_with("Splitter ")).collect()
}

/// Run `script` to its end (or until `exit:`), then check that every input widget on screen has an accessible name (T53).
pub fn drive(h: &mut Harness<'static, App>, script: &str, limit: Duration) -> Result<(), String> {
    drive_unchecked(h, script, limit)?;
    let bad = unnamed(h);
    if bad.is_empty() { Ok(()) } else { Err(format!("{} input widget(s) lack an accessible name:\n{}", bad.len(), bad.join("\n"))) }
}

/// Run `script` to its end (or until `exit:`), feeding each step through the app's own script hook. Err after `limit`.
pub fn drive_unchecked(h: &mut Harness<'static, App>, script: &str, limit: Duration) -> Result<(), String> {
    let mut script: String = script.split(';').map(str::trim).take_while(|s| *s != "exit:" && *s != "exit").collect::<Vec<_>>().join(";");
    // end on a settled frame: no open, index or job still running, then a few frames so panel sizes catch up
    script.push_str(";waitjob;wait:5");
    h.state_mut().set_script(&script);
    let t = Instant::now();
    loop {
        let mut raw = h.input().clone();
        let ctx = h.ctx.clone();
        eframe::App::raw_input_hook(h.state_mut(), &ctx, &mut raw);
        *h.input_mut() = raw;
        h.step();
        if let Some(e) = h.state().script_errors().first() { return Err(e.clone()) }
        if h.state().script_idle() { return Ok(()) }
        if t.elapsed() > limit { return Err(format!("script not finished after {} s", limit.as_secs())) }
    }
}

/// A folder named `data` holding `name` with `body` (the side bar shows the folder name: never a temp name).
pub fn data_file(root: &Path, name: &str, body: &str) -> PathBuf {
    let d = root.join("data");
    std::fs::create_dir_all(&d).unwrap();
    let p = d.join(name);
    std::fs::write(&p, body).unwrap();
    p
}
