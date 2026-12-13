//! sort_perm: stable, multi-key, parallel, cancellable, external merge under a memory budget; sort_by applies it.
use csvedit_core::*;
use proptest::prelude::*;
use std::sync::atomic::{AtomicBool, Ordering};

fn opts() -> OpenOptions { OpenOptions { delimiter: Some(b','), ..Default::default() } }
fn csv(rows: &[(&str, &str)]) -> Vec<u8> {
    let mut s = String::from("a,b\n");
    for (a, b) in rows { s.push_str(&format!("\"{}\",\"{}\"\n", a.replace('"', "\"\""), b.replace('"', "\"\""))) }
    s.into_bytes()
}
fn none() -> AtomicBool { AtomicBool::new(false) }
fn key(col: usize, kind: SortKind, desc: bool) -> SortKey { SortKey { col, kind, desc } }

#[test]
fn single_key_numeric_text_natural_and_desc() {
    let t = Table::from_bytes(csv(&[("10", "x"), ("9", "y"), ("abc", "z"), ("-1.5", "w"), ("9", "v"), ("", "u")]), &opts()).unwrap();
    let p = |k| t.sort_perm(&[k], &none(), &mut |_, _| {}).unwrap().to_vec();
    // data rows 0..6 ; numeric: -1.5(3), 9(1), 9(4) stable, 10(0), then unparsable in original order: abc(2), ""(5)
    assert_eq!(p(key(0, SortKind::Numeric, false)), vec![3, 1, 4, 0, 2, 5]);
    // desc numeric: unparsable still last
    assert_eq!(p(key(0, SortKind::Numeric, true)), vec![0, 1, 4, 3, 2, 5]);
    assert_eq!(p(key(0, SortKind::Text, false)), vec![5, 3, 0, 1, 4, 2]);
    assert_eq!(p(key(0, SortKind::Text, true)), vec![2, 1, 4, 0, 3, 5]);
    assert_eq!(p(key(0, SortKind::Natural, false)), vec![5, 3, 1, 4, 0, 2]);
}

#[test]
fn multi_key_is_lexicographic_and_stable() {
    let t = Table::from_bytes(csv(&[("b", "2"), ("a", "2"), ("b", "1"), ("a", "2"), ("a", "10")]), &opts()).unwrap();
    let p = t.sort_perm(&[key(0, SortKind::Text, false), key(1, SortKind::Numeric, true)], &none(), &mut |_, _| {}).unwrap().to_vec();
    assert_eq!(p, vec![4, 1, 3, 0, 2]);
}

#[test]
fn sort_by_applies_perm_and_is_one_undo_step() {
    let mut t = Table::from_bytes(csv(&[("3", "c"), ("1", "a"), ("2", "b")]), &opts()).unwrap();
    t.sort_by(0, SortKind::Numeric, false).unwrap();
    assert_eq!((1..4).map(|r| t.get(r, 1).into_owned()).collect::<Vec<_>>(), ["a", "b", "c"]);
    assert_eq!(t.get(0, 0), "a");
    t.undo();
    assert_eq!(t.get(1, 1), "c");
    assert!(!t.can_undo());
}

