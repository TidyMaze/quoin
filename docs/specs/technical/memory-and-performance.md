# Memory and performance

Rule (owner, ADR 0013): at most 1 GB RSS per process (GUI, CLI, csvedit-mcp, including DuckDB), any file size, judged on max RSS from `/usr/bin/time -l`.

## Budget per component
| Component | Budget / mechanism | Evidence |
|---|---|---|
| Row index | sparse u64 checkpoint every 1024 rows (about 1 MB for 150 M rows) | `index.rs` doc; ADR 0011 |
| Mapped file | never copied; scanned pages released by MAP_FIXED remap | TDD 18:23: 197 to 1.7 MB |
| Edit overlay | edited rows only; undo holds edits only | core `overlay::undo_memory_is_edits_only` |
| Row views (filter/find) | bitmap + rank, 142 M rows about 18 MB (vs 1.1 GB `Vec<usize>`) | gui `rowset::memory_is_about_one_bit_per_row` |
| Sort | permutation view; external merge and disk perm above a byte budget | core `sort::external_merge_used_and_disk_perm_when_over_budget` |
| Stats | streamed, HyperLogLog distinct above a cap, 20 s budget in control | core `colstats::*`, control `column_stats_streams_with_a_budget_and_says_when_partial` |
| DuckDB | memory_limit 600 MB (hard max 800 MB), 2 threads, temp spill, max temp 4096 MB | query `limits::*` |
| Control previews | copy of table: fine to about 100 MB; above 5 M cells only `set_cell` previews | control `large_table_proposes_set_cell_without_a_copy_and_refuses_structural_previews` |
| Sort permutation | Vec<u32> up to 16 M rows, else temp file (142 M rows = 570 MB disk) | API.md; core `sort::*` |
| Materializing ops | refused above 5 M rows (`MAT_LIMIT_ROWS`) | `store.rs` |

DuckDB alone peaks at 107-522 MB RSS on the 10 GB file (loaded); DuckDB inside the GUI process together with an open 10 GB table: not measured (not done).

## Measured numbers (all LOADED unless stated)
Source: qa/perf-results.md. Medians of 3, interleaved before/after, load1 26-36 (other agents' builds + a VM); absolute ms inflated, ratios and RSS indicative; alone rerun not done.

| File | Version | first100 ms | full index ms | peak RSS MB |
|---|---|---|---|---|
| 200mb.csv | before (eager) | 4108.8 | 4109 | 414 |
| 200mb.csv | after (lazy) | 1.2 | 495 | 41 |
| 1gb.csv | before (eager) | 31253.5 | 31254 | 1275 |
| 1gb.csv | after (lazy) | 1.4 | 2209 | 69 |
| one_100mb_field.csv | before / after (lazy) | 486.2 / 517.4 | 486 / 517 | 185 / 185 |

crlf_alt.csv (200 MB, 3.04 M rows, CRLF in quotes): before 3790 ms full, after 360-596 ms, RSS 44-51 MB. Date 2026-12-13T18:16Z.
10 GB (`qa/data/10gb.csv`, 142 M rows, README-mcp, load1 9-16): open 12-14 s, peak RSS 45-50 MB for read tools; whole-table sort 23 s, column_stats 20 s budget, RSS 379 MB (TDD 19:44, loaded). Date 2026-12-13.
GUI (qa/perf-results.md 2026-12-13T20:05Z 'egui 0.38 upgrade', load1 14.6 LOADED, 1 run, not repeated alone): 200mb.csv first grid frame 1341 ms, cpu p50/p99 1.08/1.81 ms, wall 16.66/24.28 ms, max RSS 262 MB; 10gb.csv first grid frame 294.5 ms, index done 18.3 s, cpu 0.31/1.81 ms, wall 16.66/18.02 ms, max RSS 262 MB (footprint 311 MB). The 0.33 baseline row set was 381 MB max RSS on 10gb (gui note: to repeat alone).
DuckDB on 10gb.csv (20:01, loaded, memory_limit 600 MB, 2 threads): count 37 s / 107 MB; group by 41 s / 112 MB; ORDER BY LIMIT 100 61 s / 110 MB; parquet export 73 s / 522 MB.
Core on 10gb.csv (loaded): filter_view 32.1 s, 117 MB; disk-backed unique key declare 26.7 s, 288 MB, check median 0.14 ms; check_unique 142 M keys 45 s after index, 186 MB (36 disk buckets, 1.7 GB temp); sort_view 42-57 s, 410 MB.

## Protocol
1. `uptime` first; load1 above 3 means the number is labelled "loaded" and is not final (TEAM-BRIEF).
2. Measure before and after with the same script (`qa/perf_open.sh`, `qa/perf.sh`), interleaved, 3 runs, median; report max RSS from `/usr/bin/time -l`.
3. Append results to qa/perf-results.md with date, load and binary; never generate other big files; repeat a surprising result alone before concluding (owner global rule).
4. Component-library threshold: more than 5 % p99 frame time or more than 20 MB RSS goes to the owner (ADR 0014).
