//! Column statistics (design/types-stats.md sections 5-6): progressive background jobs that never block the UI, cancel/resume,
//! at most 2 at once, stale after an edit, plus the histogram and top-values data behind the charts.
use super::job::Job;
use quoin_core::{ColType, ColumnStats, StatsState, Table, TypeSpec};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase { Idle, Running, Done, Cancelled, Failed, Stale }

#[derive(Clone, Copy, Debug)]
pub struct Tuning { pub step_rows: usize, /// Snapshot period (the spec says ~100 ms).
    pub period: Duration, /// Test hook: sleep after each step.
    pub step_delay: Duration }
impl Default for Tuning { fn default() -> Self { Tuning { step_rows: 50_000, period: Duration::from_millis(100), step_delay: Duration::ZERO } } }

enum End { Done, Cancelled(Box<StatsState>), Failed(String) }

struct ColJob { phase: Phase, snap: Option<ColumnStats>, saved: Option<StatsState>, resumed_from: Option<f32>, cancel_requested: bool, seq: u64,
    shared: Arc<Mutex<Option<ColumnStats>>>, job: Option<Job<End>>, error: Option<String> }

pub struct StatsManager { cols: BTreeMap<usize, ColJob>, tuning: Tuning, max_parallel: usize, seq: u64 }
impl Default for StatsManager { fn default() -> Self { StatsManager::new() } }
impl StatsManager {
    pub fn new() -> StatsManager { StatsManager::with_tuning(Tuning::default()) }
    pub fn with_tuning(tuning: Tuning) -> StatsManager { StatsManager { cols: BTreeMap::new(), tuning, max_parallel: 2, seq: 0 } }
    pub fn phase(&self, col: usize) -> Phase { self.cols.get(&col).map_or(Phase::Idle, |c| c.phase) }
    pub fn snapshot(&self, col: usize) -> Option<&ColumnStats> { self.cols.get(&col).and_then(|c| c.snap.as_ref()) }
    pub fn error(&self, col: usize) -> Option<&str> { self.cols.get(&col).and_then(|c| c.error.as_deref()) }
    pub fn is_running(&self, col: usize) -> bool { self.cols.get(&col).is_some_and(|c| c.job.is_some()) }
    pub fn cancel_requested(&self, col: usize) -> bool { self.cols.get(&col).is_some_and(|c| c.cancel_requested) }
    /// Where a resumed scan continued from (fraction already done); None = a fresh scan.
    pub fn resumed_from(&self, col: usize) -> Option<f32> { self.cols.get(&col).and_then(|c| c.resumed_from) }
    /// Jobs running and not being cancelled.
    pub fn active(&self) -> usize { self.cols.values().filter(|c| c.job.is_some() && !c.cancel_requested).count() }
    pub fn any_running(&self) -> bool { self.cols.values().any(|c| c.job.is_some()) }

