//! Stats panel (design/types-stats.md section 5-6, tests 13-22): progressive jobs, cancel/resume, max 2 parallel, histogram, top values.
use quoin_core::{ColType, OpenOptions, Table, TypeSpec};
use quoin_gui::panels::stats::*;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, RwLock};
use std::time::Duration;

fn table(n: usize) -> Arc<RwLock<Table>> {
    let mut s = String::from("id,v,name\n");
    for i in 0..n { s.push_str(&format!("{i},{}.5,n{}\n", i % 100, i % 7)) }
    Arc::new(RwLock::new(Table::from_bytes(s.into_bytes(), &OpenOptions { delimiter: Some(b','), ..Default::default() }).unwrap()))
}
fn slow() -> Tuning { Tuning { step_rows: 500, period: Duration::ZERO, step_delay: Duration::from_millis(1) } }
fn pump(m: &mut StatsManager, col: usize) { let t0 = std::time::Instant::now(); while m.is_running(col) { m.poll(); assert!(t0.elapsed() < Duration::from_secs(30)); std::thread::sleep(Duration::from_millis(1)) } m.poll(); }

#[test]
fn stats_progressive_monotonic_and_flagged_approx_until_done() {
    let t = table(20_000);
    let mut m = StatsManager::with_tuning(slow());
    m.request(t, 1, None);
    let mut last = 0.0f32;
    let mut saw_partial = false;
    let t0 = std::time::Instant::now();
    while m.is_running(1) {
        m.poll();
        if let Some(s) = m.snapshot(1) {
            assert!(s.pct >= last, "pct never decreases");
            last = s.pct;
            if s.pct < 1.0 { assert!(s.approx, "partial values are flagged approx"); saw_partial = true }
        }
        assert!(t0.elapsed() < Duration::from_secs(30));
        std::thread::sleep(Duration::from_millis(1));
    }
    m.poll();
    assert!(saw_partial);
    assert_eq!(m.phase(1), Phase::Done);
    let s = m.snapshot(1).unwrap();
    assert!(!s.approx);
    assert_eq!(s.count, 20_000);
}

#[test]
fn cancel_keeps_a_partial_snapshot_tagged_and_resume_continues_not_restarts() {
    let t = table(20_000);
    let mut m = StatsManager::with_tuning(slow());
    m.request(t.clone(), 1, None);
    let t0 = std::time::Instant::now();
    while m.snapshot(1).is_none_or(|s| s.pct < 0.1) { m.poll(); std::thread::sleep(Duration::from_millis(1)); assert!(t0.elapsed() < Duration::from_secs(30)) }
    m.cancel(1);
    pump(&mut m, 1);
    assert_eq!(m.phase(1), Phase::Cancelled);
    let part = m.snapshot(1).unwrap().clone();
    assert!(part.approx && part.pct > 0.0 && part.pct < 1.0, "pct {}", part.pct);
    m.request(t.clone(), 1, None);
    assert_eq!(m.resumed_from(1), Some(part.pct), "continued from the saved state");
    pump(&mut m, 1);
    let end = m.snapshot(1).unwrap();
    assert_eq!(m.phase(1), Phase::Done);
    let one_shot = t.read().unwrap().column_stats_job(1, None, &AtomicBool::new(false), &mut |_| {}).0;
    assert_eq!((end.count, end.empty, end.distinct), (one_shot.count, one_shot.empty, one_shot.distinct));
    assert_eq!((end.min.clone(), end.max.clone(), end.mean), (one_shot.min.clone(), one_shot.max.clone(), one_shot.mean));
}

#[test]
fn an_edit_marks_stale_and_the_recompute_is_lazy() {
    let t = table(300);
    let mut m = StatsManager::new();
    m.request(t.clone(), 0, None);
    pump(&mut m, 0);
    assert_eq!(m.phase(0), Phase::Done);
    m.mark_stale(0);
    assert_eq!(m.phase(0), Phase::Stale);
    assert!(!m.is_running(0), "nothing recomputes until it is asked for");
    assert!(m.snapshot(0).is_some(), "the old numbers stay visible, marked stale");
    m.request(t, 0, None);
    pump(&mut m, 0);
    assert_eq!(m.phase(0), Phase::Done);
}

