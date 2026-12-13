# csvedit-core API (v0.1, strict by default)

Workspace: `crates/csvedit-core` (lib, no GUI/duckdb deps), `crates/csvedit-cli` (binary `csvedit`, `target/release/csvedit`).
Other crates (query, export, gui) are owned by other agents and join via `crates/*`. Not done: GUI, SQL/DuckDB, Parquet/XLSX export.

## Open
```rust
Table::open(path, &OpenOptions) -> Result<Table, OpenError>       // mmap (UTF-8) ; .csv => ',' ; .tsv/.tab => TAB + no quoting
Table::from_bytes(Vec<u8>, &OpenOptions) -> Result<Table, OpenError>
Table::from_rows(Vec<Vec<String>>, Dialect) -> Table
```
`OpenOptions { delimiter: Option<u8>, sniff, quote: Option<u8> (None = IANA TSV), backslash, tsv_escapes, comment: Option<u8>, header, allow: Allow, encoding: Option<Encoding> }`.
Default = STRICT: `Allow::default()` (all false). `Allow::all()` = lenient. Strict never guesses the delimiter:
no `delimiter` and no `sniff` (and no known extension) gives `OpenError::DelimiterUnconfirmed{proposed}`; `Table::sniff_delimiter()` is a hint only.
UTF-16 (BOM) is an error `Utf16Bom` unless `encoding: Some(Utf16Le|Be)` (or `allow.encoding_mismatch`). UTF-8 BOM is accepted and kept.

## Read (cells are byte ranges into the mmap; no per-cell allocation)
`nrows() ncols() row_len(r) get(r,c)->Cow<str>` (unquoted value) `raw(r,c)->&str` (as in file) `cell_range(r,c)->Option<(start,end)>` (byte range in `text()`, None if edited)
`text()` decoded source, `dialect() encoding() default_eol() header_rows() header_names() eol_counts() has_final_newline() comment_lines() mode_label()` ("STRICT" | "LENIENT(a,b)").

## Errors (strict by default)
`errors() -> &[ParseError]` (first 1000), `error_count()` (total), `is_read_only()` (true while errors remain), `revalidate()`.
`ParseError { kind: ErrorKind, line, col (1-based, chars), offset (0-based byte in file), row, field, message }`; `Display` = `LINE:COL: class: message (byte N)`.
`ErrorKind`: StrayQuote, UnterminatedQuote, TextAfterQuote, MixedEol, InvalidUtf8, EncodingMismatch, Utf16Bom, Ragged{expected,found}, DuplicateHeader, EmptyHeader (`class()` gives the snake_case name).
Offsets of UTF-16 / lossy-decoded files are in decoded text (approximate). Rules: blank line = record with one empty field (error only via the field-count rule); final line break is a terminator, not a blank record; empty file is valid; TSV mode: quote is an ordinary char.
Edits return `Err(EditError::ReadOnly)` and `save` returns `Err(SaveError::Errors)` until errors are gone or an explicit repair is chosen:
`repair(Repair::{PadRagged, NormalizeEol(e), FixQuotes, RenameHeaders, AcceptLossy, AcceptEncoding}) -> fixed count` (undoable except Accept*; Accept* sets the matching `allow` flag, shown in `mode_label`).

## Edit (all undoable, one step each)
`set_value set_block(r0,c0,&[Vec<String>]) fill(r0,r1,c0,c1,v) insert_row delete_row duplicate_row move_row insert_col delete_col duplicate_col move_col set_header set_encoding set_dialect set_eol`
`undo() redo() can_undo() can_redo() is_dirty()`. Unedited cells keep their raw quoting; edited cells are re-serialized minimally (or `Dialect.always_quote`).
Byte-exact: `write_to(&mut W)` (unchecked), `to_bytes()`; `save(path)` atomic (temp + rename), refused with errors. `write_as(w,&Dialect)` converts, `write_subset(w, rows, cols)` keeps raw cells.

## Query (in core; DuckDB lives in csvedit-query)
`sort_by(col, SortKind::{Text,Numeric,Natural}, desc)` (header excluded, stable, one undo step, permutation = row-index vector internally),
`filter_rows(Option<col>, &Regex) -> Vec<usize>`, `find_next(&Regex, (r,c), forward, rows)`, `column_stats() -> Vec<ColumnStats>` (`ColType`: Empty Int Float Bool Date Text; no enum type yet), `resolve_col("name"|"3")`.

