# Find, replace, filter, sort

Purpose: search and narrow millions of rows without freezing the UI.
Design: [../../../design/search.md](../../../design/search.md). Technical: [../technical/storage-and-index.md](../technical/storage-and-index.md).

## Behaviour
Find (regex, forward/backward, wrap, per column) runs lazily and cancellably (`find_iter`); a hit near the start costs under 50 ms on 400 k rows. Column filters build a row view in a background job. Replace has a lazy preview, skips unchanged cells, and replace-all is one undo step. Views die on any mutation.

## Limits
Filter on one column of 142 M rows stays a bitmap view; heavy jobs are cancellable and never block the UI thread.

## Acceptance criteria
| # | Criterion | Test | Status |
|---|---|---|---|
| F1 | forward/backward/wrap/col, same order as old `find_next` | core `find::{forward_backward_wrap_and_col,same_order_as_the_old_find}` | done |
| F2 | lazy, cancellable, progress; file-backed and edited tables search current values | core `find::{lazy_and_cancellable_on_a_big_table,step_gives_control_back_and_reports_progress,file_backed_and_edited_tables_search_current_values}` | done |
| F3 | filter and find (core) | core `edit::filter_and_find`, `colstats::filter_view_u32_cancellable` | done |
| F4 | replace preview lazy; replace-all one undo step | core `colstats::replace_preview_is_lazy_skips_unchanged_and_replace_all_is_one_undo_step` | done |
| F5 | GUI jobs: filter, find, sort in background, cancel | gui `jobs::{filter_job_runs_in_background_and_matches_sync,cancelled_scan_returns_none_and_job_cancel_leaves_no_filter,find_job_moves_cursor_and_reports_no_match,sort_job_sorts_and_blocks_until_done,background_find_agrees_with_the_synchronous_search_both_ways_and_wraps}` | done |
| F6 | filter on one column and edit inside the filtered view | gui `model::filter_on_one_column_and_edit_in_filtered_view` | done |
| F7 | find/filter via CLI (`filter -c COL --regex RE [--invert]`, header and raw bytes kept) | cli `core_cmds::filter_by_regex_column_and_invert_keep_header_and_raw_bytes` | done |
| F9 | filter_view on 10 GB: 47.5 M hits | qa/perf-results.md 20:18Z (core, loaded): 32.1 s after 24.7 s index, peak RSS 117 MB; gui job 30.4 s, max RSS 296 MB (20:25Z, loaded, 1 run); an earlier 231 s gui run was withdrawn by gui (overlapped other builds) | done (loaded, not repeated alone) |
| F10 | find_iter runs in parallel waves (ramp 512 to 512K rows, 4096-row chunks), hits joined in file order, still lazy | core `find::parallel_waves_keep_order_and_laziness`; qa/perf-results.md 20:58Z (loaded 30-36): 1gb no-hit 5.7-6.7 s to 3.66-3.73 s, RSS 71 to 108 MB; 10gb no-hit 45.8 s at load 35; clean-machine rerun not done | done (loaded) |
| F11 | replace panel: preview lists the first 5000 changes lazily; Apply is ONE undo step; with no exclusion Apply = `replace_all` over the scope (any size, cancellable); with an exclusion it writes only the listed cells and REFUSES when the list is truncated (never guesses); `$N`/`${name}` naming no group is an inline error; cancel keeps already-written cells as one undo step; stale preview blocks Apply; read-only table refuses with the reason | gui `panels_replace::*` (20, incl. `r1_literal_hits_listed_before_after`, `r3_r4_excluding_entries_applies_only_the_included_in_one_undo_step`, `excluding_in_a_truncated_list_is_refused_not_guessed`, `apply_without_exclusion_uses_replace_all_even_when_the_list_is_truncated`, `r11_a_group_that_does_not_exist_is_an_inline_error`, `r8_stale_preview_blocks_apply_until_recomputed`) | done (panel drawing: see panels_ui / ui_snapshot, not reviewed by docs) |
| F8 | design/search.md section 10 acceptance names | not mapped by docs yet | no test yet (to map) |
