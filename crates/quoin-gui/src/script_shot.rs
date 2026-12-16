//! Scripted screenshots (`QUOIN_SCRIPT=...;shot:path.png;...;exit:`): the PNG arrives from the window system some frames after the
//! request, so `exit:` waits for it, and a shot that cannot be taken or written ends the process with a message and code 1, never 0.
use eframe::egui::ColorImage;
use std::time::Duration;

#[derive(Debug, PartialEq, Eq)]
pub enum ExitDecision { Now, Wait, Fail(String) }

/// What `exit:` does: leave now, keep running one more frame (a shot is still pending), or give up because the shot never came.
/// `since` = time since the `shot:` step ran (None: not known yet).
pub fn exit_decision(shot_pending: bool, since: Option<Duration>, limit: Duration) -> ExitDecision {
    if !shot_pending { return ExitDecision::Now }
    match since {
        Some(s) if s > limit => ExitDecision::Fail(format!("screenshot not delivered after {} s (the window system gave no image: locked screen or hidden window?)", limit.as_secs())),
        _ => ExitDecision::Wait,
    }
}

/// Whether the app starts without activating itself (no keyboard focus, not brought to the front): a scripted run
/// (`QUOIN_SCRIPT`, screenshots and tests) or `QUOIN_BACKGROUND=1`. A plain launch activates as usual (owner 2026-12-16).
pub fn starts_in_background(script: Option<&str>, background: Option<&str>) -> bool {
    script.is_some_and(|s| !s.trim().is_empty()) || background.is_some_and(|b| b == "1")
}

/// QUOIN_SCRIPT text -> steps (`;`-separated, trimmed, empty ones dropped).
pub fn parse(script: &str) -> std::collections::VecDeque<String> { script.split(';').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect() }

pub fn write_png(path: &str, img: &ColorImage) -> Result<(), String> {
    let f = std::fs::File::create(path).map_err(|e| format!("screenshot {path}: {e}"))?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(f), img.width() as u32, img.height() as u32);
    enc.set_color(png::ColorType::Rgba); enc.set_depth(png::BitDepth::Eight);
    let mut w = enc.write_header().map_err(|e| format!("screenshot {path}: {e}"))?;
    let px: Vec<u8> = img.pixels().iter().flat_map(|c| c.to_array()).collect();
    w.write_image_data(&px).map_err(|e| format!("screenshot {path}: {e}"))?;
    w.finish().map_err(|e| format!("screenshot {path}: {e}"))
}
