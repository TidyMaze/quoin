
## 2026-12-13T18:12Z open benchmark, load1=38.48 LOADED
| file | bin | mode | run | first100 ms | full ms | peak RSS MB | rows | errors |
|---|---|---|---|---|---|---|---|---|
| 200mb.csv | before | eager | 1 | 5248.1 | 5248.1 | 353 | 2920001 | 0 |
| 200mb.csv | after | eager | 1 | 503.8 | 503.8 | 219 | 2920001 | 0 |
| 200mb.csv | after | lazy | 1 | 11.06 | 615.8 | 218 | 2920001 | 0 |
| 200mb.csv | before | eager | 2 | 3831.1 | 3831.1 | 340 | 2920001 | 0 |
| 200mb.csv | after | eager | 2 | 478.2 | 478.2 | 220 | 2920001 | 0 |
| 200mb.csv | after | lazy | 2 | 1.25 | 498.1 | 219 | 2920001 | 0 |
| 200mb.csv | before | eager | 3 | 3423.1 | 3423.1 | 353 | 2920001 | 0 |
| 200mb.csv | after | eager | 3 | 362.1 | 362.1 | 222 | 2920001 | 0 |
| 200mb.csv | after | lazy | 3 | 1.20 | 252.7 | 219 | 2920001 | 0 |

## 2026-12-13T18:16Z open benchmark, load1=31.77 LOADED
| file | bin | mode | run | first100 ms | full ms | peak RSS MB | rows | errors |
|---|---|---|---|---|---|---|---|---|
| 200mb.csv | before | eager | 1 | 4108.8 | 4108.8 | 405 | 2920001 | 0 |
| 200mb.csv | after | eager | 1 | 460.7 | 460.7 | 38 | 2920001 | 0 |
| 200mb.csv | after | lazy | 1 | 1.22 | 522.6 | 34 | 2920001 | 0 |
| 200mb.csv | before | eager | 2 | 2852.8 | 2852.8 | 483 | 2920001 | 0 |
| 200mb.csv | after | eager | 2 | 333.8 | 333.8 | 40 | 2920001 | 0 |
| 200mb.csv | after | lazy | 2 | 1.24 | 480.8 | 41 | 2920001 | 0 |
| 200mb.csv | before | eager | 3 | 6208.7 | 6208.7 | 414 | 2920001 | 0 |
| 200mb.csv | after | eager | 3 | 675.0 | 675.0 | 38 | 2920001 | 0 |
| 200mb.csv | after | lazy | 3 | 1.40 | 495.2 | 46 | 2920001 | 0 |
| 1gb.csv | before | eager | 1 | 39283.5 | 39283.5 | 1078 | 14460001 | 0 |
| 1gb.csv | after | eager | 1 | 6167.5 | 6167.5 | 64 | 14460001 | 0 |
| 1gb.csv | after | lazy | 1 | 2.71 | 8286.3 | 43 | 14460001 | 0 |
| 1gb.csv | before | eager | 2 | 31253.5 | 31253.5 | 1308 | 14460001 | 0 |
| 1gb.csv | after | eager | 2 | 4655.5 | 4655.5 | 77 | 14460001 | 0 |
| 1gb.csv | after | lazy | 2 | 1.39 | 2123.0 | 90 | 14460001 | 0 |
| 1gb.csv | before | eager | 3 | 28234.8 | 28234.8 | 1275 | 14460001 | 0 |
| 1gb.csv | after | eager | 3 | 2303.1 | 2303.1 | 90 | 14460001 | 0 |
| 1gb.csv | after | lazy | 3 | 1.43 | 2208.8 | 69 | 14460001 | 0 |
| one_100mb_field.csv | before | eager | 1 | 1216.7 | 1216.7 | 185 | 2 | 0 |
| one_100mb_field.csv | after | eager | 1 | 772.4 | 772.4 | 186 | 2 | 0 |
| one_100mb_field.csv | after | lazy | 1 | 608.15 | 608.2 | 185 | 2 | 0 |
| one_100mb_field.csv | before | eager | 2 | 486.2 | 486.2 | 165 | 2 | 0 |
| one_100mb_field.csv | after | eager | 2 | 591.7 | 591.7 | 140 | 2 | 0 |
| one_100mb_field.csv | after | lazy | 2 | 517.42 | 517.4 | 178 | 2 | 0 |
| one_100mb_field.csv | before | eager | 3 | 365.5 | 365.5 | 185 | 2 | 0 |
| one_100mb_field.csv | after | eager | 3 | 450.3 | 450.3 | 186 | 2 | 0 |
| one_100mb_field.csv | after | lazy | 3 | 453.80 | 453.8 | 186 | 2 | 0 |

