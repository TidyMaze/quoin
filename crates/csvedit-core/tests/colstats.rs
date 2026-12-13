//! Column types, type errors, progressive stats, distinct values, unique keys, replace preview (design/types-stats.md, search.md).
use csvedit_core::*;
use regex::Regex;
use std::sync::atomic::{AtomicBool, Ordering};

fn opts() -> OpenOptions { OpenOptions { delimiter: Some(b','), ..Default::default() } }
fn tbl(rows: &[&str]) -> Table { Table::from_bytes(format!("c\n{}\n", rows.join("\n")).into_bytes(), &opts()).unwrap() }
fn col(vals: impl IntoIterator<Item = String>) -> Table { let v: Vec<String> = vals.into_iter().collect(); Table::from_bytes(format!("c\n{}\n", v.join("\n")).into_bytes(), &opts()).unwrap() }
fn st(t: &Table) -> ColumnStats { t.column_stats().remove(0) }
fn no() -> AtomicBool { AtomicBool::new(false) }

#[test]
fn detect_int_column_is_int_100() {
    let s = st(&col((0..1000).map(|i| i.to_string())));
    assert_eq!((s.ty, s.confidence, s.type_errors, s.confident), (ColType::Int, 1.0, 0, true));
}

#[test]
fn one_percent_rule_boundaries() {
    let mk = |bad: usize| col((0..1000).map(|i| if i < bad { "oops".to_string() } else { format!("{i}.5") }));
    let s = st(&mk(10)); // 99 %
    assert_eq!((s.ty, s.type_errors, s.confident), (ColType::Float, 10, true));
    let s = st(&mk(11)); // 98.9 %: still float, flagged, not confident
    assert_eq!((s.ty, s.type_errors, s.confident), (ColType::Float, 11, false));
    let s = st(&mk(100)); // 90 %
    assert_eq!((s.ty, s.type_errors), (ColType::Float, 100));
    assert_eq!(st(&mk(110)).ty, ColType::Text); // 89 %
}

#[test]
fn ints_with_one_float_are_float_not_int_with_error() {
    let s = st(&tbl(&["1", "2", "3.5", "4"]));
    assert_eq!((s.ty, s.type_errors), (ColType::Float, 0));
}

#[test]
fn ambiguous_date_is_date_unresolved_and_a_13_resolves_it() {
    let s = st(&tbl(&["01/02/2026", "03/04/2026"]));
    assert_eq!((s.ty, s.date_unresolved, s.type_errors), (ColType::Date, true, 0));
    let s = st(&tbl(&["01/02/2026", "13/04/2026"]));
    assert_eq!((s.ty, s.date_unresolved, s.type_errors), (ColType::Date, false, 0));
    let s = st(&col((0..100).map(|i| if i == 50 { "2026-02-30".to_string() } else { "2026-01-02".to_string() }))); // Feb 30 does not exist
    assert_eq!((s.ty, s.type_errors), (ColType::Date, 1));
}

#[test]
fn datetime_and_date_are_distinct_types() {
    assert_eq!(st(&tbl(&["2026-01-02T10:11:12Z", "2026-01-02 10:11", "2026-01-03T00:00:00.123+01:00"])).ty, ColType::Datetime);
    assert_eq!(st(&tbl(&["2026-01-02", "2026-01-03"])).ty, ColType::Date);
    assert_eq!(st(&tbl(&["2026-01-02T25:00:00"])).ty, ColType::Text);
}

#[test]
fn bool_vocabularies_one_per_column() {
    assert_eq!(st(&tbl(&["yes", "no", "YES"])).ty, ColType::Bool);
    assert_eq!(st(&tbl(&["oui", "non"])).ty, ColType::Bool);
    assert_eq!(st(&tbl(&["t", "f", "t"])).ty, ColType::Bool);
    assert_eq!(st(&tbl(&["yes", "true", "no", "false"])).ty, ColType::Text); // mixed vocabularies
}

#[test]
fn enum_threshold_256_and_one_percent() {
    assert_eq!(st(&col((0..1000).map(|i| format!("k{}", i % 5)))).ty, ColType::Enum);
    assert_eq!(st(&col((0..100).map(|i| format!("k{}", i % 5)))).ty, ColType::Text); // 5 > 1 % of 100
    assert_eq!(st(&col((0..100_000).map(|i| format!("k{}", i % 300)))).ty, ColType::Text); // 300 > 256
    assert_eq!(st(&col((0..100_000).map(|i| format!("k{}", i % 256)))).ty, ColType::Enum);
}