fn arb_val() -> impl Strategy<Value = String> {
    prop_oneof![Just("".to_string()), "[0-9]{1,4}", "-?[0-9]{1,3}\\.[0-9]{1,2}", "[a-cA-C]{0,3}[0-9]{0,3}[a-c ]{0,2}", "[a-z\u{e9}\u{4e2d}]{0,5}", Just("x\u{0}y".to_string())]
}
fn reference(rows: &[(String, String)], keys: &[SortKey]) -> Vec<usize> {
    // oracle = the previous single-key semantics, applied key by key from the last to the first (stable multi-pass)
    let mut idx: Vec<usize> = (0..rows.len()).collect();
    for k in keys.iter().rev() {
        let v = |i: usize| if k.col == 0 { rows[i].0.clone() } else { rows[i].1.clone() };
        idx.sort_by(|&x, &y| {
            let (a, b) = (v(x), v(y));
            match k.kind {
                SortKind::Numeric => {
                    let n = |s: &str| s.trim().parse::<f64>().ok().filter(|x| !x.is_nan());
                    match (n(&a), n(&b)) {
                        (Some(p), Some(q)) => { let o = p.partial_cmp(&q).unwrap(); if k.desc { o.reverse() } else { o } }
                        (Some(_), None) => std::cmp::Ordering::Less, (None, Some(_)) => std::cmp::Ordering::Greater, _ => std::cmp::Ordering::Equal,
                    }
                }
                SortKind::Text => { let o = a.cmp(&b); if k.desc { o.reverse() } else { o } }
                SortKind::Natural => { let o = nat(&a, &b); if k.desc { o.reverse() } else { o } }
            }
        });
    }
    idx
}
fn nat(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if a[i].is_ascii_digit() && b[j].is_ascii_digit() {
            let (si, sj) = (i, j);
            while i < a.len() && a[i].is_ascii_digit() { i += 1 }
            while j < b.len() && b[j].is_ascii_digit() { j += 1 }
            let (x, y) = (std::str::from_utf8(&a[si..i]).unwrap().trim_start_matches('0'), std::str::from_utf8(&b[sj..j]).unwrap().trim_start_matches('0'));
            let o = x.len().cmp(&y.len()).then_with(|| x.cmp(y));
            if o != Ordering::Equal { return o }
        } else {
            let o = a[i].to_ascii_lowercase().cmp(&b[j].to_ascii_lowercase());
            if o != Ordering::Equal { return o }
            i += 1; j += 1;
        }
    }
    (a.len() - i).cmp(&(b.len() - j))
}
fn arb_key() -> impl Strategy<Value = SortKey> {
    (0usize..2, prop_oneof![Just(SortKind::Text), Just(SortKind::Numeric), Just(SortKind::Natural)], any::<bool>()).prop_map(|(col, kind, desc)| SortKey { col, kind, desc })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]
    #[test]
    fn matches_reference_in_memory_and_external(rows in proptest::collection::vec((arb_val(), arb_val()), 0..60), keys in proptest::collection::vec(arb_key(), 1..4),
                                                budget in 1usize..400, mem_perm in prop_oneof![Just(0usize), Just(1usize << 30)]) {
        let pairs: Vec<(&str, &str)> = rows.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        let t = Table::from_bytes(csv(&pairs), &opts()).unwrap();
        let want = reference(&rows, &keys);
        let o = SortOpts { mem_budget: budget, perm_in_memory_rows: mem_perm, ..SortOpts::default() };
        let got = t.sort_perm_with(&keys, &none(), &mut |_, _| {}, &o).unwrap();
        prop_assert_eq!(got.len(), rows.len());
        prop_assert_eq!(got.to_vec().into_iter().map(|x| x as usize).collect::<Vec<_>>(), want.clone());
        for (i, &w) in want.iter().enumerate() { prop_assert_eq!(got.get(i), w as u32) }
        let big = t.sort_perm(&keys, &none(), &mut |_, _| {}).unwrap();
        prop_assert_eq!(big.to_vec(), got.to_vec());
    }
}

#[test]
fn external_merge_used_and_disk_perm_when_over_budget() {
    let rows: Vec<(String, String)> = (0..5000).map(|i| (format!("k{}", (i * 7919) % 1000), i.to_string())).collect();
    let pairs: Vec<(&str, &str)> = rows.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    let t = Table::from_bytes(csv(&pairs), &opts()).unwrap();
    let o = SortOpts { mem_budget: 4096, perm_in_memory_rows: 100, ..SortOpts::default() };
    let p = t.sort_perm_with(&[key(0, SortKind::Text, false)], &none(), &mut |_, _| {}, &o).unwrap();
    assert!(p.is_disk() && o.mem_budget < 5000 * 20);
    assert_eq!(p.to_vec(), t.sort_perm(&[key(0, SortKind::Text, false)], &none(), &mut |_, _| {}).unwrap().to_vec());
}

#[test]
fn cancel_and_progress() {
    let rows: Vec<(String, String)> = (0..20000).map(|i| (((i * 7919) % 1000).to_string(), i.to_string())).collect();
    let pairs: Vec<(&str, &str)> = rows.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    let t = Table::from_bytes(csv(&pairs), &opts()).unwrap();
    let c = AtomicBool::new(false);
    let (mut last, mut calls) = (0u64, 0);
    let r = t.sort_perm_with(&[key(0, SortKind::Numeric, false)], &c, &mut |d, tot| { assert!(d >= last && d <= tot); last = d; calls += 1 }, &SortOpts { mem_budget: 20_000, ..SortOpts::default() });
    assert!(r.is_ok() && calls > 2);
    let n = std::cell::Cell::new(0);
    let c2 = AtomicBool::new(false);
    let r = t.sort_perm_with(&[key(0, SortKind::Numeric, false)], &c2, &mut |_, _| { n.set(n.get() + 1); if n.get() == 2 { c2.store(true, Ordering::Relaxed) } }, &SortOpts { mem_budget: 20_000, ..SortOpts::default() });
    assert!(matches!(r, Err(SortError::Cancelled)));
}

#[test]
fn refuses_while_errors_or_out_of_range() {
    let t = Table::from_bytes(b"a,b\n1\n".to_vec(), &opts()).unwrap();
    assert!(matches!(t.sort_perm(&[key(0, SortKind::Text, false)], &none(), &mut |_, _| {}), Err(SortError::ReadOnly(_))));
    let t = Table::from_bytes(csv(&[("1", "2")]), &opts()).unwrap();
    assert!(matches!(t.sort_perm(&[key(5, SortKind::Text, false)], &none(), &mut |_, _| {}), Err(SortError::OutOfRange)));
}
