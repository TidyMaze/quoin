//! Lazy find iterator: same order as the old O(cells) find_next, lazy, cancellable, restartable.
use csvedit_core::*;
use proptest::prelude::*;
use regex::Regex;
use std::sync::atomic::{AtomicBool, Ordering};

fn opts() -> OpenOptions { OpenOptions { delimiter: Some(b','), ..Default::default() } }
fn table(rows: &[Vec<String>]) -> Table {
    let mut s = String::from("h0,h1,h2\n");
    for r in rows { s.push_str(&r.iter().map(|c| format!("\"{}\"", c.replace('"', "\"\""))).collect::<Vec<_>>().join(",")); s.push('\n') }
    Table::from_bytes(s.into_bytes(), &opts()).unwrap()
}
/// The old semantics: the whole cell list, then wrap.
fn oracle(t: &Table, re: &Regex, from: (usize, usize), forward: bool, col: Option<usize>, rows: Option<&[usize]>) -> Vec<(usize, usize)> {
    let all: Vec<usize>;
    let rs = match rows { Some(r) => r, None => { all = (t.header_rows()..t.nrows()).collect(); &all } };
    let cells: Vec<(usize, usize)> = rs.iter().flat_map(|&r| (0..t.row_len(r)).filter(move |&c| col.is_none_or(|k| k == c)).map(move |c| (r, c))).collect();
    let n = cells.len();
    if n == 0 { return vec![] }
    let pos = cells.iter().position(|&x| x >= from).unwrap_or(n);
    let exact = cells.get(pos) == Some(&from);
    let mut out = vec![];
    for k in 0..n {
        // strictly after/before `from`, wrapping, `from` itself last
        let i = if forward { (pos + usize::from(exact) + k) % n } else { (pos + 2 * n - 1 - k) % n };
        let (r, c) = cells[i];
        if re.is_match(&t.get(r, c)) { out.push((r, c)) }
    }
    out
}

#[test]
fn forward_backward_wrap_and_col() {
    let t = table(&[vec!["a".into(), "b".into(), "a".into()], vec!["b".into(), "a".into(), "b".into()], vec!["a".into(), "a".into(), "a".into()]]);
    let re = Regex::new("^a$").unwrap();
    let f = |from, forward, col| t.find_iter(&re, FindOpts { from, forward, col, ..FindOpts::default() }).collect::<Vec<_>>();
    assert_eq!(f((1, 0), true, None), vec![(1, 2), (2, 1), (3, 0), (3, 1), (3, 2), (1, 0)]);
    assert_eq!(f((1, 0), true, None).len(), 6);
    assert_eq!(f((2, 1), false, None), vec![(1, 2), (1, 0), (3, 2), (3, 1), (3, 0), (2, 1)]);
    assert_eq!(f((1, 0), true, Some(1)), vec![(2, 1), (3, 1)]);
    let nowrap = t.find_iter(&re, FindOpts { from: (2, 1), forward: true, wrap: false, ..FindOpts::default() }).collect::<Vec<_>>();
    assert_eq!(nowrap, vec![(3, 0), (3, 1), (3, 2)]);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(500))]
    #[test]
    fn same_order_as_the_old_find(vals in proptest::collection::vec(proptest::collection::vec("[ab]{0,2}", 1..4), 1..40), r in 0usize..40, c in 0usize..3, forward in any::<bool>(),
                                  col in prop_oneof![Just(None), (0usize..3).prop_map(Some)], sub in any::<bool>()) {
        let t = table(&vals);
        let re = Regex::new("a").unwrap();
        let r = 1 + r % t.nrows().saturating_sub(1).max(1);
        let rows: Vec<usize> = (1..t.nrows()).filter(|x| x % 2 == 1).collect();
        let rs = if sub { Some(&rows[..]) } else { None };
        let c = c % t.row_len(r.min(t.nrows() - 1)).max(1);
        let from = if sub { rows.first().map(|&x| (x, 0)).unwrap_or((1, 0)) } else { (r.min(t.nrows() - 1), c) };
        let want = oracle(&t, &re, from, forward, col, rs);
        let got: Vec<_> = t.find_iter(&re, FindOpts { from, forward, col, rows: rs, ..FindOpts::default() }).collect();
        prop_assert_eq!(got, want);
    }
}

