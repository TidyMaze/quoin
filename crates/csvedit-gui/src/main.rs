use csvedit_gui::{app::App, keymap::Config};
use std::time::Instant;

fn main() {
    let t0 = Instant::now();
    let mut files = vec![];
    let mut cfg_override = (None::<()>, None::<csvedit_gui::keymap::Theme>);
    for a in std::env::args().skip(1) {
        match a.as_str() {
            "--light" => cfg_override.1 = Some(csvedit_gui::keymap::Theme::Light),
            "--dark" => cfg_override.1 = Some(csvedit_gui::keymap::Theme::Dark),
            "-h" | "--help" => { println!("usage: quoin [--light|--dark] [FILE...]\nenv: CSVEDIT_TIMING=1 CSVEDIT_EXIT_AFTER=secs CSVEDIT_AUTOSCROLL=px_per_frame"); return }
            _ => files.push(std::path::PathBuf::from(a)),
        }
    }
    let (mut cfg, err) = Config::load();
    if let Some(t) = cfg_override.1 { cfg.theme = t }
    let icon = {
        let mut r = png::Decoder::new(std::io::Cursor::new(&include_bytes!("../assets/icon-256.png")[..])).read_info().expect("icon");
        let mut buf = vec![0; r.output_buffer_size()];
        let info = r.next_frame(&mut buf).expect("icon frame");
        eframe::egui::IconData { rgba: buf[..info.buffer_size()].to_vec(), width: info.width, height: info.height }
    };
    let opts = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: eframe::egui::ViewportBuilder::default().with_inner_size(std::env::var("CSVEDIT_SIZE").ok().and_then(|v| { let (w, h) = v.split_once('x')?; Some([w.parse().ok()?, h.parse().ok()?]) }).unwrap_or([1360.0, 860.0])).with_title("quoin").with_icon(icon).with_drag_and_drop(true),
        ..Default::default()
    };
    eframe::run_native("quoin", opts, Box::new(move |cc| Ok(Box::new(App::new(cc, files, cfg, err, t0))))).unwrap();
}
