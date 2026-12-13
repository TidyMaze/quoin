# Grid and editing UX (v0.1)

Owner: ux-grid. Tokens: until `tokens.toml` exists, values come from `Main.dc.html`
(row 28 px, header 32 px, accent `#6c8cff`, sel `#243049`, active bg `#1b2338`, grid `#232730`, ok `#5fd4a0`).
Names below are placeholders `--accent --sel --grid --err --warn`; ux-global maps them. Keys are provisional, to reconcile with `global.md`.
Pareto order: 1 cursor/selection, 2 edit + validation, 3 copy/paste, 4 completion, 5 fill, 6 undo feedback, 7 columns/rows ops, 8 scroll/minimap, 9 multi-cursor, 10 read-only.

Model: `Cell(r,c)` cursor (always exactly one) + `Sel` = list of rects (anchor, focus). Row index shown is the file row, stable under sort. Header row is row 0 of the grid only when `header=false`.

## 1. Cursor and selection
- Trigger: click, arrows, Tab/Shift+Tab (wraps to next/prev row), Enter/Shift+Enter (down/up, after commit), Home/End (row start/end), Ctrl+Home/End (grid corners), PgUp/PgDn (one viewport minus 1 row), Ctrl+Arrow (jump to edge of data run, skips to next non-empty boundary).
- Selection: Shift+click / Shift+Arrow extends rect; Shift+Ctrl+Arrow extends to edge; click row number = row, click column header = column; Ctrl+A = all (second press = all incl. header); drag = rect, autoscroll at edge (speed proportional to distance, 60 px/frame max); Ctrl+click adds a rect (see 9).
- Visual: active cell 2 px accent outline, bg `active`; selected cells `sel` bg, rect has 1 px accent outer border; row/col header of selection tinted; selection fill handle (6 px square) at bottom-right of the rect.
- States: idle; hover (bg +4 % lightness, cursor `cell`, tooltip on truncated text after 600 ms showing full value, ⏎ shown for newlines); focus (grid has keyboard focus, outline accent; unfocused grid outline 1 px grey, selection dimmed 50 %); active = editing (section 2); disabled = read-only (section 10); error = cell with type error (red 2 px bottom border + red dot top-right).
- Status bar (shared): `E5 · amount`, selection `3 × 2 · somme 392.50` (sum/avg/count for numeric cols, count for text), computed async on selection > 100k cells, shows `…` meanwhile.
- A11y: grid role `grid`, cells `gridcell` with `aria-rowindex/colindex`; screen reader announces `E5 amount 128.40, row 5 of 2 917 346`; selection announced `3 by 2 selected`.
- Edge cases: cursor on a hidden column impossible (skipped); selection of 10M rows is a descriptor, never materialized; Ctrl+A on 10M rows stays instant; ragged rows (read-only state only) show missing cells as hatched, not editable.
- Acceptance: A1 arrows move one cell and clamp at edges; A2 Tab at last col goes to next row col 0; A3 Shift+Arrow grows rect, anchor fixed; A4 Ctrl+A selects (0..n,0..m) in O(1); A5 click on column header selects whole column; A6 hidden column skipped by Tab; A7 Ctrl+Down on empty cell jumps to next non-empty or last row; A8 status bar sum equals sum of selected numeric cells.