#[test]
fn a_stale_job_in_flight_is_cancelled_and_not_resumed() {
    let t = table(20_000);
    let mut m = StatsManager::with_tuning(slow());
    m.request(t.clone(), 1, None);
    m.mark_stale(1);
    pump(&mut m, 1);
    assert_eq!(m.phase(1), Phase::Stale);
    m.request(t, 1, None);
    assert_eq!(m.resumed_from(1), None, "an edit invalidates the saved state: a fresh scan");
    m.cancel(1);
    pump(&mut m, 1);
}

#[test]
fn max_two_run_at_once_the_oldest_is_cancelled() {
    let t = table(20_000);
    let mut m = StatsManager::with_tuning(slow());
    m.request(t.clone(), 0, None);
    m.request(t.clone(), 1, None);
    assert_eq!(m.active(), 2);
    m.request(t.clone(), 2, None);
    assert_eq!(m.active(), 2, "the third request cancelled the oldest");
    assert!(m.cancel_requested(0) && !m.cancel_requested(1) && !m.cancel_requested(2));
    pump(&mut m, 0);
    assert_eq!(m.phase(0), Phase::Cancelled);
    for c in [1, 2] { m.cancel(c); pump(&mut m, c) }
}

#[test]
fn type_override_is_used_for_the_scan() {
    let t = table(100);
    let mut m = StatsManager::new();
    m.request(t, 1, Some(TypeSpec::auto(ColType::Text)));
    pump(&mut m, 1);
    assert_eq!(m.snapshot(1).unwrap().ty, ColType::Text);
}

#[test]
fn histogram_bins_cover_the_range_and_sum_equals_count() {
    let t = table(1000);
    let g = t.read().unwrap();
    let h = histogram(&g, 0, &TypeSpec::auto(ColType::Int), 10, None, 1_000_000, &AtomicBool::new(false)).unwrap();
    assert_eq!(h.counts.len(), 10);
    assert_eq!(h.counts.iter().sum::<u64>(), 1000);
    assert!(!h.sampled);
    assert_eq!((h.lo, h.hi), (0.0, 999.0));
    assert_eq!(h.counts, vec![100; 10]);
    let (a, b) = h.bin_range(0);
    assert_eq!((a, b), (0.0, 99.9));
    assert_eq!(h.peak(), 0);
}

#[test]
fn histogram_counts_non_numbers_apart_and_handles_a_constant_column() {
    let g = Table::from_bytes(b"x\n5\n5\nabc\n\n5\n".to_vec(), &OpenOptions { delimiter: Some(b','), ..Default::default() }).unwrap();
    let h = histogram(&g, 0, &TypeSpec::auto(ColType::Int), 8, None, 1000, &AtomicBool::new(false)).unwrap();
    assert_eq!((h.counts.clone(), h.skipped), (vec![3], 1));
}

#[test]
fn histogram_samples_blocks_above_the_budget_and_says_so() {
    let t = table(50_000);
    let g = t.read().unwrap();
    let h = histogram(&g, 0, &TypeSpec::auto(ColType::Int), 10, Some((0.0, 49_999.0)), 5_000, &AtomicBool::new(false)).unwrap();
    assert!(h.sampled);
    assert!(h.n <= 5_000 && h.n >= 4_000, "{}", h.n);
    assert_eq!(h.counts.iter().sum::<u64>(), h.n);
    assert!(h.counts.iter().all(|&c| c > 0), "blocks are spread over the whole file");
}

