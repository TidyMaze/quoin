use quoin_gui::{app::App, keymap::Config};
use std::time::Instant;

fn main() {
    let t0 = Instant::now();
    let mut files = vec![];
    let mut cfg_override = (None::<()>, None::<quoin_gui::keymap::Theme>);
    let mut lang_override = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let a = match a.strip_prefix("--lang=") { Some(v) => { lang_override = Some(v.to_string()); continue } None => a };
        match a.as_str() {
            "--lang" => lang_override = args.next(),
            "--light" => cfg_override.1 = Some(quoin_gui::keymap::Theme::Light),
            "--dark" => cfg_override.1 = Some(quoin_gui::keymap::Theme::Dark),
            "-h" | "--help" => { println!("usage: quoin [--light|--dark] [--lang en|fr] [FILE...]\nenv: QUOIN_TIMING=1 QUOIN_EXIT_AFTER=secs QUOIN_AUTOSCROLL=px_per_frame"); return }
            _ => files.push(std::path::PathBuf::from(a)),
        }
    }
    let (mut cfg, err) = Config::load();
    if let Some(t) = cfg_override.1 { cfg.theme = t }
    if let Some(l) = lang_override { match quoin_core::lang::Lang::parse(&l) { Some(l) => cfg.lang = l, None => { eprintln!("quoin: unknown language {l:?} (en|fr)"); std::process::exit(2) } } }
    let icon = {
        let mut r = png::Decoder::new(std::io::Cursor::new(&include_bytes!("../assets/icon-256.png")[..])).read_info().expect("icon");
        let mut buf = vec![0; r.output_buffer_size()];
        let info = r.next_frame(&mut buf).expect("icon frame");
        eframe::egui::IconData { rgba: buf[..info.buffer_size()].to_vec(), width: info.width, height: info.height }
    };
    let background = quoin_gui::script_shot::starts_in_background(std::env::var("QUOIN_SCRIPT").ok().as_deref(), std::env::var("QUOIN_BACKGROUND").ok().as_deref());
    let mut opts = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: eframe::egui::ViewportBuilder::default().with_active(!background).with_inner_size(std::env::var("QUOIN_SIZE").ok().and_then(|v| { let (w, h) = v.split_once('x')?; Some([w.parse().ok()?, h.parse().ok()?]) }).unwrap_or([1360.0, 860.0])).with_title("quoin").with_icon(icon).with_drag_and_drop(true),
        ..Default::default()
    };
    // winit activates the app at launch (activateIgnoringOtherApps): a background run asks it not to, so the person at the machine keeps the keyboard.
    #[cfg(target_os = "macos")]
    if background {
        opts.event_loop_builder = Some(Box::new(|b| { use winit::platform::macos::EventLoopBuilderExtMacOS; b.with_activation_policy(winit::platform::macos::ActivationPolicy::Accessory).with_activate_ignoring_other_apps(false); }));
    }
    eframe::run_native("quoin", opts, Box::new(move |cc| Ok(Box::new(App::new(cc, files, cfg, err, t0))))).unwrap();
}
