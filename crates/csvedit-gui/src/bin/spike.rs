use eframe::egui;
use std::time::Instant;
const ROWS: usize = 10_000_000;
const COLS: usize = 12;
struct App { y: f32, t0: Instant, last: Instant, cpu: Vec<f64>, wall: Vec<f64>, buf: String }
impl eframe::App for App {
    fn ui(&mut self, root: &mut egui::Ui, _f: &mut eframe::Frame) {
        let ctx = &root.ctx().clone();
        let s = Instant::now();
        let wall = s.duration_since(self.last).as_secs_f64() * 1000.0; self.last = s;
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(root, |ui| {
            let rect = ui.max_rect();
            let rh = 20.0f32; let cw = 110.0f32;
            self.y += 3000.0; // fast scroll px/frame
            let first = (self.y / rh) as usize % (ROWS - 100);
            let n = (rect.height() / rh) as usize + 2;
            let p = ui.painter_at(rect);
            let font = egui::FontId::monospace(13.0);
            let col = ui.visuals().text_color();
            for r in 0..n { let row = first + r; let y = rect.top() + r as f32 * rh;
                for c in 0..COLS { use std::fmt::Write; self.buf.clear(); let _ = write!(self.buf, "r{}c{}", row, c);
                    p.text(egui::pos2(rect.left() + c as f32 * cw + 4.0, y), egui::Align2::LEFT_TOP, &self.buf, font.clone(), col); } }
            for c in 0..=COLS { let x = rect.left() + c as f32 * cw; p.line_segment([egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())], (1.0, egui::Color32::DARK_GRAY)); }
        });
        let cpu = s.elapsed().as_secs_f64() * 1000.0;
        self.cpu.push(cpu); self.wall.push(wall);
        if self.t0.elapsed().as_secs() >= 6 {
            let mut c = self.cpu[30..].to_vec(); let mut w = self.wall[30..].to_vec();
            c.sort_by(|a, b| a.partial_cmp(b).unwrap()); w.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let m = |v: &Vec<f64>, q: f64| v[((v.len() as f64 - 1.0) * q) as usize];
            eprintln!("frames={} cpu_ms p50={:.2} p99={:.2} max={:.2} | wall_ms p50={:.2} p99={:.2}", c.len(), m(&c, 0.5), m(&c, 0.99), m(&c, 1.0), m(&w, 0.5), m(&w, 0.99));
            std::process::exit(0);
        }
        ctx.request_repaint();
    }
}
fn main() {
    let o = eframe::NativeOptions { renderer: eframe::Renderer::Wgpu, viewport: egui::ViewportBuilder::default().with_inner_size([1400.0, 900.0]), ..Default::default() };
    eframe::run_native("spike", o, Box::new(|_| Ok(Box::new(App { y: 0.0, t0: Instant::now(), last: Instant::now(), cpu: vec![], wall: vec![], buf: String::new() })))).unwrap();
}
