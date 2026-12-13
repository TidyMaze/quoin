# csvedit-mcp: let an AI agent work on your CSV files

`csvedit-mcp` is an MCP server (stdio) for csvedit. Strict by default: a file with errors opens read-only, nothing is ever fixed silently, saving is refused while strict errors remain, round trips are byte-exact.

## Build
```sh
cargo build --release -p csvedit-mcp                 # binary: target/release/csvedit-mcp
cargo build --release -p csvedit-mcp --features sql  # + sql_query (DuckDB, bundled: slow first build)
```

## Claude Code (do this yourself; this repo does not touch any Claude config)
Headless, read-only, on two files (the only files the agent can read):
```sh
claude mcp add csvedit -- /ABS/PATH/target/release/csvedit-mcp /ABS/data/ventes.csv /ABS/data/clients.tsv
```
Headless with edits enabled (edit / save / export tools work) and a whole folder readable:
```sh
claude mcp add csvedit -- /ABS/PATH/target/release/csvedit-mcp --allow-write --allow-path /ABS/data /ABS/data/ventes.csv
```
Attached to the running GUI (the GUI decides what the agent may do: per-tab write switch, allowed files):
```sh
claude mcp add csvedit-gui -- /ABS/PATH/target/release/csvedit-mcp --attach
```
(`claude mcp add -s project ...` writes a `.mcp.json` instead; remember `CLAUDE_CONFIG_DIR` if you use a custom config directory.)

## Flags
| Flag | Mode | Meaning |
|---|---|---|
| `FILE...` | headless | files to open (and the only readable files) |
| `--allow-write` | headless | enable propose/apply/undo/redo/repair/save/save_as/export (off by default) |
| `--allow-path DIR` | headless | also allow every file under DIR |
| `--delimiter C|tab`, `--sniff`, `--no-header`, `--allow FLAG` | headless | how to open FILEs (strict never guesses: `.csv`/`.tsv` by extension, otherwise say it) |
| `--attach` / `--socket P --token-file P` | attached | drive the newest running GUI (Unix socket in `$XDG_RUNTIME_DIR/csvedit` or `$TMPDIR/csvedit-<uid>`, 0600, token per launch, no TCP) |

In attached mode `--allow-write`, `--allow-path` and FILEs are refused: the GUI shows "Agent connected", enables writes per tab, puts every agent edit in the history (undoable).

## Tools
Read (always allowed): `list_tabs`, `open_file`, `file_info` (incl. sniffed delimiter), `type_errors`, `distinct_values`, `check_unique`, `column_settings`, `view_state`, `complete_cell`, `complete_sql` (sql build), `get_settings` (attached), `validate` (LINE:COL, byte, class, paged), `read_range` (window, max 500x100, ~100k chars), `find`, `filter` and `sort` (non-destructive views), `column_stats`, `sql_query` (SELECT only, needs the `sql` build), `group_by`, `pivot`, `join`, `table_stats` (same), `diff_files`.
Write (disabled by default): `propose_edits` (preview + approval id, nothing changes), `apply_edits` (one undo step), `undo`, `redo`, `repair` (by error class, preview first), `save` (refused with `conflict` when the file changed on disk), `save_as`, `export` (csv, tsv, json, jsonl, markdown, sql_insert, xlsx, parquet), `export_query` (sql build), `close_tab`, `set_column_settings`, `set_view_state`, `set_settings` (attached). `propose_edits` edits: set_cell, set_block, fill, insert/delete/duplicate/move row, insert/delete/duplicate/move column, set_header, set_dialect, set_encoding, set_eol, replace (regex). `poll_events` also reports `external_change`. Resources: `csvedit://tab/<id>/schema`, `.../errors`. Indexes are 1-based, row 0 is the header. Details: `design/control.md`.

