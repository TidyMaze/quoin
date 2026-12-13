# Column types, stats, group-by, pivot: UX (v0.1)
Sources: API.md (`ColType` Empty/Int/Float/Bool/Date/Text, `column_stats()`), design/Main.dc.html (inspector 260 px right, header shows type under the name), Errors.dc.html (red tokens #ff8f8f on #6b2c33). Colours are token names from tokens.toml (ux-global); no hex here.
Pareto: P1 = header type + type errors + inspector (80 % of value); P2 = override/locale; P3 = group-by; P4 = pivot.

## 1. Principles (decisions)
1. A type is a VIEW, never a rewrite. No cell is converted, trimmed or normalised by typing. Save writes bytes as read.
2. Strict: a cell that does not parse as the column type is an ERROR MARK, never coerced, never silently dropped from stats (counted apart).
3. Ambiguity is never guessed: `01/02/2026` with both orders possible => type "date ?" and the user picks the format. Same for `1,234` (decimal or thousands).
4. Detection = first 100k rows sync (grid is typed at once), then full scan in background (see 3). Type may change when the scan finishes: header shows "≈" until then, and a type already set by the owner is never changed by detection.
5. Overrides live in the session; sidecar `<file>.csvedit.json` next to the CSV (lead decision), written ONLY when the user sets something worth keeping (type overrides, locale, key constraints, frozen/hidden columns); never touches the CSV bytes. Setting "stocker les réglages de vue dans les données de l'app" for read-only folders. Checkbox "Mémoriser pour ce fichier" in the type menu controls it per override.
6. Types feed: sort kind (API `SortKind`), alignment (numbers right, mono), stats, `TRY_CAST` in generated SQL.

## 2. Types and detection
Types: `int, float, date, datetime, bool, enum, text` (+ `empty` all null). API gap: add `Datetime`, `Enum`, per-column locale to `ColType` (csv-core).
Rule: type T if >= 99 % of non-null cells parse as T, else the best T with >= 90 % shown as "float ⚠" (type + error count), else text. Confidence = parsed / non-null, shown 0-100 %. 100 % = no mark; < 100 % = ⚠ + count in header.
Enum: text with distinct <= 256 AND distinct <= 1 % of rows (rule, shown as "enum 6"). Enum is a hint, owner can force.
Bool vocab: {true,false}, {0,1}, {yes,no}, {oui,non}, {t,f}: one vocabulary per column, mixed => text. Null = empty string only (also option "NA, null, N/A" off by default).

### Header (28 px name + 14 px type line, as Main.dc)
```
 amount            status           ts
 float 100%        enum 6           date ⚠ 41     <- type, confidence or error count
```
Type line = icon + word (never colour alone). ⚠ = triangle glyph + token `warning` (+ `warning_bg`). Click type line = override menu. Alt+T on active column = same. Width < 64 px: icon only + tooltip.
Cell error mark: 2 px dotted underline token `error` (tokens.toml) + 6 px corner triangle top-right (shape visible without colour). Hover/focus tooltip: "Attendu float, lu « 12,5€ »".

## 3. Override menu (popover under header, 280 px)
```
┌ Type de « amount » ───────────────┐
│ ( ) Auto        float (détecté)   │
│ ( ) Texte                         │
│ (•) Entier   ( ) Décimal          │
│ ( ) Date  ▸  ( ) Date-heure ▸     │
│ ( ) Booléen ▸  ( ) Énumération    │
│ ───────────────────────────────── │
│ Décimal  [ , ▾]  Milliers [ esp ▾]│
│ Aperçu : 1 234,50 → 1234.5        │
│ Erreurs si appliqué : 41 / 2.9 M  │
│ [ ] Mémoriser pour ce fichier     │
│           [Annuler] [Appliquer]   │
└───────────────────────────────────┘
```
- Radios, arrow keys move, Enter applies, Esc closes. Date submenu: ISO `YYYY-MM-DD`, `DD/MM/YYYY`, `MM/DD/YYYY`, `DD.MM.YYYY`, custom strftime field.
- "Erreurs si appliqué" is computed on the sample at once, exact when the scan ends (progressive, cancellable): the owner sees the cost before applying. Apply never blocks on it.
- Applying = one undoable step (type change is undo-able but not a file edit: does not set dirty).
- Locale presets: Auto (from OS), "1 234,56" (FR), "1,234.56" (EN), "1.234,56" (DE). Decimal and thousands cannot be equal (Apply disabled + message).

## 4. Type errors
- Counted per column (`type_errors`), shown: header ⚠ n, status bar "⚠ 41 erreurs de type" (click = list), inspector row.
- List = bottom panel / inspector tab "Erreurs" (same virtual list as Errors.dc): `ligne · valeur · attendu`. Enter jumps to cell; F8 / Shift+F8 = next/prev type error in the column (grid-wide: Ctrl+F8).
- Actions on a list: "Filtrer ces lignes" (view filter, no change), "Copier la liste". NO "convert all". Fixing = edit the cell (normal undo) or Find/Replace. Offer (not apply) Find/Replace prefilled when all errors share a pattern (e.g. suffix "€").
- Type errors do NOT make the file read-only (that is the parse-error STRICT rule). Distinct status chips: `STRICT ✓` (syntax) vs `types ⚠ 41`.
- Group-by/pivot on a column with errors: error cells are NULL in the result and a banner says "41 valeurs non typées exclues" with link to the list.

## 5. Inspector (right panel, 260-320 px, Main.dc layout)
```
 COLONNE  amount  [float ▾]  ⚠41
 ▓▓▓▓▓▓░░░░ 62 %  6.2 M / 10 M lignes   [Annuler]
 Valeurs     ≈ 9 998 100     Nulls     1 900
 Distinctes  ≈ 184 902       Erreurs   41
 Min   0.50   Max 9 840.00   Moyenne ≈ 212.37  Médiane ≈ 98.0
 ┌ Histogramme (40 classes)   [Tableau] ┐
 │ ▁▂▄▆█▇▅▃▂▁                           │
 └ 0.50 ───────────────── 9 840.00 ─────┘
 Valeurs fréquentes (top 10)   [Tableau]
  paid     ████████████ 6.1 M  61 %
  refund   ███ 1.2 M  12 %
  … autres (184 892)  ░░░ 2.7 M
 Erreurs de type (41)  ▸ liste
```
- Compute: one background pass per column, on demand (selected column) + prefetch neighbours; max 2 columns in parallel; priority to the selected one. Results cached until an edit touches the column (then marked "périmé" and recomputed lazily, sample first).
- Progressive: numbers show "≈" while running (count, min/max exact-so-far, distinct HLL, quantiles sketch, top values space-saving); at 100 % "≈" disappears and values are exact (distinct above 5 M rows stays HyperLogLog, shown "≈ 1,2 M" with a tooltip on the error bound; button "Compter exactement" runs an exact count on demand, in background, cancellable; below 5 M exact at 100 %). Histogram bins refine live (animation off if reduce-motion), range grows => bins rebin.
- Cancel: button + Esc while inspector focused; partial values stay with a "partiel 62 %" tag, "Reprendre" button. Selecting another column keeps the old job in background unless > 2 running (oldest cancelled, state "annulé").
- Never blocks the grid: UI thread only receives snapshots every 100 ms.
- Stats by type: int/float = count, nulls, distinct, min, max, mean, median, stddev, histogram; date = min, max, span, histogram by month/day auto; bool = true/false/null counts; enum/text = distinct, top values, min/max length, empty count; no min/max/mean for text.
- Empty column: "Colonne vide (10 M nulls)". Selection stats (status bar) unchanged: sum/avg of selection, typed cells only.

## 6. Charts (decisions)
- Histogram: vertical bars, ONE series colour token `accent` (accent vs bg_panel passes the 3:1 ui pair in check_contrast.py), gap 1 px, y axis starts at 0, linear (toggle log for skew), x ticks at 3 values (min, mid, max). Hover/focus bar: "[2.0, 2.4[ : 1 204 lignes (12 %)". Arrow keys move between bars.
- Top values: horizontal bars with the label and the count printed (value is never carried by colour). Bar = `accent`; "autres" = hatched `fg_muted`; null = outlined bar + "(vide)" label; errors = hatched + ⚠.
- Colour-blind safe: single hue for single series; if >1 series (group-by chart later) use the Okabe-Ito order with direct labels and different marker shapes, never red/green pairs. Contrast >= 3:1 for bars vs panel background, >= 4.5:1 for text.
- Every chart has "Tableau" toggle (same numbers in a grid, keyboard + screen reader) and an accessible name "Histogramme de amount, 40 classes, de 0.50 à 9 840.00, pic 2.0-2.4". No tooltips-only information.
- Alternative rejected: pie (unreadable beyond 4 slices), sparkline-only (no values).

## 7. Group-by builder (SQL panel tab "Grouper", also menu Données ▸ Grouper)
```
┌ Grouper ───────────────────────────────────────────────────┐
│ Clés      [country ✕] [status ✕] [+]                        │
│ Mesures   [Nombre de lignes ✕] [Somme ▾ amount ✕] [+]       │
│ Tri       [Somme amount ▾ ↓]   Limite [1000 ▾]              │
│ ┌ Aperçu (100 premières lignes, ≈ 12 ms) ────────────────┐  │
│ │ country  status  count   sum(amount)                   │  │
│ └────────────────────────────────────────────────────────┘  │
│ SQL   SELECT country, status, COUNT(*) …      [Éditer en SQL]│
│ [Annuler]                            [Ouvrir dans un onglet] │
└─────────────────────────────────────────────────────────────┘
```
- Build by: drag a header (or inspector title) onto Clés/Mesures, or "+" menu (keyboard: Tab to slot, Enter opens column list with type-ahead, Alt+Up/Down reorders chips). Right-click header: "Grouper par cette colonne" opens builder with it as key.
- Aggregates by type: all = count, count distinct, count nulls, first/last; numeric = sum, mean, min, max, median, stddev; date = min, max; text = min, max, concat(,). Invalid pairs are absent from the menu (no error to make).
- Live preview: debounced 250 ms, first 100 groups, run in background, cancellable; shows "≈" count of groups when known. Preview error = inline message under the preview, builder stays editable.
- SQL shown read-only, syntax-highlighted, always in sync (generated by the builder, uses `TRY_CAST` for typed columns and named column quoting). "Éditer en SQL" = copies it into the SQL panel editor (Query.dc) and DETACHES: builder shows "Requête modifiée à la main", back-link "Reconstruire depuis le builder" (discards edits, confirm). One-way: SQL is never parsed back into the builder.
- Result opens as a NEW tab (`group_orders_2026.csv`, unsaved, in-memory/spill table, typed columns pre-set, source link "depuis orders_2026.csv · requête"), never replaces the source; result tab has "Rafraîchir" while the source is open. Save-as only (no overwrite of the source). 10 M rows: run streaming, tab opens at first batch with a progress strip, cancel keeps what was produced and marks "partiel".
- Defaults: no key = one global row (valid "résumé"); no measure = count(*).

## 8. Pivot builder (tab "Pivot", same panel)
```
 Lignes   [country ✕]        Colonnes [status ✕]  (max 50 valeurs)
 Valeurs  [Somme ▾ amount]   Totaux [x] lignes [x] colonnes
 Aperçu: country | paid | refund | pending | Total
```
- 1 or 2 row keys, 1 column key, 1-3 values. Column key with > 50 distinct: warning "412 colonnes, limite 50" + options "Top 50 + Autres" (default) or "Annuler"; never silently truncates.
- Totals: extra row/column labelled "Total" with distinct style (bold + top border, not colour only). Empty combos = empty cell (null), not 0 (tooltip "aucune ligne").
- Same SQL view (`PIVOT` / conditional aggregation, whichever core picks), same "Éditer en SQL", same new tab, same preview/cancel rules.

## 9. GUI state machine (for TDD)
Machines are pure reducers `(State, Event) -> (State, [Effect])`, no UI needed.
ColumnType: `Detecting(sample) -> Typed{ty,conf,approx:true} -> Typed{approx:false}` ; `Typed -> Overriding(draft) -> Typed{owner:true}` ; `Overriding -> Typed` on Esc. Owner types never change on detection.
StatsJob(col): `Idle -> Running{pct,partial} -> Done | Cancelled{partial} | Failed(msg) | Stale` ; `Stale -> Running` on view or request ; `Cancelled -> Running` on resume.
Builder: `Closed -> Editing{keys,measures,sql} -> Previewing(id) -> Editing{preview|error}` ; `Editing -> SqlDetached` ; `Editing -> Running -> Done(tab)|Cancelled(partial tab)|Failed`.

### Acceptance tests (write first; names = test fn names)
Types
1. `detect_int_column_shows_int_100` : 1000 ints => Typed{int,100}.
2. `detect_float_with_3_bad_cells_is_float_warn_3` ; 1 % rule boundary: 99 % => float⚠, 98.9 % => next rule; 89 % => text.
3. `detect_ambiguous_date_is_date_unresolved` : 01/02/2026 only, no chosen format => type "date ?", no cell marked, apply requires a format.
4. `detect_never_modifies_cells` : bytes before == after for any typing/override; dirty flag unchanged.
5. `override_survives_background_detection` : owner=int, scan says float => stays int.
6. `override_reports_error_count_before_apply` ; `override_apply_is_one_undo_step` ; `override_esc_restores`.
7. `locale_decimal_equals_thousands_rejected`.
8. `decimal_comma_parses_1_234_50_with_fr_locale` and is an error under EN.
9. `bool_mixed_vocab_is_text`; `enum_threshold_256_and_1pct`; `empty_column_is_empty`.
10. `type_error_cell_marked_not_converted` : value "12,5€" kept, error list has line/value/expected.
11. `next_type_error_wraps_and_skips_other_columns` (F8).
12. `type_errors_do_not_make_table_read_only`.
Stats
13. `stats_progressive_monotonic` : pct never decreases, values flagged approx until Done.
14. `stats_cancel_keeps_partial_tagged` ; `stats_resume_continues_not_restarts`.
15. `stats_never_blocks_ui_snapshot_100ms` (fake clock; reducer returns snapshot effect only at tick).
16. `stats_max_2_parallel_oldest_cancelled`.
17. `edit_marks_column_stats_stale_then_recompute_lazy`.
18. `stats_10m_rows_first_snapshot_under_200ms` (bench, data on disk, numbers in report).
19. `stats_exact_vs_naive_on_1m_rows` : min/max/mean/null/distinct equal brute force; distinct ≈ within 1 % when sketch.
20. `typed_error_cells_excluded_from_numeric_stats_and_counted`.
21. `text_column_has_no_mean`; `date_stats_have_span`.
Charts
22. `histogram_bins_cover_range_sum_equals_count`; `top_values_sum_with_others_equals_count`.
23. `chart_has_table_view_with_same_numbers`; `chart_accessible_name_contains_range_and_peak`.
24. `chart_palette_colour_blind_safe` : deuteranopia/protanopia simulation, adjacent series dE >= threshold set by owner; contrast >= 3:1 (owner decides any change).
Group-by / pivot
25. `groupby_sql_generated_matches_golden` for 6 builders (1 key; 2 keys; no key; no measure; typed cast; quoted names).
26. `groupby_invalid_aggregate_not_offered` (sum on text).
27. `groupby_preview_debounced_and_cancels_previous`.
28. `groupby_result_opens_new_tab_source_untouched` (source bytes and dirty unchanged).
29. `groupby_cancel_partial_tab_marked_partial`.
30. `edit_as_sql_detaches_and_never_parses_back`; `rebuild_from_builder_asks_confirm`.
31. `groupby_excludes_typed_errors_with_banner`.
32. `pivot_over_50_columns_requires_choice` ; `pivot_totals_row_and_col_equal_groupby_totals` ; `pivot_empty_combo_is_null_not_zero`.
33. `groupby_on_10m_rows_streams_first_batch_under_1s` (bench).
34. Keyboard-only: `builder_all_actions_reachable_by_keyboard`, `popover_focus_trap_and_restore`.

## 10. Keys
Alt+T type menu · F8/Shift+F8 next/prev type error (column) · Ctrl+F8 any column · Ctrl+I toggle inspector · Esc cancel job / close popover · Ctrl+Shift+G group-by builder · Ctrl+Shift+P pivot · Enter apply · Alt+Up/Down reorder chip · Delete remove chip · Ctrl+Enter run to tab · Ctrl+Shift+Enter edit as SQL. (Mac: Cmd for Ctrl; check conflicts with ux-global map.)
Touch/large target: hit area >= 32 px on chips and radios; header type line 28 px tall hit zone.

## 11. A11y
- Type, ⚠, progress and charts carry text and shape, never colour alone. Progress = `progressbar` role with value + "approximatif". Announcements (polite): "Type détecté : float, 41 erreurs", "Statistiques 100 %".
- Focus order: inspector sections in reading order; popovers trap focus and restore to the header. Contrast text >= 4.5:1, UI shapes >= 3:1. Reduce-motion: no bin animation. Text min 11 px (type line) at 100 %; scales with UI zoom.
- Screen-reader tables for charts (toggle). Drag has a keyboard equivalent for every drop.

## 12. Empty and error states
- No file: inspector "Ouvrez un fichier". No column selected: "Sélectionnez une colonne".
- 0 rows: stats "—", charts hidden, message "Aucune donnée".
- All null: "Colonne vide". All cells errors: type forced to text suggestion banner.
- Job failed (I/O, memory): "Statistiques interrompues : <msg> [Réessayer]", partial values kept.
- File changed on disk during scan: job cancelled "Fichier modifié, recalcul ?".
- Builder: no source column => "Ajoutez une clé ou une mesure"; SQL error => inline message with position, never a dialog; pivot over limit => section 8; result > memory => spill note "résultat sur disque".

## 13. Left out / open for owner
- Sidecar and distinct policy: decided by lead (owner may overrule); sidecar JSON schema still to define by core. Median exact vs sketch open.
- Palette for multi-series charts: no chart tokens in tokens.toml; ask ux-global to add `chart_1..n` (Okabe-Ito) + contrast pairs.
- Added tests: `sidecar_written_only_on_override`, `sidecar_never_modifies_csv_bytes`, `sidecar_fallback_to_app_data`, `distinct_over_5m_is_hll_and_exact_on_demand_cancellable`.
- Charts beyond inspector (user charts) not designed.
- No wireframe pixels/screenshots yet: design/*.dc.html mockup for these screens not produced (tokens.toml absent).
- Core gaps: `Datetime`, `Enum`, locale, error list per type, progressive/cancellable stats in `column_stats()` (currently one blocking call).
