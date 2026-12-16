//! Group-by / pivot builder state machine (design/types-stats.md section 7-8, tests 25-32). No DuckDB here: SQL text and states only.
use quoin_core::ColType;
use quoin_gui::panels::groupby::*;

fn cols() -> Vec<(String, ColType)> { vec![("country".into(), ColType::Text), ("status".into(), ColType::Enum), ("amount".into(), ColType::Float), ("day".into(), ColType::Date), ("flag".into(), ColType::Bool)] }
fn spec(keys: &[&str], ms: Vec<Measure>) -> GroupBySpec { GroupBySpec { table: "orders".into(), keys: keys.iter().map(|s| s.to_string()).collect(), measures: ms, sort: None, limit: 0 } }
fn m(kind: AggKind, col: &str) -> Measure { Measure { kind, col: Some(col.into()) } }

#[test]
fn groupby_sql_golden_one_key() {
    let s = spec(&["country"], vec![Measure { kind: AggKind::CountRows, col: None }]);
    assert_eq!(s.sql(), "SELECT \"country\", count(*) AS \"count\" FROM \"orders\" GROUP BY \"country\" ORDER BY \"country\"");
}
#[test]
fn groupby_sql_golden_two_keys_and_sum() {
    let s = spec(&["country", "status"], vec![Measure { kind: AggKind::CountRows, col: None }, m(AggKind::Sum, "amount")]);
    assert_eq!(s.sql(), "SELECT \"country\", \"status\", count(*) AS \"count\", sum(TRY_CAST(\"amount\" AS DOUBLE)) AS \"sum_amount\" FROM \"orders\" GROUP BY \"country\", \"status\" ORDER BY \"country\", \"status\"");
}
#[test]
fn groupby_sql_golden_no_key_is_one_summary_row() {
    let s = spec(&[], vec![m(AggKind::Avg, "amount")]);
    assert_eq!(s.sql(), "SELECT avg(TRY_CAST(\"amount\" AS DOUBLE)) AS \"avg_amount\" FROM \"orders\"");
}
#[test]
fn groupby_sql_golden_no_measure_defaults_to_count() {
    let s = spec(&["status"], vec![]);
    assert_eq!(s.sql(), "SELECT \"status\", count(*) AS \"count\" FROM \"orders\" GROUP BY \"status\" ORDER BY \"status\"");
    assert_eq!(spec(&[], vec![]).sql(), "SELECT count(*) AS \"count\" FROM \"orders\"");
}
#[test]
fn groupby_sql_golden_quoted_names_and_text_min_max_count() {
    let s = spec(&["a \"b\""], vec![m(AggKind::Min, "day"), m(AggKind::Count, "country")]);
    assert_eq!(s.sql(), "SELECT \"a \"\"b\"\"\", min(NULLIF(\"day\", '')) AS \"min_day\", count(NULLIF(\"country\", '')) AS \"count_country\" FROM \"orders\" GROUP BY \"a \"\"b\"\"\" ORDER BY \"a \"\"b\"\"\"");
}
#[test]
fn groupby_sql_golden_numeric_min_max_cast_sort_and_limit() {
    let mut s = spec(&["country"], vec![m(AggKind::Max, "amount")]);
    s.sort = Some((1, true));
    s.limit = 10;
    assert_eq!(s.sql_with_types(&cols()), "SELECT \"country\", max(TRY_CAST(\"amount\" AS DOUBLE)) AS \"max_amount\" FROM \"orders\" GROUP BY \"country\" ORDER BY 2 DESC LIMIT 10");
}

#[test]
fn groupby_invalid_aggregate_is_not_offered() {
    let c = cols();
    let ty = |n: &str| c.iter().find(|x| x.0 == n).unwrap().1;
    assert!(!offered(ty("country")).contains(&AggKind::Sum), "sum on text");
    assert!(!offered(ty("day")).contains(&AggKind::Avg));
    assert!(offered(ty("amount")).contains(&AggKind::Sum) && offered(ty("amount")).contains(&AggKind::Max));
    assert!(offered(ty("day")).contains(&AggKind::Min));
    assert!(offered(ty("country")).contains(&AggKind::Count));
    assert!(!offered(ty("flag")).contains(&AggKind::Sum));
}

#[test]
fn validate_names_unknown_columns_and_invalid_pairs() {
    let c = cols();
    assert!(spec(&["nope"], vec![]).validate(&c).unwrap_err().contains("nope"));
    assert!(spec(&[], vec![m(AggKind::Sum, "country")]).validate(&c).unwrap_err().contains("sum"));
    assert!(spec(&["country"], vec![m(AggKind::Sum, "amount")]).validate(&c).is_ok());
    assert!(spec(&[], vec![Measure { kind: AggKind::Sum, col: None }]).validate(&c).is_err());
}