## 2. Cell edit flow
- Trigger: typing a printable key (replaces content, caret at end), F2 or double-click (keeps content, caret at end), Enter on a cell (same as F2), Backspace/Delete on selection clears without opening (Delete clears; Backspace clears and opens empty editor).
- Editor: in-place overlay exactly over the cell, same font, grows right up to viewport edge then wraps; multi-line (value contains newline or Shift+Enter typed) grows down to max 8 lines (then scrolls inside), min width = column width. Embedded newline shown as `⏎` glyph (dim) in the non-edit cell, real line break in the editor. Formula bar above grid (Main mockup: `E5 · amount`, value, hint line) mirrors the editor; editing in either is the same buffer.
- Keys: Enter commit + down; Shift+Enter newline (mockup hint: `Entrée = valider · Maj+Entrée = saut de ligne · Échap = annuler`); Tab commit + right; Shift+Tab commit + left; Esc cancel (restores value, no undo step); Ctrl+Z inside editor undoes typing only; arrows move caret (Up/Down at first/last line commit nothing, they move caret; to leave use Enter/Tab). Alt+Enter = alias of Shift+Enter for mac IME.
- Commit = one `set_value` = one undo step. Empty edit that changes nothing = no step.
- Typed columns (from `column_stats`, `ColType`): validation runs on every keystroke, debounced 150 ms, never blocks typing. Invalid draft: editor border `--err`, inline message under editor (`Entier attendu : "12a"`, `Date attendue : AAAA-MM-JJ`, `Booléen : true/false`), gutter icon. Enter on an invalid draft is NOT silently refused: first Enter shows the message and keeps the editor open; second Enter within 3 s commits as-is with a warning toast `Valeur hors type enregistrée` and the cell gets the error mark. Esc always escapes. Rationale: strict, but the file is the owner's data; text columns accept anything.
- Type hints in editor: numbers right-aligned mono; enum shows chevron + dropdown of distinct values (section 4); date column offers format hint chip (`AAAA-MM-JJ`) and Ctrl+; inserts today (ISO).
- A11y: editor `role=textbox aria-multiline`, error message `aria-live=polite`, `aria-invalid`.
- Acceptance: E1 typing `x` on a cell opens editor with `x`; E2 F2 keeps content; E3 Esc restores and leaves undo stack unchanged; E4 Enter commits one undo step and moves down; E5 Shift+Enter inserts `\n` and cell shows `⏎`; E6 int column draft `12a` shows error within 200 ms and first Enter keeps editor open; E7 second Enter commits and sets error mark; E8 Tab commits and moves right, at last col wraps; E9 editor in a read-only table never opens (section 10); E10 editing value with `"` or delimiter saves quoted (core), shown raw in tooltip on request.

## 3. Copy / cut / paste (TSV clipboard)
- Copy Ctrl+C: selection to clipboard as TSV (tab-separated, `\n` rows; cells with tab/newline/quote are quoted RFC-4180 style, same as Excel/Sheets) plus `text/plain` identical; also `text/html` table. Multi-rect: refused with toast `Copie impossible : plusieurs zones` unless rects share the same rows or columns (then concatenated). Whole-column copy of 10M rows streams async with progress toast and cancel; above 1 M cells a confirm line `Copier 2 917 346 lignes ?`.
- Ctrl+Shift+C copies with headers. Ctrl+X = copy + clear (marching-ants border until next action, Esc clears marker).
- Paste Ctrl+V: parses clipboard as TSV (if single column of delimiter-separated text with no tab and commas, offers `Coller en colonnes ?` chip). Anchor = top-left of selection.
  - Same size as selection, or selection is one cell: paste directly, one `set_block` = one undo step, toast `Collé 3 × 2` with Undo.
  - Selection is one cell and clipboard larger: paste extends from cursor; if it overflows the grid right: dimension-mismatch dialog (below); overflowing bottom: offers append rows.
  - Selection larger than clipboard: if selection is an exact multiple, tile; else mismatch dialog.
  - Clipboard is a single value and selection larger: fill all (like fill, one step).
- Mismatch / preview dialog (small modal anchored under the selection, not covering it; Esc cancels):
```
 +-- Coller 5 x 4 dans 3 x 2 ----------------------+
 |  ! Le presse-papiers (5x4) dépasse la sélection  |
 |  ( ) Coller 5x4 depuis E5 (étend la zone)        |
 |  ( ) Tronquer à 3x2                              |
 |  ( ) Ajouter 2 colonnes manquantes (+C,+D)       |
 |  Aperçu : 3 premières lignes, cellules écrasées   |
 |  en bleu, hors type en rouge (2)                 |
 |             [Annuler]  [Coller  Entrée]          |
 +--------------------------------------------------+
```
  Preview also lists type errors the paste would create (`2 cellules hors type`) with Go-to; pasting them is allowed (marked errors). Paste over > 10 000 cells shows the preview always, below that only on mismatch. Default choice = first (extend), Enter confirms.
- Edge cases: clipboard with trailing newline ignored; CRLF normalized; paste into frozen/hidden columns skips hidden columns (warn count); paste while read-only is disabled with message (section 10); paste of 10M rows async with progress.
- A11y: dialog `role=dialog`, focus trapped, radio group arrows; announce `Collé 3 par 2`.
- Acceptance: C1 copy 2x2 gives `a\tb\nc\td`; C2 cell with newline round-trips quoted; C3 paste same size = 1 undo step; C4 paste 5x4 into 3x2 opens dialog, Esc leaves table unchanged; C5 option Tronquer writes 3x2 only; C6 single value over selection fills; C7 paste creating type errors lists count; C8 multi-rect copy with different rows refused; C9 Ctrl+X then Esc keeps data and clears marker.

