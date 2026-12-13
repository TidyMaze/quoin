# SQL editor and Join/Diff: UX spec (v0.1, 2026-12-13 17:5x UTC)

Owner: ux-sql. Sources: design/Query.dc.html, design/Diff.dc.html, API.md. `design/tokens.toml` and `design/global.md` did not exist when written: colours below cite the mockup hex values; replace with token names when tokens.toml lands (listed in "Open points").
Language of UI strings: French (as mockups); keys are given in English for tests.

Pareto order of this doc: (1) Shared completion popup, (2) SQL editor + completion contexts and ranking, (3) async/state machine, (4) results/export, (5) join/diff, (6) tests. Left out: multi-statement scripts, saved-query folders, query plan view, collaborative features.

## 0. Decisions (decisive)
1. **Typed views.** DuckDB reads all text (mockup footer). The editor registers, per open table, a view `name` whose columns are `TRY_CAST`ed to the detected `ColType` (Int->BIGINT, Float->DOUBLE, Bool->BOOLEAN, Date->DATE/TIMESTAMP, Text/Empty->VARCHAR); raw text view = `name__raw`. Why: type-aware completion and type diagnostics are only true if the engine agrees. csv-query to confirm; fallback: completion suggests `TRY_CAST(col AS ...)` and flags every numeric op on VARCHAR as a warning.
2. Completion is **never auto-applied**: only Tab or Enter on an explicitly highlighted item. Popup opens automatically (after 1 typed identifier char, `.`, or space after a keyword) or on Ctrl+Space; Esc closes.
3. Strict files only: a table with parse errors is never offered nor queryable (see 7).
4. Query runs on a worker; UI thread never waits on DuckDB or on completion. Budget: keystroke-to-paint <= 1 frame (16.6 ms at 60 Hz; display refresh rate on faster panels); popup content may lag by <= 50 ms, never block typing.

## 1. Shared completion popup (cite as "SCP")
Used by: SQL editor (this doc), ux-grid cell editor (values/enum/previous values of the column), ux-search regex/filter inputs (column names, regex tokens, operators). One component, three providers.

### 1.1 Provider contract
```
trait CompletionProvider {            // runs OFF the UI thread
  fn complete(&self, req: Req, cancel: &CancelToken) -> Vec<Item>   // Req{text, cursor_byte, trigger, generation}
}
Item { label, insert, kind, detail(type or signature), doc(1 line), score_parts{scope,type_fit,freq,fuzzy}, match_ranges, cursor_after: Option<usize>, snippet_stops }
Kind = Table|Column|Function|Keyword|Operator|Snippet|Value|History
```
Data comes from caches (schema, `column_stats`, function catalog, history); no provider reads a file or calls the engine. Each keystroke increments `generation`; a result whose generation < current is dropped (stale), and the previous request is cancelled via the token. While a request is pending the popup shows the previous list greyed (opacity .6), never blank, never empty-flash.

### 1.2 Layout
```
  SELECT cou|
  +--------------------------------------------+
  | [col] country        text       orders     |  <- row 28 px, 13 px mono label, 12 px detail right
  | [col] count_total    int        orders     |
  | [fn ] count(x)       -> BIGINT              |
  | [kw ] COUNT                                 |
  | [snp] count by group         (snippet)      |
  +--------------------------------------------+
  | count(expr) -> BIGINT   Number of non-NULL rows.   |  <- doc line (selected item), 12 px, 1 line, ellipsis
  +--------------------------------------------+
  Tab/Enter accept · Esc close · ↑↓ move · Ctrl+Space open
```
- Max 8 visible rows (scroll beyond; list virtualised, up to 5 000 items), width = clamp(content, 280, 520 px), doc strip 1 line below the list.
- Kind shown by a 3-letter text tag AND colour (not colour alone): `col`, `tbl`, `fn`, `kw`, `op`, `snp`, `val`, `hst`.
- Matched characters bold + underline (not colour only).
- Placement: below the caret line, left edge at the start of the token being completed; flips above when < 8 rows of room below; shifts left to stay inside the window. Never covers the line being edited, the grid header or the status bar: it is clamped to the editor pane, and in a pane too short for 3 rows it opens as a bottom sheet (see 1.5). It never covers the HUD/status bar (z-order below, rect clamped).
- Min touch row 44 px at coarse pointer; mouse/hover row 28 px.

