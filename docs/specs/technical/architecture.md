# Architecture

Workspace at the repository root (edition 2024, resolver 3). Crates are named `quoin-*` (renamed from `csvedit-*`, ADR 0021).

| Crate | Role | Main deps | DuckDB |
|---|---|---|---|
| quoin-core | strict parser, lazy index, table, overlay, edits, sort, find, types/stats | memchr, memmap2, regex, encoding_rs, rayon, tempfile, libc | no |
| quoin-query | DuckDB engine: select, group-by, pivot, join, diff, typed views, SQL completion, limits | duckdb (system lib in dev, `duckdb-bundled` in release, ADR 0027), quoin-core | yes |
| quoin-export | json, jsonl, md, sql, csv, xlsx, parquet | rust_xlsxwriter, serde_json; query (feature `sql`) | optional |
| quoin-ai | optional LLM client, payload, masking, cost cap, sent-log | reqwest (rustls), tokio, keyring, sha2 | no |
| quoin-control | agent protocol, controller, path policy, Unix-socket transport | core, export, serde, schemars; query (feature `sql`) | optional |
| quoin-mcp | MCP stdio server (rmcp), headless or attached | control, core, rmcp 3.13, tokio | optional |
| quoin-cli | binary `quoin` (validate, info, convert, sort, select, filter, edit, query...) | core, export, clap; query (feature `sql`) | optional |
| quoin-gui | egui/eframe 0.33 (wgpu 27) app | core, notify, rfd, toml; optional query, control, ai | optional (`sql`) |

Features: `sql` (DuckDB: query, export Parquet, SQL panel, diff via SQL), `control` (attached mode host in the GUI), `ai` (AI panel). All off by default (ADR 0008, 0015, 0018).

```mermaid
flowchart TD
  FILE[(CSV/TSV file, mmap)] --> CORE[quoin-core: parse, lazy index, overlay, edits]
  CORE --> GUI[quoin-gui: egui grid, tabs, panels]
  CORE --> CLI[quoin-cli]
  CORE --> CTL[quoin-control: protocol, policy, socket]
  CTL --> MCP[quoin-mcp: rmcp stdio]
  CTL <-->|attached socket 0600, feature control| GUI
  CORE --> EXP[quoin-export]
  CORE -.feature sql.-> Q[quoin-query: DuckDB]
  Q -.-> EXP
  Q -.-> GUI
  Q -.-> CLI
  Q -.-> CTL
  AI[quoin-ai] -.feature ai.-> GUI
  AGENT([AI agent]) --> MCP
  CORE -->|streaming atomic save| FILE
```

Data flow: open (mmap, first screen, background index) -> `Table` (rows are byte ranges; cells scanned on demand) -> edits go to the overlay (undo stack holds edits only) -> save streams unchanged ranges plus overlay to a temp file then renames. SQL: the clean file is a DuckDB VIEW over `read_csv`, an edited unsaved table is registered through an appender; results page back off thread. Control: every tool is a `Command` on a `Controller`; headless owns its tables, attached mode shares the GUI's `Arc<RwLock<Table>>`.

Source of this page: Cargo.toml files and `src/` module lists (2026-12-13). `Table` is `Send + Sync`.