    /// Start (or resume a cancelled scan of) a column. A third request cancels the oldest running one.
    pub fn request(&mut self, table: Arc<RwLock<Table>>, col: usize, spec: Option<TypeSpec>) {
        if self.is_running(col) { return }
        while self.active() >= self.max_parallel {
            let oldest = self.cols.iter().filter(|(_, c)| c.job.is_some() && !c.cancel_requested).min_by_key(|(_, c)| c.seq).map(|(k, _)| *k);
            match oldest { Some(k) => self.cancel(k), None => break }
        }
        self.seq += 1;
        let seq = self.seq;
        let entry = self.cols.entry(col).or_insert_with(|| ColJob { phase: Phase::Idle, snap: None, saved: None, resumed_from: None, cancel_requested: false, seq, shared: Default::default(), job: None, error: None });
        entry.seq = seq;
        entry.cancel_requested = false;
        entry.error = None;
        let resume = if entry.phase == Phase::Cancelled { entry.saved.take() } else { entry.saved = None; None };
        entry.resumed_from = resume.as_ref().map(|s| s.pct());
        if resume.is_none() { entry.snap = None }
        entry.phase = Phase::Running;
        let shared = Arc::new(Mutex::new(None));
        entry.shared = shared.clone();
        let tuning = self.tuning;
        entry.job = Some(Job::spawn(move |cancel, _| run(table, col, spec, resume, tuning, cancel, &shared)));
    }
    pub fn cancel(&mut self, col: usize) { if let Some(c) = self.cols.get_mut(&col) && let Some(j) = &c.job { j.cancel(); c.cancel_requested = true } }
    pub fn cancel_all(&mut self) { let k: Vec<usize> = self.cols.keys().copied().collect(); for c in k { self.cancel(c) } }
    /// The column's numbers are out of date (an edit): a running scan is cancelled and its state dropped; the old numbers stay, marked.
    pub fn mark_stale(&mut self, col: usize) {
        if let Some(c) = self.cols.get_mut(&col) {
            c.saved = None;
            if let Some(j) = &c.job { j.cancel(); c.cancel_requested = true }
            if c.snap.is_some() || c.job.is_some() { c.phase = Phase::Stale }
        }
    }
    pub fn mark_all_stale(&mut self) { let k: Vec<usize> = self.cols.keys().copied().collect(); for c in k { self.mark_stale(c) } }
    /// Take the newest snapshots and finished results. Cheap; call every frame.
    pub fn poll(&mut self) {
        for c in self.cols.values_mut() {
            let stale = c.phase == Phase::Stale;
            if let Some(s) = c.shared.lock().ok().and_then(|mut g| g.take()) { c.snap = Some(s) }
            let Some(j) = c.job.as_mut() else { continue };
            let Some(end) = j.try_take() else { continue };
            c.job = None;
            c.cancel_requested = false;
            if let Some(s) = c.shared.lock().ok().and_then(|mut g| g.take()) { c.snap = Some(s) }
            if stale { continue }
            match end {
                End::Done => c.phase = Phase::Done,
                End::Cancelled(st) => { c.saved = Some(*st); c.phase = Phase::Cancelled }
                End::Failed(e) => { c.error = Some(e); c.phase = Phase::Failed }
            }
        }
    }
}

fn run(table: Arc<RwLock<Table>>, col: usize, spec: Option<TypeSpec>, resume: Option<StatsState>, tuning: Tuning, cancel: &AtomicBool, shared: &Mutex<Option<ColumnStats>>) -> End {
    let publish = |s: ColumnStats| { if let Ok(mut g) = shared.lock() { *g = Some(s) } };
    let mut st = match resume { Some(s) => s, None => match table.read() { Ok(g) => g.stats_state(col, spec), Err(_) => return End::Failed("table lock poisoned".into()) } };
    let mut last = Instant::now();
    loop {
        if cancel.load(Ordering::Relaxed) { publish(st.snapshot()); return End::Cancelled(Box::new(st)) }
        // the read lock is taken per step so an edit is never blocked for the whole scan
        let done = match table.read() { Ok(g) => g.stats_step(&mut st, tuning.step_rows), Err(_) => return End::Failed("table lock poisoned".into()) };
        if !tuning.step_delay.is_zero() { std::thread::sleep(tuning.step_delay) }
        if done {
            if st.disk_changed() { return End::Failed("the file changed on disk".into()) }
            publish(st.snapshot());
            return End::Done;
        }
        if last.elapsed() >= tuning.period { publish(st.snapshot()); last = Instant::now() }
    }
}

// ---------- summary lines ----------
/// (i18n key, formatted value) for the inspector, in display order. Text columns have no mean, median or deviation.
pub fn summary_lines(s: &ColumnStats, phase: Phase) -> Vec<(&'static str, String)> {
    let approx = if s.approx || phase == Phase::Stale { "≈ " } else { "" };
    let mut v = vec![("stats.values", format!("{approx}{}", crate::i18n::int(s.count.saturating_sub(s.empty) as u64))), ("stats.empty", crate::i18n::int(s.empty as u64)),
        ("stats.distinct", format!("{}{}", if s.distinct_exact && !s.approx { "" } else { "≈ " }, crate::i18n::int(s.distinct as u64))), ("stats.errors", crate::i18n::int(s.type_errors as u64))];
    if let Some(m) = &s.min { v.push(("stats.min", m.clone())) }
    if let Some(m) = &s.max { v.push(("stats.max", m.clone())) }
    if matches!(s.ty, ColType::Int | ColType::Float) {
        if let Some(m) = s.mean { v.push(("stats.mean", fmt_num(m))) }
        if let Some(m) = s.median { v.push(("stats.median", fmt_num(m))) }
        if let Some(m) = s.stddev { v.push(("stats.stddev", fmt_num(m))) }
    }
    if let Some(d) = s.span_days { v.push(("stats.span", format!("{d} j"))) }
    if let (Some(a), Some(b)) = (s.min_len, s.max_len) { if s.ty == ColType::Text || s.ty == ColType::Enum { v.push(("stats.length", format!("{a}–{b}"))) } }
    v
}
pub fn fmt_num(x: f64) -> String { if x.fract() == 0.0 && x.abs() < 1e15 { format!("{x:.0}") } else { format!("{x:.4}").trim_end_matches('0').trim_end_matches('.').to_string() } }

