# SQL and analytics (group-by, pivot, stats)

Purpose: SQL over the open table, group-by and pivot builders, with DuckDB as embedded engine behind the `sql` feature.
Design: [../../../design/sql-join.md](../../../design/sql-join.md), [../../../design/types-stats.md](../../../design/types-stats.md) 7-8. ADRs: 0008, 0016. Technical: [../technical/query-engine.md](../technical/query-engine.md).

## Behaviour
Our strict validator is the authority: a table with strict errors is not queryable. A clean file is a VIEW over `read_csv` (no copy); an edited unsaved table is what the query sees. Typed views (`t_typed`) use TRY_CAST by our `ColType`; a non-conforming cell becomes NULL, never an error. Only one read-only SELECT/WITH is accepted (no multi-statement injection). Queries run off thread, page, and cancel. Hostile column names are quoted.

## Limits
`memory_limit` 600 MB default, clamped to 800 MB (`QUOIN_SQL_MEMORY_MB`), 2 threads (`QUOIN_SQL_THREADS`), spill to temp dir, `max_temp_directory_size` 4096 MB. Without feature `sql` the CLI, MCP and GUI say so (`Unsupported`).

## Acceptance criteria
| # | Criterion | Test | Status |
|---|---|---|---|
| Q1 | count/select basics; corpus cells equal core | query `load_select::{count_on_basic,every_ok_corpus_file_matches_core_cells}` | done |
| Q2 | strict refusal on bad file | query `load_select::strict_refusal_on_bad_file` | done |
| Q3 | read-only selects only | query `load_select::only_read_only_selects_are_accepted` | done |
| Q4 | empty string stays empty, not NULL; lenient ragged pads NULL | query `load_select::{empty_string_stays_empty_not_null,lenient_ragged_pads_with_null_through_appender}` | done |
| Q5 | edited unsaved table is what the query sees | query `load_select::edited_unsaved_table_is_what_the_query_sees`; gui `sql_session::a_second_run_after_an_edit_sees_the_new_version` | done |
| Q6 | async run, paging, cancel | query `load_select::{query_runs_off_thread_and_can_be_cancelled,paging_and_unusual_headers}`; gui `sql_session::run_is_async_and_pages_come_back` | done |
| Q7 | typed view casts | query `typed::*` | done |
| Q8 | group-by, pivot, hostile names cannot inject, stats | query `analytics::{group_by_count_sum_avg_min_max,group_by_unknown_column_and_hostile_name,pivot_sum_by_two_dimensions,pivot_with_hostile_values_cannot_inject,stats_per_column}` | done |
| Q9 | limits applied, under 1 GB, spill on big sort | query `limits::{default_limits_are_under_1gb_and_applied,custom_limits_and_env_override,big_sort_spills_instead_of_failing}` | done |
| Q10 | clean file is a view not a copy; copy_to .part + rename + free space | query `limits::{clean_file_is_a_view_over_read_csv_not_a_copy,copy_to_writes_part_then_renames_and_checks_space}` | done |
| Q11 | SQL table names safe identifiers; table with errors not queryable | gui `sql_session::{table_names_are_safe_sql_identifiers,a_table_with_strict_errors_is_not_queryable,non_select_is_refused_and_a_syntax_error_is_reported}` | done (gui sql built by query agent: "NOT built by gui" per TDD 19:36, run status to confirm) |
| Q12 | default build has no libduckdb-sys | TDD 19:22: `cargo build -v`/`cargo tree` check, no automated test | partial |
| Q13 | RSS of a SQL query on a 1 GB / 10 GB file under 1 GB | qa/perf-results.md 20:01 (query, loaded, memory_limit 600 MB, 2 threads) on 10gb.csv: count(*) 37 s / 107 MB; group by 41 s / 112 MB; ORDER BY LIMIT 100 61 s / 110 MB; parquet export 73 s / 522 MB. 1gb count 4.9 s / 586 MB before a fix (view line size), see TDD.md | done (loaded; after-fix 1 GB number not recorded) |
| Q14 | CLI `query`, `group-by`, `stats` | cli `query_cli::{query_select_and_formats,query_refuses_bad_file_and_non_select,group_by_stats_and_exports}` (feature sql) | done |
| Q15 | overlay API for SQL over an edited file-backed table: `overlay_layout`, `overlay_edits`, `overlay_deleted`, `view_to_file_row`, `file_row_offset` (file row 0 = header; O(pieces + edits), 0.49 ms with 50 edits on 10gb.csv, loaded) | core `overlay_api::{layout_edits_and_deleted_describe_the_view,overlay_api_equals_materialized}` (800-case proptest) | partial: core side done; use by csvedit-query not evidenced yet |
| Q16 | group-by / pivot builder: generated SQL shown read-only (golden tests); 250 ms debounce cancels the previous run; "edit as SQL" detaches and is never parsed back; only aggregates valid for the type are offered (count/sum/avg/min/max; count distinct, median, stddev, first, last NOT offered because the query engine lacks them); pivot over 50 columns requires a choice, never truncates | gui `panels_groupby::*` (15) | partial: state machine and SQL text done; the DuckDB run path behind `sql` is not compiled by gui (gui2 report) |
