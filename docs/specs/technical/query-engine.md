# Query engine

ADRs: 0008, 0016. Code: `crates/csvedit-query/src/{lib,analytics}.rs`, `completion/`.

## Gate
Feature `sql` (default off) on csvedit-cli, csvedit-export, csvedit-control, csvedit-mcp, csvedit-gui. Only the query agent builds DuckDB (TEAM-BRIEF). The default build has 0 `libduckdb-sys` in `cargo build -v` / `cargo tree` (TDD 19:22). Without the feature: `Unsupported` replies.

## Loading
Strict validator first: a table with errors is refused (`strict_refusal_on_bad_file`). A clean file is registered as a VIEW over `read_csv` (no copy); an edited unsaved table goes through an appender (lenient ragged pads with NULL); empty string stays empty. Typed view `t_typed` = TRY_CAST per our `ColType` (non-conforming cell = NULL). A SQL table name is a safe identifier derived from the tab name.

## Limits (Limits struct)
`memory_limit` 600 MB default, clamped 32..800 (`QUOIN_SQL_MEMORY_MB`); `threads` 2 (1..8, `QUOIN_SQL_THREADS`); `temp_directory` per-process dir; `max_temp_directory_size` 4096 MB; `preserve_insertion_order = true`. `copy_to` writes `.part`, checks free space, renames.

## Safety
Only one read-only SELECT/WITH accepted; multi-statement injection fixed (TDD 18:03: execute_batch). Hostile column names and pivot values are quoted. Runs on a worker thread, pageable, cancellable.

## Analytics
group_by (count, sum, avg, min, max), pivot, per-column stats, join (inner/left/full), diff by key (added/removed/changed; composite; duplicate keys refused). Control `diff_sql` for large diffs.

## Completion
`completion/`: lexer, fuzzy, catalog from `duckdb_functions`, scope, ranking, diagnostics; 5 ms budget (37 tests).

## Not measured
RSS of queries on 1 GB and 10 GB files, and of Parquet export: not done.