// ---------- top values ----------
#[derive(Clone, Debug, PartialEq)]
pub struct TopValues { pub items: Vec<(String, usize)>, pub others: usize, pub empty: usize }
impl TopValues {
    /// items + others + empty = the rows counted: the bars never hide a remainder.
    pub fn of(s: &ColumnStats) -> TopValues {
        let listed: usize = s.top.iter().map(|x| x.1).sum();
        TopValues { items: s.top.clone(), others: s.count.saturating_sub(s.empty).saturating_sub(listed), empty: s.empty }
    }
}

// ---------- histogram ----------
#[derive(Clone, Debug)]
pub struct Histogram { pub lo: f64, pub hi: f64, pub counts: Vec<u64>, /// Values binned.
    pub n: u64, /// Non-empty cells that do not parse (not binned).
    pub skipped: u64, /// True when only blocks spread over the file were read (the shape is approximate).
    pub sampled: bool }
impl Histogram {
    pub fn bin_range(&self, i: usize) -> (f64, f64) {
        let w = (self.hi - self.lo) / self.counts.len() as f64;
        (round2(self.lo + w * i as f64), round2(if i + 1 == self.counts.len() { self.hi } else { self.lo + w * (i + 1) as f64 }))
    }
    pub fn peak(&self) -> usize { self.counts.iter().enumerate().max_by_key(|(i, c)| (**c, std::cmp::Reverse(*i))).map_or(0, |(i, _)| i) }
    /// The same numbers as the chart, for the "Tableau" toggle and screen readers.
    pub fn table(&self) -> Vec<(String, u64)> { self.counts.iter().enumerate().map(|(i, &c)| { let (a, b) = self.bin_range(i); (format!("[{}, {}{}", fmt_num(a), fmt_num(b), if i + 1 == self.counts.len() { "]" } else { "[" }), c) }).collect() }
    pub fn accessible_name(&self, col: &str) -> String {
        let (a, b) = self.bin_range(self.peak());
        crate::i18n::tf("stats.accessible", &[("col", col.to_string()), ("bins", self.counts.len().to_string()), ("lo", format!("{:.2}", self.lo)), ("hi", format!("{:.2}", self.hi)), ("a", fmt_num(a)), ("b", fmt_num(b))])
    }
}
fn round2(x: f64) -> f64 { (x * 100.0).round() / 100.0 }

const BLOCK: usize = 256;
/// Bins the numeric cells of `col` into `bins` classes over `range` (the column's min/max when known, else the data's own).
/// Reads at most `budget_rows` rows: above that, blocks of rows spread evenly over the file are read (flagged `sampled`) so a 10 GB file
/// stays instant. Cancellable.
pub fn histogram(t: &Table, col: usize, spec: &TypeSpec, bins: usize, range: Option<(f64, f64)>, budget_rows: usize, cancel: &AtomicBool) -> Result<Histogram, String> {
    let bins = bins.max(1);
    let h = t.header_rows();
    let n = t.nrows().saturating_sub(h);
    let sampled = n > budget_rows;
    let mut starts: Vec<(usize, usize)> = vec![];
    if !sampled { starts.push((h, h + n)) } else {
        let nb = (budget_rows / BLOCK).max(1);
        let stride = n / nb;
        for b in 0..nb { let s = h + b * stride; starts.push((s, (s + BLOCK).min(h + n))) }
    }
    let mut vals: Vec<f64> = vec![];
    let mut skipped = 0u64;
    for (a, b) in starts {
        if cancel.load(Ordering::Relaxed) { return Err("cancelled".into()) }
        for r in a..b {
            if r % 1024 == 0 && cancel.load(Ordering::Relaxed) { return Err("cancelled".into()) }
            if col >= t.row_len(r) { continue }
            let c = t.get(r, col);
            let c = c.trim();
            if c.is_empty() { continue }
            match spec.locale.parse(c) { Some(x) if x.is_finite() => vals.push(x), _ => skipped += 1 }
        }
    }
    let (lo, hi) = match range { Some(r) => r, None => (vals.iter().copied().fold(f64::INFINITY, f64::min), vals.iter().copied().fold(f64::NEG_INFINITY, f64::max)) };
    let (lo, hi) = if lo.is_finite() && hi.is_finite() { (lo, hi) } else { (0.0, 0.0) };
    let nb = if hi > lo { bins } else { 1 };
    let mut counts = vec![0u64; nb];
    for &v in &vals {
        let i = if nb == 1 { 0 } else { (((v - lo) / (hi - lo)) * nb as f64) as usize };
        counts[i.min(nb - 1)] += 1;
    }
    Ok(Histogram { lo, hi, counts, n: vals.len() as u64, skipped, sampled })
}

