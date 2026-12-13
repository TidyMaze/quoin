# Storage and index

ADRs: 0010, 0011, 0012. Code: `crates/csvedit-core/src/{index,store,parse,table,ops,sort,find}.rs`.

## Mmap and decoded text
UTF-8 files are memory-mapped and never modified. UTF-16, lossy or non-mmap inputs are decoded synchronously into memory (no lazy path). A UTF-8 BOM is kept.

## Lazy parallel index
`open_lazy` parses the first screen (about 256 KB, `HEAD`), then a background thread indexes in 1 MB chunks (`CHUNK`): chunk k starts at a speculated row boundary (hypothesis A: first line break after the nominal offset; B: nominal offset is inside a quoted field), and a sequential walk accepts a chunk only if its start equals the true end of the previous one, else re-parses. The result equals a sequential parse for stray quotes, unterminated quotes, CRLF in quotes, backslash escapes, comments (proptest: lazy == eager at chunk sizes 1..40). `Agg` merge accumulates counts, EOLs, errors (first 1000 kept, total counted). `poll()` merges finished chunks; `index_progress()` reports bytes, rows, errors.

## Sparse checkpoints
`cps[i]` = u64 byte offset of row `i * k` (k = 1024). Row r = checkpoint r/k + a quote-aware scan of at most k-1 rows; a cursor makes sequential access O(1); parallel sort/stat readers use their own cursors. Cells are scanned from the row's bytes on `get/raw/cell_range` (O(c) bytes for column c). API.md now states u64 checkpoints (files over 4 GB work); the older u32 note is superseded there.

## Overlay
File-backed tables keep edits in a copy-on-write overlay: `edits` (edited rows by file row) and `order` (view order as pieces `File{start,len}` / `New(Row)` with cumulative counts, coalesced after undo). Undo entries store edits only. Ops touching every row refuse above `MAT_LIMIT_ROWS` = 5 000 000 (`TooLarge`). Edits are refused while indexing in the GUI (reason shown); core `overlay::edit_while_indexing_keeps_overlay_and_saves_exactly` covers the library path.

## Streaming save
Atomic: write temp file next to the target, stream unchanged byte ranges from the mapping plus overlay rows, rename; keep permissions; progress monotonic; cancel leaves the original and no temp. Save is refused while strict errors remain. Control `save` refuses with `conflict` if the file changed on disk.

## Sort and find
`sort_perm` / `sort_view`: key extraction in parallel, external merge sort when over a byte budget, permutation on disk, cancellable with progress. `find_iter`: lazy, cancellable, a hit near the start costs under 50 ms on 400 k rows.

## Added by core (2026-12-13, API.md)
`save_stream`/`save_finish` (SaveTicket, NoSpace check); `release_rows`; resident pages dropped every 96 MB read; sticky `disk_state()` and `check_disk()`; `set_unique_key` (ukey.rs); `Sidecar` (sidecar.rs); sort permutation is `Vec<u32>` up to 16 M rows else a temp file with a 4 KB block cache (142 M rows = 570 MB disk, about 0 RAM).

Later (core, 21:01-21:04Z): `build_unique_key` + `install_unique_key` (shared-borrow build, Stale check); overlay API `overlay_layout`/`overlay_edits`/`overlay_deleted`/`view_to_file_row`/`file_row_offset` (file row numbering includes the header; under a sort the File pieces are positions, `overlay_deleted` is in file rows); `find_iter` parallel.

## Known gaps
external truncation no longer panics (sticky DiskChanged state, core `overlay::truncated_file_never_panics_or_faults`); U+FEFF edge in no-quote dialects; unterminated quote swallows to EOF.