## 4. Smart completion in the cell editor
- Principle: suggestions are proposals, never applied without an explicit Tab/Enter-on-highlighted-item/click. No auto-commit, no autocorrect. Typing never waits on completion.
- Trigger: while editing, after 1 char typed (0 chars on Ctrl+Space or ArrowDown on empty editor; enum columns open on F2/double-click). Suppressed for columns of ColType Int/Float after the first non-prefix char, for multi-line cells, and for columns with > 50 % distinct values (ids) unless Ctrl+Space.
- Sources, in rank order, merged and de-duplicated, max 8 shown:
  1. Enum/closed-set values (column declared or inferred enum: distinct count <= 64 and <= 5 % of rows) listed first, all values when editor empty, with count.
  2. Column distinct values matching prefix (then substring, case-insensitive, accent-insensitive), score = log(freq) + 2 * recency (last edited in this session / last 200 values entered) + prefix bonus.
  3. Format completions by type: date column proposes the column's dominant format filled from the typed digits (`2026-11-0` -> `2026-11-02`), today (`Aujourd'hui 2026-12-13`), number column proposes dominant decimal precision (`12.4` -> `12.40` if column mostly 2 decimals), bool `true/false` as column uses.
  4. Typed completions: country/ISO codes only if the column is enum; no external dictionary (offline, deterministic).
- Data source: per column lazy `DistinctIndex { value -> (count, last_row) }` built by a background worker from `column_stats`/a scan, top 5 000 values by frequency kept (rest: count approximate, prefix search via sorted array over the full distinct set if <= 1 M). First use before ready: popup shows `Indexation… 42 %` row, typing unaffected. Index updated incrementally on commit and invalidated on edit of the column by paste (rebuilt async). Query runs on the worker with a 16 ms UI budget: results arrive as a message; stale results (older keystroke id) are dropped; popup keeps last results dimmed meanwhile. On 10M rows: index build is cancellable, off the UI thread, progress in status bar; never blocks scrolling.
- UI: ghost text = top suggestion's remainder in dim colour after the caret (only when prefix match). Tab accepts ghost (or highlighted item), Right-arrow at end of text accepts ghost, Esc closes popup first (second Esc cancels edit), Up/Down move highlight (popup only; when closed, Enter commits as usual). Enter with a highlighted item (highlight set by arrows) accepts it and commits; Enter with only ghost text commits the typed text, not the ghost. Popup below the editor, flips above near the viewport bottom, never covers the cell being edited nor the formula bar.
```
  +----------+
  | pa|id      <- ghost "id" dim after caret
  +----------+
  | paid    2 104 881  <- value, count (right, mono, dim)
  | pending     73 412
  | partial        218
  +----------+
  Tab = accepter · Échap = fermer