#[test]
fn empty_column_and_nulls() {
    let s = st(&tbl(&["", "", ""]));
    assert_eq!((s.ty, s.empty, s.count), (ColType::Empty, 3, 3));
}

#[test]
fn detection_never_modifies_cells_or_dirty_flag() {
    let t = tbl(&["12,5€", "1", "01/02/2026"]);
    let before = t.to_bytes();
    let _ = t.column_stats();
    assert_eq!(t.to_bytes(), before);
    assert!(!t.is_dirty());
}

#[test]
fn locale_decimal_comma_and_thousands() {
    let t = tbl(&["\"1 234,50\"", "\"12,5\"", "7"]);
    let fr = TypeSpec { ty: ColType::Float, locale: NumLocale::FR, date: DateFmt::Auto };
    let en = TypeSpec { ty: ColType::Float, locale: NumLocale::EN, date: DateFmt::Auto };
    let e = t.type_errors(0, &fr, 100, &no(), &mut |_, _| {}).unwrap();
    assert_eq!(e.total, 0);
    let e = t.type_errors(0, &en, 100, &no(), &mut |_, _| {}).unwrap();
    assert_eq!((e.total, e.first.iter().map(|x| x.value.as_str()).collect::<Vec<_>>()), (2, vec!["1 234,50", "12,5"]));
    let s = t.column_stats_job(0, Some(fr), &no(), &mut |_| {}).0;
    assert_eq!((s.ty, s.type_errors, s.mean), (ColType::Float, 0, Some((1234.5 + 12.5 + 7.0) / 3.0)));
    assert!(NumLocale::new(',', Some(',')).is_err()); // decimal == thousands rejected
    assert_eq!(NumLocale::DE.parse("1.234,5"), Some(1234.5));
    assert_eq!(NumLocale::EN.parse("1,23,4"), None); // bad grouping is an error, never guessed
}

#[test]
fn type_error_cells_are_listed_not_converted() {
    let mut rows: Vec<String> = (0..50).map(|i| format!("{i}.5")).collect();
    rows[7] = "\"12,5€\"".into();
    rows[30] = "n/a".into();
    let t = col(rows);
    let e = t.type_errors(0, &TypeSpec::auto(ColType::Float), 10, &no(), &mut |_, _| {}).unwrap();
    assert_eq!((e.total, e.expected), (2, ColType::Float));
    assert_eq!((e.first[0].row, e.first[0].value.as_str()), (8, "12,5€")); // view row (header = 0)
    assert_eq!(t.get(8, 0), "12,5€");
    assert!(!t.is_read_only(), "type errors are not parse errors");
    let e = t.type_errors(0, &TypeSpec::auto(ColType::Float), 1, &no(), &mut |_, _| {}).unwrap();
    assert_eq!((e.total, e.first.len()), (2, 1)); // limit caps the list, not the count
}

#[test]
fn typed_error_cells_excluded_from_numeric_stats_and_counted() {
    let s = st(&tbl(&["1", "2", "3", "x", "4"]));
    assert_eq!((s.ty, s.type_errors, s.mean, s.min.as_deref(), s.max.as_deref()), (ColType::Text, 0, None, Some("1"), Some("x")));
    let t = col((0..200).map(|i| if i == 3 { "x".to_string() } else { i.to_string() }));
    let s = st(&t);
    assert_eq!((s.ty, s.type_errors), (ColType::Int, 1));
    assert_eq!((s.min.as_deref(), s.max.as_deref()), (Some("0"), Some("199")));
    assert_eq!(s.mean, Some((0..200).filter(|&i| i != 3).sum::<i32>() as f64 / 199.0));
}

#[test]
fn text_has_no_mean_dates_have_span() {
    let s = st(&tbl(&["b", "a", "c"]));
    assert!(s.mean.is_none() && s.median.is_none());
    assert_eq!((s.min_len, s.max_len), (Some(1), Some(1)));
    let s = st(&tbl(&["2026-01-01", "2026-01-31"]));
    assert_eq!((s.ty, s.span_days, s.min.as_deref(), s.max.as_deref()), (ColType::Date, Some(30), Some("2026-01-01"), Some("2026-01-31")));
}

