//! Measurements of the panel operations on qa/data/10gb.csv (ignored by default). Run:
//!   /usr/bin/time -l cargo test --release -p csvedit-gui --test panels_bench -- --ignored --nocapture
//! Prints one line per operation; every long scan is cancelled after a budget and says so.
use csvedit_core::{OpenOptions, Table};
use csvedit_gui::panels::{diff::{diff_tables, DiffOpts}, export::{run_export, ExportSpec, Format}, replace::{compute_preview, Preview, ReplaceParams, ReplaceState}, stats::*};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

fn with_budget<T: Send + 'static>(secs: u64, f: impl FnOnce(&AtomicBool) -> T + Send + 'static) -> (T, f64, bool) {
    let cancel = Arc::new(AtomicBool::new(false));
    let c2 = cancel.clone();
    let t0 = Instant::now();
    let h = std::thread::spawn(move || f(&c2));
    while !h.is_finished() { if t0.elapsed() > Duration::from_secs(secs) { cancel.store(true, Ordering::Relaxed) } std::thread::sleep(Duration::from_millis(20)) }
    let cancelled = cancel.load(Ordering::Relaxed);
    (h.join().unwrap(), t0.elapsed().as_secs_f64(), cancelled)
}

#[test]
#[ignore]
fn ten_gb_panel_operations() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../qa/data/10gb.csv");
    let load = std::fs::read_to_string("/proc/loadavg").unwrap_or_default();
    let t0 = Instant::now();
    let mut t = Table::open_lazy(&path, &OpenOptions { delimiter: Some(b','), ..Default::default() }).unwrap();
    println!("open_lazy: {:.2} s", t0.elapsed().as_secs_f64());
    let t1 = Instant::now();
    t.wait_indexed();
    println!("wait_indexed: {:.1} s, rows {} {load}", t1.elapsed().as_secs_f64(), t.nrows());
    let table = Arc::new(RwLock::new(t));

    // replace preview, frequent pattern, first 5000
    let tb = table.clone();
    let (r, s, _) = with_budget(60, move |c| compute_preview(&tb.read().unwrap(), &ReplaceParams::new("O'Brien", "OB"), 5000, c));
    println!("replace preview frequent (limit 5000): {:.3} s, {} entries, truncated {}", s, r.as_ref().unwrap().entries.len(), r.as_ref().unwrap().truncated);
    // replace preview, no match: a full scan
    let tb = table.clone();
    let (r, s, cancelled) = with_budget(90, move |c| compute_preview(&tb.read().unwrap(), &ReplaceParams::new("zzzzqqqq", "x"), 5000, c));
    println!("replace preview no match (full scan, 90 s budget): {:.1} s, cancelled {cancelled}, ok {}", s, r.is_ok());
    // replace_all of one exact value (a full scan with a handful of edits), one undo step
    let tb = table.clone();
    let (r, s, cancelled) = with_budget(120, move |c| { let mut p = ReplaceParams::new("^-927949\\.6480$", "0"); p.scope = csvedit_gui::panels::replace::Scope::Column(2); let mut st = ReplaceState::new(p); st.set_preview(Preview::default()); st.apply(&mut tb.write().unwrap(), c) });
    println!("replace_all rare value (120 s budget): {:.1} s, cancelled {cancelled}, result {:?}", s, r);
    table.write().unwrap().undo();

    // stats: first snapshot latency and progress after 20 s
    let mut m = StatsManager::new();
    let t0 = Instant::now();
    m.request(table.clone(), 2, None);
    let mut first = None;
    while t0.elapsed() < Duration::from_secs(20) { m.poll(); if first.is_none() && m.snapshot(2).is_some() { first = Some(t0.elapsed().as_secs_f64()) } std::thread::sleep(Duration::from_millis(10)) }
    let pct = m.snapshot(2).map_or(0.0, |s| s.pct);
    println!("stats col amount: first snapshot {:?} s, {:.1} % after 20 s", first, pct * 100.0);
    m.cancel(2);
    while m.is_running(2) { m.poll(); std::thread::sleep(Duration::from_millis(10)) }
    println!("stats cancel -> phase {:?}", m.phase(2));

    // histogram, sampled
    let tb = table.clone();
    let (h, s, _) = with_budget(60, move |c| histogram(&tb.read().unwrap(), 2, &csvedit_core::TypeSpec::auto(csvedit_core::ColType::Float), 40, None, 200_000, c));
    let h = h.unwrap();
    println!("histogram sampled: {:.2} s, n {}, sampled {}", s, h.n, h.sampled);

    // type errors under an FR locale: full scan, 60 s budget
    let tb = table.clone();
    let (n, s, cancelled) = with_budget(60, move |c| { let spec = csvedit_core::TypeSpec { ty: csvedit_core::ColType::Float, locale: csvedit_core::NumLocale::FR, date: csvedit_core::DateFmt::Auto }; csvedit_gui::panels::typing::count_type_errors(&tb.read().unwrap(), 2, &spec, c, &mut |_, _| {}) });
    println!("type errors count FR col amount (60 s budget): {:.1} s, cancelled {cancelled}, {:?}", s, n.ok());

    // export: rows 1..2_000_000 as JSONL (a selection), written then removed
    let tb = table.clone();
    let out = std::env::temp_dir().join("panels_bench_export.jsonl");
    let o2 = out.clone();
    let (r, s, _) = with_budget(300, move |c| { let mut sp = ExportSpec::new(Format::Jsonl, o2); sp.scope = csvedit_gui::panels::export::Scope::Selection; sp.sel_rows = (1, 2_000_000); run_export(&tb.read().unwrap(), &sp, c, &mut |_, _| {}) });
    let size = std::fs::metadata(&out).map(|m| m.len()).unwrap_or(0);
    println!("export JSONL 2M rows (selection): {:.1} s, {:?}, {} MB", s, r.as_ref().map(|d| d.rows), size / 1_048_576);
    let _ = std::fs::remove_file(&out);

    // diff of the file with itself: refused with the engine hint (in-memory limit)
    let g = table.read().unwrap();
    let t0 = Instant::now();
    let e = diff_tables(&g, &g, &["id".to_string()], &DiffOpts::default(), &AtomicBool::new(false), &mut |_, _| {}).unwrap_err();
    println!("diff 10gb vs itself: {:.3} s -> {e}", t0.elapsed().as_secs_f64());
}

/// Where the time goes before the histogram shows on 200mb.csv: the full column scan (the histogram waits for it) versus the sampled histogram.
#[test]
#[ignore]
fn two_hundred_mb_histogram_vs_scan() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../qa/data/200mb.csv");
    let mut t = Table::open_lazy(&path, &OpenOptions { delimiter: Some(b','), ..Default::default() }).unwrap();
    t.wait_indexed();
    let spec = csvedit_core::TypeSpec::auto(csvedit_core::ColType::Float);
    let t0 = Instant::now();
    let h = histogram(&t, 2, &spec, 40, None, 200_000, &AtomicBool::new(false)).unwrap();
    println!("histogram sampled, no range: {:.3} s, n {}", t0.elapsed().as_secs_f64(), h.n);
    let t0 = Instant::now();
    let mut st = t.stats_state(2, Some(spec));
    while !t.stats_step(&mut st, 100_000) {}
    println!("full stats scan: {:.2} s", t0.elapsed().as_secs_f64());
}