#[test]
fn lazy_and_cancellable_on_a_big_table() {
    let mut s = String::from("a,b\n");
    for i in 0..400_000 { s.push_str(&format!("{i},{}\n", if i == 300_000 { "needle" } else { "hay" })) }
    let t = Table::from_bytes(s.into_bytes(), &opts()).unwrap();
    let re = Regex::new("needle").unwrap();
    let t0 = std::time::Instant::now();
    let mut it = t.find_iter(&re, FindOpts { from: (0, 0), ..FindOpts::default() });
    assert_eq!(it.next(), Some((300_001, 1)));
    assert!(t0.elapsed().as_millis() < 3000);
    // a first hit at row 5 must not scan the table
    let re2 = Regex::new("^5$").unwrap();
    let t1 = std::time::Instant::now();
    assert_eq!(t.find_iter(&re2, FindOpts { from: (0, 0), ..FindOpts::default() }).next(), Some((6, 0)));
    assert!(t1.elapsed().as_millis() < 50);
    // cancel flag set: the iterator stops and says so
    let c = AtomicBool::new(true);
    let mut it = t.find_iter(&re, FindOpts { from: (0, 0), ..FindOpts::default() }).with_cancel(&c);
    assert_eq!(it.next(), None);
    assert!(it.cancelled());
    c.store(false, Ordering::Relaxed);
}

#[test]
fn step_gives_control_back_and_reports_progress() {
    let mut s = String::from("a\n");
    for i in 0..100_000 { s.push_str(&format!("{}\n", if i == 99_000 { "needle" } else { "hay" })) }
    let t = Table::from_bytes(s.into_bytes(), &opts()).unwrap();
    let re = Regex::new("needle").unwrap();
    let mut it = t.find_iter(&re, FindOpts { from: (0, 0), ..FindOpts::default() });
    let (mut pending, mut found) = (0, None);
    loop {
        match it.step(2000) { FindStep::Pending => pending += 1, FindStep::Match(r, c) => { found = Some((r, c)); break } _ => break }
    }
    assert_eq!(found, Some((99_001, 0)));
    assert!(pending >= 40);
    let (done, total) = it.progress();
    assert!(done > 90_000 && done <= total);
}

#[test]
fn file_backed_and_edited_tables_search_current_values() {
    let mut s = String::from("a,b\n");
    for i in 0..5000 { s.push_str(&format!("{i},x\n")) }
    let t0 = Table::from_bytes_chunked(s.into_bytes(), &opts(), 64, 3).unwrap();
    let mut t = t0;
    t.set_value(2500, 1, "needle").unwrap();
    t.insert_row(10).unwrap();
    let re = Regex::new("needle").unwrap();
    assert_eq!(t.find_iter(&re, FindOpts { from: (0, 0), ..FindOpts::default() }).next(), Some((2501, 1)));
    assert_eq!(t.find_next(&re, (0, 0), true, None), Some((2501, 1)));
}

/// Big enough for the parallel waves (several 4096-row chunks): same hits, same order, forward and backward, from anywhere.
#[test]
fn parallel_waves_keep_order_and_laziness() {
    let n = 120_000usize;
    let rows: Vec<Vec<String>> = (0..n).map(|i| vec![i.to_string(), if i % 9973 == 0 { "needle".into() } else { "x".into() }, if i % 40_009 == 7 { "needle2".into() } else { String::new() }]).collect();
    let t = table(&rows);
    let re = Regex::new("needle").unwrap();
    for &(from, forward) in &[((0usize, 0usize), true), ((60_000, 1), true), ((60_000, 1), false), ((n, 2), false), ((1, 0), false)] {
        let got: Vec<_> = t.find_iter(&re, FindOpts { from, forward, ..Default::default() }).collect();
        assert_eq!(got, oracle(&t, &re, from, forward, None, None), "from {from:?} forward {forward}");
    }
    // a hit in the first rows is found after scanning one small block, not a whole wave
    let mut it = t.find_iter(&re, FindOpts { from: (0, 0), ..Default::default() });
    assert_eq!(it.next(), Some((1, 1)));
    assert!(it.progress().0 <= 512, "scanned {} rows", it.progress().0);
    // cancelling mid-wave stops promptly and loses no earlier hit
    let stop = AtomicBool::new(false);
    let it = t.find_iter(&re, FindOpts { col: Some(1), ..Default::default() }).with_cancel(&stop);
    let mut seen = vec![];
    for h in it { seen.push(h); if seen.len() == 3 { stop.store(true, Ordering::Relaxed) } }
    assert!(seen.len() >= 3 && seen.windows(2).all(|w| w[0] < w[1]));
}