#[test]
fn stats_exact_vs_naive_on_a_big_column() {
    let n = 20_000usize;
    let vals: Vec<i64> = (0..n as i64).map(|i| (i * 7919) % 1013 - 500).collect();
    let t = col(vals.iter().enumerate().map(|(i, v)| if i % 50 == 0 { String::new() } else { v.to_string() }));
    let s = st(&t);
    let nn: Vec<i64> = vals.iter().enumerate().filter(|(i, _)| i % 50 != 0).map(|(_, v)| *v).collect();
    assert_eq!((s.count, s.empty), (n, n / 50));
    assert_eq!(s.min.as_deref(), Some(nn.iter().min().unwrap().to_string().as_str()));
    assert_eq!(s.max.as_deref(), Some(nn.iter().max().unwrap().to_string().as_str()));
    let mean = nn.iter().sum::<i64>() as f64 / nn.len() as f64;
    assert!((s.mean.unwrap() - mean).abs() < 1e-9);
    let mut u = nn.clone(); u.sort(); u.dedup();
    assert_eq!((s.distinct, s.distinct_exact), (u.len(), true));
    let mut sorted = nn.clone(); sorted.sort();
    let med = s.median.unwrap();
    assert!((med - sorted[sorted.len() / 2] as f64).abs() <= 5.0, "median {med}");
    assert!(s.stddev.unwrap() > 100.0);
}

#[test]
fn progressive_stats_are_monotonic_approx_until_done_and_resume_equals_one_shot() {
    let t = col((0..5000).map(|i| (i % 321).to_string()));
    let mut state = t.stats_state(0, None);
    let (mut last_pct, mut last_count) = (0.0f32, 0usize);
    let mut steps = 0;
    while !t.stats_step(&mut state, 300) {
        let s = state.snapshot();
        assert!(s.approx && s.pct >= last_pct && s.count >= last_count && s.pct < 1.0);
        (last_pct, last_count) = (s.pct, s.count);
        steps += 1;
    }
    assert!(steps >= 10);
    let fin = state.snapshot();
    assert!(!fin.approx && fin.pct == 1.0);
    let one = st(&t);
    assert_eq!((fin.count, fin.distinct, fin.ty, fin.min.clone(), fin.max.clone()), (one.count, one.distinct, one.ty, one.min.clone(), one.max.clone()));
    assert_eq!(fin.mean, one.mean);
}

#[test]
fn job_cancel_keeps_partial_and_resume_continues() {
    let t = col((0..20_000).map(|i| i.to_string()));
    let c = AtomicBool::new(false);
    let mut seen = 0;
    let (partial, state) = t.column_stats_job_with(0, None, &c, &mut |s| { seen += 1; if s.pct > 0.3 { c.store(true, Ordering::Relaxed) } }, std::time::Duration::ZERO);
    assert!(partial.approx && partial.pct > 0.3 && partial.pct < 1.0 && seen >= 1);
    let mut state = state.expect("a cancelled job returns its state");
    let at = state.snapshot().count;
    while !t.stats_step(&mut state, 1000) {}
    let fin = state.snapshot();
    assert_eq!((at < fin.count, fin.count), (true, 20_000)); // continued, did not restart
    assert_eq!(fin.max.as_deref(), Some("19999"));
}

#[test]
fn distinct_above_cap_is_hyperloglog_within_two_percent() {
    let t = col((0..60_000).map(|i| format!("v{i}")));
    let mut state = t.stats_state_with(0, None, &StatsOpts { exact_distinct_cap: 1000, ..StatsOpts::default() });
    while !t.stats_step(&mut state, 5000) {}
    let s = state.snapshot();
    assert!(!s.distinct_exact && s.distinct_capped);
    assert!((s.distinct as f64 - 60_000.0).abs() / 60_000.0 < 0.02, "estimate {}", s.distinct);
}

#[test]
fn top_values_with_counts() {
    let t = col((0..1000).map(|i| if i % 10 < 6 { "paid".to_string() } else if i % 10 < 8 { "refund".to_string() } else { format!("o{}", i % 7) }));
    let s = st(&t);
    assert_eq!(s.top[0], ("paid".to_string(), 600));
    assert_eq!(s.top[1], ("refund".to_string(), 200));
}

