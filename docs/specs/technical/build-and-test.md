# Build and test

ADR: 0020. Rules from TEAM-BRIEF.md.

## Build rules (shared machine)
- `export CARGO_BUILD_JOBS=4`; each agent uses its own `CARGO_TARGET_DIR=target-<name>`.
- Build and test only your crates with `-p`; never `--workspace`, never `--all-targets` on the workspace.
- Only the query agent builds DuckDB (query, export, cli, mcp, gui with feature `sql`). Everyone else builds without it.
- A new crate gets Cargo.toml + src before joining workspace members; after any Cargo.toml edit `cargo metadata --format-version 1 >/dev/null` must pass.
- Long commands under `timeout <s>`; never `pkill -f` / `killall`.
- Perf numbers: `uptime` first; load1 > 3 = "loaded", not final.

## TDD
Red first (seen), minimal code, green; one line per cycle in TDD.md `time | what | red | green` (time from `date -u`). When a test was written after the code, the line says so. The docs specs derive their status from these lines and from test presence; docs does not rerun the tests.

## Test suites
| Crate | Suites (tests/) |
|---|---|
| core | roundtrip, strict, edit, edit_prop (proptest), lazy, overlay, group, sort, find, colstats |
| query | load_select, analytics, typed, limits, completion |
| export | export |
| ai | client, cost, features, keys, kill_switch, payload, placeholders, prices, redaction, scope, sse, wave2 (mock HTTP server in common) |
| control | control, transport |
| mcp | e2e, coverage |
| cli | edit_cmd, query_cli |
| gui | model, strict, jobs, keymap, rowset, completion, ai_flow, sql_session, control_host |
| corpus | `qa/run.sh` (64 cases `qa/corpus/*.expect.json`), `qa/check.py`, `qa/editcheck.py`, `qa/gen.py`, `qa/mkcorpus.py` |

## DuckDB linking
Dev: `.cargo/config.toml` sets `DUCKDB_LIB_DIR` and `DUCKDB_INCLUDE_DIR` to Homebrew (`brew install duckdb`, 2.0.1). Release/publish: `--features duckdb-bundled` on the crate built (query, export, control, mcp, cli, gui). ADR 0027.

## Features
`sql`, `control`, `ai`: all off by default; see architecture.md. `cargo test -p csvedit-control -p csvedit-mcp` runs the control and MCP tests; add `--features sql` only on the query agent's builds.
