# Tabs, reload, save

Purpose: several files open, safe save, disk-change detection.
Design: [../../../design/files.md](../../../design/files.md) sections 4-6. ADR: 0010, 0012. Technical: [../technical/storage-and-index.md](../technical/storage-and-index.md).

## Behaviour
Tabs keyed by canonical path (the same file opens once). Save is atomic (temp file + rename), refused while strict errors remain, keeps file permissions, can be cancelled (original untouched, no temp left) and reports monotonic progress. Streaming save writes unchanged byte ranges from the mmap plus overlay rows, so memory stays small. Unsaved-changes guard on close. Disk change detection (notify) and reload; control `save` refuses with `conflict` when the file changed on disk.

## Acceptance criteria
| # | Criterion | Test | Status |
|---|---|---|---|
| R1 | atomic save round trip, clean flag | core `edit::atomic_save_roundtrip_and_clean_flag` | done |
| R2 | streaming save exact, cancel leaves original, progress monotonic, permissions kept | core `overlay::{edit_while_indexing_keeps_overlay_and_saves_exactly,save_cancel_leaves_original_and_no_temp,save_progress_is_monotonic_and_reaches_total,save_keeps_file_permissions}` | done |
| R3 | save without edits byte-exact for all ok corpus files | control `save_without_edits_is_byte_exact_for_all_ok_corpus_files` | done |
| R4 | workspace dedupes same path; unsaved guard; disk change and reload | gui `model::{workspace_dedupes_same_path,unsaved_guard_on_close,disk_change_detection_and_reload,save_save_as_and_dirty}` | done |
| R5 | external change reported once and save refuses to overwrite | control `external_change_is_reported_once_and_save_refuses_to_overwrite_it` | done |
| R9 | streaming save as `save_stream` then `save_finish` (cancellable, NoSpace check, keeps file mode) under a shared borrow; GUI runs save as a cancellable job | core `overlay::save_stream_then_finish_runs_under_a_shared_borrow`; gui `jobs.rs` (2 tests, TDD 20:13) | done |
| R10 | truncated file never panics; sticky disk state Ok/Truncated/Grown; edits, save, sort return DiskChanged; control reports external change | core `overlay::truncated_file_never_panics_or_faults`, `unique_key::disk_state_is_sticky_and_edits_saves_report_it`; control (TDD 20:12: no red seen, already satisfied) | done |
| R6 | auto-reload and change journal (design/files.md 6) | no test found | not done |
| R7 | drag and drop, recent files, first-run window | design only | not done (no evidence) |
| R8 | save of a 10 GB file: time and RSS | no measurement found | not done |
