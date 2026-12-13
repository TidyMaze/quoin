# MCP and agent control

Purpose: let an agent read, query and (when allowed) edit files, through MCP (rmcp, stdio) or the attached GUI.
Docs: [../../../README-mcp.md](../../../README-mcp.md), [../../../design/control.md](../../../design/control.md). ADRs: 0015, 0017. Technical: [../technical/control-and-mcp.md](../technical/control-and-mcp.md).

## Behaviour
Read tools always on; write tools (`propose_edits`, `apply_edits`, `undo`, `redo`, `repair`, `save`, `save_as`, `export`) off unless `--allow-write` (headless) or the per-tab GUI switch (attached). Path sandbox: only command-line files or `--allow-path DIR`. Attached mode: Unix socket 0600, token per launch, off by default (config `control = true`), refuses `--allow-write`/`--allow-path`/FILEs. Agent edits are one undo step (`Table::group`). Proposals preview first and go stale if the table changes. No automatic Accept* repairs.

## Limits
Previews copy the table (fine to about 100 MB; larger tables propose `set_cell` only and refuse structural previews). column_stats above 2 M rows, sort above 4 M rows, diff above 2 M rows per side refuse with advice; views capped. Peak RSS 33-50 MB on the 10 GB file (loaded). stdio only (no HTTP).

## Acceptance criteria
| # | Criterion | Test | Status |
|---|---|---|---|
| M1 | protocol round trips; unknown command is an error | control `protocol_round_trips_*`, `unknown_command_is_a_protocol_error_not_a_panic` | done |
| M2 | validate line/col/byte for every bad corpus file, paged and capped | control `validate_reports_line_col_byte_for_every_bad_corpus_file`, `validate_is_paged_and_capped` | done |
| M3 | write tools refused by default; reads still work | control `every_write_command_is_refused_by_default_and_reads_still_work`; mcp `e2e::headless_read_tools_on_corpus_files_and_writes_refused_by_default` | done |
| M4 | path sandbox | control `paths_outside_the_allowed_set_are_refused`, `only_command_line_files_when_no_dir_is_allowed`; mcp `e2e::path_sandbox_over_mcp` | done |
| M5 | propose changes nothing; apply is one undo step; preview matches apply | control `propose_changes_nothing_apply_changes_and_undo_restores_bytes`, `apply_edits_is_exactly_one_undo_step`, `structural_edits_preview_matches_apply`, `proposals_go_stale_when_the_table_changes` | done |
| M6 | repair previews first; mixed EOL needs explicit choice; unrepairable classes | control `repair_*`, `unrepairable_classes_have_no_agent_repair` | done |
| M7 | socket 0600, token per launch, directory ownership, garbage tolerated | control transport `socket_round_trip_permissions_and_agent_badge_hooks`, `wrong_token_is_refused_and_tokens_are_per_launch`, `a_directory_open_to_others_is_refused`, `garbage_does_not_kill_the_server` | done |
| M8 | attached mode over MCP; headless flags refused when attached | mcp `e2e::{attached_mode_drives_a_running_gui_over_the_socket,attached_mode_refuses_headless_permission_flags_and_missing_gui}` | done |
| M9 | GUI ControlHost: write switch, one undo step for 2 agent edits, stale after user edit, open waits for user, heavy commands off UI thread, cancel | gui `control_host::*` (8) | done |
| M10 | 100 % feature coverage: every GUI action and public core/query/export fn has a tool, an edit variant or a reason | mcp `coverage::every_feature_has_a_tool_or_a_reason` | done |
| M11 | stdout carries only protocol; bad args are errors | mcp `e2e::{stdout_carries_only_protocol,bad_arguments_are_errors_not_crashes,lists_every_tool_with_schema_and_description}` | done |
| M12 | large-table guards | control `large_table_proposes_set_cell_without_a_copy_and_refuses_structural_previews`, `caps_refuse_huge_views_sorts_and_diffs_with_advice`, `column_stats_streams_with_a_budget_and_says_when_partial` | done |
| M14 | ViewState/SetViewState answered from the grid (set needs the write switch, bad args refused); GetSettings/SetSettings handed to the app, SetSettings asks the user first and the config is written atomically; headless says settings belong to the GUI; invalid sidecar reported, CSV still opens | gui `control_host::{view_state_is_answered_from_the_grid_and_set_needs_the_write_switch,settings_commands_are_handed_to_the_app_which_answers}`; control `app_settings_belong_to_the_gui_and_headless_says_so`, `an_invalid_sidecar_is_reported_and_the_csv_still_opens`, `column_settings_override_types_and_unique_key_and_feed_the_checks` | done |
| M13 | SO_PEERCRED check, token rotation, Windows, HTTP transport, MCP evaluation set | README-mcp "Not done" | not done |