// ---------- the panel ----------
use super::{Panel, PanelEvent};
use crate::panels::i18n_panels::tf;
use crate::model::Doc;
use crate::panels::i18n_panels::tp;
use crate::theme::Palette;
use eframe::egui::{self, RichText};

const BINS: usize = 40;
const HIST_ROWS: usize = 200_000;

pub struct StatsPanel {
    mgr: StatsManager, col: Option<usize>, version: Option<u64>, hist: Option<(usize, Result<Histogram, String>)>, hist_job: Option<(usize, Job<Result<Histogram, String>>)>, partial: PartialTracker,
    show_table: bool, specs: std::collections::BTreeMap<usize, TypeSpec>,
}
impl Default for StatsPanel { fn default() -> Self { StatsPanel::new() } }
impl StatsPanel {
    pub fn new() -> StatsPanel { StatsPanel { mgr: StatsManager::new(), col: None, version: None, hist: None, hist_job: None, partial: PartialTracker::default(), show_table: false, specs: Default::default() } }
    pub fn manager(&self) -> &StatsManager { &self.mgr }
    /// Start a scan and remember whether the file was still being indexed (then the numbers are partial until the index ends).
    fn start(&mut self, doc: &Doc, col: usize) {
        let t = doc.table();
        self.partial.note_start(col, t.nrows().saturating_sub(t.header_rows()), doc.is_indexing());
        drop(t);
        self.mgr.request(doc.table_arc(), col, self.specs.get(&col).cloned());
    }
    /// The owner's type for a column (from the typing panel), used by the next scan.
    pub fn set_spec(&mut self, col: usize, spec: Option<TypeSpec>) { match spec { Some(s) => { self.specs.insert(col, s); } None => { self.specs.remove(&col); } } self.mgr.mark_stale(col) }
}
/// Columns whose scan started while the file was still being indexed: their numbers cover only the rows indexed then.
#[derive(Default)]
pub struct PartialTracker { cols: std::collections::HashMap<usize, usize> }
impl PartialTracker {
    pub fn note_start(&mut self, col: usize, rows: usize, indexing: bool) { if indexing { self.cols.insert(col, rows); } else { self.cols.remove(&col); } }
    /// Data rows the column's numbers cover, when they are partial.
    pub fn rows_covered(&self, col: usize) -> Option<usize> { self.cols.get(&col).copied() }
    /// True once, when indexing has ended on a partial column: the caller rescans it in full.
    pub fn due_refresh(&mut self, col: usize, indexing: bool) -> bool { !indexing && self.cols.remove(&col).is_some() }
}
/// "Partiel : calculé sur 313 969 lignes, indexation en cours : 4 %"
pub fn partial_label(rows: usize, index_pct: f32) -> String {
    let spaced = crate::i18n::int(rows as u64);
    crate::i18n::tf("stats.partial_label", &[("n", spaced), ("pct", format!("{:.0}", (index_pct * 100.0).floor()))])
}
fn progress_bar(ui: &mut egui::Ui, p: &Palette, pct: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width().min(260.0), 8.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, 2.0, p.bg_raised);
    ui.painter().rect_filled(egui::Rect::from_min_size(rect.min, egui::vec2(rect.width() * pct.clamp(0.0, 1.0), rect.height())), 2.0, p.accent);
}
impl StatsPanel {
    /// The run state of a column (tests, status line).
    pub fn phase_of(&self, col: usize) -> Phase { self.mgr.phase(col) }
}
impl Panel for StatsPanel {
    fn id(&self) -> &'static str { "stats" }
    fn title(&self) -> String { tp("stats.title").to_string() }
    fn busy(&self) -> bool { self.mgr.any_running() || self.hist_job.is_some() }
    fn cancel(&mut self) { self.mgr.cancel_all(); if let Some((_, j)) = &self.hist_job { j.cancel() } }
    fn ui(&mut self, ui: &mut egui::Ui, p: &Palette, doc: Option<&mut Doc>) -> Vec<PanelEvent> {
        let Some(doc) = doc else { ui.label(RichText::new(tp("panel.no_file")).color(p.dim)); return vec![] };
        self.mgr.poll();
        if let Some((c, r)) = self.hist_job.as_mut().and_then(|(c, j)| j.try_take().map(|r| (*c, r))) { self.hist_job = None; self.hist = Some((c, r)) }
        if self.busy() { ui.ctx().request_repaint_after(std::time::Duration::from_millis(80)) }
        if self.version.is_some_and(|v| v != doc.data_version) { self.mgr.mark_all_stale(); self.hist = None }
        self.version = Some(doc.data_version);
        let col = doc.tcol(doc.cursor().1);
        if col == usize::MAX { return vec![] }
        self.col = Some(col);
        let name = doc.table().header_names().get(col).cloned().unwrap_or_default();
        ui.heading(tf("stats.column", &[("name", name.clone())]));
        let phase = self.mgr.phase(col);
        if matches!(phase, Phase::Idle) { self.start(doc, col) }
        else if phase != Phase::Running && self.partial.rows_covered(col).is_some() && self.partial.due_refresh(col, doc.is_indexing()) { self.hist = None; self.start(doc, col) }
        let phase = self.mgr.phase(col);
        if let (Some(r), true) = (self.partial.rows_covered(col), doc.is_indexing()) {
            let ip = doc.index_progress();
            ui.colored_label(p.warn, partial_label(r, if ip.bytes_total > 0 { ip.bytes_done as f32 / ip.bytes_total as f32 } else { 0.0 }));
        }
        ui.horizontal(|ui| {
            match phase {
                Phase::Running => { ui.spinner(); ui.label(tp("stats.running")); if ui.button(tp("job.cancel")).clicked() { self.mgr.cancel(col) } }
                Phase::Cancelled => { ui.colored_label(p.warn, tp("stats.partial")); if ui.button(tp("stats.resume")).clicked() { self.start(doc, col) } }
                Phase::Stale => { ui.colored_label(p.warn, tp("stats.stale")); if ui.button(tp("stats.recompute")).clicked() { self.start(doc, col) } }
                Phase::Failed => { ui.colored_label(p.error, self.mgr.error(col).unwrap_or("?")); }
                Phase::Done | Phase::Idle => {}
            }
        });
        let Some(s) = self.mgr.snapshot(col).cloned() else { return vec![] };
        if s.pct < 1.0 { progress_bar(ui, p, s.pct); ui.label(RichText::new(format!("{:.0} % · {} / {}", s.pct * 100.0, s.count, doc.table().nrows().saturating_sub(doc.table().header_rows()))).small().color(p.dim)); }
        ui.label(RichText::new(format!("{}{}", crate::panels::typing::Choice::word(s.ty), if s.approx { " ≈" } else { "" })).color(p.accent));
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_min_width(250.0);
                egui::Grid::new("stats_lines").num_columns(2).striped(true).show(ui, |ui| {
                    for (k, v) in summary_lines(&s, phase) { ui.label(RichText::new(tp(k)).color(p.dim)); ui.label(RichText::new(v).monospace()); ui.end_row(); }
                });
            });
            ui.separator();
            ui.vertical(|ui| {
                // ---- charts: numeric -> histogram, else top values
                let numeric = matches!(s.ty, ColType::Int | ColType::Float);
                ui.horizontal(|ui| { ui.label(RichText::new(tp(if numeric { "stats.histogram" } else { "stats.top" })).strong()); crate::theme::check(ui, &mut self.show_table, tp("stats.as_table")); });
                if numeric {
                    if self.hist.as_ref().is_none_or(|(c, _)| *c != col) && self.hist_job.is_none() && s.pct >= 1.0 {
                        let table = doc.table_arc();
                        let spec = self.specs.get(&col).cloned().unwrap_or_else(|| TypeSpec::auto(s.ty));
                        let range = s.min.as_deref().and_then(|a| a.parse::<f64>().ok()).zip(s.max.as_deref().and_then(|a| a.parse::<f64>().ok()));
                        self.hist_job = Some((col, Job::spawn(move |cancel, _| { let g = table.read().map_err(|_| "lock".to_string())?; histogram(&g, col, &spec, BINS, range, HIST_ROWS, cancel) })));
                    }
                    match self.hist.as_ref().filter(|(c, _)| *c == col).map(|(_, h)| h) {
                        Some(Ok(h)) => draw_histogram(ui, p, h, &name, self.show_table, self.partial.rows_covered(col).is_some() && doc.is_indexing()),
                        Some(Err(e)) => { ui.colored_label(p.error, e); }
                        None => { if s.pct < 1.0 { ui.label(RichText::new(tp("stats.hist_wait")).color(p.dim)); } else { ui.spinner(); } }
                    }
                } else {
                    draw_top(ui, p, &TopValues::of(&s), s.count, self.show_table);
                }
            });
        });
        vec![]
    }
}

