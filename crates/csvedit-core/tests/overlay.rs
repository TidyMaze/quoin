//! Copy-on-write overlay over the compact index (file-backed tables): every edit sequence must behave exactly like the eager
//! (fully materialized) table, including undo/redo and the saved bytes; plus streaming save (verbatim ranges), cancel, space check.
use csvedit_core::*;
use proptest::prelude::*;

fn opts() -> OpenOptions { OpenOptions { delimiter: Some(b','), ..Default::default() } }
fn view(t: &Table) -> String {
    let mut s = format!("rows={} cols={} dirty={} undo={} redo={}\n", t.nrows(), t.ncols(), t.is_dirty(), t.can_undo(), t.can_redo());
    for r in 0..t.nrows() { for c in 0..t.row_len(r) { s.push_str(&format!("[{}]", t.get(r, c))) } s.push('\n') }
    s.push_str(&String::from_utf8_lossy(&t.to_bytes()));
    s
}
fn data(n: usize) -> Vec<u8> {
    let mut s = String::from("id,name,note\n");
    for i in 0..n { s.push_str(&format!("{i},n{i},\"q,{i}\"\n")) }
    s.into_bytes()
}

#[derive(Debug, Clone)]
enum E { Set(usize, usize, String), Ins(usize), Del(usize), Dup(usize), Mov(usize, usize), Undo, Redo, Grp, Sort(usize, u8, bool) }
fn arb_e() -> impl Strategy<Value = E> {
    prop_oneof![
        (0usize..40, 0usize..4, "[a-z,\"\n ]{0,5}").prop_map(|(r, c, v)| E::Set(r, c, v)),
        (0usize..40).prop_map(E::Ins), (0usize..40).prop_map(E::Del), (0usize..40).prop_map(E::Dup),
        (0usize..40, 0usize..40).prop_map(|(a, b)| E::Mov(a, b)), Just(E::Undo), Just(E::Redo), Just(E::Grp),
        (0usize..3, 0u8..3, any::<bool>()).prop_map(|(c, k, d)| E::Sort(c, k, d)),
    ]
}
fn run(t: &mut Table, e: &E) {
    let n = t.nrows().max(1);
    let _ = match e {
        E::Set(r, c, v) => t.set_value(r % n, *c, v),
        E::Ins(a) => t.insert_row(a % (n + 1)),
        E::Del(a) => t.delete_row(a % n),
        E::Dup(a) => t.duplicate_row(a % n),
        E::Mov(a, b) => t.move_row(a % n, b % n),
        E::Sort(c, k, d) => t.sort_by(*c, [SortKind::Text, SortKind::Numeric, SortKind::Natural][*k as usize], *d),
        E::Undo => { t.undo(); Ok(()) }
        E::Redo => { t.redo(); Ok(()) }
        E::Grp => { t.group(|t| { let _ = t.set_value(0, 1, "g1"); let _ = t.delete_row(1 % n); let _ = t.insert_row(0); }); Ok(()) }
    };
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1500))]
    #[test]
    fn overlay_equals_eager(rows in 1usize..30, chunk in 1usize..300, k in 1usize..6, ops in proptest::collection::vec(arb_e(), 1..25)) {
        let b = data(rows);
        let mut eager = Table::from_bytes(b.clone(), &opts()).unwrap();
        let mut lazy = Table::from_bytes_chunked(b, &opts(), chunk, k).unwrap();
        for e in &ops {
            run(&mut eager, e);
            run(&mut lazy, e);
            prop_assert_eq!(view(&eager), view(&lazy), "after {:?}", e);
        }
        while eager.undo() { prop_assert!(lazy.undo()); prop_assert_eq!(view(&eager), view(&lazy)); }
        prop_assert!(!lazy.undo());
        while eager.redo() { prop_assert!(lazy.redo()); }
        prop_assert_eq!(view(&eager), view(&lazy));
    }
}

fn tmp_file(bytes: &[u8]) -> (tempfile::TempDir, std::path::PathBuf) {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("big.csv");
    std::fs::write(&p, bytes).unwrap();
    (d, p)
}

#[test]
fn edit_while_indexing_keeps_overlay_and_saves_exactly() {
    let b = data(400_000);
    let (_d, p) = tmp_file(&b);
    let mut t = Table::open_lazy(&p, &opts()).unwrap();
    t.set_value(1, 1, "EARLY").unwrap(); // the first screen is indexed, the rest may not be
    assert_eq!(t.get(1, 1), "EARLY");
    t.wait_indexed();
    assert_eq!(t.nrows(), 400_001);
    assert_eq!(t.get(1, 1), "EARLY");
    t.set_value(399_999, 2, "x\"y").unwrap();
    t.delete_row(10).unwrap();
    let out = p.with_file_name("out.csv");
    t.save(&out).unwrap();
    let mut eager = Table::from_bytes(b, &opts()).unwrap();
    eager.set_value(1, 1, "EARLY").unwrap(); eager.set_value(399_999, 2, "x\"y").unwrap(); eager.delete_row(10).unwrap();
    assert_eq!(std::fs::read(&out).unwrap(), eager.to_bytes());
    assert!(!t.is_dirty());
}