## Large files and memory
Measured on `qa/data/10gb.csv` (142M rows, 7 columns), release build, machine loaded (load1 9-16): open 12-14 s, peak RSS 45-50 MB (read_range, find, filter, validate, propose/apply/undo of a cell), `read_range` anywhere is instant (never loads the file). Guards that keep the process under 1 GB: `file_info` infers types from the first 1000 rows; `sort` of the whole table uses core's external sort (bounded memory, permutation in a temp file above 16M rows) and returns a view; `column_stats` is streamed (one thread per column, HyperLogLog distinct) with a 20 s budget and answers `approx` + `scanned_pct` when the budget ends the scan (about 28 % of 142M rows in 20 s, loaded); `diff_files` above 2M rows per side needs `key` and a `--features sql` build (DuckDB full outer join, code written but NOT compiled or run by mcp: query must build-check it), otherwise it is refused; sorting an existing view above 4M rows, a view above 10M rows (filter) and exporting a view above 10M rows are refused; `propose_edits` on tables above 5M cells accepts `set_cell` only (no preview copy) and `repair` previews are unavailable there.

## Tests
`cargo test -p csvedit-control -p csvedit-mcp` (protocol round trips, every tool against `qa/corpus`, write tools refused by default, path sandbox, strict save refusal, pagination caps, socket permissions, and an end-to-end test that spawns the binary and drives it with the rmcp client, headless and attached).

## Not done
Streamable HTTP transport (stdio only, by design), `sql_query` run in this session without the `sql` feature unless noted in the report, SO_PEERCRED check on the socket, Windows, Parquet/XLSX export, MCP evaluation set.


## Coverage: every app feature -> MCP tool
Generated by `cargo test -p csvedit-mcp --test coverage -- --nocapture`; the test FAILS when a GUI action (keymap.rs) or a public core / query / export operation has neither a tool, a `propose_edits` edit, nor a reason below. Prefixes: `action:` GUI action, `config:` GUI app settings, `model:` GUI document model, `core:` csvedit-core, `query:` csvedit-query, `export:` csvedit-export.