#[test]
fn distinct_values_counts_limit_overflow_cancel() {
    let t = col((0..1000).map(|i| format!("k{}", i % 4)));
    let d = t.distinct_values(0, 10, &no(), &mut |_, _| {}).unwrap();
    assert_eq!((d.overflow, d.values.len()), (false, 4));
    assert_eq!(d.values[0], ("k0".to_string(), 250));
    let t2 = col((0..1000).map(|i| format!("k{i}")));
    let d = t2.distinct_values(0, 10, &no(), &mut |_, _| {}).unwrap();
    assert!(d.overflow && d.values.is_empty());
    let c = AtomicBool::new(true);
    assert!(t2.distinct_values(0, 10_000, &c, &mut |_, _| {}).is_err());
}

#[test]
fn unique_key_reports_duplicates_and_empty_keys() {
    let t = Table::from_bytes(b"a,b,v\n1,x,0\n2,y,1\n1,x,2\n3,,3\n3,,4\n1,z,5\n2,y,6\n".to_vec(), &opts()).unwrap();
    let r = t.check_unique(&[0, 1], 100, &no(), &mut |_, _| {}).unwrap();
    assert_eq!((r.duplicate_rows, r.empty_keys), (2, 2));
    assert_eq!(r.examples, vec![(1, 3), (2, 7)]); // (first row, repeated row) in view rows
    let r = t.check_unique(&[0], 1, &no(), &mut |_, _| {}).unwrap();
    assert_eq!((r.duplicate_rows, r.examples.len()), (4, 1));
    let r = t.check_unique(&[2], 100, &no(), &mut |_, _| {}).unwrap();
    assert_eq!(r.duplicate_rows, 0);
}

#[test]
fn unique_key_multi_pass_equals_single_pass() {
    let t = col((0..30_000).map(|i| format!("{}", (i * 31) % 20_000)));
    let one = t.check_unique(&[0], 1_000_000, &no(), &mut |_, _| {}).unwrap();
    let many = t.check_unique_with(&[0], 1_000_000, &no(), &mut |_, _| {}, &UniqueOpts { max_keys_in_memory: 700 }).unwrap();
    assert_eq!((one.duplicate_rows, one.examples.len()), (10_000, 10_000));
    assert_eq!(one.duplicate_rows, many.duplicate_rows);
    let (mut a, mut b) = (one.examples.clone(), many.examples.clone());
    a.sort(); b.sort();
    assert_eq!(a, b);
}

#[test]
fn replace_preview_is_lazy_skips_unchanged_and_replace_all_is_one_undo_step() {
    let t0 = Table::from_bytes(b"a,b\nfoo 1,bar\nbar,foo 22\nxx,yy\nfoo 3,foo 4\n".to_vec(), &opts()).unwrap();
    let re = Regex::new(r"foo (\d+)").unwrap();
    let got: Vec<_> = t0.replace_preview(&re, "<$1>", ReplaceScope::default()).collect();
    assert_eq!(got, vec![
        Replacement { row: 1, col: 0, before: "foo 1".into(), after: "<1>".into() },
        Replacement { row: 2, col: 1, before: "foo 22".into(), after: "<22>".into() },
        Replacement { row: 4, col: 0, before: "foo 3".into(), after: "<3>".into() },
        Replacement { row: 4, col: 1, before: "foo 4".into(), after: "<4>".into() }]);
    let one_col: Vec<_> = t0.replace_preview(&re, "<$1>", ReplaceScope { col: Some(1), ..ReplaceScope::default() }).collect();
    assert_eq!(one_col.len(), 2);
    let mut t = t0;
    let n = t.replace_all(&re, "<$1>", ReplaceScope::default(), &no()).unwrap();
    assert_eq!(n, 4);
    assert_eq!(t.to_bytes(), b"a,b\n<1>,bar\nbar,<22>\nxx,yy\n<3>,<4>\n");
    assert!(t.undo());
    assert_eq!(t.to_bytes(), b"a,b\nfoo 1,bar\nbar,foo 22\nxx,yy\nfoo 3,foo 4\n");
    assert!(!t.can_undo());
}

#[test]
fn filter_view_u32_cancellable() {
    let t = Table::from_bytes(b"a,b\nfoo,1\nbar,2\nfood,3\n".to_vec(), &opts()).unwrap();
    let re = Regex::new("^foo").unwrap();
    assert_eq!(t.filter_view(Some(0), &re, &no(), &mut |_, _| {}).unwrap(), vec![1u32, 3]);
    let c = AtomicBool::new(true);
    assert!(t.filter_view(None, &re, &c, &mut |_, _| {}).is_err());
}