### Medians of 3 runs, final build (CHUNK 1 MB, page release); interleaved before/after at the same time
Machine LOADED (load1 26-36: other agents' builds + a VM), run not alone and not repeated alone: absolute ms are inflated, ratios and RSS are indicative. Alone-rerun: not done.

| file | version | first100 ms | full index ms | peak RSS MB |
|---|---|---|---|---|
| 200mb.csv | before (eager) | 4108.8 | 4109 | 414 |
| 200mb.csv | after (eager) | 460.7 | 461 | 38 |
| 200mb.csv | after (lazy) | 1.2 | 495 | 41 |
| 1gb.csv | before (eager) | 31253.5 | 31254 | 1275 |
| 1gb.csv | after (eager) | 4655.5 | 4656 | 77 |
| 1gb.csv | after (lazy) | 1.4 | 2209 | 69 |
| one_100mb_field.csv | before (eager) | 486.2 | 486 | 185 |
| one_100mb_field.csv | after (eager) | 591.7 | 592 | 186 |
| one_100mb_field.csv | after (lazy) | 517.4 | 517 | 185 |

Extra (not interleaved, same load): crlf_alt.csv (200 MB, 3.04 M rows, every row has 2 quoted fields with embedded CRLF): before 3790 ms full; after lazy full 360/451/596 ms, first100 1.0-5.9 ms, RSS 44-51 MB; same row count.
Findings: one_100mb_field.csv has no gain (first100 = scanning the single 100 MB row; the closing quote of row 1 must be found before row 1 can be shown): kept, not a regression within noise (before 365-1217 ms, after 450-772 ms, load 30). Cold/warm page cache not controlled.
Method note: before = binary built from the pre-change code (target-fast/bench_open_before); after = qa/perf_open.sh on examples/bench_open (eager = Table::open, lazy = open_lazy + 100 rows then wait_indexed). qa/perf_open.sh appends here.

## 2026-12-13T19:55Z gui-perf 'egui 0.33 baseline' load1=10.06 LOADED binary=14677 KB
| file | win+gpu ready ms | first grid frame ms | index done ms | cpu ms p50/p99 | wall ms p50/p99 | max RSS MB | footprint MB |
|---|---|---|---|---|---|---|---|
| 200mb.csv | 633.1 | 729.2 | 1008.5 | 0.75/1.74 | 16.66/19.67 | 132 | 445 |
| 10gb.csv | 400.9 | 484.8 | 20189.2 | 0.30/1.41 | 16.67/17.03 | 381 | 443 |

## 2026-12-13 core huge-file run (10gb.csv, 142 460 001 rows, 10.0 GB) 'core overlay+sort+stats' load1=8-13 LOADED (other agents running; times are upper bounds, RSS is not load-sensitive)
| op | wall s | peak RSS MB (getrusage / time -l) | note |
|---|---|---|---|
| open_lazy, first 100 rows read | 0.002-0.05 | 3 | 3971 rows parsed before open_lazy returns |
| full index + strict validation | 13-36 (best 13.6) | 30-49 | 0 errors |
| edit 4 cells + insert row + delete row, streaming save (new file, 10 001 169 801 B) | 41-67 after index | 44-47 | verified: 200 119 rows compared to the original, 0 mismatches |
| sort_view by numeric col (external merge, perm on disk 570 MB, 36 runs) | 42-57 after index | 410 | 6 random sorted rows read 2.5 ms; undo instant |
| column stats col 2 (float, exact distinct 20 000, median, top) | 48 | 106 | single thread |
| column stats col 1 (enum 12 values) | 49 | 103 | |
| find, no hit (full cycle, 142 M rows) | 58-64 | 73 | single thread; first hit near the start: microseconds |
| check_unique on id (142 M keys, 36 disk buckets, 1.7 GB temp) | 45 after index | 186 | 0 duplicates |
Peak "memory footprint" of the first sort run was 350 MB; time -l reports the sort peak RSS 430 MB. Method: crates/csvedit-core/examples/big.rs (release), `/usr/bin/time -l`, one run alone per row after the machine stayed at load 8+ (could not get load < 3).

Cold release build of csvedit-gui (egui 0.33, CARGO_BUILD_JOBS=4, fresh target dir, load1 ~10 LOADED): 125 s, 193 crates compiled. Baseline for the egui 0.38 upgrade (gui, 20:01Z).
- 20:01 query (loaded, load1 5-16): peak RSS /usr/bin/time -l, release csvedit --features sql, memory_limit 600 MB, 2 threads. qa/data/10gb.csv: count(*) 37 s / 107 MB; group by active count 41 s / 112 MB; ORDER BY id DESC LIMIT 100 61 s / 110 MB; export --to parquet 73 s / 522 MB (output 1.9 GB). 1gb: count 4.9 s / 586 MB before the fix (view line size = file size), see TDD.md. Completion (release): mean 0.68 ms, worst 1.14 ms per keystroke over 200, 496 catalog functions (loaded).

## 2026-12-13T20:05Z gui-perf 'egui 0.38 upgrade' load1=14.60 LOADED binary=16295 KB
| file | win+gpu ready ms | first grid frame ms | index done ms | cpu ms p50/p99 | wall ms p50/p99 | max RSS MB | footprint MB |
|---|---|---|---|---|---|---|---|
| 200mb.csv | 1316.3 | 1341.5 | 1798.1 | 1.08/1.81 | 16.66/24.28 | 262 | 315 |
| 10gb.csv | 272.0 | 294.5 | 18262.7 | 0.31/1.81 | 16.66/18.02 | 262 | 311 |

gui note 20:08Z: rows above labelled 'egui 0.33 baseline' vs 'egui 0.38 upgrade' were both taken at load1 9-15 (LOADED), 1 run each; the RSS drop (381->262 MB max RSS, 443->311 footprint on 10gb) is large enough to be real but must be repeated alone before it is quoted. Frame cpu p50 0.75->1.08 ms on 200mb is within load noise, also to repeat.

gui 20:14Z LOADED (load1 ~13, 1 run): 10gb.csv filter 'true' via core filter_view (egui 0.38 build): 231 s after index, 47,560,271 matches (same count as before), max RSS 277 MB (was 5.69 GB with own scan), footprint 429 MB.

## filter_view on 10gb.csv (core, release, 20:18 UTC, machine LOADED 8-14)
filter_view regex "true" (47.5 M hits): 32.1 s after 24.7 s index, peak RSS 117 MB. No-hit regex: 29.7 s, 105 MB. 1gb.csv: 2.0 s no hit, 2.8 s "true". find_iter no-hit 1gb: 4.4 s (single thread). Not reproduced: gui's 231 s.

gui 20:25Z LOADED (load1 ~14, nothing else of mine running), 10gb.csv filter 'true' via filter_view, instrumented: filter_view 30.1 s (47,560,271 hits), bitmap+rank 0.3 s, whole job 30.4 s (start filter at 18.4 s, finished 48.8 s), max RSS 296 MB, footprint 427 MB. The earlier 231 s run overlapped my own cargo test/build runs: that run is withdrawn.

## Disk-backed unique key on 10gb.csv column id (core, release, 20:27 UTC, machine LOADED 12-14)
declare 26.7 s after 30 s index; peak RSS 288 MB; 400 edits (200 refused, 200 accepted): median 0.14 ms, p99 2.30 ms, max 3.15 ms; undo + edit 0.1 ms. 1gb.csv: declare 2.2 s, RSS 302 MB, median 0.09 ms. Temp disk during build about 3.4 GB (anonymous, freed at exit).

gui 20:49Z step 2 verdicts (no benchmark run unless stated): egui_table 0.12 NOT adopted, from its source: row offsets are f32 (row_top_offset = row_nr as f32 * height, scroll offset f32); on 142,460,000 rows f32 cannot hold the row number (off by 1 at the last row, positions off by 42 px = about 2 rows, scroll steps smaller than 256 px vanish above 3e9 px); our grid uses f64. Not benchmarked. egui-notify 0.24 needs egui 0.37: incompatible. egui_kittest 0.38: adopted as dev-dependency (no runtime cost; release binary unchanged). Others (dock, tiles, plot, commonmark, phosphor): compatible with 0.38 but not tried.

## 2026-12-13T20:55Z gui-perf 'pre-dock egui 0.38 run 1' load1=38.29 LOADED binary=16663 KB
| file | win+gpu ready ms | first grid frame ms | index done ms | cpu ms p50/p99 | wall ms p50/p99 | max RSS MB | footprint MB |
|---|---|---|---|---|---|---|---|
| 200mb.csv | 2010.4 | 2045.9 | 3446.9 | 0.27/1.98 | 0.54/2.37 | 247 | 207 |

## 2026-12-13T20:55Z gui-perf 'pre-dock egui 0.38 run 2' load1=38.51 LOADED binary=16663 KB
| file | win+gpu ready ms | first grid frame ms | index done ms | cpu ms p50/p99 | wall ms p50/p99 | max RSS MB | footprint MB |
|---|---|---|---|---|---|---|---|
| 200mb.csv | 629.8 | 665.5 | 1876.7 | 0.26/2.05 | 0.54/2.41 | 263 | 207 |

## 2026-12-13T20:55Z gui-perf 'pre-dock egui 0.38 run 3' load1=38.51 LOADED binary=16663 KB
| file | win+gpu ready ms | first grid frame ms | index done ms | cpu ms p50/p99 | wall ms p50/p99 | max RSS MB | footprint MB |
|---|---|---|---|---|---|---|---|
| 200mb.csv | 459.3 | 530.7 | 1245.9 | 0.26/2.03 | 0.54/2.41 | 278 | 204 |

## find_iter parallel waves (core, release, 20:58 UTC, machine LOADED 30-36, so absolute numbers are slow)
1gb.csv no-hit regex, same period: before 5.7-6.7 s, after 3.66-3.73 s (filter_view 3.5-3.7 s); peak RSS 71 -> 108 MB. 10gb.csv no-hit: after 45.8 s at load 35 (before: 58-64 s at load 8-13, not same conditions). Clean-machine rerun not done.

## 2026-12-13T21:01Z gui-perf 'post-dock egui_dock 0.23 run 1' load1=23.75 LOADED binary=16963 KB
| file | win+gpu ready ms | first grid frame ms | index done ms | cpu ms p50/p99 | wall ms p50/p99 | max RSS MB | footprint MB |
|---|---|---|---|---|---|---|---|
| 200mb.csv | 349.1 | 377.2 | 722.6 | 0.28/2.05 | 0.99/2.39 | 279 | 203 |

## 2026-12-13T21:01Z gui-perf 'post-dock egui_dock 0.23 run 2' load1=23.75 LOADED binary=16963 KB
| file | win+gpu ready ms | first grid frame ms | index done ms | cpu ms p50/p99 | wall ms p50/p99 | max RSS MB | footprint MB |
|---|---|---|---|---|---|---|---|
| 200mb.csv | 333.6 | 362.8 | 613.8 | 0.84/2.06 | 1.19/2.41 | 279 | 203 |

## 2026-12-13T21:01Z gui-perf 'post-dock egui_dock 0.23 run 3' load1=22.33 LOADED binary=16963 KB
| file | win+gpu ready ms | first grid frame ms | index done ms | cpu ms p50/p99 | wall ms p50/p99 | max RSS MB | footprint MB |
|---|---|---|---|---|---|---|---|
| 200mb.csv | 330.2 | 360.4 | 657.9 | 0.32/2.10 | 1.10/2.44 | 279 | 204 |

## overlay API on 10gb.csv (core, release, 21:04 UTC, load ~19-33)
50 cell edits + 5 deletes + 1 insert, then overlay_layout + overlay_edits + overlay_deleted + file_row_offset + view_to_file_row: 0.49 ms total, peak RSS 30 MB (index itself 43 s under load).

gui 21:10Z LOADED (load1 ~29, 1 run): sidecar unique key ["id"] on 10gb.csv (142,460,000 rows) as a background job: index complete at 27.4 s, key job finished at 91.1 s (64 s, disk-backed index), no conflict, max RSS 299 MB, footprint 523 MB. The grid stayed responsive (read lock).

## 2026-12-13T21:21Z gui-perf 'post-dock egui_dock 10gb (loaded)' load1=6.45 LOADED binary=17519 KB
| file | win+gpu ready ms | first grid frame ms | index done ms | cpu ms p50/p99 | wall ms p50/p99 | max RSS MB | footprint MB |
|---|---|---|---|---|---|---|---|
| 10gb.csv | 129.6 | 157.7 | 13224.6 | 0.24/1.24 | 16.66/17.24 | 277 | 323 |

## 2026-12-13T21:19Z gui2 'panel operations on 10gb.csv (142 460 000 rows)' LOADED load1=12.6 (end 6.8), 1 run, release, tests/panels_bench.rs (ignored test), whole run /usr/bin/time -l: max RSS 122 MB, footprint 20 MB
| operation | time | note |
|---|---|---|
| index (wait_indexed) | 39.5 s | |
| replace preview, frequent pattern, first 5000 hits | 0.047 s | lazy, stops at the limit |
| replace preview, no match (full scan) | 74.5 s | cancellable, not cancelled in this run |
| replace_all of one rare value on one column | 33.7 s | 7123 cells, one undo step |
| stats, column amount: first snapshot / progress | 0.12 s / 45.8 % after 20 s | cancel gives phase Cancelled |
| histogram, 200 000-row block sample | 0.19 s | sampled flag set |
| type errors count, float with FR locale, whole column | 24.7 s | no per-row Vec |
| export JSONL, selection of 2 000 000 rows | 3.6 s | 259 MB written through .part |
| diff of the file against itself | 0.000 s | refused: above the 2 000 000-row in-memory limit, message names DuckDB |
Not measured: unique-key declare (gui measured it: 64 s), group-by / pivot / SQL diff / Parquet (feature sql, not built by gui2). Single run each: repeat alone before relying on a number.
- 21:29 query (load ~4-5): SQL over an EDITED 10gb.csv (4 edits, 2 deletes, 1 insert, overlay view): count + filter 21 s, peak RSS 110 MB; row_number() ordering verified on all 142.46 M rows (0 mismatches vs id).

## 2026-12-13T21:48Z gui2 'sql paths on 200mb.csv (2 920 000 rows), system DuckDB 2.0.1' LOADED load1=12.9 (end 12.6), 1 run, release, tests/panels_sql_big.rs (ignored): max RSS 1196 MB (includes the file-backed mmap pages of two 200 MB tables), peak memory footprint 700 MB
| operation | time | note |
|---|---|---|
| group-by preview (12 groups, count + median) | 0.24 s | |
| pivot preview, 2 values, totals, 12 columns | 0.99 s | |
| pivot to CSV | 1.22 s | |
| Parquet of a 1 000 000-row selection (3 columns) | 0.83 s | through a temp CSV, removed |
| Parquet of the whole file | 0.71 s | 40 MB |
| SQL diff of the file with itself (key id) | 1.71 s | header only, no differences |
| SQL inner join of the file with itself (key id) | 5.37 s | 384 MB CSV written |
Not measured: the same on 10gb.csv. RSS is above 1 GB only through the two mapped files (footprint 700 MB); repeat alone before relying on it.

## 2026-12-13T21:59Z gui2 'sql ops alone, max RSS per operation' load1 6.3-8.2 (LOADED if > 3), 1 run each, one operation per process (/usr/bin/time -l, QUOIN_OP=...), tests/panels_sql_big.rs
Earlier 1196 MB on 200mb.csv was all operations in ONE process (RSS never shrinks; two mapped tables). Alone:
| operation | 200mb.csv time / max RSS | 10gb.csv time / max RSS |
|---|---|---|
| open + index only | - / 50 MB | - / 38 MB |
| group-by preview (count + median) | 0.26 s / 139 MB | Out of Memory error at the engine's 572 MB limit (median is not spillable) / 430 MB |
| pivot preview (2 values, totals) | 0.99 s / 285 MB | 142.7 s / 275 MB |
| pivot to CSV | 0.93 s / 258 MB | 81.1 s / 259 MB |
| Parquet, 1 M-row selection | 0.56 s / 411 MB | 1.50 s / 339 MB |
| Parquet, whole file | 0.51 s / 274 MB | 49.9 s / 573 MB (1.95 GB written) |
| SQL diff vs itself (key id) | 1.55 s / 717 MB | Out of Memory error at 572 MB engine limit / 854 MB |
| SQL join vs itself | 3.63 s / 750 MB | error: spill hit max_temp_directory_size 3.8 GiB / 601 MB |
Every operation alone stays under 1 GB RSS on both files (highest: diff on 10gb, 854 MB, headroom 146 MB, no app around it). The 10gb group-by-with-median, diff and join stop with an engine error that the panels now translate ("Mémoire insuffisante...", "Espace disque temporaire insuffisant..."); they do not complete on 142 M rows. Not measured: the app's own baseline added to these.

## 2026-12-14 query 'T21 10gb.csv spilling plans' (system DuckDB 2.0.1, release, 1 run each, load1 4-5 = LOADED, one op per process, /usr/bin/time -l)
| operation on 10gb.csv (142 460 000 rows) | before | after |
|---|---|---|
| group-by active, count + median(amount) | Out of Memory (572 MB) | 90 s / 597 MB RSS, exact: false 10665.6397, true 24589.6974, empty 14824.02235 |
| same, approx_quantile (not shipped) | - | 24 s / 106 MB, 11123.7 / 24420.7 / 13951.8 = errors 4.3 % / 0.7 % / 5.9 % |
| SQL diff vs itself, key id | Out of Memory | 686 s / 765 MB RSS, 0 differences (header only) |
| SQL join vs itself, key id, all columns | spill cap 3.8 GiB | still fails: Out of Memory at 572 MB (hash join of two 10 GB tables with the long note column; result would be ~20 GB sorted) |
Changes: exact median = sorted window plan, temp tables per step, memory 300 MB; diff = key + two 64-bit hashes per side in temp tables, 64-bucket grace join, full rows only for differing keys; spill cap = free disk - 10 GiB (was half of free/ 4 GiB; the `>> 21` unit bug fixed); `common_subexpressions` optimizer disabled (DuckDB 2.0.1 pushed a shared TRY_CAST into read_csv and failed on the first non-numeric cell when one column fed two aggregates); diff orders numeric keys numerically (T25 test). `QUOIN_SQL_TRACE=1` prints each spilling step with its time.

## T22 - one process, 10gb.csv (142 460 000 rows, 10 GB), SQL ops in sequence (2026-12-14 07:15 UTC)
Driver: crates/csvedit-gui/tests/panels_sql_big.rs (QUOIN_OP=all, ONE process, QUOIN_MAX_RSS_MB=1024), run under /usr/bin/time -l. Load at start 2.6 (not quiet: "loaded"). Gate = measured peak RSS of the whole sequence < 1024 MB.
Three runs, same sequence (RSS = ps current / getrusage peak after the op):

| op | before: one DuckDB per op, fixed limits (load 5-6, loaded) | one DuckDB per op + budget (load 6, loaded) | after: ONE shared DuckDB + budget (load 2.6) |
|---|---|---|---|
| group-by count + exact median (3 groups) | 44.7 s, 403/475 MB | 53.5 s, 421/499 MB | 41.1 s, 394/471 MB |
| pivot preview | 102.0 s, 593/609 MB | 129.8 s, 626/627 MB | 76.2 s, 596/596 MB |
| pivot to csv | 106.1 s, 593/609 MB | 98.8 s, 627/628 MB | 66.9 s, 596/596 MB |
| parquet 1M-row selection | 1.0 s, 687/729 MB | 0.8 s, 712/762 MB | 0.7 s, 705/736 MB |
| parquet whole file (1.9 GB out) | 38.7 s, 911/912 MB | 35.8 s, 860/861 MB | 24.1 s, 683/831 MB |
| diff file against itself | 646.5 s, 678/1058 MB | 416.6 s, 617/1136 MB | 328.5 s, 546/970 MB |
| peak of the sequence | 1058 MB (FAIL; /usr/bin/time max RSS 1109 MB) | 1136 MB (FAIL) | 970 MB (PASS; time -l max RSS 1016758272 B = 969.6 MiB; peak memory footprint 683 MB) |

What changed the peak: not the formula (with the app at ~35 MB the budget 1024 - 35 - 330 = 659 MB is above the 300-600 MB the ops ask for, so it did not bind in the passing run) but ONE DuckDB instance per process (Db::new shares it, one schema per Db): what an op frees the next reuses. Margin is 54 MB: narrow. Join on 10 GB not measured here (T28). The GUI group-by panel still ran raw SQL for a median in these runs (op group = Db::group_by).

## Group-by panel, median on 10gb.csv, from the real app (2026-12-14 07:23 UTC, load 2.5)
Before: the panel's raw SQL (median(TRY_CAST(...))) ran out of memory at 572 MB. Now the panel takes the spilling plan (Db::group_by) when the spec has a median, no sort/limit, and the file is big.
- Real app (target-gui release, 900x760, scripted clicks: key active, measure median id), /usr/bin/time -l over the whole run (open + index + preview): preview 137.9 s shown by the panel, max RSS 688 947 200 B (657 MiB), peak memory footprint 1 026 590 640 B (979 MiB). Result: 3 groups, medians 71230085.5 / 71229796.0 / 71230062.0. Screenshot: <scratch>/gp/e.png
- Driver (same function run_preview_spec, count + median amount): 41.7 s, peak RSS 488 MB.
Not measured: median of amount from the panel itself (the measure menu is long; median id was used), join from the panel.
Flags (lead's note): (1) another 6 GB test by the lead overlapped the T22 "after" run around 07:09-07:11 UTC: its per-op TIMES are not clean, its RSS numbers stand. (2) The panel-median run's peak memory footprint (979 MiB) is close to the 1 GiB limit while its RSS is 657 MiB: the footprint of that run includes the opened 10 GB table's index and the preview; both figures are given, the footprint is the one to watch.

## T28 - 10 GB join with the column picker (2026-12-14 08:09 UTC)
10gb.csv joined with itself on id (inner), kept columns: name, amount from A and score from B (key + 3), driver QUOIN_OP=join, /usr/bin/time -l, load 2.8 (not quiet).
- Direct streamed join (one COPY of the join): Out of Memory at 572 MB after 38-44 s, even with only key + 3 columns. Not shippable.
- Grace plan v1 (Db::join_to_csv: both sides cut into 64 hash buckets of the key as temp tables, one small join per bucket appended to the CSV, memory 600 MB): works, 1554.9 s, 4 736 574 777 B result, BUT process peak RSS 1207 MB (max resident 1 266 139 136 B, footprint 1 419 MB): FAIL.
- Grace plan v2 (temp tables sorted by bucket so each pass reads only its bucket; memory 300 MB): 112.6 s, 4 736 574 777 B result (same size), RSS after 502 MB, peak 636 MB, max resident set 667 385 856 B (636 MiB), peak memory footprint 608 091 064 B (580 MiB). PASS (< 1 GB). Temp disk use during the run was about 12 GB (free space fell 39 -> 26 GB, released at the end).
- Correctness: same grace code forced on 200mb.csv (QUOIN_SQL_BIG_BYTES=1): 2 920 001 lines = header + 2 920 000 rows = rows of the table. Unit test: grace output rows equal the plain join rows for inner/left/full. Not checked: row-by-row comparison of the 10 GB output.
- Picker: shown above 256 MiB on either file, key always kept, nothing else ticked at first; snapshot crates/csvedit-gui/tests/snapshots/panel_join_picker.png (egui_kittest, threshold lowered by QUOIN_JOIN_PICKER_BYTES so a small file counts as big). Not driven in the real app by clicks (layout of the scripted run drifted).

## Budget from the live RSS, whole sequence incl. the 10 GB join (2026-12-14 08:40 UTC, load 2-3: loaded)
One process, 10gb.csv, QUOIN_OP=group,pivot_prev,pivot_csv,pq_sel,pq_all,diff,join, memory_limit re-set before every query from the CURRENT resident size.
- Pure live RSS (limit = 1024 - rss now - 330): the sequence DIES at pivot csv with Out of Memory (limit 101 MB), because the allocator keeps ~590 MB resident after the previous operation. Not shippable.
- Live RSS minus ALL the allocator's free memory (malloc_zone_statistics: allocated - in use): all 7 ops run, join 101 s, 142 460 001 lines (= header + all rows), but peak RSS 1069 MB (max resident 1 120 944 128 B): FAIL (diff grew the process 197 MB on top of ~870 MB retained: the free pages are not fully reusable).
- Live RSS minus 50 % of the allocator's free memory (REUSABLE_PERCENT = 50, one measured point, not a derived constant): peak 855 MiB (max resident 896 335 872 B, peak memory footprint 676 192 344 B). Per op: group+median 43.8 s, pivot preview 79.5 s, pivot csv 72.3 s, parquet 1M 0.7 s, parquet all 30.1 s, diff 317 s, join key+3 cols 109.4 s (142 460 001 lines, 4 736 574 777 B). PASS < 1024, margin 169 MB. Only ONE run of this variant.

## T29 Parquet cache, 10gb.csv, one op per process under timeout 300 (2026-12-14, load 2-5 so labelled loaded)
Op times (s), CSV vs cached Parquet (cache dir in scratch): group+median 56 vs 69 (cached run includes the one conversion), pivot preview 100 vs 54, pivot csv 73 vs 39, parquet 1M rows 0.65 vs 4.4, parquet whole file 25 vs 15, join 124 vs 98, diff over 5 min both (killed at 300 s). Parquet file 1.95 GB. Peak RSS (max resident) per process 281-684 MB. The conversion took about 70 s within the first process (total 151 s). Diff is measured on 1gb.csv instead: 25.5 s, peak 852 MB. Not done: a standalone timing of the conversion; GUI status-bar progress.

## 2026-12-15T21:14Z T15 quiet-machine run (gui agent; only agent running, load1 recorded before each run)
Build: release quoin-gui (default features, system Homebrew DuckDB 2.0.1, binary 22 980 784 B), commit 78b701b + uncommitted T35 files. Egui 0.38 + egui_dock. Scripted runs: QUOIN_TIMING=1, 300 PageDown frames, scripts need no vsync so wall ms is the frame loop, not the 60 Hz display. Every run under timeout 300. Medians of 3 runs (GUI) or 2 runs (ops); load1 2.1-3.4 (rows above 3.0 marked loaded). Page cache warm except the first run of each file (200mb first run: win+gpu ready 299.7 ms, 1gb first run: index done 836 ms; medians below exclude that outlier effect).
### 1. GUI open and scroll (3 runs each, median)
| file | load1 | win+gpu ready ms | first grid frame ms | index done ms | cpu ms p50/p99 | wall ms p50/p99 | max RSS MB | footprint MB |
|---|---|---|---|---|---|---|---|---|
| 200mb.csv | 2.15 | 100.5 | 111.1 | 200.7 | 0.40/0.73 | 0.53/0.86 | 259 | 178 |
| 1gb.csv | 2.15-2.29 | 98.8 | 112.6 | 603.7 | 0.09/0.71 | 0.19/0.83 | 271 | 180 |
### 2. egui 0.33 vs 0.38
Not run: the repository history starts after the 0.38 upgrade (first commit 13 Dec 22:20) and the sources use 0.38 APIs, so only qa/Cargo.lock.egui-0.33 exists, without the 0.33 source to build. The 0.33 numbers stay the old LOADED rows (cpu p99 1.8 ms, RSS 381 MB on 10gb).
### 3. egui_dock cost, 1gb.csv, 3 runs each for closed and stats panel, 1 run for the others
| state | load1 | cpu ms p50/p99 | wall ms p50/p99 | max RSS MB | footprint MB | cells per frame |
|---|---|---|---|---|---|---|
| bottom panel closed | 2.19-3.06 | 0.09/0.71 | 0.19/0.82 | 271 | 179 | 203 |
| stats panel docked (3 runs) | 2.19-3.06 | 0.09/0.57 | 0.19/0.66 | 273 | 200 | 91 |
| group-by panel docked (1 run) | 2.89 | 0.09/0.54 | 0.19/0.64 | 273 | 184 | 91 |
| sql panel (1 run) | 2.89 | 0.09/0.71 | 0.19/0.83 | 273 | 178 | 203 (footprint as closed: probably not docked at the bottom by panel:sql; not verified) |
Docked panels shrink the grid (91 cells per frame instead of 203), which is why p99 is lower; per cell the cost is the same, the dock adds no measurable frame cost. Footprint +5 to +21 MB with a panel open.
### 4. DuckDB memory and time per SQL op (tests/panels_sql_big.rs, ONE op per process, /usr/bin/time -l; time = op itself, wall in brackets includes open+index)
1gb.csv (14 460 000 rows), 2 runs, system DuckDB, parquet cache off:
| op | load1 | op time s | wall s | max RSS MB |
|---|---|---|---|---|
| open + index only | 2.5 | - | 0.9 | 50 |
| group-by count + exact median | 2.4 | 3.2 | 3.7 | 413 |
| pivot preview | 2.3 | 7.5 | 8.0 | 290 |
| pivot to csv | 2.3 | 6.4 | 6.9 | 262 |
| parquet 1M-row selection | 2.3 | 0.5 | 1.0 | 481 |
| parquet whole file (197 MB) | 2.3 | 2.4 | 2.9 | 303 |
| diff vs itself | 2.3 | - | 21.9 | 479 |
| join vs itself | 2.5 | - | 7.3 | 428 |
10gb.csv (142 460 000 rows), parquet cache ON (cache dir in scratch), 2 runs except cold group:
| op | load1 | op time s | wall s | max RSS MB |
|---|---|---|---|---|
| open + index only | 2.3-2.6 | - | 15.1 / 22.7 | 40 |
| group-by + median, cold (conversion included, loaded) | 3.0 | 49.9 | 71.7 | 546 |
| same, cached (load 3.0-3.35, slightly loaded) | 3.0-3.35 | 25.6 | 40.5 | 465 |
| parquet 1M-row selection | 2.6-2.8 | 0.6-0.7 | 17.9 | 372 |
| parquet whole file (1.94 GB) | 2.4-2.9 | 13.5 | 33.0 | 424 |
| pivot preview | 2.6 | 51.7-54.0 | 72.7 | 123 |
| pivot to csv | 2.1-2.2 | 39.1-41.3 | 63.0 | 92 |
| join vs itself | 2.3-2.6 | FAILED twice (rc 101) | 54-63 | 524-540 at the failure |
| diff | not run: over 5 min (known, 686 s / 328 s in older sections) |
Join failure: "Out of Memory Error: failed to offload data block of size 256.0 KiB (13.1 GiB/13.1 GiB used)... 'max_temp_directory_size'". The spill cap is free disk minus 10 GiB; with 24-25 GiB free it is 13.1 GiB and the 10 GB join needs more (T29 ran it, 98 s, when more disk was free). An engine error, not a crash; not an RSS problem.
Not done: GUI open/scroll on 10gb.csv (the lead asked for 200mb and 1gb), diff on 10gb, a clean 0.33 build.