```
- Item row: value (matched chars bold), right: count; icon prefix for source (clock = recent, enum badge, calendar). Max popup width 320 px, items 28 px, min touch target 44 px on touch layout.
- Shared with ux-sql: same popup component (item row, max 8, bold match, right-aligned meta, Tab accept, Esc close, 16 ms budget, aria-activedescendant listbox). Cell popup adds ghost text + counts; SQL adds kind icon (column/function/keyword). To confirm with ux-sql.
- Settings: `Completion` on/off per file and global (status bar toggle), off for columns marked sensitive.
- A11y: popup `role=listbox`, input `aria-autocomplete=both aria-controls aria-activedescendant`; announce `3 suggestions`; ghost text not read, only on highlight.
- Acceptance: S1 typing `pa` shows ghost `id` from the most frequent value within 1 frame (no wait for index: uses last results or none); S2 Tab accepts ghost, buffer = `paid`, no commit; S3 Enter without highlight commits `pa` exactly; S4 Esc closes popup, cell still editing; S5 results for keystroke n are dropped if n+1 sent; S6 10M row column: key-to-paint latency of the editor unaffected (p99 < 16 ms) while index builds; S7 enum column lists all values on empty editor; S8 ranking: freq 100 beats freq 10 at equal prefix; a value entered 1 min ago beats it only if freq within 3x; S9 completion off = no popup, no ghost; S10 never modifies cell without user key (state machine has no transition popup->commit without Tab/click/Enter-on-highlight).

## 5. Fill (down/right/series)
- Ctrl+D fill down, Ctrl+R fill right (first row/col of the selection copied; one `fill`/`set_block` step). Drag the fill handle: copy by default; series if the seed is 2+ cells forming a pattern (numbers, dates step, `item1,item2`), Ctrl-drag toggles. Double-click handle fills down to the last contiguous non-empty row of the left column.
- Dragging shows dashed preview rect and a floating tip `12 lignes`; Esc cancels. Fill over > 10 000 cells shows toast with Undo, no dialog. After fill, an options chip near the corner: `Copier | Série | Formats seulement`.
- Edge: series on typed column validated, out-of-type cells marked; read-only disabled.
- Acceptance: F1 Ctrl+D copies top row down in one undo step; F2 drag with seeds 1,2 gives 3,4,..; F3 double-click handle stops at last non-empty neighbour; F4 Esc mid-drag changes nothing.

## 6. Undo / redo feedback
- Ctrl+Z / Ctrl+Shift+Z (and Ctrl+Y). Each undo/redo moves cursor to the affected range, scrolls into view, flashes it 400 ms (accent 40 % fade; no flash when reduced motion, use a static 1 s outline).
- Toast bottom-left of grid (never over the HUD/status bar): `Annulé : coller 3 × 2` with `Rétablir`, auto-hide 4 s, aria-live polite. Toasts of bulk ops (paste, fill, delete) carry an Undo action for 8 s.
- History panel (right dock, toggle Ctrl+Alt+Z or toolbar clock icon): list of steps newest first, `label · range · time` (`Coller 3×2 · E5:F7 · 17:56`), current step marked; click a step = undo/redo to there (confirm if > 100 steps away); dirty marker `●` in tab, `modifié : 0 cellule` in status bar counts changed cells.
- Acceptance: U1 undo selects and scrolls to range; U2 toast text names the op; U3 history click jumps to step N; U4 save marks clean point in history; U5 undo disabled state (toolbar button disabled, aria-disabled) when stack empty.

## 7. Columns and rows
- Resize: drag header edge (cursor `col-resize`), min 40 px, max 800; double-click edge = auto-fit (measures visible rows + 1000 sampled, cap 400 px, async); Alt+drag all selected columns. Width is a view setting, not file data (saved in sidecar/session, never in the CSV).
- Reorder: drag header (ghost + insertion line); this is a view-only reorder by default; `Déplacer dans le fichier` (menu) calls `move_col`, undoable. Hide/show: menu `Masquer` (column indicator `2 masquées` in status bar, click to list/unhide; thin 3 px marker between neighbours with a double-chevron to unhide). Hidden columns stay in the file and in saves.
- Freeze: columns via header menu `Figer jusqu'ici` (or drag the freeze bar, 4 px handle right of the row-number gutter, snap to column edges); frozen shadow separator 1 px accent at 55 %. Frozen rows: first N rows via the handle under the header; header row always frozen. Mockup: `2 colonnes figées`. Max frozen width = 50 % viewport, else freeze refused with message.
- Context menu (right-click, or Menu key/Shift+F10) on header: Trier asc/desc, Filtrer, Figer, Masquer, Auto-ajuster, Insérer à gauche/droite, Dupliquer, Supprimer, Renommer (F2 on header), Type. On row number: Insérer au-dessus/dessous, Dupliquer, Supprimer, Déplacer, Figer jusqu'ici. Shortcuts: Ctrl+Shift+= insert, Ctrl+- delete (on a header/row selection; on cells asks Row/Col chip), Ctrl+Shift+D duplicate, Alt+Up/Down move row, Alt+Left/Right move column.
- Delete is destructive: no dialog below 1000 rows/1 column of data, Undo toast always; above, confirm dialog with count. Delete of the last column or row refused.
- Rename header = `set_header`; duplicate-header error appears inline and keeps editor open (strict).
- Insert row opens the cell editor on the first cell of the new row (empty row marked until first non-empty value? no: row exists immediately, one undo step).
- A11y: header buttons `role=columnheader` with `aria-sort`; resize also by keyboard: Alt+Shift+Left/Right on a column selection, step 10 px (50 px with Ctrl); menu fully arrow-navigable.
- Acceptance: R1 drag edge changes width, min 40; R2 double-click edge = fit; R3 hide removes from Tab order but not from saved bytes; R4 freeze keeps columns while h-scroll; R5 move_col undo restores order; R6 delete 2 000 rows asks confirm; R7 insert row = 1 undo step; R8 duplicate header rename refused with message.

