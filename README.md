# quoin

A strict, fast CSV/TSV editor for very large files. Desktop app (Rust, egui on wgpu), a command-line tool, and an MCP server so an AI agent can work on the same files, with your say-so.

![quoin: grid, SQL editor with completion and results](docs/screenshots/03-sql.png)

- **Strict by default.** RFC 4180 for CSV, IANA for TSV, UTF-8 only. A file with errors opens read-only and every error is listed with its line and column. Nothing is ever fixed silently, saving is refused while strict errors remain, and unedited cells keep their original bytes: a round trip without edits is byte-identical.
- **Big files stay light.** The file is memory-mapped and indexed lazily; the first rows show immediately, edits live in an overlay and are written back by streaming. See [Measured numbers](#measured-numbers).
- **Everything is undoable, nothing runs by surprise.** Find and replace shows a preview first and applies in one undo step. SQL, group-by, diff and the AI assistant never run on their own.
- **English by default, French as an option.** Set `lang = "fr"` in the config file, start with `--lang fr`, or pick it in Settings.

Status: version 0.1.3, macOS only (Apple Silicon and Intel), developed and tested there. Other platforms are not tested.

## What it does

| | |
|---|---|
| Grid | Virtualized grid (142 million rows scroll), cell editing with completion from the column's own values, copy/paste, insert/delete/duplicate/move rows and columns, sort (stable, external merge for big files), filter by regex, find |
| Typing | Column types are inferred and shown; a column can be given a type and a unique key (disk-backed for big files); type errors are listed, never coerced |
| Replace | Regex or plain, whole cell, scope file/column/selection, preview list with per-change exclusion, one undo step |
| Statistics | Per column: count, empty, distinct, min, max, mean, median, standard deviation, top values, histogram. While the file is still indexing the panel says it is partial |
| Group by / pivot | Built from a form, shows the SQL it runs, opens the result in a tab |
| SQL | DuckDB over your tabs, read-only, with completion (tables, columns, functions, values) |
| Compare | Row diff of two files by key (in memory up to 2 million rows per file, through DuckDB above that) |
| Export | csv, tsv, json, jsonl, markdown, sql, xlsx, parquet |
| Keys | Every action is rebindable in the settings panel or in `~/.config/quoin/config.toml`; bindings have contexts (global, grid, cell editor, SQL editor, panel, dialog) and the most specific wins |
| Themes | Dark and light |
| Languages | English (default) and French |

Screenshots: [grid](docs/screenshots/01-grid.png), [cell completion](docs/screenshots/02-cell-completion.png), [SQL](docs/screenshots/03-sql.png), [statistics](docs/screenshots/04-stats.png), [group by](docs/screenshots/05-groupby.png), [replace preview](docs/screenshots/06-replace.png), [light theme](docs/screenshots/07-light-groupby.png), [light SQL](docs/screenshots/08-light-sql.png), [a 10 GB file](docs/screenshots/09-big-file.png).

![Find and replace with a preview](docs/screenshots/06-replace.png)

## Measured numbers

Taken from [`qa/perf-results.md`](qa/perf-results.md), where the full tables are. **Every figure below was measured on a machine that was loaded** (other builds and agents running, load average 8 to 38), so times are upper bounds; peak memory is not load-sensitive. Most rows are single runs or medians of three. There is no quiet-machine run yet, and nothing here is a benchmark against another editor.

Opening a file (release build, median of 3, machine load 26-36):

| File | First 100 rows readable | Full index | Peak memory |
|---|---|---|---|
| 200 MB, 2.9 M rows | 1.2 ms | 0.5 s | 41 MB |
| 1 GB, 14.5 M rows | 1.4 ms | 2.2 s | 69 MB |

A 10 GB file, 142,460,001 rows, 7 columns (core library, release, load 8-14, one run per row):

| Operation | Wall time | Peak memory |
|---|---|---|
| Open, first 100 rows | 2-50 ms | 3 MB |
| Full index with strict validation | 13-36 s | 30-49 MB |
| Edit a few cells, insert and delete a row, save by streaming (10.0 GB written) | 41-67 s after the index | 44-47 MB |
| Sort by a numeric column (external merge), undo instant | 42-57 s after the index | 410 MB |
| Column statistics (float, exact distinct count, median) | 48 s | 106 MB |
| Find with no hit across all rows | 58-64 s | 73 MB |
| Regex filter, 47.5 million matches | 32 s after a 25 s index | 117 MB |
| Declare a unique key on `id` (142 M keys, disk-backed) | 27 s | 288 MB |

The desktop app on the same file peaked at 262-296 MB resident (load 13-14, one run each). Group by, count and `ORDER BY ... LIMIT` through DuckDB with a 600 MB memory limit peaked at 107-112 MB (command line, loaded). Not measured: SQL operations inside the desktop app on this file, and anything on Windows or Linux.

## Download

Latest release: <https://github.com/TidyMaze/quoin/releases/latest>. Two archives:

- `quoin-v0.1.3-macos-arm64.tar.gz` for Apple Silicon,
- `quoin-v0.1.3-macos-amd64.tar.gz` for Intel Macs.

Each holds two standalone binaries, `quoin-gui` (the app) and `quoin` (the command line), plus the licence files. They link no library outside the system (DuckDB is inside), so there is nothing else to install.

The binaries are not signed by Apple, so macOS blocks the first open. To allow it, either right-click `quoin-gui` in Finder and choose Open, then confirm; or try to open it once and then go to System Settings > Privacy & Security and click "Open Anyway".

## Build

Rust 2024 edition (a recent stable toolchain).

```sh
# development: DuckDB linked from the system (brew install duckdb; .cargo/config.toml points at Homebrew)
cargo build --release -p quoin-gui          # target/release/quoin-gui
cargo build --release -p quoin-cli --features sql   # target/release/quoin

# release method: the official static DuckDB 2.0.1 libraries, checked against a pinned sha256, linked into standalone binaries;
# also runs the checks (--version, a t_typed query, no non-system library) and writes dist/. About 2 minutes, DuckDB is not compiled.
qa/release-build.sh arm64 <sha256 of duckdb-static-libs-osx-arm64.tar.gz>   # or amd64
```

The sha256 values used for the releases are in `.github/workflows/release.yml` (amd64) and are the digests GitHub shows for the assets of DuckDB v2.0.1. Fallback, slow: `--features duckdb-bundled` compiles DuckDB from C++ (the release build took about 55 minutes in CI for both binaries before the static libraries were used).

The release binaries have no dependency on a DuckDB library (checked with `otool -L` by `qa/release-build.sh`) and use DuckDB v2.0.1. The SQL panel and the `query` command need the `sql` feature, which is on by default for the app.

```sh
target/release/quoin-gui big.csv            # --light for the light theme, --lang fr for French
target/release/quoin validate data.csv      # every error as FILE:LINE:COL, exit 1 if any
target/release/quoin info data.csv --stats
target/release/quoin query data.csv "SELECT city, count(*) FROM t GROUP BY city"
target/release/quoin query data.csv "SELECT city, sum(price) FROM t_typed GROUP BY city"
```

In `query`, `t` has every column as text; `t_typed` has the same columns cast to the types quoin infers (numbers, dates, booleans; a cell that does not fit becomes NULL), so use it for `sum`, `avg` and comparisons. `info` and `validate` count data rows, the header line is not a row.

The command line also has `convert`, `sort`, `join`, `diff`, `export`, `edit`, `select` and `filter`; `quoin --help` lists them.

## MCP server and AI (both optional)

`quoin-mcp` lets an agent read and, only if you allow it, edit files through the same strict engine. Read-only by default; writes need `--allow-write`, every edit is proposed with a preview first and applied as one undo step. It can also attach to the running app, which then decides per tab what the agent may do. Details and the tool list: [README-mcp.md](README-mcp.md).

The in-app AI assistant is off by default. When enabled it shows the exact text that would be sent before sending anything, keeps a log of what was sent, and stops at a monthly cost cap (5 USD by default) before any network call. The MCP server and the AI assistant are separate: the assistant does not go through MCP.

## Tests and design notes

`cargo test -p quoin-gui --features ai,control` and the same per crate. The test plan, the decisions (ADRs) and the acceptance list are in [`docs/`](docs/README.md). Rendering is checked by scripted runs of the real app: [`qa/readme-shots.sh`](qa/readme-shots.sh) regenerates the screenshots above.

## Licence

GPL-3.0-or-later, see [LICENSE](LICENSE). Third-party crates, fonts and DuckDB: [THIRD-PARTY.md](THIRD-PARTY.md) (regenerate with `python3 qa/third-party.py`).