#[test]
fn preview_is_debounced_250ms_and_cancels_the_previous_run() {
    let mut d = Debounce::new(250);
    d.changed(1000);
    assert_eq!(d.poll(1100), None);
    d.changed(1200);
    assert_eq!(d.poll(1300), None, "the delay restarts at each change");
    let first = d.poll(1450).unwrap();
    assert_eq!(first.cancel, None);
    d.changed(1500);
    let second = d.poll(1750).unwrap();
    assert_eq!(second.cancel, Some(first.id), "the previous run is cancelled");
    assert!(!d.finish(first.id), "a stale result is dropped");
    assert!(d.finish(second.id));
    assert_eq!(d.poll(5000), None);
}

#[test]
fn builder_states_edit_detach_rebuild_with_confirm() {
    let mut b = Builder::new("orders", cols());
    b.add_key("country");
    b.add_measure(m(AggKind::Sum, "amount"));
    assert_eq!(b.state(), BuilderState::Editing);
    let sql = b.edit_as_sql();
    assert!(sql.starts_with("SELECT \"country\""));
    assert_eq!(b.state(), BuilderState::SqlDetached);
    assert!(!b.add_key("status"), "the builder is frozen while detached: SQL is never parsed back");
    assert_eq!(b.rebuild(false), RebuildAnswer::NeedsConfirm);
    assert_eq!(b.state(), BuilderState::SqlDetached);
    assert_eq!(b.rebuild(true), RebuildAnswer::Done);
    assert_eq!(b.state(), BuilderState::Editing);
    assert!(b.add_key("status"));
}

#[test]
fn builder_refuses_invalid_measures_and_reorders_keys() {
    let mut b = Builder::new("orders", cols());
    assert!(!b.add_measure(m(AggKind::Sum, "country")));
    assert!(b.add_key("country") && b.add_key("status") && !b.add_key("country"), "no duplicate key");
    b.move_key(1, -1);
    assert_eq!(b.spec().keys, vec!["status", "country"]);
    b.remove_key("status");
    assert_eq!(b.spec().keys, vec!["country"]);
}

#[test]
fn typed_errors_banner_names_the_excluded_values() {
    quoin_core::lang::set_thread_lang(Some(quoin_core::lang::Lang::Fr));
    assert_eq!(excluded_banner(41).as_deref(), Some("41 valeurs non typées exclues"));
    assert_eq!(excluded_banner(1).as_deref(), Some("1 valeur non typée exclue"));
    assert_eq!(excluded_banner(0), None);
}

#[test]
fn pivot_over_50_columns_requires_a_choice_never_truncates_silently() {
    assert_eq!(check_pivot_width(12), Ok(()));
    assert_eq!(check_pivot_width(50), Ok(()));
    assert_eq!(check_pivot_width(412), Err(PivotChoice::TooMany { found: 412, limit: 50 }));
}

#[test]
fn pivot_spec_validates_rows_column_and_value() {
    let c = cols();
    let ok = PivotSpec { table: "orders".into(), rows: vec!["country".into()], column: "status".into(), value: m(AggKind::Sum, "amount") };
    assert!(ok.validate(&c).is_ok());
    assert!(PivotSpec { rows: vec![], ..ok.clone() }.validate(&c).is_err());
    assert!(PivotSpec { rows: vec!["a".into(), "b".into(), "country".into()], ..ok.clone() }.validate(&c).is_err(), "1 or 2 row keys");
    assert!(PivotSpec { column: "country".into(), rows: vec!["country".into()], ..ok.clone() }.validate(&c).is_err(), "column key cannot also be a row key");
    assert!(PivotSpec { value: m(AggKind::Sum, "country"), ..ok.clone() }.validate(&c).is_err());
    assert!(ok.sql().starts_with("PIVOT \"orders\" ON \"status\" USING sum(TRY_CAST(\"amount\" AS DOUBLE)) GROUP BY \"country\""));
}

#[test]
fn result_tab_request_leaves_the_source_alone_and_is_named_from_the_source() {
    let b = Builder::new("orders_2026", cols());
    assert_eq!(b.result_tab_name(), "group_orders_2026.csv");
}

// ---- pivot: totals and "Top 50 + Autres" (design/types-stats.md section 8) ----
fn plan(values: &[&str], others: bool, tc: bool, tr: bool) -> PivotPlan {
    PivotPlan { spec: PivotSpec { table: "orders".into(), rows: vec!["country".into()], column: "status".into(), value: m(AggKind::Sum, "amount") },
        values: values.iter().map(|s| s.to_string()).collect(), others, total_col: tc, total_row: tr, extra: vec![] }
}