### 1.3 Keyboard (all actions reachable without mouse)
| Key | Popup closed | Popup open |
|---|---|---|
| Ctrl+Space | open | refresh |
| ↑ ↓ | caret | move selection (wraps; first item NOT pre-selected when trigger was automatic, see below) |
| PgUp/PgDn, Home/End | caret | page / first-last item |
| Tab | indent (SQL editor: 2 spaces) | accept selected |
| Enter | newline | accept selected; if nothing selected: newline (popup closes) |
| Esc | -- | close, keep text |
| Ctrl+Enter / ⌘↵ | run | run (closes popup) |
| Ctrl+J / Alt+/ | -- | accept the 1st item (power-user shortcut) |
| typing | -- | filters; closes on a non-word char except `.` `(` `,` which re-trigger |
- Selection model: automatic popups open with **no item selected** (a plain Enter still inserts a newline: nothing is applied behind the user's back); first ↓ or Tab selects item 1; Tab with nothing selected selects item 1 then a second Tab accepts. Ctrl+Space opens with item 1 selected. This is the "never auto-applied" rule.
- Accept replaces the token under the caret (`[token_start, caret]` plus identifier chars after caret); functions insert `name(` with the caret inside and parameter hint shown; snippets enter snippet mode: Tab / Shift+Tab jump between stops, Esc leaves snippet mode.
- Gamepad: not applicable to a text editor; on the virtual keyboard path (touch) see 1.5.

### 1.4 A11y
- Input has `role=combobox`, `aria-expanded`, `aria-controls`, `aria-activedescendant`; list `role=listbox`, items `role=option` with `aria-selected`. Native GPU UI: expose the same tree through AccessKit (accesskit role ComboBox/ListBox/ListItem).
- Announce on open: "N suggestions" (polite, debounced 300 ms); on selection: "label, kind, detail". Doc strip is the description of the active option.
- Contrast >= 4.5:1 text, >= 3:1 selection edge; selected row = 2 px left bar + inverted background (not hue alone). Reduced motion: no fade/slide; popup appears instantly.
- Text size follows editor font; popup minimum 12 px; scales with the OS text scale.
- Escape never loses typed text; focus never leaves the input (popup is not focusable by Tab).

### 1.5 Touch / narrow (360, 375 px)
- Under 600 px width the popup becomes a bar of chips docked **above the on-screen keyboard** and below the editor (one row, horizontal scroll, 44 px tall chips, top 6 items); a tap accepts; "..." opens the full list as a bottom sheet (height <= 50 % of the screen, editor caret line stays visible). Chips never overlay the result grid or the Run button (Run stays in the toolbar row above the keyboard).
- Large screens (>= 1280): popup as 1.2; doc strip may show 2 lines at >= 1920 px.

### 1.6 Per-consumer providers
| Consumer | Items | Trigger | Accept effect |
|---|---|---|---|
| SQL editor | tables, columns, functions, keywords, snippets, history | see 2 | token replace |
| ux-grid cell editor | distinct values of the column (enum candidates, top 200 by frequency), then recently typed values; no keywords | auto after 1 char if column has <= 10 000 distinct values, else Ctrl+Space | replace cell text; Enter on **unselected** list commits the typed text (cell commit wins) |
| ux-search regex/filter | column names (for `col:` scoping), regex tokens (`\d`, `[0-9]+`, `^`, `$`, `(?i)`) with one-line doc, values of the scoped column | `col:` prefix, `\`, Ctrl+Space | token replace |
Rule for all: popup content is derived from caches; the grid editor never waits.

## 2. SQL editor
### 2.1 Layout (1280x800; mockup Query.dc.html)
```
+------------------------------------------------------------------------------+
| tabs: orders_2026.csv | customers.tsv | Requête 1                              |
+--------------+---------------------------------------------------------------+
| TABLES       | 1 SELECT country, count(*) AS n, round(sum(amount),2) AS total|
| orders 2,9 M |   FROM orders                          [!] unknown column 'ctry'|
|  id int      |   WHERE status = 'paid'                                         |
|  ts datetime | -- DuckDB · typage de l'éditeur                                 |
|  ...         +---------------------------------------------------------------+
| customers 48k| [Exécuter ⌘↵] [Annuler Esc] [Historique ▾] [Jointure…] [Pivot…] |
| (invalid ->  +---------------------------------------------------------------+
|  grayed+lock)| result grid (virtual, paged)                                  |
| HISTORIQUE   |                                                               |
+--------------+---------------------------------------------------------------+
| STRICT ✓ | 10 lignes × 3 · 128 ms · [Exporter ▾] [Ouvrir en onglet]          |
+------------------------------------------------------------------------------+
```
- Left panel (tables + columns with type tag text, never colour only) collapses under 900 px to a button "Tables" opening a sheet. Click/Enter on a column inserts its name (same as SCP accept).
- Phone (360/375): vertical stack: editor (min 5 lines) / toolbar (Run, Cancel, History as 44 px buttons; secondary in "..." menu) / results (card view option: one row per card when width < 480). Status bar single line, ellipsis.
- Run: ⌘↵ / Ctrl+Enter; runs the selection if any, else the statement under the caret (split on `;` outside strings/comments). Cancel: Esc when running (when popup open Esc closes popup first), or button.
- Syntax colour in the mockup (.k .s .f .c) is paired with weight/italic: keywords bold, comments italic, strings underline-free but quoted: nothing relies on hue alone.

### 2.2 Context detection (cursor context from a tolerant tokenizer, cached incrementally per line)
| Context | Offered, in kind order |
|---|---|
| start / after `;` | statement keywords (SELECT, WITH, FROM...), snippets, history |
| after `FROM`/`JOIN`/`INTO` | tables (open tabs/files; invalid ones listed disabled with reason), CTE names, `read_csv(`. |
| after `ON`/`USING (` | columns of the two joined tables, pre-ranked: same name in both sides first |
| after `SELECT`, `,` in select list, `WHERE`, `AND/OR`, `HAVING`, `ORDER BY`, `GROUP BY`, `PARTITION BY` | columns of tables **in scope** (FROM/JOIN already written, even below the cursor), aliases of select list (ORDER BY/GROUP BY/HAVING only), functions, keywords. Scope derives from the whole statement, not only text before the caret. |
| after `alias.` or `table.` | only columns of that table, plus `*` |
| after a column (`amount |`) | operators valid for its type (below), then `AS`, `ASC/DESC`, keywords |
| after operator, e.g. `amount > ` | columns of compatible type, literals hints, functions returning that type |
| inside `fn(` | parameter hint (2.4), columns matching parameter type first |
| inside string literal | values of the compared column (top 50 by frequency) when the left side is a column |
| inside comment | nothing |
Operators by detected type: Int/Float: `= <> < <= > >= BETWEEN IN`; Text: `= <> LIKE ILIKE IN regexp_matches( ~~ ||`; Date: `= < > BETWEEN date_trunc( strftime(`; Bool: `IS TRUE`, `= `; any: `IS NULL`, `IS NOT NULL`.
Functions are filtered to those whose first parameter accepts the column type (e.g. `round` for numeric, `lower` for text, `date_trunc` for date) and shown with signature + one-line doc: `round(x DOUBLE, n INT) -> DOUBLE · Rounds to n decimals.` Catalogue = DuckDB function list bundled at build time (name, params, return, 1-line doc), ~600 entries; aggregates tagged.

### 2.3 Snippets (Tab stops `$1..`)
| Trigger | Expansion |
|---|---|
| `groupby` | `SELECT $1, count(*) AS n FROM $2 GROUP BY $1 ORDER BY n DESC;` |
| `topn` | `SELECT * FROM $1 ORDER BY $2 DESC LIMIT 10;` |
| `dedupe` | `SELECT DISTINCT ON ($2) * FROM $1 ORDER BY $2, $3 DESC;` |
| `window` | `SELECT *, row_number() OVER (PARTITION BY $2 ORDER BY $3) AS rn FROM $1;` |
| `pivot` | `PIVOT $1 ON $2 USING sum($3) GROUP BY $4;` |
| `joinkey` | `SELECT a.*, b.* FROM $1 a JOIN $2 b ON a.$3 = b.$3;` (stops prefilled with the suggested key if the join dialog has run) |
| `count nulls` | `SELECT count(*) FILTER (WHERE $1 IS NULL) AS nulls FROM $2;` |
Stops are completion-enabled (table stop lists tables; column stops list columns of the table typed at stop 1 once known).

### 2.4 Ranking (deterministic; score tuple compared lexicographically)
1. **Scope**: in-scope column/alias (2) > in-scope table/function valid here (1) > out-of-scope/other (0). Items illegal in the context are not shown at all.
2. **Type fit**: exact type match with the expected type (left operand, parameter) 2 > castable 1 > unknown 0.
3. **Frequency of use**: count in history + current text (decayed, 30-day half-life), 0..N.
4. **Fuzzy match quality** is applied BEFORE the tuple as a filter and as tie-break between frequency and alphabetical: prefix > word-boundary/subsequence > substring; case-insensitive, `_` and camelCase boundaries as word starts; min 1 char; typo tolerance 1 edit when token >= 4 chars and no result otherwise.
5. **Alphabetical** (locale-independent, case-insensitive), then kind order (col, fn, kw).
Note: when the user has typed >= 1 char, items that do not fuzzy-match are dropped before ranking; a prefix match always outranks a non-prefix of the same scope tier (done in step 1 tier by a +0.5 within tier: prefix beats subsequence in the same scope and type tier).

### 2.5 Inline diagnostics (before running; debounce 250 ms, off thread, parser = DuckDB `json_serialize_sql`/own tokenizer)
- Unknown column/table: red squiggle plus a `[!]` gutter marker (shape + text, not colour alone), message in a hover/focus tooltip and in a "Problèmes" list (F8 next, Shift+F8 previous): `Colonne inconnue « ctry ». Vouliez-vous dire « country » ?` Quick fix: Alt+Enter replaces with the closest (Damerau edit distance <= 2, same table first).
- Type mismatch: `amount > 'abc'` -> warning `amount est numérique (Float); 'abc' est du texte.` ; `sum(status)` -> `sum attend un nombre, status est du texte.`
- Ambiguous column (in both tables) -> `Colonne ambiguë: préfixer par orders. ou customers.`
- Reference to an invalid file -> error with the "Réparer" link (7).
- Errors never block Run (the engine is authority); Run with a known error shows a confirm-less one-line banner `1 problème · exécuter quand même ⌘↵` (second ⌘↵ within 2 s runs).
- Parameter hint: tooltip above the line while inside `(`: `round(x DOUBLE, ‹n INT›) -> DOUBLE`, current param bold + underline; Ctrl+Shift+Space reopens; Esc closes.

### 2.6 History
- Last 200 runs per workspace (text, tables used, duration, rows, time `date`). Ctrl+↑/Ctrl+↓ in an empty or caret-at-line-1 editor cycles; `Historique ▾` opens a searchable list (same SCP list component, kind `hst`); Enter loads into the editor (replaces only if the editor is empty or after confirmation "Remplacer ?" no: inserts at caret by default; Shift+Enter replaces). Star pins (max 50). Stored locally only; clear-all button.

### 2.7 Result preview while typing
For a single `SELECT` with no error and idle >= 600 ms, auto-run `... LIMIT 20` as a **preview** (opt-out in settings, default OFF for tables > 1 M rows or if the statement contains a function not marked pure). Preview is labelled `Aperçu (20 lignes)` with a hatch pattern in the header (not colour alone), cancelled on the next keystroke. Pareto: ship manual Run first, preview second.

## 3. Async and state machine
### 3.1 Threads
UI thread: input, layout, paint only. Workers: (a) completion worker (single, latest-wins queue of depth 1), (b) diagnostics worker (same), (c) query worker (one DuckDB connection per run; `interrupt()` for cancel). Caches (schema from `Table::header_names` + `column_stats`, function catalog, history index) are rebuilt on file open/edit through a versioned snapshot; completion reads the snapshot, so edits in the grid invalidate it (`schema_version` bump) without blocking.

### 3.2 Query state machine
States: `Idle`, `Running{id,t0}`, `Cancelling{id}`, `Done{id,rows,ms}`, `Failed{id,err}`, `TimedOut{id}`, `Blocked{reason}`.
| From | Event | To | Effect |
|---|---|---|---|
| Idle/Done/Failed/TimedOut | Run, no invalid table referenced | Running | spawn worker, id++, status `En cours…` after 150 ms |
| any | Run, an invalid table referenced | Blocked(invalid_file) | banner with `Réparer` (7); no worker |
| Running | Cancel (Esc/button) | Cancelling | `interrupt()`; button disabled |
| Cancelling | worker ack | Idle | status `Annulée` |
| Running | first page ready | Running | grid shows page 1 (rows streamed) |
| Running | finished | Done | status `N lignes × M · X ms` |
| Running | error | Failed | error panel with line/col mapped to editor, click selects |
| Running | t > timeout (default 60 s, setting 5 s-30 min) | TimedOut | auto interrupt; banner `Délai dépassé (60 s) · Relancer · Augmenter le délai` |
| Running | Run again | Cancelling then Running (new id) | stale results with old id dropped |
| Running/Done | edit of a referenced table in grid | stays; result flagged `Obsolète` badge | no auto rerun |
| any | close tab | Cancelling | worker joined |

### 3.3 Popup state machine
`Closed -> Opening(gen) -> Open{items, sel: None|i} -> Closed`. Events: Typed(ch) (gen++, cancel previous, stay Open with greyed previous list until new items arrive), Result(gen, items) (ignored if gen != current), Arrow(+/-), Accept, Esc, CaretMoved outside token, Blur, SchemaVersionChanged (re-request).

## 4. Results
- Virtual table (reuses the grid renderer, read-only): pages of 1 000 rows fetched on demand (`LIMIT 1000 OFFSET`/cursor), scrollbar reflects total once known (`>= 12 000` shown while unknown, then exact); header sticky; right-align numbers; NULL shown as the italic `NULL` tag (text, not colour); sort click on header re-runs `ORDER BY` only if the result is complete, otherwise sorts the loaded pages with a `trié sur N lignes chargées` hint.
- Copy: Ctrl+C copies selection as TSV; Shift+Ctrl+C as Markdown.
- `Ouvrir comme nouvel onglet`: materialises the result as a new in-memory strict table (unsaved, dirty), typed as text.
- Export menu `Exporter ▾`, keyboard reachable (Alt+E): JSON, JSONL, Parquet, XLSX, Markdown, SQL INSERT (asks the table name, default `result`; batches of 1 000 rows per INSERT; identifiers quoted). Each shows a file-name field + `Enregistrer`; progress bar with Cancel; for > 1 048 576 rows XLSX is disabled with the reason inline (Excel limit), pointing to Parquet/CSV. Exports run on the worker; the whole result, not only loaded pages.
- Wide screens: grid area gets all spare width; phones: card mode (see 2.1).

## 5. Join / Diff flow (mockup Diff.dc.html)
### 5.1 Flow
1. Entry: menu `Comparer / Joindre…`, or `Jointure…` in the SQL toolbar, or drag file onto the open tab. Dialog (full screen under 600 px).
2. **Pick A and B**: two dropdowns of open tabs + `Ouvrir un fichier…`. If a file is invalid (strict errors) it is listed but disabled with a line `3 erreurs · Réparer` (see 7). A == B is refused (`Choisissez deux fichiers différents`).
3. **Key**: suggested key(s) shown pre-ticked with the reason (`id: unique dans A et B, 100 % rempli`). Suggestion = header-name match in both files, ranked by: same name both sides, uniqueness ratio in A (>= 99.9 %), no empties, type Int/Text, name hints (`id`, `*_id`, `key`). User can add a second column (composite key) or choose a different one; mapping A-col to B-col dropdowns when names differ.
4. **Uniqueness check** (async, progress, cancellable): result line per side `A: clé unique ✓` or `B: 12 doublons (ex. 2918351 ×2) · Afficher`. Duplicates: Continue is disabled until the user picks a policy `Garder la première / Garder la dernière / Erreur` (default Erreur = Continue stays disabled); never silently pick.
5. **Join type** radio: Complète A∪B (default, diff), Interne, Gauche, Droite, A sans B (anti), B sans A. Plain-language sub-label each.
6. `Comparer` -> diff view (mode diff) or, for a plain join, result opens in the SQL result grid (same results component) with the generated SQL shown and editable.
7. Primary action disabled with the reason text visible next to it whenever a step is incomplete (no tooltip-only reasons).
```
+ Comparaison ----------------------------------------------------------------+
| A [orders_2026-10.csv v]  <->  B [orders_2026-11.csv v]   [Inverser A/B]      |
| Clé [id v] [+ colonne]   suggérée: unique dans A et B ✓                       |
| Jointure (•) Complète ( ) Interne ( ) Gauche ( ) Droite ( ) A\B ( ) B\A       |
| [Comparer]                                  [Exporter le diff ▾]              |
+------------------------------------------------------------------------------+
| ~ 4 modifiées | + 3 ajoutées | − 2 supprimées | = 7 identiques  [x] masquer = |
| (stat chips are toggles = row filters)                                        |
|   |  id       | user     | country | amount          | status          |
| ~ | 2918351   | sofia.m  | ES      | 64.00 → 69.00   | paid            |
| ~ | 2918353   | li.wei   | DE      | 5.50            | pending → paid  |
| + | 2918402   | amelie.r | FR      | 19.90           | paid            |
| − | 2918299   | li.wei   | BE      | 150.00          | pending         |
+------------------------------------------------------------------------------+
| Cellule: amount (id 2918351)   A 64.00 → B 69.00  [Prendre A] [Prendre B]    |
| STRICT ✓ A et B valides                                                       |
+------------------------------------------------------------------------------+
```
### 5.2 Diff view rules
- Each changed row has a marker column (`~`, `+`, `−`, `=`) in text. Colours (amber/green/red from the mockup) are secondary. Changed cell: `A → B` text with arrow; added row: cells prefixed by marker, bold left border 3 px; removed row: strikethrough text **and** `−`; modified-cell has dotted underline. Pass checks: colours distinct in greyscale simulation and for deuteranopia/protanopia; contrast of the mockup `.del` (#8a1c1c on #fde0e0 = 6.0:1 est.), `.chg` (#6b4a00 on #fff1c7 ~ 7:1 est.), `.add` (#0f5132 on #d8f3e3 ~ 7:1 est.): to be measured by compliance tester (not measured here).
- Screen-reader row text: `Modifiée, id 2918351, amount: A 64.00, B 69.00`.
- Keyboard: ↑↓←→ move cell; `]`/`[` or F3/Shift+F3 jump to next/previous difference; `a` take A, `b` take B for the selected cell; Shift+a / Shift+b for the whole row; Ctrl+Z undoes (one step each, uses core edit/undo); `h` toggles hide-identical; `Ctrl+E` export menu. Buttons mirror each (visible 44 px targets on touch; row action sheet on long-press).
- `Prendre A/B` edits the **target file** chosen by a persistent toggle `Appliquer à: ( ) A (•) B` shown in the detail bar (default B, the newer file); the cell value is set with `set_value`; the other file is untouched. Edits to a read-only (errored) file are impossible (7). The mockup footer "la valeur d'origine de chaque fichier reste intacte" holds until Save; Save keeps the strict atomic path.
- Added/removed rows: `Prendre A` on a `−` row inserts it into B, `Prendre B` on a `+` row inserts it into A, with a confirm-less undoable step.
- Phone (360/375): table collapses to cards `~ 2918351 · amount 64.00 → 69.00`; detail bar becomes a bottom sheet; stat chips scroll horizontally.
- Large tables: diff computed by DuckDB on the worker, rows paged as in 4; changed counts stream in; Cancel available.

### 5.3 Export diff
`Exporter le diff ▾`: Diff CSV (key, column, A, B, kind), Merged CSV (after take-A/B), JSON, JSONL, Parquet, XLSX (with the colours AND the marker column), Markdown (`+/~/-` prefix), SQL (INSERT/UPDATE/DELETE statements to turn A into B). Default file name `A__vs__B.diff.csv`.

## 6. Invalid (non-strict-clean) files
- Never queried, never joined, never diffed. In every picker such files appear disabled with `N erreurs strictes` and a **Réparer** button.
- `Réparer` opens that file in the Errors view (design/Errors.dc.html) at the first error; after `repair(...)` or a manual fix the file revalidates and the dialog/editor refreshes itself and re-enables it (schema_version bump). `AcceptLossy/AcceptEncoding` repairs are offered there with their warnings; after them the file counts as valid but shows `LENIENT(...)` in its label and the join dialog prints `A: mode LENIENT(lossy)` as a warning.
- Query referencing such a table: state `Blocked`, banner `« customers » a 3 erreurs en mode strict · Réparer · (Ouvrir)`; text is never auto-fixed.
- Delimiter unconfirmed (`DelimiterUnconfirmed`): same path with `Confirmer le séparateur`.

## 7. Acceptance tests (GUI state machine, TDD: write first, red then green)
Notation: `[]` = caret. Tables: `orders(id Int, ts Date, user Text, country Text, amount Float, status Text, note Text)`, `customers(id Int, name Text, country Text)`. History: `SELECT country, ...` used 5x, `amount` used 9x.
### 7.1 Completion ranking (top 5 expected, in order)
| # | Input context | Caret | Expected top 5 |
|---|---|---|---|
| C1 | `SELECT * FROM []` | after FROM | orders, customers, (open tabs only; no columns/functions), `read_csv(`, -- |
| C2 | `SELECT * FROM o[]` | after o | orders, (tables fuzzy-matching `o`: none other) ; no keywords |
| C3 | `SELECT [] FROM orders` | after SELECT | amount, country, id, note, status (in-scope columns: frequency amount>country, then alphabetical; `*` listed first by kind rule `*`, so list = `*`, amount, country, id, note; strict alphabetical after frequency, ADR 0023) |
| C4 | `SELECT cou[] FROM orders` | after cou | country, count( , (customers.country not in scope: hidden), COUNT keyword, count_if( |
| C5 | `SELECT * FROM orders WHERE am[]` | after am | amount, no other column; aggregates such as `avg(` are illegal in WHERE and not offered (ADR 0023) |
| C6 | `SELECT * FROM orders WHERE amount []` | after column amount (Float) | `=`, `<>`, `<`, `<=`, `>` (numeric operators; no LIKE) |
| C7 | `SELECT * FROM orders WHERE country []` | after Text col | `=`, `<>`, `LIKE`, `ILIKE`, `IN` |
| C8 | `SELECT * FROM orders WHERE amount > []` | after operator | columns of numeric type first: amount, id, then `round(`, `abs(`; no aggregates in WHERE (ADR 0023) |
| C9 | `SELECT o.[] FROM orders o` | after dot | `*`, amount, country, id, note (columns of orders only, alphabetical after `*`/frequency) |
| C10 | `SELECT round([] FROM orders` | inside fn | param hint `round(x DOUBLE, n INT)`; list: amount, id (numeric columns), then other numeric fns |
| C11 | `SELECT * FROM orders o JOIN customers c ON o.[]` | after dot | id, country, amount, note, status; `id` and `country` first because same name exists in customers; no `*` in an ON clause (ADR 0023) |
| C12 | `SELECT country FROM orders GROUP BY []` | GROUP BY | country (already selected), amount, id, note, status |
| C13 | `... ORDER BY []` with `SELECT sum(amount) AS total` | ORDER BY | total (alias), amount, country, id, note (strict alphabetical, ADR 0023) |
| C14 | `SELECT * FROM orders WHERE status = '[]'` | in string | values of status by frequency: `paid`, `pending`, `refund` (counts descending) |
| C15 | `gro[]` at statement start | snippet | `groupby` snippet, GROUP (kw absent at start) : snippets first, then none |
| C16 | `SELECT ctry[] FROM orders` | typo | country (1 edit) only; no other |
| C17 | `SELECT COUNT[]` | uppercase prefix | count(, COUNT, count_if(, countif(, count_star( (case-insensitive) |
| C18 | `-- co[]` | comment | none |
| C19 | `SELECT * FROM [] ` with `customers.tsv` invalid | after FROM | orders; customers listed disabled with reason, not selectable (Enter does nothing, announced) |
| C20 | `SELECT amount::[]` | after `::` | `DOUBLE`, `BIGINT`, `VARCHAR`, `DECIMAL`, `FLOAT` (types castable from Float first, ADR 0023) |
(Item counts exact numbers in the lists are asserted with the first 5 only; ties follow rank 2.4.)

### 7.2 Popup behaviour
| # | Given | When | Then |
|---|---|---|---|
| P1 | auto popup open, no selection | Enter | newline inserted, text unchanged otherwise, popup closed |
| P2 | auto popup open | Tab | item 1 selected, text unchanged |
| P3 | item selected | Tab / Enter | token replaced, popup closed, caret after (or inside `(` for fn) |
| P4 | popup open | Esc | closed, text unchanged, focus in editor |
| P5 | request gen 7 pending | key typed (gen 8), result gen 7 arrives | result ignored, previous list stays until gen 8 |
| P6 | popup open | caret moved outside token | closed |
| P7 | completion worker 500 ms slow | typing 20 keys | no frame > 16.6 ms attributable to completion; text appears at once |
| P8 | popup open near bottom edge | render | flips above; rect inside editor pane; does not overlap status bar |
| P9 | width 360 | popup trigger | chip bar above keyboard, 44 px chips, Run button visible |
| P10 | schema_version bumps (column renamed in grid) | popup open | list refreshed, renamed column present |
| P11 | cell editor provider | Enter with unselected list | cell commits the typed text |
| P12 | screen reader on | selection moves | announces `label, kind, detail` |

### 7.3 Query state machine
| # | Given | When | Then |
|---|---|---|---|
| Q1 | Idle, valid table | Run | Running, status after 150 ms, grid page 1 on first page |
| Q2 | Running | Esc (popup closed) | Cancelling then Idle `Annulée`; engine interrupted |
| Q3 | Running, popup open | Esc | popup closes, query keeps running |
| Q4 | Running id 3 | Run again | id 4 starts; any id-3 row never shown |
| Q5 | Running | exceeds timeout | TimedOut, banner with Relancer / Augmenter |
| Q6 | referenced table invalid | Run | Blocked, no worker spawned, `Réparer` focusable |
| Q7 | Done | grid edit of referenced table | `Obsolète` badge, no auto-rerun |
| Q8 | engine error at line 2 col 8 | Failed | caret/selection jumps to 2:8 on click |
| Q9 | known diagnostic error | ⌘↵ | banner; second ⌘↵ within 2 s runs |
| Q10 | result 3 M rows | scroll to row 2 M | page fetch, UI never blocks; scrollbar exact after count |
| Q11 | Done | export XLSX with 2 M rows | disabled with reason; Parquet enabled |
| Q12 | Done | export SQL INSERT | table-name prompt, 1 000-row batches, quoted identifiers |

### 7.4 Join/Diff
| # | Given | When | Then |
|---|---|---|---|
| J1 | A and B both valid, both have unique `id` | open dialog | `id` pre-ticked with reason, Comparer enabled |
| J2 | B has duplicate keys | check done | `B: N doublons`, Comparer disabled until policy chosen |
| J3 | A invalid (2 errors) | picker | A disabled with `2 erreurs` + Réparer; cannot be chosen |
| J4 | A == B | pick | refused with text |
| J5 | differing key names | mapping | A-col to B-col dropdowns shown |
| J6 | diff built | render | each row has marker `~ + − =`; greyscale screenshot still distinguishes kinds |
| J7 | `~` row amount | `b` key | target (B) cell set to B value, undo restores; A untouched |
| J8 | `-` row | Prendre A with target B | row inserted into B, undoable |
| J9 | diff | F3 | selection jumps to next difference, wraps |
| J10 | hide identical | toggled | `=` rows hidden, chip shows count `7 identiques masquées` |
| J11 | width 360 | open diff | cards; detail sheet; no horizontal clipping of marker or A→B text |
| J12 | export diff XLSX | done | file has marker column and colours |
| J13 | repair path | repaired A | dialog re-enables A without reopening |

## 8. Screenshots
Required proof for any UI change (rule). **None taken yet**: this is a spec; mockups exist only in design/*.dc.html. Not done: 360/375 px renders, popup mock. Platform-programmer/ui-cinematic-artist to produce them from this spec.

## 9. Open points (for owner/lead)
1. Typed views (decision 0.1): needs csv-query confirmation.
2. tokens.toml/global.md absent: tokens for popup (selection bar, kind tags) to define by ux-global.
3. API.md `ColType` has no Enum, mockup shows `enum`: completion treats low-cardinality Text as Value source only; type tag stays `text`. ux-types to confirm.
4. Contrast ratios in 5.2 are estimates, not measured.