fn draw_histogram(ui: &mut egui::Ui, p: &Palette, h: &Histogram, name: &str, as_table: bool, partial: bool) {
    ui.label(RichText::new(h.accessible_name(name)).small().color(p.dim));
    if h.sampled { ui.label(RichText::new(tf(if partial { "stats.sampled_partial" } else { "stats.sampled" }, &[("n", crate::i18n::int(h.n as u64))])).small().color(p.warn)); }
    if as_table {
        egui::ScrollArea::vertical().max_height(180.0).id_salt("hist_table").show(ui, |ui| { egui::Grid::new("hist_grid").striped(true).show(ui, |ui| { for (r, c) in h.table() { ui.label(RichText::new(r).monospace()); ui.label(c.to_string()); ui.end_row(); } }); });
        return;
    }
    ui.label(RichText::new(tf("stats.hist_max", &[("n", crate::i18n::int(h.counts.iter().copied().max().unwrap_or(0) as u64))])).small().color(p.dim));
    let w = (h.hi - h.lo) / h.counts.len() as f64;
    let w = if w > 0.0 { w } else { 1.0 };
    let bars: Vec<egui_plot::Bar> = h.counts.iter().enumerate().map(|(i, &c)| egui_plot::Bar::new(h.lo + w * (i as f64 + 0.5), c as f64).width(w * 0.92).fill(p.accent).name({ let (r, n) = &h.table()[i]; format!("{r} : {n}") })).collect();
    egui_plot::Plot::new(("hist", name)).height(150.0).allow_zoom(false).allow_drag(false).allow_scroll(false).include_y(0.0).show_grid(false)
        .x_axis_formatter(|m, _| format!("{:.4}", m.value).trim_end_matches('0').trim_end_matches('.').to_string())
        .show(ui, |pu| pu.bar_chart(egui_plot::BarChart::new("histogram", bars)));
}