#[test]
fn histogram_is_cancellable_and_uses_the_locale() {
    let g = Table::from_bytes("x\n\"1 234,5\"\n\"2 000,0\"\n".as_bytes().to_vec(), &OpenOptions { delimiter: Some(b','), ..Default::default() }).unwrap();
    let fr = TypeSpec { ty: ColType::Float, locale: quoin_core::NumLocale::FR, date: quoin_core::DateFmt::Auto };
    let h = histogram(&g, 0, &fr, 4, None, 100, &AtomicBool::new(false)).unwrap();
    assert_eq!((h.lo, h.hi, h.n), (1234.5, 2000.0, 2));
    assert!(histogram(&g, 0, &fr, 4, None, 100, &AtomicBool::new(true)).is_err());
}

#[test]
fn chart_table_view_has_the_same_numbers_and_the_name_states_range_and_peak() {
    quoin_core::lang::set_thread_lang(Some(quoin_core::lang::Lang::Fr));
    let t = table(1000);
    let g = t.read().unwrap();
    let h = histogram(&g, 1, &TypeSpec::auto(ColType::Float), 5, None, 10_000, &AtomicBool::new(false)).unwrap();
    let rows = h.table();
    assert_eq!(rows.iter().map(|r| r.1).collect::<Vec<_>>(), h.counts);
    let name = h.accessible_name("v");
    assert!(name.contains("Histogramme de v") && name.contains("5 classes") && name.contains("0.50") && name.contains("99.50") && name.contains("pic"), "{name}");
}

#[test]
fn top_values_sum_with_others_and_empty_equals_count() {
    let t = table(700);
    let mut m = StatsManager::new();
    m.request(t, 2, None);
    pump(&mut m, 2);
    let s = m.snapshot(2).unwrap();
    let tv = TopValues::of(s);
    assert_eq!(tv.items.len(), 7);
    assert_eq!(tv.items.iter().map(|x| x.1).sum::<usize>() + tv.others + tv.empty, s.count);
    assert_eq!(tv.others, 0);
    let tv2 = TopValues::of(&quoin_core::ColumnStats { top: vec![("a".into(), 5), ("b".into(), 3)], count: 20, empty: 2, ..s.clone() });
    assert_eq!((tv2.others, tv2.empty), (10, 2));
    assert_eq!(tv2.items.iter().map(|x| x.1).sum::<usize>() + tv2.others + tv2.empty, 20);
}

#[test]
fn text_column_has_no_mean_and_the_summary_lines_say_so() {
    let t = table(50);
    let mut m = StatsManager::new();
    m.request(t, 2, None);
    pump(&mut m, 2);
    let lines = summary_lines(m.snapshot(2).unwrap(), m.phase(2));
    assert!(lines.iter().all(|(k, _)| *k != "stats.mean"));
    assert!(lines.iter().any(|(k, _)| *k == "stats.distinct"));
}

// ---- partial results while the file is still indexing ----
#[test]
fn a_scan_started_while_indexing_is_labelled_partial_and_refreshed_when_indexing_ends() {
    let mut t = PartialTracker::default();
    t.note_start(2, 313_969, true);
    assert_eq!(t.rows_covered(2), Some(313_969), "the label names the rows the numbers cover");
    assert!(!t.due_refresh(2, true), "no refresh while the index still grows");
    assert_eq!(t.rows_covered(2), Some(313_969));
    assert!(t.due_refresh(2, false), "indexing is over: one automatic full rescan");
    assert_eq!(t.rows_covered(2), None, "after the rescan request the label is gone");
    assert!(!t.due_refresh(2, false), "and it is asked only once");
}

#[test]
fn a_scan_started_on_a_fully_indexed_file_is_never_partial() {
    let mut t = PartialTracker::default();
    t.note_start(0, 2_000, false);
    assert_eq!(t.rows_covered(0), None);
    assert!(!t.due_refresh(0, false));
}

#[test]
fn partial_label_text_names_rows_and_index_percent() {
    quoin_core::lang::set_thread_lang(Some(quoin_core::lang::Lang::Fr));
    assert_eq!(partial_label(313_969, 0.04), "Partiel : calculé sur 313\u{202f}969 lignes, indexation en cours : 4 %");
    assert_eq!(partial_label(5, 0.999), "Partiel : calculé sur 5 lignes, indexation en cours : 99 %");
}