#[test]
fn pivot_plan_sql_golden_with_both_totals() {
    let p = plan(&["paid", "refund"], false, true, true);
    let agg = "sum(TRY_CAST(\"amount\" AS DOUBLE))";
    let data = format!("SELECT 0 AS _o, CAST(\"country\" AS VARCHAR) AS \"country\", {agg} FILTER (WHERE coalesce(\"status\", '') = 'paid') AS \"paid\", {agg} FILTER (WHERE coalesce(\"status\", '') = 'refund') AS \"refund\", {agg} AS \"Total\" FROM \"orders\" GROUP BY \"country\"");
    let tot = format!("SELECT 1 AS _o, 'Total' AS \"country\", {agg} FILTER (WHERE coalesce(\"status\", '') = 'paid') AS \"paid\", {agg} FILTER (WHERE coalesce(\"status\", '') = 'refund') AS \"refund\", {agg} AS \"Total\" FROM \"orders\"");
    assert_eq!(p.sql(), format!("SELECT \"country\", \"paid\", \"refund\", \"Total\" FROM ({data} UNION ALL {tot}) ORDER BY _o, \"country\""));
    assert_eq!(p.column_names(), vec!["country", "paid", "refund", "Total"]);
}

#[test]
fn pivot_without_totals_has_no_union_and_no_total_column() {
    let s = plan(&["paid"], false, false, false).sql();
    assert!(!s.contains("UNION") && !s.contains("\"Total\""), "{s}");
    let s = plan(&["paid"], false, true, false).sql();
    assert!(!s.contains("UNION") && s.contains("AS \"Total\""));
}

#[test]
fn pivot_counts_show_empty_combinations_as_null_not_zero() {
    let mut p = plan(&["paid"], false, false, false);
    p.spec.value = Measure { kind: AggKind::CountRows, col: None };
    assert!(p.sql().contains("NULLIF(count(*) FILTER (WHERE coalesce(\"status\", '') = 'paid'), 0)"), "{}", p.sql());
    p.spec.value = m(AggKind::Sum, "amount");
    assert!(!p.sql().contains("NULLIF("), "sum is already NULL on no rows");
}

#[test]
fn others_column_collects_every_value_not_kept_and_the_empty_value_is_named() {
    let p = plan(&["paid", ""], true, true, false);
    assert_eq!(p.column_names(), vec!["country", "paid", "(vide)", "Autres", "Total"]);
    let s = p.sql();
    assert!(s.contains("FILTER (WHERE NOT (coalesce(\"status\", '') = 'paid' OR coalesce(\"status\", '') = '')) AS \"Autres\""), "{s}");
    assert!(s.contains("coalesce(\"status\", '') = '' ) AS \"(vide)\"") || s.contains("FILTER (WHERE coalesce(\"status\", '') = '') AS \"(vide)\""), "{s}");
}

#[test]
fn a_value_called_total_or_like_a_key_gets_a_distinct_column_name() {
    let p = plan(&["Total", "country"], false, true, false);
    assert_eq!(p.column_names(), vec!["country", "Total", "country_2", "Total_2"]);
}

#[test]
fn quotes_in_values_are_escaped() {
    let s = plan(&["it's"], false, false, false).sql();
    assert!(s.contains("= 'it''s'"), "{s}");
}

#[test]
fn width_plan_top_and_others_only_above_50_and_refusal_is_explicit() {
    assert_eq!(plan_width(50, TooManyChoice::TopAndOthers), Ok(false));
    assert_eq!(plan_width(51, TooManyChoice::TopAndOthers), Ok(true));
    assert_eq!(plan_width(412, TooManyChoice::Refuse), Err(PivotChoice::TooMany { found: 412, limit: 50 }));
    assert_eq!(plan_width(12, TooManyChoice::Refuse), Ok(false));
}

#[test]
fn value_selection_sql_golden() {
    assert_eq!(distinct_sql("orders", "status"), "SELECT count(DISTINCT coalesce(\"status\", '')) FROM \"orders\"");
    assert_eq!(values_sql("orders", "status", None), "SELECT DISTINCT coalesce(\"status\", '') AS v FROM \"orders\" ORDER BY 1");
    assert_eq!(values_sql("orders", "status", Some(50)), "SELECT coalesce(\"status\", '') AS v, count(*) AS n FROM \"orders\" GROUP BY 1 ORDER BY n DESC, v LIMIT 50");
}

