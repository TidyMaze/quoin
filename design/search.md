# Find / Replace / Filter / Sort: UX spec (v0.1, ux-search, 2026-12-13)
Palette from Main.dc.html (bg #14161a, panel #1a1d23, line #2a2e36, accent #6c8cff, ok #5fd4a0). Final tokens come from design/tokens.toml (not yet present: names below are placeholders `--accent`, `--match`, `--match-active`, `--danger`). Labels in English; mockups are French, strings go through the i18n table.

## 0. Decisions (Pareto order)
1. **Filter and sort are a VIEW, never a mutation.** A view = (filter set, sort keys) -> ordered list of original row ids. File bytes, undo stack and dirty flag are untouched. Core `sort_by` (mutating, undoable) stays as an explicit menu command "Apply sort to file" (one undo step). Ask core: view index as `Vec<u32>` / bitmap, not `Vec<usize>` (10M rows = 40 MB, not 80 MB), and a cancellable `filter_rows`.
2. **Find bar first** (80 % of use): Cmd-F, regex/case/whole-cell toggles, counter, next/prev, live highlight. Replace = same bar expanded (Cmd-Opt-F or Cmd-H).
3. **Replace never applies blind**: "Replace all" opens the Preview panel (every change listed, per-match exclude) -> Apply = ONE undo step. "Replace" (single, current match) applies immediately (one undo step each), no preview.
4. **Gutter always shows the ORIGINAL row id** (file row number, header = 0 or hidden per file). Under a view, the status bar adds "view row 3 / 12,408". Out-of-order or gapped ids are the visual proof that a view is active; a 3 px accent bar on the gutter edge and the view chips row also show it.
5. **Edits under a view write to the original row.** A row that stops matching stays visible, dimmed, with a "no longer matches" dot until Refresh (button in chip row / F5). Same for sort: no auto re-sort while editing.
6. **Regex engine = Rust `regex` (linear time, no lookaround, no backrefs).** Error text says so ("lookahead not supported; use a column filter or SQL"). No catastrophic backtracking, so cancel is only needed for volume.
7. **Everything over 50 ms runs in the background** with progress + Esc/Cancel; partial results are usable and labelled "at least".
8. Strict mode: Replace/sort-apply are disabled while `is_read_only()` (file has parse errors) with tooltip "Fix N errors first (Errors panel)". Find, filter, view-sort stay enabled (read-only operations).

## 1. Layout map
```
+--------------------------------------------------------------------------+
| tabs                                                                     |
| toolbar                                                                  |
+--------------------------------------------------------------------------+
| FIND BAR (docked under toolbar, pushes grid down 40/76 px, never covers) |
| CHIPS ROW (only if a filter/sort is active, 32 px)                       |
+---+----------------------------------------------------------------+-+---+
|#  | A▲1 ⏷ | B ⏷ | C▼2 ⏷ | ...                      grid        |m|   |
|   |                                                                |i|   |
+---+----------------------------------------------------------------+-+---+
| status: 12,408 of 10,000,000 rows (filtered) | 3/57 matches | job bar    |
+--------------------------------------------------------------------------+
```
`m/i` = minimap strip (12 px wide) on the vertical scrollbar. Preview panel is a bottom drawer (40 % height, resizable) so the grid and HUD remain visible above it; on narrow windows it becomes a full-height side sheet. Nothing floats over the grid.

## 2. Find bar
```
+--------------------------------------------------------------------------+
| ⌕ [ regex or text___________ ] [Aa][.*][⟦⟧] Scope:[File ▾]  3 / 57  ↑ ↓ ✕ |
| ⇄ [ replacement ($1, ${name})_ ]  [Replace] [Replace all…]               |
+--------------------------------------------------------------------------+
```
- Toggles: `Aa` case (Alt-C), `.*` regex (Alt-R), `⟦⟧` whole cell (Alt-W). Defaults: text mode (literal), case-insensitive, substring. State persisted per window.
- Scope dropdown: File (default), Column (active column; or pick by name, completion), Selection (disabled when no selection; auto-picked when a range of >1 cell is selected on open). Scope label also shown in the counter tooltip.
- Header row is excluded unless scope=File and "Include header" is ticked in the dropdown.
- Counter: `3 / 57` current/total; while running `3 / ≥ 57 …` with spinner; none: `0 matches` (danger-less, muted text, input border stays neutral); invalid regex: counter replaced by `⚠` and message below the input.
- Live: search starts 120 ms after last keystroke; previous job cancelled. First match at/after the active cell is selected (cell gets `--match-active` outline), others get `--match` fill. Grid highlights only matched substring inside the cell text when visible (not whole-cell tint) plus a cell-corner dot for matches clipped by ellipsis.
- Minimap: one tick per match bucket on the scrollbar (10M rows -> 2,000 buckets, density = opacity), active match = brighter tick; click jumps. Under a view, ticks map to view positions.
- Keys: Cmd-F open/focus (prefills active cell text if a single cell is selected, selects it); Enter / Cmd-G next; Shift-Enter / Cmd-Shift-G prev; Esc closes bar (focus back to grid, highlight cleared, query kept for Cmd-G); Tab cycles input -> toggles -> scope -> replace; Cmd-Opt-F replace row; Cmd-Enter in replace input = Replace all…
- Wrap: after the last match, Enter wraps and the counter flashes "wrapped" for 1.2 s (aria-live polite).
- Regex errors (inline, below input, danger text + `aria-invalid`, input border danger):
```
 ⌕ [ (ab_____________ ]  ⚠
   unclosed group at char 4  ·  engine: linear-time regex, no lookaround/backrefs
```
  Message = engine message, caret position highlighted in the input. Last valid result stays displayed greyed ("stale") until the regex is valid again.

## 3. Replace with Preview
Flow: type pattern + replacement -> `Replace all…` (or Cmd-Enter) -> drawer opens.
```
+-- Replace preview: 1,204 changes in 3 columns ------ [x] hide unchanged ctx -+
| [✓] row   col     before                    after              [ Exclude ]   |
| [✓] 17    email   ana@old.com               ana@new.com                      |
| [✓] 52    email   bob@old.com               bob@new.com                      |
| [ ] 90    email   x@old.com.old.com         x@new.com.old.com   (excluded)   |
| [!] 211   note    a,b                       a,"b"   ⓘ will be quoted         |
|  …virtualized, sorted by file order, filter box: [__] [Only excluded]        |
+ 1,204 of 1,204 will change · 0 conflicts   [Cancel]  [Apply 1,204 changes] +
```
- Diff inside before/after: removed span red-underlined, inserted span green-underlined; capture groups `$1` rendered resolved; hover shows group mapping.
- Per-match checkbox; header checkbox toggles all visible; Space toggles the focused row; per-column group header toggles a column. "Apply N" count updates live. Keys: Up/Down move, Space toggle, Enter = Apply, Esc = Cancel, Cmd-Z not involved.
- Matches are per cell occurrence; with "replace all occurrences in a cell" (default) the row is one entry (a cell with 3 hits = one entry, "3 hits" badge). Excluding is per cell.
- Warnings, not blockers: result needs quoting (ⓘ), result equals before (auto-excluded, hidden by default), result empty (badge "empties cell"), result contains the delimiter/newline (ⓘ "will be quoted/multi-line"). Strict invariant: a replace can never change row/field counts, so no ragged risk; the preview states "0 conflicts" to say it.
- Preview is computed in background (progress in drawer footer, list fills as it goes; Apply disabled until done unless user presses "Apply to the N computed so far", not offered: Pareto, Apply waits).
- Apply = `set_block`-style batch = ONE undo step labelled "Replace 1,204 in 3 columns". Toast with Undo for 8 s. Applying while a view is active replaces only visible rows if scope=File+view ("Scope: file, filtered view: 12,408 rows" shown in drawer header; toggle "Include rows hidden by filter", default off).
- Stale guard: if the file is edited while the drawer is open, preview shows banner "File changed, recompute" and Apply is disabled until recomputed.

## 4. Column filters
- Funnel icon `⏷` in each header (always visible on hover/focus, filled accent when active). Opens a 280 px popover anchored under the header (never covering the grid beyond itself, flips above at bottom edge). Keyboard: focus header, Alt-Down or Cmd-Shift-L; Esc closes.
```
+-- Filter: status ---------------+
| (•) Values  ( ) Text  ( ) Number |
| [search values______]            |
| [✓] (Select all 4)               |
| [✓] paid               6,120,004 |
| [✓] pending            2,001,330 |
| [ ] refunded             512,011 |
| [✓] (Empty)              12,400  |
|  Also: [ ] Errors only           |
|  [Clear]            [Apply]      |
+----------------------------------+
```
Modes by detected `ColType` (user can switch): 
- **Values (enum checklist)**: only offered when distinct count <= 10,000 (computed in background, cached per column+file revision; above that show "10,000+ distinct, use Text"). Counts per value. Search box inside filters the list.
- **Text**: operator (contains / equals / starts / ends / regex / not contains), case toggle, input with completion (distinct values).
- **Number** (Int/Float): min / max fields (inclusive, either optional), operators > >= < <= = between; non-numeric cells excluded by default, checkbox "include non-numeric".
- **Date**: from / to (ISO input + text field, no custom picker in v1; format hint shown from detected format).
- **Empty / non-empty / Errors** quick toggles: "Empty", "Non-empty", "Cells with errors" (error cells = rows touched by `ParseError` in this column; only meaningful in lenient mode; hidden in strict clean files, shown with count 0 disabled).
- Apply on Enter; live preview of count in popover footer ("12,408 rows") after 200 ms (background, cancellable).
- Combination: filters on different columns AND together; within one column's checklist OR. A global "Match any" switch is NOT in v1 (left out; SQL covers it).
- **Chips row**:
```
 View: [status: paid, pending ✕] [amount: 10 – 500 ✕] [email: /@old\./ ✕]  | Sort: [1 A▲ ✕][2 C▼ ✕] | 12,408 rows · [Refresh] [Save…] [Clear all]
```
  Chip click re-opens its popover; ✕ removes; Backspace on focused chip removes; chips are a tab-order list with `role="list"`. Overflow scrolls horizontally with ◂ ▸ at 360 px; never wraps over grid.
- **Saved filters**: `Save…` names the current view (filters + sort) stored per file path hash in the user config (not in the CSV). `Views ▾` menu in chips row lists them; applying one whose columns are missing shows a toast "column 'x' not found, 2 of 3 conditions applied" and marks the chip broken (danger outline) rather than silently dropping.
- Empty result: grid area shows centered "0 rows match" with chips listed and a `Clear all` button; header stays visible; status "0 of 10,000,000 rows".

## 5. Sort
- Click header label: sort asc (priority 1) -> click again desc -> click again off. Shift-click adds/cycles a secondary key (priorities 1..4 max). Plain click on an already multi-sorted other column replaces the whole sort (Shift keeps). Keyboard: on focused header, Alt-Up / Alt-Down = asc/desc replace, Shift-Alt-Up/Down = add key, Alt-Backspace = remove.
- Drawn: arrow + priority badge in header `A▲₁`, `C▼₂` (badge numbers shown only when >1 key). Text `aria-sort` + `aria-label="sorted ascending, priority 1"`.
- Kind picker per key (in funnel popover, "Sort as"): Auto (from ColType) / Text / Numeric / Natural / Date. Default Auto: Int/Float -> numeric, Date -> date, else text. Core has Text/Numeric/Natural; Date sort needs a core addition (ask csv-core-fast; until then the GUI offers 3 kinds, Date falls back to Text with ISO dates being already correct).
- Stable: ties keep original row order (final implicit key = original id). Empty cells last in asc, last in desc too (always last). Non-numeric in numeric sort: after numbers, in original order, badge "N non-numeric" in status.
- View sort is cheap to toggle; "Apply sort to file" (menu) calls core `sort_by` and clears the view sort.
- Under sort: row move/drag-reorder disabled; Insert row inserts after the active row in the ORIGINAL order and is pinned visible until Refresh; delete works.

## 6. Row numbers and edits under a view
| Situation | Behaviour |
|---|---|
| gutter | original row id; view position in status bar and gutter tooltip |
| filter on | gapped ids; accent bar on gutter edge |
| sort on | non-monotonic ids |
| edit makes row not match | stays, dimmed + dot, "no longer matches" tooltip; vanishes at Refresh |
| paste block | pastes into visible rows in view order (rows 1..n of view), warning toast if view is sorted/filtered: "pasted into 40 view rows" |
| Go to row (Cmd-G conflict: Cmd-L) | `Cmd-L` goes to ORIGINAL row id; if hidden, toast "row 99 hidden by filter" + [Show] (clears filter) |
| copy/export | copies view (what is visible); Save file always writes the whole file in original order (a view never alters save; status says "saving all 10,000,000 rows") |
| undo/redo | edits only; filter/sort changes are not in the undo stack (they live in chips; Cmd-Z never silently changes the view). Exception: a replace undo restores cells and refreshes the view |

## 7. Background jobs (10M rows)
- Every job (find, count, filter, sort, distinct, preview) has: id, kind, revision of file, progress 0..1, state. Starting a new job of the same kind cancels the previous; file revision change cancels stale jobs.
- Progress: status-bar job slot `Filtering… 37 %  [Cancel]` (button focusable, Esc when the focus is in the bar/popover). After 500 ms a thin 2 px accent bar also runs under the chips row. Under 100 ms nothing is shown (no flicker).
- Partial results: find streams matches in file order (first match jumps within ~50 ms for typical files); filter shows first screenful as soon as it exists, rows count "≥ N …", scrollbar thumb sized by estimate (dimmed until final). Sort shows the old order until the new permutation is ready (no half-sorted display), with "Sorting… 62 %".
- Cancel: keeps previous completed view; chip being applied reverts to its previous state. Toast "Cancelled".
- Grid stays interactive (scroll, edit) during jobs; edits bump the revision -> the running job is restarted automatically (max 1 restart per 500 ms, debounced).
- Budget targets for core to confirm (numbers from owner brief "ultra-fast", not measured by me): first match < 100 ms; full filter 10M rows single column text < 1 s; sort numeric < 3 s. NOT MEASURED: I have no benchmark; csv-qa to measure and put real numbers in the PR.

## 8. Smart completion (shared popup with ux-sql)
One component `CompletionPopup` (list, 8 rows visible, anchored under caret, Up/Down/Tab/Enter accept, Esc dismiss, `role="listbox"`, `aria-activedescendant`). Provider interface: `provide(ctx) -> [{label, insert, kind: column|value|keyword|flag, detail}]`. ux-sql owns the popup visuals; I only supply providers:
- In find/filter text inputs with scope=Column or in the Text filter: **values** (distinct values of that column, prefix/substring ranked by count, max 8, only when column distinct <= 10,000, else none).
- Regex mode: after `(?<` offers named groups; after `$` in replacement offers `$1..$n` and `${name}` from the pattern's groups; `\` offers `\d \w \s \b \.`: kind=flag with one-line description.
- Scope picker and filter "column" fields: **column names** (header names; `3` also accepted as in `resolve_col`).
- Values are regex-escaped on insert when regex mode is on.
- Never auto-opens on empty input; opens after 1 char or Ctrl-Space; no popup while a job is running on a stale column (stats cached).
- Strings from the file are rendered as text, never as markup.

## 9. Accessibility
- All actions keyboard reachable (table above); tab order: find input -> toggles -> scope -> replace -> buttons; Esc returns focus to grid.
- Contrast >= 4.5:1 for text, 3:1 for outlines/ticks on #14161a/#1a1d23; match fill must pass 3:1 against cell text, and match/active-match must differ by outline+shape, not color alone (active = 2 px outline + corner marker). Verify with compliance-accessibility-tester; I will not loosen any threshold, I raise findings to the owner.
- Counter and job state in an `aria-live="polite"` region ("3 of 57 matches", "Filter applied: 12,408 rows", "0 matches", "Cancelled"). Errors `role="alert"`.
- Min target 44 px on touch widths (<= 480): toggles collapse into a `⋯` menu; find bar becomes 2 rows (query row / actions row); replace drawer is a full-height sheet; at 360/375 px chips scroll horizontally, header funnel is a 44 px tap area (long-press header = filter menu). Min text 12 px; honors OS text scaling.
- Reduced motion: no counter flash, progress bar static.
- Screenshot proof: NOT DONE (no GUI build available to me; wireframes above are ASCII). To do once csv-gui has a build: captures at 360, 375, 1280 px for find bar, preview drawer, filter popover, chips.

## 10. State machine and acceptance tests
States: `Find: Closed | Open.Idle | Open.Searching | Open.Results(n) | Open.NoMatch | Open.Invalid(err)`; `Replace: Off | Editing | Previewing(computing|ready) | Applying | Done`; `Filter popover: Closed | Editing | Counting`; `Sort: None | Keys(k1..k4)`; `Job: Idle | Running(p) | Cancelled | Failed`. Events: Open, Type(q), Toggle(opt), Next, Prev, Esc, ReplaceAll, Exclude(i), Apply, CancelJob, EditCell, FileRevision, ApplyFilter, ClearFilters, HeaderClick(col, shift), Refresh.
Format: Given / When / Then. Each is one test in `crates/csvedit-gui/tests/search_state.rs` (pure reducer tests, no GPU), written RED first; report red then green in TDD.md.

| ID | Given | When | Then |
|---|---|---|---|
| F1 | closed | Open | Open.Idle, input focused |
| F2 | single cell selected "abc" | Open | query = "abc" selected |
| F3 | Idle | Type("a") ; 120 ms | Searching then Results(n) with n = matches |
| F4 | Searching job J1 | Type("ab") | J1 Cancelled, new job J2 |
| F5 | Results(3), active=3 | Next | active=1, "wrapped" announced |
| F6 | Results | Prev at 1 | active=n |
| F7 | any Open | Esc | Closed, highlights cleared, focus grid, query kept |
| F8 | Closed, query kept | Next (Cmd-G) | Open.Results, jumps next |
| F9 | regex on | Type("(ab") | Invalid(err with position), last results stale, `aria-invalid` |
| F10 | regex on | Type("(?=a)b") | Invalid("lookaround not supported") |
| F11 | text mode | Type("a.b") | literal match only "a.b" |
| F12 | Results | Toggle(case) | recount, case-sensitive counts differ |
| F13 | whole-cell on | Type("ab") | only cells == "ab" |
| F14 | scope=Column B | Type | matches only in B |
| F15 | no selection | scope Selection | option disabled |
| F16 | file `a,b` rows none match | Type("zzz") | NoMatch, text "0 matches", live "0 matches" |
| F17 | strict, `is_read_only` | ReplaceAll | disabled with reason, find still works |
| F18 | 10M rows, job running | CancelJob | Cancelled, previous results retained |
| F19 | Results | EditCell changing a match | revision++, job restarted once |
| R1 | pattern `@old` repl `@new`, 3 hits | ReplaceAll | Previewing, list has 3 entries before/after correct |
| R2 | pattern `(\w+)@(\w+)` repl `$2:$1` | ReplaceAll | after = resolved groups |
| R3 | Previewing | Exclude(2) | Apply count = 2, entry 2 unchecked |
| R4 | Previewing, 2 of 3 included | Apply | exactly 2 cells changed, undo stack +1, undo restores both |
| R5 | cell with 3 hits | ReplaceAll | one entry, badge "3 hits" |
| R6 | result contains `,` | preview | entry has "will be quoted"; saved bytes quote it |
| R7 | result == before | preview | entry auto-excluded, hidden |
| R8 | Previewing | FileRevision | banner stale, Apply disabled |
| R9 | Previewing | Esc | Replace=Editing, no change, undo stack unchanged |
| R10 | view filter active, hidden-rows off | ReplaceAll | only visible rows listed; toggle on adds hidden ones |
| R11 | invalid replacement `$9` (no group 9) | ReplaceAll | error inline "group 9 does not exist", no preview |
| R12 | Replace single | click Replace | current match replaced, +1 undo step, next active |
| FL1 | numeric col | filter min=10 max=500 | rows with 10 <= v <= 500, non-numeric excluded |
| FL2 | values checklist | uncheck "refunded" | rows without refunded; count popover matches |
| FL3 | two columns filtered | both active | AND of both |
| FL4 | distinct > 10,000 | open popover | "10,000+ distinct", checklist hidden |
| FL5 | filter active | ClearFilters | all rows, chips gone |
| FL6 | filter 0 rows | apply | empty state "0 rows match", Clear all focusable |
| FL7 | saved view with missing column | apply | toast + broken chip, other conditions applied |
| FL8 | filtered view | gutter | shows original ids (e.g. 17, 52, 90) |
| FL9 | filtered, edit makes row not match | EditCell | row stays dimmed; Refresh removes it |
| FL10 | filtered | Save | writes all rows original order (bytes identical to unfiltered save) |
| FL11 | filter job 10M | CancelJob | previous view kept, chip reverted |
| S1 | none | HeaderClick(A) | asc, aria-sort ascending |
| S2 | asc A | HeaderClick(A) twice | desc then none |
| S3 | asc A | HeaderClick(C, shift) | keys [A asc 1, C asc 2], badges drawn |
| S4 | keys on A | HeaderClick(C) no shift | keys [C asc] only |
| S5 | A values 1,10,2 numeric | sort | 1,2,10 ; text sort gives 1,10,2 |
| S6 | ties in A | sort | ties keep original order (stable) |
| S7 | empties in col | asc and desc | empties last both times |
| S8 | sorted view | gutter | original ids, non-monotonic |
| S9 | sorted view | undo stack | unchanged (no step); file bytes unchanged |
| S10 | sorted view | "Apply sort to file" | core sort_by, one undo step, view sort cleared |
| S11 | sorted view | row move | disabled |
| S12 | 5 keys requested | Shift-click 5th | rejected, toast "max 4 sort keys" |
| A1 | any | Tab through find bar | order per section 9, no trap, Esc exits |
| A2 | Results change | live region | text updated with count |
| A3 | width 360 and 375 | open find bar | no overlap with grid/HUD, targets >= 44 px |
| C1 | regex mode, column scope | type "a" | completion lists distinct values starting with a, regex-escaped on accept |
| C2 | replacement input | type "$" | offers $1..$n for groups in pattern |
| C3 | column > 10,000 distinct | type | no value completions |

## 11. Asks to others
- csv-core-fast: view index type `u32`, cancellable `filter_rows`/`find_next` with progress callback, multi-key stable sort returning a permutation (no mutation), Date sort kind, `distinct_values(col, limit)` with counts, `replace_preview(pattern, repl, scope) -> iterator of (row,col,before,after)`.
- csv-gui: reducer in a pure module (tests above), jobs on worker threads with revision tokens.
- ux-sql: confirm `CompletionPopup` shared API (section 8).
- ux-global: tokens for match/active-match/danger/stale; focus ring.

## 12. Left out (Pareto)
Match-any (OR) across columns, fuzzy search, multi-file search, regex builder UI, date picker widget, find in header names, search history dropdown, filter by cell color. Reason: SQL view covers OR/complex; rest < 20 % of use.
