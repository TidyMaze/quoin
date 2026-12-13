# Decision log (append-only)

Format: `date time | who | what | where`.

2026-12-13T20:00Z | docs | Backfill: 22 ADRs (0001-0022; 0019 and 0022 Proposed), 13 functional specs, 7 technical specs, README | docs/
2026-12-13T20:00Z | docs | Spec gap noted: API.md lazy section says u32 row offsets, code uses u64 sparse checkpoints (core to reconcile) | specs/technical/storage-and-index.md
2026-12-13T20:00Z | docs | Added acceptance.csv (137 criteria) and adr.csv (22 ADRs), generated from the specs, validated strict by csvedit validate; regenerate on every spec change (script: scratchpad gen.py) | docs/
2026-12-13T20:00Z | docs | ADR 0007 now holds the lead scored comparison (egui 4.55 ... Freya 3.00); ADR 0014 thresholds confirmed by owner | docs/adr
2026-12-13T20:15Z | docs | core landed: Sidecar, save_stream/save_finish, release_rows, sticky disk_state, set_unique_key; specs T8/T10/R9/R10/O13, storage, memory, ADR 0009/0011 updated; API.md u32 gap closed | specs
2026-12-13T20:23Z | docs | gui landed: column groups, view saved in sidecar, ViewState/SetViewState, Get/SetSettings; specs G16 G17 M14 | specs
2026-12-13T20:49Z | docs | core landed disk-backed unique key, sidecar key names, DiskChanged stops; CLI core_cmds tests; perf evidence added (gui 10 GB, query 10 GB, filter_view, unique key); specs T7 T10-T12 F7 F9 E7 E9 O10 Q13, memory page, ADR 0013 | specs
2026-12-13T20:50Z | docs | core renamed unique_key test (mem_budget_constant); disk-backed key covered by unique_key_disk (4 tests); T10 updated | specs/functional/types-and-stats.md
2026-12-13T20:59Z | docs | ADR 0023: SQL completion follows ranking/legality rules, not design/sql-join.md 7.1 examples, on C3 C5 C8 C11 C13 C20 (accepted by lead) | adr/0023
2026-12-13T20:59Z | docs | design/sql-join.md 7.1: six examples C3 C5 C8 C11 C13 C20 aligned with the code, marked ADR 0023 (lead authorised, nothing else changed) | design/sql-join.md
2026-12-13T21:04Z | docs | core landed build_unique_key/install, overlay API, KeyColumn remap, parallel find_iter (T13 T14 F10 Q15); egui_dock 0.23 in gui: ADR 0024 Proposed, numbers in ui.md | specs, adr
2026-12-13T21:05Z | docs | Lead: egui_dock (ADR 0024) and egui 0.38 vs 0.33 measured in one quiet perf window (>= 5 paired runs, load1 < 3), then owner decides; 0024 stays Proposed | adr/0024
2026-12-13T21:17Z | docs | gui2 landed panels (replace, typing, stats, group-by/pivot, diff/join, export, settings); specs F11 T15 T16 Q16 J7 J8 E10 K8 K9 | specs
2026-12-13T21:21Z | docs | gui2: panels_i18n proves French strings (K10); panels_bench 10 GB figures (O14, partial, not in perf-results); panels_ui snapshots are review aids | specs
2026-12-13T21:21Z | docs | Owner: ADR 0019 Accepted (AI not over MCP); new ADR 0025 local git safety net (only lead commits, never pushed, .gitattributes -text); ADR 0022 licence stays Proposed | adr
2026-12-13T21:22Z | docs | Owner: licence GPL-3.0, ADR 0022 Accepted (variant only/or-later to confirm at publication; dependency licence re-check before publication) | adr/0022
2026-12-13T21:36Z | docs | Owner: keymap contexts (global, grid, cell editor, SQL editor, panel, dialog; most specific wins), ADR 0026, K11 not done; Homebrew DuckDB 2.0.1 build switch: waiting for query ADR line | adr/0026
2026-12-13T21:41Z | docs | ADR 0027: dev builds link system DuckDB 2.0.1 (.cargo/config.toml), release uses feature duckdb-bundled; refines ADR 0008 | adr/0027
2026-12-13T21:41Z | docs | ADR 0027 deciders corrected to owner (switch + brew upgrade duckdb 2.0.1); memory re-measure with system lib planned in the quiet perf window | adr/0027
2026-12-13T21:47Z | docs | Owner: TASKS.csv single task list (ADR 0028); docs row T14 noted | adr/0028
2026-12-13T21:48Z | docs | ADR 0028: TASKS.csv edited only via qa/task.py (lead instruction) | adr/0028
2026-12-13T22:03Z | docs | Owner rule: screenshot after every task, recorded in ADR 0028; docs screenshot of acceptance.csv taken | adr/0028
2026-12-13T22:06Z | docs | Owner: Vim keys removed (ADR 0029); specs K3, design/global.md files.md control.md updated; code/tests/README-mcp/mockup still to clean by gui, mcp, lead | adr/0029