#[test]
fn undo_memory_is_edits_only() {
    // 300k rows, 3 edits: undo/redo must work and not depend on materialized rows (no TooLarge/ReadOnly, instant)
    let (_d, p) = tmp_file(&data(300_000));
    let mut t = Table::open(&p, &opts()).unwrap();
    let t0 = std::time::Instant::now();
    for r in [5, 150_000, 299_999] { t.set_value(r, 0, "E").unwrap() }
    t.insert_row(7).unwrap();
    while t.undo() {}
    assert_eq!(t.to_bytes(), std::fs::read(&p).unwrap());
    while t.redo() {}
    assert_eq!(t.get(150_001, 0), "E");
    assert!(t0.elapsed().as_secs() < 5);
}

#[test]
fn save_cancel_leaves_original_and_no_temp() {
    let b = data(200_000);
    let (d, p) = tmp_file(&b);
    let mut t = Table::open(&p, &opts()).unwrap();
    t.set_value(3, 1, "Z").unwrap();
    let r = t.save_with(&p, &mut |_, _| false);
    assert!(matches!(r, Err(SaveError::Cancelled)), "{r:?}");
    assert_eq!(std::fs::read(&p).unwrap(), b);
    assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 1);
    assert!(t.is_dirty());
    t.save_with(&p, &mut |_, _| true).unwrap();
    let got = std::fs::read(&p).unwrap();
    assert_eq!(got.split(|&c| c == b'\n').nth(3).unwrap(), b"2,Z,\"q,2\"");
    assert_eq!(got.len(), b.len() - 1);
}

#[test]
fn save_progress_is_monotonic_and_reaches_total() {
    let (_d, p) = tmp_file(&data(300_000));
    let mut t = Table::open(&p, &opts()).unwrap();
    t.set_value(3, 1, "Z").unwrap();
    let (mut last, mut seen_total) = (0u64, 0u64);
    t.save_with(&p.with_file_name("o.csv"), &mut |d, tot| { assert!(d >= last); last = d; seen_total = tot; true }).unwrap();
    assert!(last > 0 && last <= seen_total + 64);
}

#[cfg(unix)]
#[test]
fn save_keeps_file_permissions() {
    use std::os::unix::fs::PermissionsExt;
    let (_d, p) = tmp_file(&data(10));
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
    let mut t = Table::open(&p, &opts()).unwrap();
    t.set_value(1, 1, "Z").unwrap();
    t.save(&p).unwrap();
    assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o644);
}

#[cfg(unix)]
#[test]
fn save_to_a_new_path_gets_a_normal_mode_not_0600() {
    use std::os::unix::fs::PermissionsExt;
    let (d, p) = tmp_file(&data(10));
    let mut t = Table::open(&p, &opts()).unwrap();
    t.set_value(1, 1, "Z").unwrap();
    let out = d.path().join("new.csv");
    t.save(&out).unwrap();
    let plain = d.path().join("plain.txt");
    std::fs::File::create(&plain).unwrap();
    assert_eq!(std::fs::metadata(&out).unwrap().permissions().mode() & 0o777, std::fs::metadata(&plain).unwrap().permissions().mode() & 0o777);
}

#[test]
fn save_stream_then_finish_runs_under_a_shared_borrow() {
    let b = data(1000);
    let (_d, p) = tmp_file(&b);
    let mut t = Table::open(&p, &opts()).unwrap();
    t.set_value(2, 1, "S").unwrap();
    let ticket = { let r: &Table = &t; r.save_stream(&p, &mut |_, _| true).unwrap() };
    assert_eq!(std::fs::read(&p).unwrap(), b, "nothing renamed before finish");
    t.save_finish(ticket).unwrap();
    assert!(!t.is_dirty());
    assert!(std::fs::read(&p).unwrap().windows(4).any(|w| w == b",S,\""));
    let ticket = t.save_stream(&p, &mut |_, _| true).unwrap();
    t.set_value(1, 1, "late").unwrap();
    assert!(t.save_finish(ticket).is_err(), "edit between stream and finish is refused");
}

#[test]
fn truncated_file_never_panics_or_faults() {
    let b = data(200_000);
    let (_d, p) = tmp_file(&b);
    let t = Table::open(&p, &opts()).unwrap();
    assert_eq!(t.get(190_000, 0), "189999");
    assert!(!t.check_disk());
    std::fs::OpenOptions::new().write(true).open(&p).unwrap().set_len(1000).unwrap();
    assert!(t.check_disk() && t.changed_on_disk());
    assert_eq!(t.get(190_000, 0), "");
    assert_eq!(t.row_len(190_000), 0);
    let mut out = Vec::new();
    assert!(t.write_to(&mut out).is_err() || out.len() < b.len());
}

#[test]
fn stats_limit_samples_and_release_rows_is_harmless() {
    let (_d, p) = tmp_file(&data(50_000));
    let t = Table::open(&p, &opts()).unwrap();
    let (s, sampled) = t.column_stats_limit(1000);
    assert!(sampled && s[0].count == 1000 && s[0].approx);
    t.release_rows(0, 40_000);
    assert_eq!(t.get(39_999, 1), "n39998");
    assert!(!t.column_stats_limit(1_000_000).1);
}