// ---- the aggregates the query engine learned: count distinct, median, stddev, first, last ----
#[test]
fn new_aggregates_are_offered_by_type_only_where_they_make_sense() {
    let names = |t| offered(t).iter().map(|k| k.name()).collect::<Vec<_>>();
    assert_eq!(names(ColType::Float), vec!["count", "count_distinct", "sum", "avg", "median", "stddev", "min", "max", "first", "last"]);
    assert_eq!(names(ColType::Text), vec!["count", "count_distinct", "min", "max", "first", "last"], "no median or stddev on text");
    assert_eq!(names(ColType::Bool), vec!["count", "count_distinct", "first", "last"]);
}

#[test]
fn new_aggregates_sql_golden_and_aliases_match_the_query_engine() {
    let s = spec(&["country"], vec![m(AggKind::CountDistinct, "status"), m(AggKind::Median, "amount"), m(AggKind::Stddev, "amount"), m(AggKind::First, "status"), m(AggKind::Last, "day")]);
    assert_eq!(s.sql(), "SELECT \"country\", count(DISTINCT NULLIF(\"status\", '')) AS \"count_distinct_status\", median(TRY_CAST(\"amount\" AS DOUBLE)) AS \"median_amount\", stddev_samp(TRY_CAST(\"amount\" AS DOUBLE)) AS \"stddev_amount\", first(NULLIF(\"status\", '')) AS \"first_status\", last(NULLIF(\"day\", '')) AS \"last_day\" FROM \"orders\" GROUP BY \"country\" ORDER BY \"country\"");
    assert!(s.validate(&cols()).is_ok());
    assert!(spec(&[], vec![m(AggKind::Median, "country")]).validate(&cols()).is_err());
}

#[test]
fn count_distinct_in_a_pivot_is_null_on_an_empty_combination() {
    let mut p = plan(&["paid"], false, false, false);
    p.spec.value = m(AggKind::CountDistinct, "country");
    assert!(p.sql().contains("NULLIF(count(DISTINCT NULLIF(\"country\", '')) FILTER (WHERE"), "{}", p.sql());
}

#[test]
fn pivot_with_three_values_makes_one_column_per_value_and_measure_and_per_total() {
    let mut p = plan(&["paid", "refund"], true, true, true);
    p.extra = vec![Measure { kind: AggKind::CountRows, col: None }, m(AggKind::Median, "amount")];
    assert_eq!(p.measures().len(), 3);
    assert_eq!(p.column_names(), vec![
        "country",
        "paid \u{b7} sum_amount", "paid \u{b7} count", "paid \u{b7} median_amount",
        "refund \u{b7} sum_amount", "refund \u{b7} count", "refund \u{b7} median_amount",
        "Autres \u{b7} sum_amount", "Autres \u{b7} count", "Autres \u{b7} median_amount",
        "Total \u{b7} sum_amount", "Total \u{b7} count", "Total \u{b7} median_amount"]);
    let s = p.sql();
    assert!(s.contains("median(TRY_CAST(\"amount\" AS DOUBLE)) FILTER (WHERE coalesce(\"status\", '') = 'paid') AS \"paid \u{b7} median_amount\""), "{s}");
    assert!(s.contains("NULLIF(count(*) FILTER (WHERE coalesce(\"status\", '') = 'refund'), 0) AS \"refund \u{b7} count\""), "{s}");
    assert_eq!(s.matches("UNION ALL").count(), 1);
}

#[test]
fn pivot_values_are_limited_to_three_and_must_be_valid() {
    let c = cols();
    let ok = PivotSpec { table: "orders".into(), rows: vec!["country".into()], column: "status".into(), value: m(AggKind::Sum, "amount") };
    assert!(validate_pivot_values(&ok, &[], &c).is_ok());
    let three = vec![m(AggKind::Count, "status"), m(AggKind::Max, "day")];
    assert!(validate_pivot_values(&ok, &three, &c).is_ok());
    assert!(validate_pivot_values(&ok, &[three[0].clone(), three[1].clone(), three[0].clone()], &c).is_err(), "at most 3 values in all");
    assert!(validate_pivot_values(&ok, &[m(AggKind::Sum, "country")], &c).is_err(), "sum of a text column is not offered");
    assert!(validate_pivot_values(&ok, &[ok.value.clone()], &c).is_err(), "the same measure twice would make two identical columns");
}

