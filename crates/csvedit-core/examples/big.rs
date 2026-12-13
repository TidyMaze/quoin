//! Big-file benchmark: big FILE [save OUT]. Prints one line per phase with elapsed ms and peak RSS (getrusage). Run ALONE.
use csvedit_core::{OpenOptions, Table};
use std::time::Instant;

fn peak_mb() -> f64 {
    // SAFETY: zeroed rusage filled by getrusage; ru_maxrss is bytes on macOS.
    let mut u: libc::rusage = unsafe { std::mem::zeroed() };
    unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut u) };
    u.ru_maxrss as f64 / 1048576.0
}

fn verify(orig: &str, saved: &str) {
    let o = OpenOptions { delimiter: Some(b','), ..Default::default() };
    let (a, b) = (Table::open(std::path::Path::new(orig), &o).unwrap(), Table::open(std::path::Path::new(saved), &o).unwrap());
    let n = a.nrows();
    assert_eq!(a.nrows(), b.nrows(), "row count");
    let row = |t: &Table, r: usize| (0..t.row_len(r)).map(|c| t.get(r, c).into_owned()).collect::<Vec<_>>();
    let edited = [1, 1000, n / 2, n - 2];
    let (mut bad, mut checked) = (0, 0);
    let mut x = 88172645463325252u64;
    let mut vs: Vec<usize> = (0..50).chain(n - 50..n).collect();
    vs.extend(edited.iter().flat_map(|&e| [e - 1, e, e + 1, e + 2]));
    vs.extend([n / 3 - 2, n / 3 - 1, n / 3, n / 3 + 1]);
    for _ in 0..200_000 { x ^= x << 13; x ^= x >> 7; x ^= x << 17; vs.push((x % n as u64) as usize) }
    for v in vs {
        if v >= n { continue }
        let want = if v == 5 { vec![String::new(); 7] } else {
            let o = if v < 5 { v } else if v < n / 3 { v - 1 } else { v };
            let mut r = row(&a, o);
            if edited.contains(&o) { r[1] = "EDITED".into() }
            r
        };
        checked += 1;
        if row(&b, v) != want { bad += 1; if bad < 5 { println!("MISMATCH view row {v}: got {:?} want {:?}", row(&b, v), want) } }
    }
    println!("verify: checked {checked} rows, {bad} mismatches");
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a[1] == "verify" { verify(&a[2], &a[3]); return }
    let path = std::path::Path::new(&a[1]);
    let o = OpenOptions { delimiter: Some(b','), ..Default::default() };
    let t0 = Instant::now();
    let p = |what: &str, extra: String| println!("{what}: {:.1} ms, peak RSS {:.0} MB {extra}", t0.elapsed().as_secs_f64() * 1e3, peak_mb());
    let mut t = Table::open_lazy(path, &o).unwrap();
    let mut n = 0usize;
    for r in 0..t.nrows().min(100) { for c in 0..t.row_len(r) { n += t.get(r, c).len() } }
    p("first_rows", format!("rows={} bytes={n}", t.nrows()));
    let mut last = Instant::now();
    while t.is_indexing() {
        std::thread::sleep(std::time::Duration::from_millis(50));
        t.poll();
        if last.elapsed().as_secs() >= 10 { last = Instant::now(); let i = t.index_progress(); p("  indexing", format!("{:.0}% rows={} errors={}", 100.0 * i.bytes_done as f64 / i.bytes_total as f64, i.rows, i.errors)) }
    }
    p("indexed", format!("rows={} errors={} cols={}", t.nrows(), t.error_count(), t.ncols()));
    match a.get(2).map(|s| s.as_str()) {
        Some("stats") => {
            let col: usize = a[3].parse().unwrap();
            let cancel = std::sync::atomic::AtomicBool::new(false);
            let mut last = Instant::now();
            let (s, _) = t.column_stats_job(col, None, &cancel, &mut |s| { if last.elapsed().as_secs() >= 10 { last = Instant::now(); eprintln!("  stats {:.0}% peak RSS {:.0} MB", s.pct * 100.0, peak_mb()) } });
            p("stats", format!("ty={} count={} distinct={} exact={} min={:?} max={:?} mean={:?} median={:?} top={:?}", s.ty.name(), s.count, s.distinct, s.distinct_exact, s.min, s.max, s.mean, s.median, &s.top[..s.top.len().min(3)]));
        }
        Some("scan") => { // what a GUI filter does: parallel Table::get over every cell
            use rayon::prelude::*;
            let n = t.nrows();
            let hits: usize = (0..n).step_by(65536).collect::<Vec<_>>().into_par_iter().map(|s| { let mut h = 0; for r in s..(s + 65536).min(n) { for c in 0..t.row_len(r) { if t.get(r, c).contains("needle") { h += 1 } } } h }).sum();
            p("scan", format!("hits={hits}"));
        }
        Some("find") => {
            let re = regex::Regex::new(&a[3]).unwrap();
            let t1 = Instant::now();
            let hit = t.find_iter(&re, csvedit_core::FindOpts { from: (0, 0), ..Default::default() }).next();
            p("find", format!("hit={hit:?} in {:.1} ms", t1.elapsed().as_secs_f64() * 1e3));
        }
        Some("filter") => { // filter_view FILTER_REGEX [col]
            let re = regex::Regex::new(&a[3]).unwrap();
            let col = a.get(4).map(|c| c.parse::<usize>().unwrap());
            let cancel = std::sync::atomic::AtomicBool::new(false);
            let t1 = Instant::now();
            let v = t.filter_view(col, &re, &cancel, &mut |_, _| {}).unwrap();
            p("filter", format!("hits={} in {:.1} s", v.len(), t1.elapsed().as_secs_f64()));
        }
        Some("ukey") => { // declare a disk-backed unique key on COL, then time edits
            let col: usize = a[3].parse().unwrap();
            let t1 = Instant::now();
            let r = t.set_unique_key(&[col]);
            p("ukey declare", format!("{r:?} in {:.1} s", t1.elapsed().as_secs_f64()));
            let n = t.nrows();
            let mut lat = vec![];
            for i in 0..200usize {
                let row = 1 + (i * 7_919_011) % (n - 1);
                let other = 1 + (i * 104_729 + 12345) % (n - 1);
                let existing = t.get(other, col).into_owned();
                let t2 = Instant::now();
                let refused = t.set_value(row, col, &existing).is_err();
                lat.push((t2.elapsed().as_secs_f64() * 1e3, refused));
                let t2 = Instant::now();
                let ok = t.set_value(row, col, &format!("fresh-{i}")).is_ok();
                lat.push((t2.elapsed().as_secs_f64() * 1e3, !ok));
            }
            let mut ms: Vec<f64> = lat.iter().map(|x| x.0).collect();
            ms.sort_by(|x, y| x.partial_cmp(y).unwrap());
            p("ukey edits", format!("400 edits: median {:.2} ms, p99 {:.2} ms, max {:.2} ms; refused-when-expected {}/200", ms[200], ms[396], ms[399], lat.iter().step_by(2).filter(|x| x.1).count()));
            let t3 = Instant::now();
            t.undo(); t.undo();
            let _ = t.set_value(1, col, "fresh-undo");
            p("ukey after undo", format!("{:.1} ms", t3.elapsed().as_secs_f64() * 1e3));
        }
        Some("overlay") => { // a few edits, then the overlay API (must be O(edits), never O(file))
            let n = t.nrows();
            for i in 0..50usize { t.set_value(1 + i * 2_000_003 % (n - 1), 1, &format!("edit{i}")).unwrap(); }
            for i in 0..5usize { t.delete_row(1 + (i * 9_000_011) % (n - 100)).unwrap(); }
            t.insert_row(7).unwrap(); t.set_value(7, 0, "new").unwrap();
            let t1 = Instant::now();
            let lay = t.overlay_layout().unwrap();
            let e = t.overlay_edits().unwrap();
            let d = t.overlay_deleted().unwrap();
            let off = t.file_row_offset(n / 2);
            let m = t.view_to_file_row(n / 2);
            p("overlay", format!("pieces={} edits={} deleted_ranges={} off={off:?} map={m:?} in {:.3} ms", lay.pieces.len(), e.len(), d.len(), t1.elapsed().as_secs_f64() * 1e3));
        }
        Some("unique") => {
            let col: usize = a[3].parse().unwrap();
            let cancel = std::sync::atomic::AtomicBool::new(false);
            let mut last = Instant::now();
            let r = t.check_unique(&[col], 5, &cancel, &mut |d, tot| { if last.elapsed().as_secs() >= 20 { last = Instant::now(); eprintln!("  unique {:.0}% peak RSS {:.0} MB", 100.0 * d as f64 / tot as f64, peak_mb()) } }).unwrap();
            p("unique", format!("dups={} empty={} examples={:?}", r.duplicate_rows, r.empty_keys, r.examples));
        }
        _ => {}
    }
    if a.get(2).map(|s| s.as_str()) == Some("sort") {
        use csvedit_core::{SortKey, SortKind};
        let col: usize = a[3].parse().unwrap();
        let kind = match a[4].as_str() { "num" => SortKind::Numeric, "nat" => SortKind::Natural, _ => SortKind::Text };
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let mut last = Instant::now();
        t.sort_view(&[SortKey { col, kind, desc: false }], &cancel, &mut |d, tot| { if last.elapsed().as_secs() >= 10 { last = Instant::now(); eprintln!("  sort {:.0}% peak RSS {:.0} MB", 100.0 * d as f64 / tot as f64, peak_mb()) } }).unwrap();
        p("sorted", format!("rows={}", t.nrows()));
        let t1 = Instant::now();
        let mut s = 0usize;
        for r in [1usize, 2, 3, 1000, t.nrows() / 2, t.nrows() - 1] { for c in 0..t.row_len(r) { s += t.get(r, c).len() } }
        println!("  6 random rows read: {:.1} ms ({s} bytes); first sorted: {:?}", t1.elapsed().as_secs_f64() * 1e3, (0..t.row_len(1)).map(|c| t.get(1, c).into_owned()).collect::<Vec<_>>());
        t.set_value(5, 1, "EDIT-AFTER-SORT").unwrap();
        t.undo(); t.undo();
        p("undone", format!("first row now {:?}", t.get(1, 0)));
    }
    if a.get(2).map(|s| s.as_str()) == Some("save") {
        let n = t.nrows();
        for r in [1, 1000, n / 2, n - 2] { t.set_value(r, 1, "EDITED").unwrap() }
        t.insert_row(5).unwrap();
        t.delete_row(n / 3).unwrap();
        p("edits", format!("dirty={} rows={}", t.is_dirty(), t.nrows()));
        let out = std::path::Path::new(&a[3]);
        let mut last = Instant::now();
        t.save_with(out, &mut |d, tot| { if last.elapsed().as_secs() >= 10 { last = Instant::now(); eprintln!("  save {:.0}%", 100.0 * d as f64 / tot as f64) } true }).unwrap();
        p("saved", format!("rows={}", t.nrows()));
    }
}
