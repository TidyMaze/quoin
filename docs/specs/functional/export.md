# Export

Purpose: write a table or a query result as CSV, TSV, JSON, JSONL, Markdown, SQL INSERT, XLSX, Parquet.
Design: [../../../design/files.md](../../../design/files.md) section 7. ADR: 0008. Crate: csvedit-export (Parquet needs `sql`).

## Behaviour
Strict refusal on a file with errors. CSV export re-imports with embedded CRLF. JSON keeps column order and CRLF, duplicate header names do not lose columns. SQL output is injection-safe, MySQL dialect escapes backslash and uses backticks; NUL and empty header refused. XLSX limit overflows are errors, never silent truncation. TSV export refuses cells with TAB/newline (control). Overwrite is refused in control `save_as`/`export`.

## Acceptance criteria
| # | Criterion | Test | Status |
|---|---|---|---|
| E1 | json/jsonl round trip of nasty cells, order, CRLF, dup names | export `json_keeps_crlf_and_column_order`, `json_and_jsonl_roundtrip_every_nasty_cell`, `json_duplicate_header_names_do_not_lose_columns` | done |
| E2 | markdown escapes | export `markdown_escapes` | done |
| E3 | SQL insert safe, MySQL, refusals | export `sql_insert_is_injection_safe_and_roundtrips_through_a_real_engine`, `sql_insert_mysql_dialect_escapes_backslash_and_uses_backticks`, `sql_insert_refuses_nul_and_empty_header` | done |
| E4 | csv re-import with CRLF; strict refusal | export `csv_export_survives_reimport_with_embedded_crlf`, `strict_refusal_on_bad_file` | done |
| E5 | xlsx round trip and limits | export `xlsx_roundtrip_through_a_reader`, `xlsx_limits_are_errors_not_silent_truncation` | done |
| E6 | parquet round trip, query result export | export `parquet_roundtrip_via_duckdb`, `query_result_exports_like_a_table` (feature sql) | done |
| E7 | CLI convert (csv/tsv/json/jsonl/md), byte-identical without `--to`, refuses a file with errors | cli `core_cmds::{convert_without_to_is_byte_identical,convert_to_tsv_json_jsonl_md_and_unknown,convert_refuses_a_file_with_errors}` | done |
| E8 | control export refuses overwrite / strict errors / unrepresentable TSV | control `save_as_and_export_refuse_overwrite_and_strict_errors`, `tsv_export_refuses_cells_it_cannot_represent` | done |
| E9 | export of 1 GB+ with RSS under 1 GB | qa/perf-results.md 20:01 (query, loaded): `export --to parquet` on 10gb.csv 73 s, 522 MB RSS (output 1.9 GB); other formats on 1 GB+: no measurement | partial |
| E10 | export panel: csv (raw bytes for the whole file, re-serialised for a subset), tsv, json, jsonl, md, sql-insert, xlsx, parquet (only with `sql`, whole file); always `<path>.part` then rename; cancel or error removes the `.part` and leaves an existing target intact; table with errors refused; xlsx sheet-name rules and over 1 048 575 rows refused with a message; json duplicate headers refused; preview at most 5 rows; default scope = view when a filter is active; note: `write_all` loops forever on `ErrorKind::Interrupted`, so cancel uses `ErrorKind::Other` (hang found by a test) | gui `panels_export::*` (17) | done |
