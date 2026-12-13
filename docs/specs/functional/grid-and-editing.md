# Grid and editing

Purpose: edit cells, rows, columns at any file size, every edit undoable, unchanged bytes preserved.
Design: [../../../design/grid.md](../../../design/grid.md). ADRs: 0007, 0012, 0014. Technical: [../technical/ui.md](../technical/ui.md), [../technical/storage-and-index.md](../technical/storage-and-index.md).

## Behaviour
Custom virtualized grid (egui), cursor, rectangular selection, type-to-replace, commit/cancel, copy/cut/paste as TSV with quoting, fill, row/column insert/delete/duplicate/move, hide/reorder/freeze/resize columns, sort (text, numeric, natural; header excluded, stable). Every edit is one undo step; `Table::group` makes agent or paste batches one step. Edited cells are re-serialized minimally (or `always_quote`).

## Limits
Edits on a file-backed table live in a copy-on-write overlay (no copy of the file); undo memory is edits only. Sort of whole table uses an external merge sort with a disk permutation above a memory budget. Filter/find views use a bitmap RowSet (142 M rows about 18 MB vs 1.1 GB as `Vec<usize>`).

## Acceptance criteria
| # | Criterion | Test | Status |
|---|---|---|---|
| G1 | cell edit minimal quoting, undo/redo | core `edit::edit_cell_minimal_quoting_and_undo_redo` | done |
| G2 | unmodified cells keep raw quoting; multiline cell and final newline preserved | core `edit::{unmodified_cells_keep_raw_quoting,multiline_cell_and_trailing_newline_preserved,append_row_without_trailing_newline_keeps_style}` | done |
| G3 | row/col ops undo; cannot delete last column | core `edit::{row_and_col_ops_undo,cannot_delete_last_column}` | done |
| G4 | block paste and fill are one undo step | core `edit::block_paste_and_fill_are_one_undo_step` | done |
| G5 | dialect, encoding, EOL change | core `edit::{dialect_change_rewrites_everything,encoding_and_eol_change}` | done |
| G6 | edit then save then parse equals edited table; undo all restores bytes | core `edit_prop::*` (proptest) | done |
| G7 | overlay equals eager over set/ins/del/dup/mov/group/sort/undo/redo | core `overlay::overlay_equals_eager` | done |
| G8 | one undo step for grouped edits (exact bytes, nested, empty) | core `group::*` | done |
| G9 | sort kinds, multi-key stable, one undo step, external merge, cancel | core `sort::*` (7), `edit::sort_kinds_and_undo` | done |
| G10 | cursor, selection, type-to-replace, delete selection | gui `model::{cursor_moves_and_clamps,rectangular_selection,type_to_replace_starts_edit_with_char,delete_selection_clears_one_undo_step}` | done |
| G11 | copy/paste TSV round trip, single-value fill | gui `model::{copy_paste_roundtrip_with_quoting,paste_single_value_fills_selection_and_truncates_overflow}` | done |
| G12 | view columns hide/reorder/freeze/resize | gui `model::view_columns_hide_reorder_freeze_resize` | done |
| G13 | RowSet compact bitmap | gui `rowset::*` | done |
| G16 | column groups: band over headers spanning contiguous columns, click collapses to a narrow stub, group splits when columns move, group/ungroup selected columns | gui `view::{groups_span_contiguous_columns_collapse_to_a_narrow_stub_and_split_when_columns_move,grouping_the_selected_columns_and_ungrouping}` | done (header menu and band context menu drawing: screenshot only) |
| G17 | view (frozen, hidden, order, groups) saved in the sidecar and restored on reopen | gui `view::the_view_is_saved_in_the_sidecar_and_restored_on_reopen`; control `settings_persist_in_the_sidecar_and_a_new_session_reads_them_without_touching_the_csv`, `view_state_frozen_hidden_order_round_trip_and_validation` | done |
| G14 | Shift+Enter does not commit the edit | found red by screenshot script (TDD 18:16); no unit test | partial: no test |
| G15 | fill series (design/grid.md 5), multi-cursor (9), minimap (8) | none found | not done / unknown |
