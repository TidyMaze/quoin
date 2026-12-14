# Join and diff

Purpose: join two files and compare them by position or by key.
Design: [../../../design/sql-join.md](../../../design/sql-join.md), mockup `design/Diff.dc.html`. ADR: 0008. Technical: [../technical/query-engine.md](../technical/query-engine.md).

## Behaviour
Join: inner, left, full. Diff by key: added, removed, changed; composite key supported; duplicate key refused; both files must be strict-valid at registration. Diff by position is available in control (`diff_files`).

## Limits
Control `diff_files` refuses above 2 M rows per side; DuckDB diff path (`diff_sql`) is behind `sql`.

## Acceptance criteria
| # | Criterion | Test | Status |
|---|---|---|---|
| J1 | join inner/left/full | query `analytics::join_inner_left_full` | done |
| J2 | diff by key added/removed/changed; composite; duplicate key refused | query `analytics::{diff_by_key_added_removed_changed,diff_composite_key_and_duplicate_key_refused}` | done |
| J3 | bad files refused at register | query `analytics::join_diff_refuse_bad_files_at_register` | done |
| J4 | CLI exit codes | cli `query_cli::join_and_diff_exit_codes` | done |
| J5 | diff by position and by key over control | control `diff_by_position_and_by_key` | done |
| J6 | diff over 2 M rows refused with a message; large diff via DuckDB on a key | control `large_diff_goes_through_duckdb_on_a_key`, `caps_refuse_huge_views_sorts_and_diffs_with_advice` | done |
| J7 | GUI diff view: core path by key in memory up to 2 M rows per file (entries list capped at 100 k, counts exact); above that it refuses naming DuckDB; strict inputs only; columns may come in another order; composite key; cancel; paging, filter, next/prev | gui `panels_diff::*` (9) | done (core path); DuckDB path for larger inputs: built (diff opens a result tab, ordered numerically on numeric keys); run in the real app on 200mb.csv vs a variant (2,842,274 rows), no automated gui test |
| J8 | join panel: spec validation and SQL text; runs only with feature `sql` | gui `panels_diff::join_spec_validation_and_sql_text` | partial: run path not built by gui |
| J9 | join of files of 256 MiB or more: column picker (key kept, nothing else ticked), only those columns read; grace plan by key hash to a CSV; French message when memory or disk runs out | query `analytics::the_grace_join_...`; gui `panels_diff::above_256_mib_...` | done (10gb.csv self-join key+3 columns 101-113 s, peak 855 MiB in the one-process sequence) |
