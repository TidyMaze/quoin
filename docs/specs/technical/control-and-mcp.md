# Control and MCP

ADRs: 0015, 0017, 0019. Specs: [../functional/mcp-control.md](../functional/mcp-control.md). Source docs: [../../../design/control.md](../../../design/control.md), [../../../README-mcp.md](../../../README-mcp.md).

## Layers
`csvedit-control`: `protocol.rs` (Command/Reply/ControlError, JSON schema via schemars), `controller.rs` + `core_impl.rs` (reference controller over core/query/export), `policy.rs` (PathPolicy), `transport.rs` (Unix socket). `csvedit-mcp`: `server.rs` maps tools one-to-one to commands (19 in design/control.md, more since: see README-mcp.md) (rmcp 3.13, stdio, tokio); `main.rs` parses flags.

## Protocol
Line-delimited JSON, max 8 MiB per line. First line `Hello{token, protocol: 1, client}`, answer `HelloReply{ok, protocol, server}`, then `Request{id, command}` -> `Response{id, result: Ok|Err}`. Indexes are 1-based; row 0 is the header; a column is a name or a 1-based number. Views (filter/sort) are non-destructive row lists that die on any mutation (`Stale`). Proposals carry an approval id and go stale when the table changes.

## Sandbox and permissions
Reads need a file passed on the command line, opened by the user in the GUI, or under `--allow-path DIR`. New files (save_as, export) need an allowed directory or the parent of an allowed file; overwriting an existing file is refused. Write commands are refused unless `--allow-write` (headless) or the per-tab switch (attached). `Accept*` repairs are never available to agents.

## Attached mode
Directory `$XDG_RUNTIME_DIR/csvedit` else `$TMPDIR/csvedit-<uid>`, 0700, refused if not owned by the user or open to others. `csvedit-<pid>.sock` and `.token` both 0600, token = 64 hex from /dev/urandom, new at each launch; wrong token or protocol refused; garbage input does not kill the server. Off unless GUI config `control = true` (feature `control`). The GUI (ControlHost) shows the agent badge, per-tab write switch, opens files only after the user's dialog, runs heavy read-only commands off the UI thread and locks user edits meanwhile; an agent edit makes older user views stale and vice versa. `Tab.table` is an `Arc<RwLock<Table>>` shared with the GUI.

## Memory guards
types in `file_info` sampled on 1000 rows; `column_stats` streamed with a 20 s budget (approx + scanned_pct), refused above 2 M rows when exact; whole-table `sort` via core external sort (view cap 4 M rows); `diff_files` above 2 M rows per side refused (DuckDB path with `sql`); preview copies up to about 100 MB.

## Coverage test
`crates/csvedit-mcp/tests/coverage.rs` reads the GUI keymap actions and the public core/query/export function names and demands, for each, a tool, an Edit variant or a written reason. It prints the table appended to README-mcp.md. AI features are listed as not exposed (ADR 0019, Accepted).

## Not done
SO_PEERCRED/getpeereid check, token rotation, Windows pipes, streamable HTTP, MCP evaluation set.
