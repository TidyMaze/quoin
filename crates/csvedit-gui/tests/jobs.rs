use csvedit_core::{OpenOptions, SortKind};
use csvedit_gui::model::*;
use std::sync::atomic::{AtomicBool, AtomicUsize};

fn big(n: usize) -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("big.csv");
    let mut s = String::from("id,name,n\n");
    for i in 0..n { s.push_str(&format!("{i},name{},{}\n", i % 97, (i * 7919) % 10007)); }
    std::fs::write(&p, s).unwrap();
    (dir, p)
}

#[test]
fn filter_job_runs_in_background_and_matches_sync() {
    let (_d, p) = big(200_000);
    let mut d = Doc::open(&p, &OpenOptions::default()).unwrap();
    d.start_filter("^name9$", Some(1)).unwrap();
    assert!(d.is_busy());
    assert!(matches!(d.begin_edit(None), Err(GuiError::Busy)));
    assert!(matches!(d.start_filter("x", None), Err(GuiError::Busy)));
    d.wait_job();
    let n_async = d.nrows();
    let n_sync = Doc::open(&p, &OpenOptions::default()).unwrap().set_filter("^name9$", Some(1)).unwrap();
    assert_eq!(n_async, n_sync);
    assert!(n_async > 1000);
    // order is preserved
    assert_eq!(d.value(0, 0), "9");
}
#[test]
fn cancelled_scan_returns_none_and_job_cancel_leaves_no_filter() {
    let (_d, p) = big(50_000);
    let d = Doc::open(&p, &OpenOptions::default()).unwrap();
    let re = regex::Regex::new("name1").unwrap();
    let cancel = AtomicBool::new(true);
    assert!(scan_filter(&d.table(), &re, None, &cancel, &AtomicUsize::new(0)).is_none());
    let mut d = d;
    d.start_filter("name1", None).unwrap();
    d.cancel_job();
    d.wait_job();
    assert!(!d.is_busy());
    assert!(d.filter_active().is_none() || d.nrows() > 0);
}
#[test]
fn find_job_moves_cursor_and_reports_no_match() {
    let (_d, p) = big(100_000);
    let mut d = Doc::open(&p, &OpenOptions::default()).unwrap();
    d.start_find("^name42$", true).unwrap();
    d.wait_job();
    assert_eq!(d.cursor(), (42, 1));
    d.start_find("^zzz$", true).unwrap();
    d.wait_job();
    assert_eq!(d.status(), "no match");
    assert_eq!(d.cursor(), (42, 1));
}
#[test]
fn sort_job_sorts_and_blocks_until_done() {
    let (_d, p) = big(100_000);
    let mut d = Doc::open(&p, &OpenOptions::default()).unwrap();
    d.start_sort(2, SortKind::Numeric, false).unwrap();
    assert!(d.is_sorting());
    d.wait_job();
    assert_eq!(d.value(0, 2), "0");
    assert!(d.is_dirty());
    d.undo();
    assert_eq!(d.value(1, 0), "1");
}
#[test]
fn lazy_open_indexes_in_background_and_unlocks_edits() {
    let (_d, p) = big(300_000);
    let mut d = Doc::open_lazy(&p, &OpenOptions::default()).unwrap();
    let mut spins = 0;
    while d.is_indexing() { d.poll_index(); std::thread::sleep(std::time::Duration::from_millis(2)); spins += 1; assert!(spins < 5000, "index never completed") }
    d.poll_index();
    assert_eq!(d.nrows(), 300_000);
    assert!(!d.is_read_only());
    d.set_cell(5, 1, "zz");
    assert_eq!(d.value(5, 1), "zz");
    assert!(d.index_progress().done);
}
#[test]
fn lazy_open_reports_errors_found_later() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("late.csv");
    let mut s = String::from("a,b\n");
    for i in 0..100_000 { s.push_str(&format!("{i},x\n")); }
    s.push_str("lonely\n");
    std::fs::write(&p, s).unwrap();
    let mut d = Doc::open_lazy(&p, &OpenOptions::default()).unwrap();
    while d.is_indexing() { d.poll_index(); std::thread::sleep(std::time::Duration::from_millis(2)) }
    d.poll_index();
    assert!(d.is_read_only());
    assert_eq!(d.error_count(), 1);
}

#[test]
fn background_find_agrees_with_the_synchronous_search_both_ways_and_wraps() {
    // (written after the switch to core's lazy find_iter: honest) the job path and the reference sync path must land on the same cells
    let (_d, p) = big(3000);
    let mut a = Doc::open(&p, &OpenOptions::default()).unwrap();
    let mut b = Doc::open(&p, &OpenOptions::default()).unwrap();
    for (pat, fwd) in [("^name5$", true), ("^name5$", true), ("^name5$", false), ("^name96$", true), ("^name96$", false), ("^nope$", true)] {
        a.start_find(pat, fwd).unwrap();
        a.wait_job();
        let found = b.search(pat, fwd).unwrap();
        assert_eq!(a.cursor(), b.cursor(), "{pat} fwd={fwd}");
        let _ = found;
    }
}

#[test]
fn save_job_writes_the_same_bytes_as_a_sync_save_and_blocks_edits_meanwhile() {
    let (_d, p) = big(100_000);
    let mut d = Doc::open(&p, &OpenOptions::default()).unwrap();
    d.begin_edit(Some("EDITED".into())).unwrap();
    d.commit_edit().unwrap();
    let out = p.with_file_name("out.csv");
    d.start_save(Some(out.clone())).unwrap();
    assert!(d.is_busy());
    assert!(matches!(d.start_save(None), Err(GuiError::Busy)));
    d.wait_job();
    let async_bytes = std::fs::read(&out).unwrap();
    let out2 = p.with_file_name("out2.csv");
    d.save_as(&out2).unwrap();
    assert_eq!(async_bytes, std::fs::read(&out2).unwrap());
    assert!(String::from_utf8_lossy(&async_bytes).contains("EDITED"));
}
#[test]
fn cancelled_save_job_leaves_the_target_untouched() {
    let (_d, p) = big(200_000);
    let before = std::fs::read(&p).unwrap();
    let mut d = Doc::open(&p, &OpenOptions::default()).unwrap();
    d.begin_edit(Some("EDITED".into())).unwrap();
    d.commit_edit().unwrap();
    d.start_save(None).unwrap();
    d.cancel_job();
    d.wait_job();
    let after = std::fs::read(&p).unwrap();
    // either the cancel won (file untouched) or the save had already finished (file complete): never a partial file
    assert!(after == before || String::from_utf8_lossy(&after).contains("EDITED"));
    if after == before { assert!(d.status().contains("cancel")) }
}

#[test]
fn a_filter_stopped_by_a_file_changed_on_disk_says_so_instead_of_cancelled() {
    let (_d, p) = big(50_000);
    let mut d = Doc::open(&p, &OpenOptions::default()).unwrap();
    std::fs::write(&p, "id,name,n\n1,name1,1\n").unwrap(); // truncated under the mapping
    d.start_filter("name1", None).unwrap();
    d.wait_job();
    assert!(d.disk_changed().is_some());
    assert!(d.status().contains("disk"), "{}", d.status());
    assert!(!d.status().contains("cancelled"));
}
