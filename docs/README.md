# quoin docs

Owner: `docs` agent. Do not edit by hand: send decisions and landed features to `docs`.
Status in the specs comes only from evidence (test present, TDD.md line, qa report). Tests are not rerun by docs: "done" = test exists and TDD.md/report shows green; "partial", "not done", "no test yet" are explicit.

## Functional specs (docs/specs/functional)
[strict-format](specs/functional/strict-format.md) | [open-and-large-files](specs/functional/open-and-large-files.md) | [grid-and-editing](specs/functional/grid-and-editing.md) | [find-replace](specs/functional/find-replace.md) | [types-and-stats](specs/functional/types-and-stats.md) | [sql-and-analytics](specs/functional/sql-and-analytics.md) | [join-diff](specs/functional/join-diff.md) | [export](specs/functional/export.md) | [tabs-reload-save](specs/functional/tabs-reload-save.md) | [themes-keys](specs/functional/themes-keys.md) | [completion](specs/functional/completion.md) | [ai](specs/functional/ai.md) | [mcp-control](specs/functional/mcp-control.md)

## Technical specs (docs/specs/technical)
[architecture](specs/technical/architecture.md) | [memory-and-performance](specs/technical/memory-and-performance.md) | [storage-and-index](specs/technical/storage-and-index.md) | [query-engine](specs/technical/query-engine.md) | [control-and-mcp](specs/technical/control-and-mcp.md) | [ui](specs/technical/ui.md) | [build-and-test](specs/technical/build-and-test.md)

## ADRs (docs/adr, MADR)
0001 strict RFC 4180 | 0002 UTF-8 only | 0003 TSV quote | 0004 empty file | 0005 blank line | 0006 delimiter | 0007 egui/eframe/wgpu | 0008 DuckDB behind `sql` | 0009 no app DB | 0010 mmap + lazy index | 0011 sparse checkpoints | 0012 overlay + streaming save | 0013 1 GB cap | 0014 component libraries | 0015 MCP server | 0016 typed views | 0017 MCP coverage | 0018 optional AI | 0019 AI not over MCP | 0020 full TDD | 0021 name quoin | 0022 licence GPL-3.0 | 0023 SQL completion ranking vs design examples | 0024 egui_dock (Proposed) | 0025 local git safety net | 0026 keymap contexts | 0027 DuckDB system lib in dev, bundled in release | 0028 TASKS.csv | 0029 Vim keys removed. Files: `adr/NNNN-*.md`.

## Other sources
[TEAM-BRIEF](../TEAM-BRIEF.md), [API](../API.md), [TDD](../TDD.md), [README-mcp](../README-mcp.md), [design/](../design/), [qa/perf-results.md](../qa/perf-results.md).

## CSV views (for quoin)
[acceptance.csv](acceptance.csv) (id,area,criterion,test,status,evidence) and [adr.csv](adr.csv) (id,title,status,date,deciders): generated from the specs; validate with `target-cli/release/csvedit validate docs/acceptance.csv`.

## Decision log
[CHANGELOG-decisions.md](CHANGELOG-decisions.md), append-only.