fn draw_top(ui: &mut egui::Ui, p: &Palette, tv: &TopValues, count: usize, as_table: bool) {
    let max = tv.items.iter().map(|x| x.1).chain([tv.others, tv.empty]).max().unwrap_or(1).max(1) as f32;
    let mut rows: Vec<(String, usize, u8)> = tv.items.iter().map(|(v, n)| (v.clone(), *n, 0)).collect();
    if tv.others > 0 { rows.push((tp("stats.others").to_string(), tv.others, 1)) }
    if tv.empty > 0 { rows.push((tp("stats.empty_label").to_string(), tv.empty, 2)) }
    for (label, n, kind) in rows {
        ui.horizontal(|ui| {
            ui.add_sized([120.0, 16.0], egui::Label::new(RichText::new(&label).small()).truncate());
            if !as_table {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(120.0 * n as f32 / max + 1.0, 12.0), egui::Sense::hover());
                match kind { 2 => { ui.painter().rect_stroke(rect, 1.0, egui::Stroke::new(1.0, p.accent), egui::StrokeKind::Inside); } 1 => { ui.painter().rect_filled(rect, 1.0, p.dim); } _ => { ui.painter().rect_filled(rect, 1.0, p.accent); } }
            }
            ui.label(RichText::new(format!("{n}  ({:.0} %)", 100.0 * n as f64 / count.max(1) as f64)).small().monospace());
        });
    }
}