## CLI contract
`csvedit {validate|info|convert|sort|select|filter} FILE [flags]`; `-d/--delimiter/--delim`, `--sniff`, `--no-header`, `--comment C`, `--tsv-escapes`, `--tsv`, `--backslash`, `--encoding`, `--lenient`, `--allow-{ragged,stray-quotes,text-after-quote,unterminated,mixed-eol,lossy,encoding,header-names}`.
`validate`: prints `FILE:LINE:COL: class: msg (byte N)` per error, exit 1 on any error, 2 on open failure (e.g. delimiter unconfirmed); on success a non-fatal `hint:` line if another delimiter looks likelier.
`info --json [--stats]` -> {rows (incl. header), fields, encoding, mode, delimiter, eol, errors, columns?}. `convert FILE [--to csv|tsv|json|jsonl|md] [--out-delim X] [-o OUT]` (no --to = byte-identical copy; convert's output delimiter is `--out-delim`, input is `--delimiter`). `select [-c a,b] [--limit N]`, `filter [-c COL] --regex RE [--invert]`, `sort -c COL [--numeric|--natural] [--desc]`. Transforming commands refuse a file with errors.

## Known limits / not done
mmap caveat: a file modified/truncated by another process while mapped is undefined behaviour (no notify-based reload yet). (Superseded: open_lazy returns after the first screen and indexes in the background, see below.)
Edit then save of a value starting with U+FEFF in a no-quote dialect is not protected. Unterminated quote swallows to EOF (value = rest of file).

## Lazy open + background index (core, additive; supersedes "The whole file is parsed on open" above)
```rust
Table::open_lazy(path, &OpenOptions) -> Result<Table, OpenError>  // returns once the first screen (~256 KB / >= 1 row) is parsed
Table::poll(&mut self) -> bool        // merge the chunks the background indexer finished (non-blocking, cheap; call from a UI tick); true = changed
Table::wait_indexed(&mut self)        // block until the index is complete
Table::is_indexing(&self) -> bool
Table::index_progress(&self) -> IndexProgress { bytes_done, bytes_total, rows, errors, done }
```
`Table::open` = `open_lazy` + `wait_indexed` (same result as before, ~7-10x faster on big files). Same row/cell API (`nrows ncols row_len get raw cell_range ...`) on both:
- While `is_indexing()`: `nrows()`, `ncols()`, `errors()`, `error_count()`, `eol_counts()`, `comment_lines()` are the values so far and only grow (errors stream in file order, same text/offsets as the final list; the first 1000 are kept as before). `text()` is the already validated prefix of the decoded text (full text once done). `is_read_only()` is true; edits, `sort_by` return `EditError::ReadOnly(n)` (n may be 0 while indexing). `default_eol()`, `has_final_newline()` are final only once `!is_indexing()`.
- Memory: the index is sparse: one `u64` byte offset per 1024 rows (k=1024, ~8 bytes per 1024 rows, 1.1 MB for 142 M rows; files > 4 GB work), a row is found from its checkpoint by a short quote-aware scan, no per-row or per-cell allocation; cells are scanned from the row's bytes on `get/raw/cell_range` (`get` costs O(c) bytes of the row). Scanned pages are released from the resident set while indexing (RSS stays near the index size, not the file size).
- File not valid UTF-8 (found late by the background pass): the table is rebuilt lossily like before (`poll` returns true, `errors()` lists `invalid_utf8`, rows may change). UTF-16 / lossy / non-mmap inputs are decoded synchronously.
- (Superseded: edits no longer materialize, sort is a permutation layer: see "Huge files" and "Sort as a permutation" below.)
- `filter_rows` is parallel (rayon), result order unchanged. `Table` stays `Send + Sync`.

## Grouped edits (core, additive)
`Table::group<R>(&mut self, f: impl FnOnce(&mut Table) -> R) -> R`: every undo entry pushed during `f` becomes ONE undo step (undo applies them in reverse order, redo restores them; redo is cleared as for any edit; `is_dirty` follows). Nested groups flatten into the outer one. If `f` records nothing (no edits, or only no-op edits) nothing is recorded and the redo stack is kept. Edits that fail inside `f` (`Err`) record nothing, as usual.

## Huge files: sparse index, overlay edits, streaming save (core, additive; supersedes the older u32 notes)
- The row index is sparse: `u64` byte offset of every 1024th row (8 bytes per 1024 rows, 1.1 MB for 142 M rows), so files > 4 GB work; a row is found from its checkpoint with a short quote-aware scan (sequential access costs O(1) through a cursor). Resident mapped pages are dropped every 96 MB read (any access pattern), so RSS stays ~50-110 MB on a 10 GB file.
- Edits never materialize: a copy-on-write overlay (edited rows by file row, a piece list for insert/delete/move, a sorted layer) sits over the mapping. Undo entries hold only the edits. Cell edits (`set_value set_block fill`) are allowed while indexing, on already indexed rows; structural edits wait for the index. Column ops, dialect/EOL change, repairs, and sort/dialect after row insert/delete still materialize and are refused above `MAT_LIMIT_ROWS` (5 M rows) with `EditError::TooLarge`.
- `Table::save_with(path, &mut |done_bytes, total_bytes| -> bool)`: untouched row ranges are copied verbatim from the mapping, edited rows are serialized, into a temp file in the same directory, then atomic rename. Checks free space first (`SaveError::NoSpace{needed,free}`), `false` from the callback cancels (`SaveError::Cancelled`, original untouched, temp removed). Keeps the mode of the file it replaces (new file: normal create mode). After saving a file-backed table >= 256 MB the new file is re-opened lazily and the undo history is dropped (the replaced inode would stay pinned otherwise); smaller tables keep their history. `save(path)` = `save_with` without progress. A sort layer saves row by row (random reads; slow on 10 GB, progress and cancel work).
- `EditError` gained `Cancelled` and `Io(String)`.

## Sort as a permutation
```rust
SortKey { col, kind: SortKind::{Text,Numeric,Natural}, desc }       SortOpts { mem_budget (256 MiB), perm_in_memory_rows (16 M), temp_dir }
Table::sort_perm(&[SortKey], &AtomicBool cancel, &mut |done,total|) -> Result<Perm, SortError>      // stable, multi-key, no mutation
Table::sort_perm_with(.., &SortOpts)
Table::sort_view(&[SortKey], cancel, progress) -> Result<(), SortError>      // sort_perm + apply: ONE undo step
Table::sort_by(col, kind, desc)                                                // = sort_view with one key, no cancel
Perm { len() get(i)->u32 to_vec() is_disk() }      SortError::{ReadOnly(n), OutOfRange, TooLarge, Cancelled, Io}
```
`get(i)` = data-row index (0 = first row after the header) placed at position i. Keys are encoded to memcmp-comparable bytes (descending = inverted; unparsable numerics last in both directions, as before), key extraction is parallel and sequential per range, runs of `mem_budget` bytes are sorted in memory (stable) and merged k-way from temp files; the permutation is a `Vec<u32>` up to 16 M rows, else a temp file read through a 4 KB block cache (142 M rows = 570 MB of disk, ~0 RAM). File-backed tables apply it as a sorted layer over the mapping (edits stay keyed by file row, so they follow their rows through re-sorts, undo/redo); pending row inserts/deletes/moves on a file-backed table make `sort_view` materialize first (refused > 5 M rows: `TooLarge`, save first). `SortKind::Date` not done (ISO dates already sort as text).

## Lazy find
`Table::find_iter(&Regex, FindOpts { col, from, forward, wrap, rows }) -> FindIter` (Iterator over `(row, col)`; strictly after/before `from`, wraps once, `from` last). `.with_cancel(&AtomicBool)`, `.cancelled()`, `.progress() -> (rows_done, rows_total)`, `.step(max_rows) -> FindStep::{Match(r,c), Pending, Done}` for UI ticks. Scans 512-row blocks sequentially, nothing materialized. `find_next` = `find_iter(..).next()`.

## Column types, stats, distinct, unique, replace (design/types-stats.md, search.md)
```rust
ColType { Empty Int Float Bool Date Datetime Enum Text }     // Date = YYYY-MM-DD / NN/NN/YYYY, Datetime has a time part, Enum = text with <= 256 distinct and <= 1 % distinct
NumLocale::{PLAIN, EN, FR, DE}  NumLocale::new(decimal, thousands) (equal separators rejected)  .parse(&str) -> Option<f64>   // strict grouping, never guessed
TypeSpec { ty, locale, date: DateFmt::{Auto,Iso,Dmy,Mdy,Custom("%d.%m.%Y")} }  TypeSpec::auto(ty)
Table::column_stats() -> Vec<ColumnStats>                       // blocking, auto types, columns in parallel
Table::stats_state(col, Option<TypeSpec>) / stats_state_with(.., &StatsOpts{exact_distinct_cap: 5 M, top_k: 10}) -> StatsState
Table::stats_step(&mut StatsState, max_rows) -> bool            // true when done; state.snapshot() -> ColumnStats (approx=true until done), state.pct()
Table::column_stats_job(col, spec, &cancel, &mut |&ColumnStats|) -> (ColumnStats, Option<StatsState>)   // snapshot ~100 ms; cancelled = partial + resumable state (stats_step continues, does not restart)
Table::type_errors(col, &TypeSpec, limit, &cancel, progress) -> Result<TypeErrors{total, first: [{row, value}], expected}, Cancelled>
Table::distinct_values(col, limit, &cancel, progress) -> Result<Distinct{values: [(value, count)], overflow, empty}, Cancelled>   // overflow => no list (checklist hidden)
Table::check_unique(&[cols], limit, &cancel, progress) -> Result<UniqueReport{checked, duplicate_rows, empty_keys, examples: [(first_row, repeated_row)]}, Cancelled>
Table::replace_preview(&Regex, "$1", ReplaceScope{col, rows, from_row}) -> impl Iterator<Item = Replacement{row,col,before,after}>   // lazy, skips unchanged cells
Table::replace_all(&Regex, repl, scope, &cancel) -> Result<usize, EditError>      // ONE undo step
Table::filter_view(Option<col>, &Regex, &cancel, progress) -> Result<Vec<u32>, Cancelled>   // parallel, cancellable, u32 VIEW row indices as get() takes them (first data row = 1 with a header; header never tested) (filter_rows kept)
```
ColumnStats adds: `confidence type_errors confident date_unresolved ambiguous_numbers median stddev min_len max_len span_days top approx pct distinct_exact` (old fields kept). Type rule: first of Bool/Int/Float/Date/Datetime parsing 100 % of the non-empty cells, else the best one >= 90 % (`confident` = >= 99 %, the others are `type_errors`, excluded from numeric stats, never converted), else Text/Enum. Bool vocabularies (one per column): true/false, yes/no, oui/non, t/f (0/1 stay Int). `01/02/2026` = Date with `date_unresolved` until a cell proves the order; `1,234` stays Text (`ambiguous_numbers`) until the owner picks a locale. Distinct is exact (64-bit hashes) up to 5 M values, then HyperLogLog (~0.8 %, `distinct_exact=false`). Median/stddev from a 65 536-value reservoir (approximate above that). Not done: unique-key enforcement on edit (only the on-demand check), sidecar JSON, exact histogram pass, `SortKind::Date`.

## Sidecar, save split, disk changes (core, additive)
- `Sidecar` (`<file>.csvedit.json`, version 1, columns matched by header name): `Sidecar::load(csv) -> Result<Option<Sidecar>, SidecarError>` (strict: unknown fields/version/type, equal decimal+thousands = error; the CSV opens regardless), `save(csv)` (atomic; empty set removes the file; CSV never touched), `path_for`, `type_of(name) -> Option<Result<TypeSpec,_>>`, `set_type(name,&TypeSpec)`, `clear_type`. Fields: `columns: Vec<ColSetting{name,type,decimal,thousands,date}>`, `unique_key: Vec<String>`, `frozen_cols`, `hidden`, `order`, `groups: Vec<ColGroup{name,columns}>`.
- `save_stream(&self, path, progress) -> SaveTicket` (read lock, cancellable) + `save_finish(&mut self, ticket)`; `save`/`save_with` are the composition. `release_rows(&self, r0, r1)`. `column_stats_limit(max_rows) -> (Vec<ColumnStats>, sampled)`.
- `check_disk()` / `changed_on_disk()`: a mapped file truncated/grown by another process is detected (fstat every 64 row lookups and on demand); afterwards reads return empty cells, saves fail with an error, nothing panics. Best effort: a read in the instant between the truncation and the next check can still fault.

## Unique key on edit, sticky disk state (core)
- `Table::set_unique_key(&[col])` (composite ok; empty key cells are not keys; refused with `EditError::KeyConflict{row,other}` if the data already duplicates, `TooLarge` above `UNIQUE_KEY_MAX_ROWS` = 16 M). `unique_key()`, `clear_unique_key()`. Not undoable, does not dirty.
- Once declared, `set_value`/`set_block`/`fill`/`duplicate_row` that would duplicate the key return `KeyConflict{row,other}` (strict) and change nothing; multi-cell edits are all-or-nothing. Memory 8-12 B/row (hashes, collisions confirmed by cell compare).
- `Table::disk_state() -> DiskState{Ok, Truncated{was,now}, Grown{was,now}}`: sticky (stays set even if the bytes are restored). GUI: show a banner and offer re-open. While set: edits return `EditError::DiskChanged`, `save_stream`/`save` return `SaveError::DiskChanged`, `sort_perm` returns `SortError::DiskChanged`; plain `get` still returns empty cells (no Result there), so check `disk_state()` after reads or on a tick.

### Unique key, disk-backed, sidecar names, DiskChanged stops (core)
- `set_unique_key(&[col])` = `set_unique_key_with(&[col], UNIQUE_KEY_MEM_ROWS = 4 M)`. File-backed tables above that many rows use a disk-backed index: sorted anonymous temp file of 12-byte (hash, file row) records + in-memory fence array (8 B per 512 rows); one lookup = one 12 KB pread; overlay edits/inserts/deletes/sorts/undo are tracked in a small overlay state (no rebuild of the file). No row limit any more (the 16 M refusal is gone). Declare is a parallel scan (hash-partitioned, temp disk about 2x12 B per row).
- 10 GB `id` (142 M rows, loaded machine): declare 26.7 s, peak RSS 288 MB, edit check median 0.14 ms, p99 2.3 ms.
- Sidecar: `Table::unique_key_names()` and `set_unique_key_names(&[String])` (unknown name = `OutOfRange`, old key kept; empty list clears). The caller (control/GUI) calls `set_unique_key_names(&sidecar.unique_key)` after open once indexing is done, and writes `sidecar.unique_key = table.unique_key_names()` when it saves the sidecar. A declare that finds existing duplicates returns `KeyConflict{row,other}` (show it, keep the sidecar entry).
- `Stop {Cancelled, DiskChanged}` replaces `Cancelled` as the error of `filter_view`, `type_errors`, `distinct_values`, `check_unique(_with)` (`Cancelled` stays, `From<Cancelled> for Stop`). `FindStep::DiskChanged` (iterator ends). `stats_step` returns true and `StatsState::disk_changed()` is set; `column_stats_job` returns the partial snapshot with `Some(state)` whose `disk_changed()` is true.
- `filter_view` returns VIEW row indices as `get()` takes them (first data row = 1 with a header).

### Column edits and the key; parallel find (core)
- `insert_col`/`delete_col`/`move_col`/`duplicate_col` (and their undo) move the declared unique key's columns with their data. `delete_col` on a key column returns `EditError::KeyColumn(col)`: call `clear_unique_key()` first.
- `find_iter` scans in parallel waves when nothing is found (512 rows, then doubling up to 512 K rows per wave; hits still come in order, a near hit still costs one 512-row block). `step(max_rows)` caps rows per call; `next()` lets waves grow.

### Unique key under a read lock (core)
`Table::build_unique_key(&self, &[col], mem_rows, &cancel, progress(done,total)) -> Result<UKeyTicket, EditError>` (also `build_unique_key_names(&[String], ...)`; pass `UNIQUE_KEY_MEM_ROWS` for the default) does the long scan under a shared borrow (the grid keeps reading). Errors: `KeyConflict{row,other}`, `DiskChanged`, `Cancelled`, `ReadOnly` (still indexing), `OutOfRange`, `Io`. Progress is called from the calling thread, ends with `done == total`. `install_unique_key(&mut self, ticket)` is instant; `EditError::Stale` if any edit/undo/redo happened since the build. `set_unique_key*` = build + install.

### Overlay API for tools that scan the source themselves (core, for query/SQL)
File row = row of the source file, header INCLUDED (file row 0 is the header when the dialect has one). All O(pieces + edits), never O(file); None for a table fully in memory.
- `overlay_layout() -> Option<OverlayLayout{header_rows, pieces: Vec<LayoutPiece>, sorted: Option<Arc<Perm>>}>`; `LayoutPiece::File{file_start,len}` (rows in view order; with `sorted` they are positions, file row = header_rows + perm.get(pos - header_rows)) | `LayoutPiece::New(Vec<String>)` (inserted row, owned values).
- `overlay_edits() -> Option<Vec<(file_row, Vec<String>)>>` ascending, edited rows still shown, full unquoted values.
- `overlay_deleted() -> Result<Vec<Range<usize>>, EditError>` file rows no longer shown (unsorted file-row numbering even when a sort is active; `TooLarge` if sorted and over 4 M deleted).
- `view_to_file_row(v) -> Option<FileRow::{File(n), New(piece_index)}>`, `file_row_offset(file_row) -> Option<u64>` byte offset in the mapped file.
- 10gb.csv with 50 edits, 5 deletes, 1 insert: all calls together 0.49 ms, RSS 30 MB (loaded machine).