| feature | MCP |
|---|---|
| action:move_up | not exposed: cursor / selection: UI state; the agent addresses cells by row and column (read_range, set_block, fill) |
| action:move_down | not exposed: cursor / selection: UI state; the agent addresses cells by row and column (read_range, set_block, fill) |
| action:move_left | not exposed: cursor / selection: UI state; the agent addresses cells by row and column (read_range, set_block, fill) |
| action:move_right | not exposed: cursor / selection: UI state; the agent addresses cells by row and column (read_range, set_block, fill) |
| action:extend_up | not exposed: cursor / selection: UI state; the agent addresses cells by row and column (read_range, set_block, fill) |
| action:extend_down | not exposed: cursor / selection: UI state; the agent addresses cells by row and column (read_range, set_block, fill) |
| action:extend_left | not exposed: cursor / selection: UI state; the agent addresses cells by row and column (read_range, set_block, fill) |
| action:extend_right | not exposed: cursor / selection: UI state; the agent addresses cells by row and column (read_range, set_block, fill) |
| action:page_up | not exposed: cursor / selection: UI state; the agent addresses cells by row and column (read_range, set_block, fill) |
| action:page_down | not exposed: cursor / selection: UI state; the agent addresses cells by row and column (read_range, set_block, fill) |
| action:row_start | not exposed: cursor / selection: UI state; the agent addresses cells by row and column (read_range, set_block, fill) |
| action:row_end | not exposed: cursor / selection: UI state; the agent addresses cells by row and column (read_range, set_block, fill) |
| action:first_row | not exposed: cursor / selection: UI state; the agent addresses cells by row and column (read_range, set_block, fill) |
| action:last_row | not exposed: cursor / selection: UI state; the agent addresses cells by row and column (read_range, set_block, fill) |
| action:edit | `propose_edits` edit `set_cell` |
| action:escape | not exposed: UI: closes a popup / cancels an edit; proposals are never applied until apply_edits |
| action:delete | `propose_edits` edit `fill` |
| action:copy | tool `read_range` |
| action:cut | `propose_edits` edit `fill` |
| action:paste | `propose_edits` edit `set_block` |
| action:select_all | not exposed: cursor / selection: UI state; the agent addresses cells by row and column (read_range, set_block, fill) |
| action:undo | tool `undo` |
| action:redo | tool `redo` |
| action:save | tool `save` |
| action:save_as | tool `save_as` |
| action:open | tool `open_file` |
| action:close_tab | tool `close_tab` |
| action:next_tab | not exposed: UI: the agent addresses tabs by id (list_tabs) |
| action:prev_tab | not exposed: UI: the agent addresses tabs by id (list_tabs) |
| action:find | tool `find` |
| action:find_next | tool `find` |
| action:find_prev | tool `find` |
| action:filter | tool `filter` |
| action:clear_filter | not exposed: views are values: omit `view` to read the whole table |
| action:insert_row_below | `propose_edits` edit `insert_row` |
| action:insert_row_above | `propose_edits` edit `insert_row` |
| action:delete_row | `propose_edits` edit `delete_row` |
| action:duplicate_row | `propose_edits` edit `duplicate_row` |
| action:move_row_up | `propose_edits` edit `move_row` |
| action:move_row_down | `propose_edits` edit `move_row` |
| action:insert_col_right | `propose_edits` edit `insert_column` |
| action:delete_col | `propose_edits` edit `delete_column` |
| action:duplicate_col | `propose_edits` edit `duplicate_column` |
| action:sort_asc | tool `sort` |
| action:sort_desc | tool `sort` |
| action:toggle_theme | not exposed: GUI appearance (theme.rs): irrelevant to data; the user's config |
| action:toggle_errors | tool `validate` |
| action:help | not exposed: the tool descriptions and README-mcp.md are the help |
| config:theme | tool `get_settings` |
| config:vim | tool `get_settings` |
| config:keys | tool `set_settings` |
| config:ai | not exposed: the AI panel is off by default and is the user's decision; the MCP client is itself an AI |
| config:control | not exposed: this switch is the agent socket itself: enabling it is the user's decision, never the agent's |
| core:is_owned | not exposed: internal accessor / constructor, not a user feature |
| core:open | tool `open_file` |
| core:open_lazy | tool `open_file` |
| core:from_bytes | tool `open_file` |
| core:from_bytes_chunked | not exposed: test / library constructor |
| core:poll | not exposed: the headless open waits for the full index; attached tabs report rows in list_tabs |
| core:wait_indexed | not exposed: the headless open waits for the full index; attached tabs report rows in list_tabs |
| core:is_indexing | not exposed: the headless open waits for the full index; attached tabs report rows in list_tabs |
| core:index_progress | not exposed: the headless open waits for the full index; attached tabs report rows in list_tabs |
| core:from_rows | not exposed: test / library constructor |
| core:text | tool `read_range` |
| core:ncols | tool `read_range` |
| core:dialect | tool `file_info` |
| core:encoding | tool `file_info` |
| core:default_eol | tool `file_info` |
| core:allow | tool `file_info` |
| core:header_rows | tool `file_info` |
| core:is_dirty | tool `list_tabs` |
| core:is_lossy | tool `file_info` |
| core:comment_lines | tool `file_info` |
| core:eol_counts | tool `file_info` |
| core:has_final_newline | tool `file_info` |
| core:mode_label | tool `file_info` |
| core:cell_range | tool `read_range` |
| core:get | tool `read_range` |
| core:raw | tool `read_range` |
| core:header_names | tool `file_info` |
| core:write_to | tool `export` |
| core:write_as | tool `save_as` |
| core:write_subset | tool `export` |
| core:to_bytes | tool `export` |
| core:save | tool `save` |
| core:save_with | tool `save` |
| core:save_stream | tool `save` |
| core:save_finish | tool `save` |
| core:release_rows | not exposed: internal accessor / constructor, not a user feature |
| core:check_disk | tool `poll_events` |
| core:changed_on_disk | tool `poll_events` |
| core:sniff_delimiter | tool `file_info` |
| core:errors | tool `validate` |
| core:error_count | tool `validate` |
| core:is_read_only | tool `validate` |
| core:group | tool `apply_edits` |
| core:undo | tool `undo` |
| core:redo | tool `redo` |
| core:can_undo | tool `list_tabs` |
| core:can_redo | tool `list_tabs` |
| core:set_value | `propose_edits` edit `set_cell` |
| core:set_block | `propose_edits` edit `set_block` |
| core:fill | `propose_edits` edit `fill` |
| core:insert_row | `propose_edits` edit `insert_row` |
| core:delete_row | `propose_edits` edit `delete_row` |
| core:duplicate_row | `propose_edits` edit `duplicate_row` |
| core:move_row | `propose_edits` edit `move_row` |
| core:insert_col | `propose_edits` edit `insert_column` |
| core:delete_col | `propose_edits` edit `delete_column` |
| core:duplicate_col | `propose_edits` edit `duplicate_column` |
| core:move_col | `propose_edits` edit `move_column` |
| core:set_header | `propose_edits` edit `set_header` |
| core:set_encoding | `propose_edits` edit `set_encoding` |
| core:set_dialect | `propose_edits` edit `set_dialect` |
| core:set_eol | `propose_edits` edit `set_eol` |
| core:repair | tool `repair` |
| core:sort_by | tool `sort` |
| core:filter_rows | tool `filter` |
| core:resolve_col | not exposed: internal accessor / constructor, not a user feature |
| core:name | not exposed: internal accessor / constructor, not a user feature |
| core:new | not exposed: internal accessor / constructor, not a user feature |
| core:parse | not exposed: internal accessor / constructor, not a user feature |
| core:auto | not exposed: internal accessor / constructor, not a user feature |
| core:pct | not exposed: internal accessor / constructor, not a user feature |
| core:is_done | not exposed: internal accessor / constructor, not a user feature |
| core:col | not exposed: internal accessor / constructor, not a user feature |
| core:snapshot | not exposed: internal accessor / constructor, not a user feature |
| core:stats_state | not exposed: internal accessor / constructor, not a user feature |
| core:stats_state_with | not exposed: internal accessor / constructor, not a user feature |
| core:stats_step | not exposed: internal accessor / constructor, not a user feature |
| core:column_stats_job | tool `column_stats` |
| core:column_stats_job_with | tool `column_stats` |
| core:column_stats_limit | tool `column_stats` |
| core:column_stats | tool `column_stats` |
| core:type_errors | tool `type_errors` |
| core:distinct_values | tool `distinct_values` |
| core:check_unique | tool `check_unique` |
| core:check_unique_with | tool `check_unique` |
| core:replace_preview | `propose_edits` edit `replace` |
| core:replace_all | `propose_edits` edit `replace` |
| core:filter_view | tool `filter` |
| core:from_vec | not exposed: internal accessor / constructor, not a user feature |
| core:len | not exposed: internal accessor / constructor, not a user feature |
| core:is_empty | not exposed: internal accessor / constructor, not a user feature |
| core:is_disk | not exposed: internal accessor / constructor, not a user feature |
| core:get | tool `read_range` |
| core:to_vec | not exposed: internal accessor / constructor, not a user feature |
| core:sort_perm | tool `sort` |
| core:sort_perm_with | tool `sort` |
| core:sort_view | tool `sort` |
| core:sort_view_with | tool `sort` |
| core:nrows | tool `read_range` |
| core:row_len | tool `read_range` |
| core:as_str | not exposed: internal accessor / constructor, not a user feature |
| core:name | not exposed: internal accessor / constructor, not a user feature |
| core:name | not exposed: internal accessor / constructor, not a user feature |
| core:parse | not exposed: internal accessor / constructor, not a user feature |
| core:all | not exposed: internal accessor / constructor, not a user feature |
| core:names | not exposed: internal accessor / constructor, not a user feature |
| core:class | not exposed: internal accessor / constructor, not a user feature |
| core:revalidate | not exposed: internal accessor / constructor, not a user feature |
| query:lit | not exposed: internal to csvedit-query (limits, paging and cancellation are handled by sql_query) |
| query:qi | not exposed: internal to csvedit-query (limits, paging and cancellation are handled by sql_query) |
| query:unique_names | not exposed: internal to csvedit-query (limits, paging and cancellation are handled by sql_query) |
| query:from_env | not exposed: internal to csvedit-query (limits, paging and cancellation are handled by sql_query) |
| query:from_env_with | not exposed: internal to csvedit-query (limits, paging and cancellation are handled by sql_query) |
| query:free_space | not exposed: internal to csvedit-query (limits, paging and cancellation are handled by sql_query) |
| query:new | tool `sql_query` |
| query:with_limits | not exposed: internal to csvedit-query (limits, paging and cancellation are handled by sql_query) |
| query:limits | not exposed: internal to csvedit-query (limits, paging and cancellation are handled by sql_query) |
| query:setting | not exposed: internal to csvedit-query (limits, paging and cancellation are handled by sql_query) |
| query:open | tool `sql_query` |
| query:register | tool `sql_query` |
| query:typed_view | tool `sql_query` |
| query:load_path | not exposed: internal to csvedit-query (limits, paging and cancellation are handled by sql_query) |
| query:columns | not exposed: internal to csvedit-query (limits, paging and cancellation are handled by sql_query) |
| query:query | tool `sql_query` |
| query:query_limit | tool `sql_query` |
| query:copy_select_to | tool `sql_query` |
| query:spawn_query | tool `sql_query` |
| query:columns | not exposed: internal to csvedit-query (limits, paging and cancellation are handled by sql_query) |
| query:total_rows | not exposed: internal to csvedit-query (limits, paging and cancellation are handled by sql_query) |
| query:page | not exposed: internal to csvedit-query (limits, paging and cancellation are handled by sql_query) |
| query:table_name | not exposed: internal to csvedit-query (limits, paging and cancellation are handled by sql_query) |
| query:db | not exposed: internal to csvedit-query (limits, paging and cancellation are handled by sql_query) |
| query:copy_to | not exposed: internal to csvedit-query (limits, paging and cancellation are handled by sql_query) |
| query:copy_to_sized | not exposed: internal to csvedit-query (limits, paging and cancellation are handled by sql_query) |
| query:try_result | not exposed: internal to csvedit-query (limits, paging and cancellation are handled by sql_query) |
| query:wait | not exposed: internal to csvedit-query (limits, paging and cancellation are handled by sql_query) |
| query:cancel | not exposed: internal to csvedit-query (limits, paging and cancellation are handled by sql_query) |
| query:group_by | tool `group_by` |
| query:pivot | tool `pivot` |
| query:stats | tool `table_stats` |
| query:join | tool `join` |
| query:diff | tool `diff_files` |
| export:new | not exposed: internal accessor / constructor, not a user feature |
| export:unique_names | not exposed: internal accessor / constructor, not a user feature |
| export:write_json | tool `export` |
| export:write_jsonl | tool `export` |
| export:md_escape | not exposed: internal accessor / constructor, not a user feature |
| export:write_markdown | tool `export` |
| export:write_csv | tool `export` |
| export:write_sql_insert | tool `export` |
| export:write_xlsx | tool `export` |
| export:write_parquet | tool `export` |
| export:write_result_parquet | tool `export` |
| model:new | tool `open_file` |
| model:new | tool `open_file` |
| model:open | tool `open_file` |
| model:table | tool `file_info` |
| model:column_completion_source | tool `complete_cell` |
| model:table_arc | tool `file_info` |
| model:opts | tool `file_info` |
| model:path | tool `file_info` |
| model:title | tool `file_info` |
| model:status | not exposed: UI state of the window (cursor, selection, open editor, job spinner): the agent addresses cells by row and column |
| model:set_status | not exposed: UI state of the window (cursor, selection, open editor, job spinner): the agent addresses cells by row and column |
| model:mode_label | tool `list_tabs` |
| model:is_dirty | tool `list_tabs` |
| model:is_read_only | tool `validate` |
| model:errors | tool `validate` |
| model:error_count | tool `validate` |
| model:nrows | tool `read_range` |
| model:ncols | tool `read_range` |
| model:trow | tool `read_range` |
| model:tcol | tool `read_range` |
| model:value | tool `read_range` |
| model:header | tool `read_range` |
| model:col_width | not exposed: pixel width of a column in the window: layout, not data |
| model:set_col_width | not exposed: pixel width of a column in the window: layout, not data |
| model:frozen | tool `view_state` |
| model:set_frozen | tool `set_view_state` |
| model:hidden_count | tool `view_state` |
| model:hide_col | tool `set_view_state` |
| model:show_all_cols | tool `set_view_state` |
| model:move_col_view | tool `set_view_state` |
| model:cursor | not exposed: UI state of the window (cursor, selection, open editor, job spinner): the agent addresses cells by row and column |
| model:selection | not exposed: UI state of the window (cursor, selection, open editor, job spinner): the agent addresses cells by row and column |
| model:in_selection | not exposed: UI state of the window (cursor, selection, open editor, job spinner): the agent addresses cells by row and column |
| model:move_cursor | not exposed: UI state of the window (cursor, selection, open editor, job spinner): the agent addresses cells by row and column |
| model:goto | not exposed: UI state of the window (cursor, selection, open editor, job spinner): the agent addresses cells by row and column |
| model:select_col | not exposed: UI state of the window (cursor, selection, open editor, job spinner): the agent addresses cells by row and column |
| model:select_all | not exposed: UI state of the window (cursor, selection, open editor, job spinner): the agent addresses cells by row and column |
| model:is_editing | not exposed: UI state of the window (cursor, selection, open editor, job spinner): the agent addresses cells by row and column |
| model:edit_text | not exposed: UI state of the window (cursor, selection, open editor, job spinner): the agent addresses cells by row and column |
| model:edit_target | not exposed: UI state of the window (cursor, selection, open editor, job spinner): the agent addresses cells by row and column |
| model:set_edit_text | not exposed: UI state of the window (cursor, selection, open editor, job spinner): the agent addresses cells by row and column |
| model:agent_busy | not exposed: UI state of the window (cursor, selection, open editor, job spinner): the agent addresses cells by row and column |
| model:set_agent_busy | not exposed: UI state of the window (cursor, selection, open editor, job spinner): the agent addresses cells by row and column |
| model:begin_edit | not exposed: UI state of the window (cursor, selection, open editor, job spinner): the agent addresses cells by row and column |
| model:begin_edit_header | not exposed: UI state of the window (cursor, selection, open editor, job spinner): the agent addresses cells by row and column |
| model:cancel_edit | not exposed: UI state of the window (cursor, selection, open editor, job spinner): the agent addresses cells by row and column |
| model:commit_edit | `propose_edits` edit `set_cell` |
| model:set_cell | `propose_edits` edit `set_cell` |
| model:external_touch | tool `poll_events` |
| model:clear_selection | `propose_edits` edit `fill` |
| model:fill_selection | `propose_edits` edit `fill` |
| model:copy_selection | tool `read_range` |
| model:paste | `propose_edits` edit `set_block` |
| model:insert_row | `propose_edits` edit `insert_row` |
| model:delete_rows | `propose_edits` edit `delete_row` |
| model:duplicate_row | `propose_edits` edit `duplicate_row` |
| model:move_row | `propose_edits` edit `move_row` |
| model:insert_col | `propose_edits` edit `insert_column` |
| model:delete_col | `propose_edits` edit `delete_column` |
| model:duplicate_col | `propose_edits` edit `duplicate_column` |
| model:sort | tool `sort` |
| model:set_filter | tool `filter` |
| model:clear_filter | not exposed: views are values: omit `view` |
| model:filter_active | tool `filter` |
| model:search | tool `find` |
| model:last_search | not exposed: UI state of the window (cursor, selection, open editor, job spinner): the agent addresses cells by row and column |
| model:search_again | tool `find` |
| model:is_busy | not exposed: UI state of the window (cursor, selection, open editor, job spinner): the agent addresses cells by row and column |
| model:is_sorting | not exposed: UI state of the window (cursor, selection, open editor, job spinner): the agent addresses cells by row and column |
| model:job_kind | not exposed: UI state of the window (cursor, selection, open editor, job spinner): the agent addresses cells by row and column |
| model:job_progress | not exposed: UI state of the window (cursor, selection, open editor, job spinner): the agent addresses cells by row and column |
| model:cancel_job | not exposed: UI state of the window (cursor, selection, open editor, job spinner): the agent addresses cells by row and column |
| model:start_filter | tool `filter` |
| model:start_find | tool `find` |
| model:start_sort | tool `sort` |
| model:poll_jobs | not exposed: UI state of the window (cursor, selection, open editor, job spinner): the agent addresses cells by row and column |
| model:wait_job | not exposed: UI state of the window (cursor, selection, open editor, job spinner): the agent addresses cells by row and column |
| model:open_lazy | tool `open_file` |
| model:is_indexing | not exposed: UI state of the window (cursor, selection, open editor, job spinner): the agent addresses cells by row and column |
| model:index_progress | not exposed: UI state of the window (cursor, selection, open editor, job spinner): the agent addresses cells by row and column |
| model:poll_index | not exposed: UI state of the window (cursor, selection, open editor, job spinner): the agent addresses cells by row and column |
| model:cell_preview | tool `read_range` |
| model:set_delimiter | `propose_edits` edit `set_dialect` |
| model:set_always_quote | `propose_edits` edit `set_dialect` |
| model:set_encoding | `propose_edits` edit `set_encoding` |
| model:set_eol | `propose_edits` edit `set_eol` |
| model:set_header | `propose_edits` edit `set_header` |
| model:undo | tool `undo` |
| model:redo | tool `redo` |
| model:save | tool `save` |
| model:save_as | tool `save_as` |
| model:check_disk | tool `poll_events` |
| model:acknowledge_disk | tool `poll_events` |
| model:reload | tool `open_file` |
| model:badge | tool `validate` |
| model:error_groups | tool `validate` |
| model:repair_preview | tool `repair` |
| model:apply_repair | tool `repair` |
| model:repair | tool `repair` |
| model:jump_to_error | tool `read_range` |
| model:parse_tsv | `propose_edits` edit `set_block` |
| model:add | tool `open_file` |
| model:open_path | tool `open_file` |
| model:request_close | tool `close_tab` |
| model:close_forced | tool `close_tab` |
| model:dirty_titles | tool `list_tabs` |
| model:cur | not exposed: UI state of the window (cursor, selection, open editor, job spinner): the agent addresses cells by row and column |
| model:scan_filter | tool `filter` |
| model:find_lazy | tool `find` |
| model:scan_find | tool `find` |
| model:preview | tool `read_range` |
| sidecar:to_spec | tool `column_settings` |
| sidecar:from_spec | tool `column_settings` |
| sidecar:path_for | tool `column_settings` |
| sidecar:is_empty | not exposed: internal accessor / constructor, not a user feature |
| sidecar:type_of | tool `column_settings` |
| sidecar:set_type | tool `set_column_settings` |
| sidecar:clear_type | tool `set_column_settings` |
| sidecar:load | tool `column_settings` |
| sidecar:save | tool `set_view_state` |

## AI features
The app's optional AI features (natural-language to SQL, explain, fix suggestions, `csvedit-ai`) are not exposed: the MCP client is itself an AI, so it writes SQL (`sql_query`), reads errors (`validate`) and proposes edits (`propose_edits`) directly. This is the lead's default pending the owner's decision.

## Settings and the sidecar
Column type overrides (type, decimal, thousands, date format), the unique key and the grid view state (frozen, hidden, order, column groups) live in `<file>.csvedit.json` next to the CSV, the same file the GUI reads and writes (csvedit-core `Sidecar`). `set_column_settings` and `set_view_state` write it atomically (an empty set removes it) and never touch the CSV. An unreadable or invalid sidecar is reported in `note`; the CSV opens anyway. Headless `get_settings` / `set_settings` (theme, vim, key bindings) answer `unsupported`: they belong to the running GUI.