## 8. Virtualized scrolling and minimap
- Render only visible rows + 20 overscan; scroll position is a row index (f64) so 10M rows keep exact position. Scrollbar thumb min 24 px; drag thumb scrubs with tooltip `ligne 1 482 003` ; wheel line step 3 rows, smooth, momentum on trackpad; Mod-L go to row/cell (`E5`, `1482003`). Cells not yet loaded never show blanks: show last known or a 0.3-opacity skeleton, no layout shift.
- Vertical scrollbar doubles as minimap (14 px wide, 24 px on hover): ticks for error rows (red), current selection (accent), search hits (amber), modified cells (blue dot), all drawn from sorted index ranges, bucketed into <= 1 px per bucket, density-coloured. Click tick jumps; ticks have a tooltip count.
- A11y: ticks are not the only indicator (errors also listed in the Errors panel); minimap hidden from screen readers, thumb `role=scrollbar aria-valuenow`.
- Acceptance: V1 jump to row 9 999 999 renders < 100 ms; V2 scroll never renders blank rows for > 1 frame; V3 error ticks equal `error_count` buckets; V4 Mod-L `1482003` positions row at 1/3 from top.

## 9. Multi-cursor
- Ctrl+click adds a rect; Ctrl+Alt+Down/Up adds a cursor on the next/previous row same column (column multi-edit); Ctrl+D is fill, so no "select next occurrence" there; use Mod-Alt-E `select all equal values in column`. All cursors have the 2 px outline, the primary is brighter.
- Typing in multi-cursor opens one editor on the primary; Enter applies the same text to every cursor (one `set_block`/`fill` step; preview chip `12 cellules`). Paste: single value fills all cursors, N values for N cursors distributes in order, else mismatch dialog. Esc collapses to primary.
- Acceptance: M1 Ctrl+Alt+Down adds cell below; M2 type `x` Enter sets all, one undo step; M3 Esc keeps primary only; M4 paste of 3 values to 3 cursors distributes in order.

## 10. Read-only and errors state
- While `is_read_only()` (strict errors): banner under toolbar, non-dismissible but collapsible: `Lecture seule : 3 erreurs. [Voir les erreurs] [Réparer ▾]` (see Errors mock). Edit keys do not open the editor; instead the cell shakes 80 ms (no shake in reduced motion) and the status bar flashes `STRICT ✗ 3 erreurs`; the banner is focusable and announced once (aria-live assertive on first edit attempt only). Navigation, selection, copy remain enabled. Cut/paste/fill/insert/delete/undo menu items disabled with tooltip reason (never hidden). Error cells carry the red mark; F8 / Shift+F8 jumps to next/previous error, the minimap shows them.
- Repair choices open the Errors flow (ux-global/ux-files own); after success the banner turns into a toast `Réparé : 12` with Undo.
- Acceptance: O1 typing on a cell in read-only does not create editor and shows banner focus hint; O2 copy works; O3 paste disabled; O4 F8 moves to next error; O5 repair clears banner and enables edits.

## Layout checks (360, 375, large)
- Phone (360/375): row height 44 px, columns default 120 px, row-number gutter 40 px; one frozen column max (first); toolbar collapses to icons + overflow; formula bar becomes bottom sheet editor (keyboard-safe: sheet sits above the soft keyboard and the active cell is scrolled above it, so nothing covers the cell). Selection by long-press then drag handles (24 px hit area); fill handle 44 px hit; context menu = bottom sheet; completion popup = chip row above keyboard (horizontal scroll, 44 px chips), Tab = tap chip. Minimap hidden, scrollbar 6 px thumb with scrub tooltip. Paste dialog full-width bottom sheet. Pinch zoom not provided (font setting instead).
- Desktop >= 1280: as mockup; side docks (column stats, history) 280 px each, grid min width 640. Ultra-wide: frozen max width stays 50 %.
- Nothing covers HUD: toasts above the status bar (8 px gap), popups flip, dialogs anchored not centered over selection.
- Contrast: all grid text >= 4.5:1 (mockup `#7b8290` row numbers on `#171a1f` = about 4.6:1, to verify by the accessibility tester; error/selection never by colour alone: error = icon + underline, selection = border + fill).
- Touch/gamepad: gamepad (desktop-less) D-pad = arrows, A = edit/commit, B = cancel, X = delete, Y = menu, bumpers = page; LT/RT = extend selection modifier. Not a priority; flagged out of scope for v1 unless owner asks.

## Open points for others
- ux-global: confirm Mod-Alt-E (select equal values; replaces Ctrl+Shift+L, now STRICT toggle). Go-to = Mod-L (Ctrl+G = find next). Use [component.toast|banner|dialog|listbox] tokens from tokens.toml.
- ux-sql: shared completion popup (section 4).
- ux-types: enum inference thresholds (64 values / 5 %), validation messages wording, date formats list.
- Left out (Pareto): frozen-row drag polish, gamepad, column type conversion UI, per-cell comments, find/replace (ux-search).
