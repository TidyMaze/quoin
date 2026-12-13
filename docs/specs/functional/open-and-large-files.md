# Open and large files

Purpose: first screen at once, files of 10 GB and more open and stay editable, under 1 GB RSS.
Design: [../../../design/files.md](../../../design/files.md) section 2-3. ADRs: 0010, 0011, 0012, 0013. Technical: [../technical/storage-and-index.md](../technical/storage-and-index.md), [../technical/memory-and-performance.md](../technical/memory-and-performance.md).

## Behaviour
`Table::open_lazy` returns when the first screen (about 256 KB, at least 1 row) is parsed; a background parallel indexer streams rows and errors (`poll`, `index_progress`). `Table::open` = lazy + `wait_indexed`. While indexing, row count and errors only grow; edits are refused with a reason until the index is done (overlay tests show edit-while-indexing keeps the overlay; the GUI refuses with a reason: `strict::edit_while_indexing_is_refused_with_reason`).

## Limits
- At most 1 GB RSS per process (GUI, CLI, csvedit-mcp, including DuckDB), judged on max RSS, any file size.
- 10 GB files supported (`qa/data/10gb.csv`, 142 M rows, 7 columns; sha256 in `qa/data/10gb.sha256`); no other big file is generated.
- Operations that must touch every row (column ops, dialect/EOL change, repairs) refuse above 5 000 000 rows on a file-backed table (`EditError::TooLarge`, `MAT_LIMIT_ROWS`).
- A single 100 MB field: first row waits for its closing quote (no gain, measured).
- mmap caveat: a file truncated by another process while mapped is undefined behaviour; a notify-based reload exists in the GUI (`notify`), see tabs-reload-save.

## Acceptance criteria
| # | Criterion | Test / evidence | Status |
|---|---|---|---|
| O1 | lazy open equals eager open (cells, errors) at chunk sizes 1..40 | core `lazy::{lazy_equals_eager,first_rows_then_background_index_same_as_eager,chunk_boundary_cases}` | done |
| O2 | errors stream while indexing; edits refused until done | core `lazy::errors_streamed_while_indexing_and_edits_refused` | done |
| O3 | invalid UTF-8 found late falls back to lossy like eager | core `lazy::invalid_utf8_late_in_file_falls_back_to_lossy_like_eager` | done |
| O4 | CRLF inside quotes and one huge quoted field across chunks | core `lazy::{big_crlf_inside_quotes_every_other_field_real_chunks_equal_eager,one_huge_quoted_field_spanning_many_chunks_equal_eager}` | done |
| O5 | `Table` is Send + Sync | core `lazy::table_is_send_and_sync` | done |
| O6 | first rows in a few ms on 200 MB / 1 GB | `qa/perf-results.md` 2026-12-13T18:16Z: first100 1.2-1.4 ms, load1 26-36 | partial: measured loaded, alone rerun not done |
| O7 | 1 GB file peak RSS under 1 GB | same: 69-90 MB lazy, 77-90 MB eager (before: 1078-1308 MB) | done (loaded run) |
| O8 | 10 GB read tools: peak RSS | TDD 19:34-19:44 (mcp): open 12-14 s, peak RSS 33-50 MB, whole-table sort 23 s, RSS 379 MB, loaded | done (loaded; not a CI test) |
| O9 | GUI opens big file in background without blocking | gui `jobs::{lazy_open_indexes_in_background_and_unlocks_edits,lazy_open_reports_errors_found_later}` | done |
| O10 | GUI first-grid-frame / RSS for 10 GB | qa/perf-results.md 2026-12-13T20:05Z 'egui 0.38 upgrade', load1 14.6 LOADED, 1 run: 10gb.csv first grid frame 294.5 ms, index done 18.3 s, max RSS 262 MB (footprint 311 MB); gui says it must be repeated alone before being quoted | partial |
| O11 | encodings: UTF-8 only, UTF-16 explicit | see strict-format S6 | done |
| O13 | `release_rows` hook and self-limiting RSS during scans (pages dropped every 96 MB read) | core `overlay::stats_limit_samples_and_release_rows_is_harmless`; API.md reports RSS 50-110 MB on 10 GB (no run recorded in qa/perf-results.md) | partial |
| O14 | panel operations on 10 GB: replace preview 0.05 s, replace_all of a rare value 33.7 s, stats first snapshot 0.12 s, JSONL export of 2 M rows 3.6 s, peak RSS 122 MB | gui `panels_bench` (ignored, run by hand; figures from gui2's report, loaded, not recorded in qa/perf-results.md) | partial |
| O12 | edit overlay without materialization | core `overlay::*` | done (see grid-and-editing) |