#[test]
fn an_out_of_memory_error_from_the_engine_is_explained_not_dumped() {
    quoin_core::lang::set_thread_lang(Some(quoin_core::lang::Lang::Fr));
    let raw = "Out of Memory Error: could not allocate block of size 32.0 MiB (552.2 MiB/572.2 MiB used)\n\nPossible solutions:\n* Reducing the number of threads";
    let m = friendly_error(raw);
    assert!(m.starts_with("Mémoire insuffisante"), "{m}");
    assert!(!m.contains("Possible solutions"), "the engine's advice about SET threads is not for the owner");
    assert_eq!(friendly_error("Parser Error: syntax error at or near \"x\""), "Parser Error: syntax error at or near \"x\"", "other errors pass through unchanged");
}

#[test]
fn a_spill_limit_error_names_the_temporary_disk_space() {
    quoin_core::lang::set_thread_lang(Some(quoin_core::lang::Lang::Fr));
    let m = friendly_error("Out of Memory Error: failed to offload data block of size 256.0 KiB (3.8 GiB/3.8 GiB used).\nThis limit was set by the 'max_temp_directory_size' setting.");
    assert!(m.contains("disque") && !m.contains("max_temp_directory_size"), "{m}");
}

#[cfg(feature = "sql")]
#[test]
fn a_median_on_a_big_file_takes_the_spilling_plan_and_only_then() {
    use quoin_gui::panels::groupby::*;
    use quoin_query::Agg;
    let m = |kind, col: Option<&str>| Measure { kind, col: col.map(String::from) };
    let spec = |measures: Vec<Measure>, sort, limit| GroupBySpec { table: "t".into(), keys: vec!["k".into()], measures, sort, limit };
    // with a median: the row count and the median map, in order
    let a = spilling_aggs(&spec(vec![m(AggKind::CountRows, None), m(AggKind::Median, Some("amount")), m(AggKind::Sum, Some("amount"))], None, 0)).unwrap();
    assert_eq!(a, vec![(Agg::Count, "*".to_string()), (Agg::Median, "amount".to_string()), (Agg::Sum, "amount".to_string())]);
    // no median: the plain SQL is fine; a sort or a limit of the panel's own is not covered by the plan
    assert!(spilling_aggs(&spec(vec![m(AggKind::Sum, Some("amount"))], None, 0)).is_none());
    assert!(spilling_aggs(&spec(vec![m(AggKind::Median, Some("amount"))], Some((1, true)), 0)).is_none());
    assert!(spilling_aggs(&spec(vec![m(AggKind::Median, Some("amount"))], None, 10)).is_none());
}

#[cfg(feature = "sql")]
#[test]
fn the_panel_runs_a_median_on_a_big_file_through_the_spilling_plan_and_gets_the_same_numbers() {
    use quoin_core::{OpenOptions, Table};
    use std::sync::atomic::Ordering;
    let dir = std::env::temp_dir().join(format!("quoin-gb-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("t.csv");
    let mut csv = String::from("k,v\n");
    for i in 0..200 { csv.push_str(&format!("{},{}\n", i % 3, i * 7 % 101)); }
    std::fs::write(&path, csv).unwrap();
    let table = |p: &std::path::Path| std::sync::Arc::new(std::sync::RwLock::new(Table::open(p, &OpenOptions::default()).unwrap()));
    let spec = GroupBySpec { table: "t".into(), keys: vec!["k".into()], measures: vec![Measure { kind: AggKind::CountRows, col: None }, Measure { kind: AggKind::Median, col: Some("v".into()) }], sort: None, limit: 0 };
    let sql = spec.sql();
    // small file: plain SQL
    let before = quoin_query::SPILLING_MEDIAN_RUNS.load(Ordering::Relaxed);
    let plain = run_preview_spec(table(&path), Some(path.clone()), "t".into(), sql.clone(), Some(spec.clone())).unwrap();
    assert_eq!(quoin_query::SPILLING_MEDIAN_RUNS.load(Ordering::Relaxed), before, "a small file does not need the spilling plan");
    // the threshold forced to 1 byte: the same spec takes the spilling plan, same rows
    unsafe { std::env::set_var("QUOIN_SQL_BIG_BYTES", "1"); std::env::set_var("QUOIN_PARQUET_CACHE", "off") } // no cache file for a test
    let big = run_preview_spec(table(&path), Some(path.clone()), "t".into(), sql, Some(spec)).unwrap();
    unsafe { std::env::remove_var("QUOIN_SQL_BIG_BYTES"); std::env::remove_var("QUOIN_PARQUET_CACHE") }
    assert_eq!(quoin_query::SPILLING_MEDIAN_RUNS.load(Ordering::Relaxed), before + 1, "the panel reached the spilling plan");
    assert_eq!(big.columns, plain.columns);
    assert_eq!(big.rows, plain.rows, "same medians either way");
    let _ = std::fs::remove_dir_all(&dir);
}
