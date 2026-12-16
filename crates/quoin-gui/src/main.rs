use quoin_gui::{app::App, keymap::Config};
use std::time::Instant;

fn main() {
    let t0 = Instant::now();
    let args = match quoin_gui::cli::parse(std::env::args().skip(1)) {
        quoin_gui::cli::Parsed::Run(a) => a,
        quoin_gui::cli::Parsed::Help => { println!("{}", quoin_gui::cli::USAGE); return }
        quoin_gui::cli::Parsed::Error(msg, code) => { eprintln!("{msg}"); std::process::exit(code) }
    };
    let files = args.files;
    let (mut cfg, err) = Config::load();
    if let Some(t) = args.theme { cfg.theme = t }
    if let Some(l) = args.lang { cfg.lang = l }
    let icon = {
        let mut r = png::Decoder::new(std::io::Cursor::new(&include_bytes!("../assets/icon-256.png")[..])).read_info().expect("icon");
        let mut buf = vec![0; r.output_buffer_size()];
        let info = r.next_frame(&mut buf).expect("icon frame");
        eframe::egui::IconData { rgba: buf[..info.buffer_size()].to_vec(), width: info.width, height: info.height }
    };
    let background = quoin_gui::script_shot::starts_in_background(std::env::var("QUOIN_SCRIPT").ok().as_deref(), std::env::var("QUOIN_BACKGROUND").ok().as_deref());
    let mut opts = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: quoin_gui::app::base_viewport().with_active(!background).with_inner_size(std::env::var("QUOIN_SIZE").ok().and_then(|v| { let (w, h) = v.split_once('x')?; Some([w.parse().ok()?, h.parse().ok()?]) }).unwrap_or([1360.0, 860.0])).with_icon(icon).with_drag_and_drop(true),
        ..Default::default()
    };
    // winit activates the app at launch (activateIgnoringOtherApps): a background run asks it not to, so the person at the machine keeps the keyboard.
    #[cfg(target_os = "macos")]
    if background {
        opts.event_loop_builder = Some(Box::new(|b| { use winit::platform::macos::EventLoopBuilderExtMacOS; b.with_activation_policy(winit::platform::macos::ActivationPolicy::Accessory).with_activate_ignoring_other_apps(false); }));
    }
    eframe::run_native("quoin", opts, Box::new(move |cc| Ok(Box::new(App::new(cc, files, cfg, err, t0))))).unwrap();
}
