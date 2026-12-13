# csvedit-control: agent control protocol (owner: csv-mcp, v1)

Crates: `crates/csvedit-control` (protocol + transport + reference controller), `crates/csvedit-mcp` (binary `csvedit-mcp`, MCP over stdio).
Goal: an AI agent (through MCP) reads, validates and, only when the user allows it, edits csvedit files, either headless or by driving a RUNNING GUI. The protocol knows nothing about the UI.

```
agent (Claude Code) --stdio MCP--> csvedit-mcp --+-- headless: CoreController (csvedit-core, csvedit-query behind `sql`)
                                                 +-- attached: RemoteController --Unix socket--> GUI (ControlServer + its Controller)
```

## 1. What the GUI implements (csv-gui, the plug-in point)
```rust
pub trait Controller: Send {
    fn execute(&mut self, cmd: Command) -> Result<Reply, ControlError>;   // one command, one reply
    fn drain_events(&mut self) -> Vec<Event> { vec![] }
    fn on_agent_connected(&mut self, client: &str) {}                     // show "Agent connected" badge
    fn on_agent_disconnected(&mut self) {}
}
```
1. Implement `Controller` for a small adapter that forwards each `Command` to the UI/model thread (channel + reply channel) and blocks for the answer. The transport serializes calls (one at a time, behind a `Mutex`).
2. At launch: `let server = ControlServer::start(Arc::new(Mutex::new(adapter)))?;` Keep `server` alive for the app's life: dropping it removes the socket and token. Show the badge between `on_agent_connected` and `on_agent_disconnected`.
3. The easiest correct adapter wraps `CoreController` (it IS the reference semantics, all tests in `crates/csvedit-control/tests` pass against it) and applies its table through the same model the grid uses. `CoreController` API for hosts: `open_user_file(path, spec)` (a file the user opened: it is added to the sandbox), `set_agent_write(tab, bool)` (the per-tab "Autoriser l'agent à modifier" switch; NOT reachable through the protocol), `policy_mut()`, `table(tab)`, `drain_events()`.
4. Rules the GUI keeps (the agent can rely on them):
   - Every agent edit enters the SAME undo history as the user's (so it is visible and undoable); label it from `Event::AgentEdit { label }`, e.g. "Agent : 3 modifications".
   - `ApplyEdits` / `Repair(approval_id)` must be ONE undo step. The GUI MAY show the proposal's diff and answer `ControlError::ApprovalDenied` if the user declines (the protocol supports an approval dialog; the headless controller approves on `approval_id` alone).
   - Writes (`Command::is_write()`) are refused with `WriteDisabled` unless the user enabled the tab. Reads are always allowed.
   - `Save`/`SaveAs`/`Export` refuse with `StrictErrors{count}` while strict errors remain (same rule as the GUI's Enregistrer), never overwrite without `overwrite: true`, never write outside the sandbox.
   - Paths: only files the user opened (+ `--allow-path` equivalents the user configured). Use `policy::PathPolicy`.
   - Responses are capped (see `protocol::limits`): 500 rows x 100 columns per read, 1000 characters per cell, ~100k characters per page, 200 errors / matches / diff items per page.

## 2. Conventions
All indexes are 1-based. Row 0 is the header row. A column is a header name or a 1-based number (`"3"`), resolved like `Table::resolve_col`. Views (filter/sort) are non-destructive row lists, die on any mutation (`Stale`). Proposals (`approval_id`) are single-use and die on any mutation of the tab. Edits in one proposal are applied in order; row numbers refer to the state after the previous edit.

## 3. Wire format
Line-delimited JSON (one object per line, max 8 MiB). Client first line `Hello{token, protocol: 1, client}`, server answers `HelloReply{ok, protocol, server}`; then `Request{id, command}` -> `Response{id, result: {Ok: Reply} | {Err: ControlError}}`. `Command` is tagged `{"cmd": "read_range", ...}`, `Reply` `{"type": "range", ...}`, `ControlError` `{"code": "write_disabled", ...}`. Events are pulled (`PollEvents`), not pushed.

## 4. Commands
| Command | Write? | Notes |
|---|---|---|
| ListTabs, OpenFile{path, spec}, FileInfo, Validate{offset,limit} | no | strict by default; `spec.allow` opts into lenient flags |
| ReadRange{view,row,rows,col,cols}, Find, Filter, Sort, ColumnStats | no | Filter/Sort return a `ViewInfo` |
| SqlQuery{sql,offset,limit} | no | one SELECT/WITH; needs feature `sql` (else `Unsupported`) |
| DiffFiles{a,b,key} | no | tabs or allowed paths; columns by name, rows by position or key |
| ProposeEdits / ApplyEdits | yes | preview (scratch copy: O(file) memory) then apply |
| Undo, Redo | yes | |
| Repair{class, eol, approval_id} | yes | no id = preview; id = apply. Classes: ragged, mixed_line_endings (needs `eol`), stray_quote, header. Never Accept* (lossy / encoding): those change the mode and stay a user decision. `stray_quote` is refused while an unterminated quote exists (core's FixQuotes would close it at EOF and glue the following records into one cell) |
| Save, SaveAs, Export{csv,tsv,json,jsonl} | yes | atomic; strict refusal; TSV export refuses cells with tab/newline |
| PollEvents | no | `TabOpened`, `AgentEdit`, `AgentUndo`, `AgentRedo`, `AgentSaved`, `AgentExported` |

## 5. Transport and security
- Directory: `$XDG_RUNTIME_DIR/csvedit`, else `$TMPDIR/csvedit-<uid>`; created 0700; refused if not owned by the user or open to others.
- `csvedit-<pid>.sock` (0600) and `csvedit-<pid>.token` (0600, 64 hex chars from /dev/urandom, new at every launch). The client reads the token file (so only the same user can connect) and sends it first; wrong token / protocol: refused. No TCP anywhere. `discover()` lists instances newest first.
- Not done: SO_PEERCRED / getpeereid check, token rotation while running, Windows named pipes.

## 6. MCP layer (`csvedit-mcp`)
19 tools, one per command (see README-mcp.md), same names as above: list_tabs, open_file, file_info, validate, read_range, find, filter, sort, column_stats, sql_query, diff_files, propose_edits, apply_edits, undo, redo, repair, save, save_as, export. Write tools are listed (so the agent can explain what it needs) but answer a `write_disabled` tool error with the way to enable them. Read tools carry `readOnlyHint`. Resources: `csvedit://tab/<id>/schema`, `csvedit://tab/<id>/errors`. Tool errors are MCP `isError` results with an actionable message and the structured `ControlError`.

## 7. Known limits / open items
- `apply_edits` / repair apply through `Table::group` (csvedit-core): ONE undo step, tested (`apply_edits_is_exactly_one_undo_step`).
- Previews copy the table (byte-exact round trip through `to_bytes` + re-parse): fine to ~100 MB, not for the 1 GB files.
- Tabs are keyed by canonical path: the same file opens once.
- Memory guards (1 GB budget, measured on qa/data/10gb.csv: peak RSS ~50 MB): types in `file_info` sampled on 1000 rows; `column_stats` > 2M rows, `sort` > 4M rows, `diff_files` > 2M rows/side refused with an actionable message; views capped at 10M rows; rows are streamed (`row_iter`), never collected, for find/filter/export; `propose_edits` on > 5M cells previews `set_cell` only on the real table (no scratch copy), `repair` preview refused there.
- Attached mode, commands the GUI adapter must answer itself (it owns the state; CoreController only stores a session copy): `view_state` / `set_view_state` (Doc frozen / hidden / column order: `set_frozen`, `hide_col`, `show_all_cols`, `move_col_view`), `get_settings` / `set_settings` (keymap::Config theme, vim, keys; `set_settings` must ask the user before writing the config file), and ideally `column_settings` / `set_column_settings` once core has a sidecar. Headless `get_settings` / `set_settings` answer `unsupported`.
