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
Dev: `.cargo/config.toml` sets `DUCKDB_LIB_DIR` and `DUCKDB_INCLUDE_DIR` to Homebrew (`brew install duckdb`, 2.0.1). Release/publish (GitHub release, `.github/workflows/release.yml`, macOS Intel runner): `qa/release-build.sh <amd64|arm64> <sha256>` downloads DuckDB's official static libs (`duckdb-static-libs-osx-<arch>.tar.gz`, release v2.0.1, sha256 pinned in the workflow), sets `DUCKDB_STATIC=1` and `DUCKDB_LIB_DIR`/`DUCKDB_INCLUDE_DIR` (they win over `.cargo/config.toml`), builds `quoin-cli` and `quoin-gui` with the `sql` feature in one cargo command (about 2 min, nothing is compiled from C++), checks `--version`, a `t_typed` sum and that no non-system library is linked, and packages two standalone binaries (about 70 MB and 86 MB) plus a tarball. The extensions (core_functions, parquet, json, icu, autocomplete) are linked by `quoin-query/build.rs` and registered at start by `static_ext` in `quoin-query/src/lib.rs`. Fallbacks kept: `--features duckdb-bundled` on the crate built (query, export, control, mcp, cli, gui) compiles DuckDB (about 25 min, ADR 0027); `--features duckdb-download` links the official prebuilt `libduckdb.dylib` (dev config `DUCKDB_LIB_DIR` must be absent; the binaries look for the dylib next to themselves, rpath `@executable_path`).

## Features
`sql`, `control`, `ai`: all off by default; see architecture.md. `cargo test -p quoin-control -p quoin-mcp` runs the control and MCP tests; add `--features sql` only on the query agent's builds.
