# csvedit — UX of files (v0.1, 2026-12-13)

Owner: ui-ux. Scope: open, tabs, load, save, conflicts, recovery, export, settings. Style tokens from `design/Main.dc.html` (bg #14161a, bar #1a1d23, accent #6c8cff, ok #5fd4a0, text #d9dde4, muted #8a919e; IBM Plex). `tokens.toml`/`global.md` absent at writing: re-check, tokens there win.
Strings: English key -> French. Pareto order = section order (P1 sections 1-5, P2 6-8, P3 9-10).

## 0. Principles (decisive)
1. Never block the first screen: the grid shows as soon as the first ~1000 rows are parsed; indexing continues in the status bar.
2. Save never guesses: the dialect, encoding, EOL, quote style are shown in the Save dialog on first save of a session and in the status bar always. Promise line: `save.promise` = "Les cellules non modifiées gardent leurs octets d'origine."
3. Every long job (load, save, export) has progress, cancel (Esc), and leaves the original file untouched on cancel.
4. Every dialog: Enter = primary, Esc = cancel, Tab order = visual order, focus returns to the grid. No dialog covers the status bar or the tab bar.
5. Destructive default is never the focused button.

## 1. First run / empty window (P1)
```
+--------------------------------------------------------------+
| csvedit                                          [Réglages]  |
|                                                              |
|        +--------------------------------------------+        |
|        |   Déposez un ou plusieurs fichiers ici      |        |
|        |   ou  [Ouvrir…  Ctrl+O]   [Coller  Ctrl+V]  |        |
|        +--------------------------------------------+        |
|   Récents                                                    |
|   > orders_2026.csv     ~/data      12 Mo   hier     [x]     |
|   > customers.tsv       ~/data      3 Mo    lundi    [x]     |
|   (vide: "Aucun fichier récent")                             |
|  STRICT par défaut: les erreurs de format bloquent l'édition |
+--------------------------------------------------------------+
```
- Recents: max 20, keys 1-9 open the n-th, Up/Down + Enter; `x` or Del removes the entry (not the file). Missing file shown dimmed with "Introuvable", Enter offers Remove.
- Keys: `empty.drop`, `empty.open`, `empty.paste` (paste of CSV text opens a new untitled tab), `recent.title`, `recent.none`, `recent.missing`.

## 2. Open, drag and drop (P1)
- Open dialog: native OS dialog (a11y free, thumbs not relevant on desktop). Filter default "Tous les fichiers tabulaires" (csv, tsv, tab, txt, jsonl); "Tous les fichiers" always available. Multi-select allowed.
- After the OS dialog, if STRICT cannot confirm the delimiter (`DelimiterUnconfirmed{proposed}`), show the **Dialect prompt** (never auto-guess):
```
+ Ouvrir data.txt ---------------------------------------+
| Séparateur non confirmé.  Proposé: ;  (point-virgule)   |
| ( ) ;   ( ) ,   ( ) TAB   ( ) |   ( ) autre: [ ]       |
| Guillemets [ " ]  En-tête [x]  Encodage [UTF-8 v]       |
| Aperçu (5 lignes, mis à jour au choix):                 |
|  id;nom;total                                           |
|  1;Ana;12,50                                            |
|            [Annuler Esc]   [Ouvrir Enter]               |
+---------------------------------------------------------+
```
  UTF-16 BOM: same dialog, Encodage pre-set to UTF-16 LE/BE with note `open.utf16` "Fichier UTF-16 détecté: choisissez l'encodage."
- Drag and drop, window overlay (full-window dashed accent border + label, does not hide tab bar):
  - 1 file, over empty area/grid: `drop.open` "Ouvrir <nom>" -> new tab (or focus tab if already open).
  - N files: `drop.open_n` "Ouvrir N fichiers" -> one tab each, last one active; opens in parallel, max 4 loads at once.
  - File over an existing tab (hover the tab 400 ms, tab highlights): overlay offers three zones: `drop.replace`? NO (never replace). Zones: "Ouvrir à côté" (split view), "Comparer" (opens Diff mockup), "Joindre (JOIN)" (opens query tab prefilled). Release elsewhere on the tab = plain open in new tab. Esc cancels.
  - Folder dropped: ignored with toast `drop.folder` "Dossier ignoré: déposez des fichiers."
  - Unsupported binary (NUL bytes in first 4 KB): toast with "Ouvrir quand même en texte".
- Keys: Ctrl/Cmd+O open, Ctrl+Shift+O reopen closed tab, Ctrl+Alt+R recents.

## 3. Loading a big file (P1)
Behaviour (requires core: first-screen-then-index; API.md says not done yet -> dependency for csv-core-fast):
```
tab: [orders_big.csv  ◔]
status: Indexation 38 %  · 4,1 M lignes · 1,2 Go/3,1 Go · 410 Mo/s   [Annuler]
```
- T<=100 ms: nothing. T>100 ms: tab shows spinner ring. First screen appears as soon as rows 1..N visible are known; scrollbar thumb is provisional (shown hatched) until count is final; "Aller à la ligne" above indexed range waits with `load.wait`.
- Editing allowed on indexed rows? No: read-only until index is done (`load.readonly` tooltip) - simple, avoids row-number shifts. Sort/filter/export wait for completion (buttons disabled with tooltip).
- Cancel (Esc or button): closes the tab, no prompt (nothing edited). Errors found during load: counter in status bar `N erreurs` -> opens Errors panel (Errors mockup); grid read-only while errors (core rule).
- Keys: `load.progress` "Indexation {pct} % · {rows} lignes · {speed}", `load.cancel`, `load.done` toast only if >3 s: "Prêt: {rows} lignes en {s} s".

## 4. Tab bar (P1)
```
[📌 orders.csv] [customers.tsv ●] [refunds.csv  ⚠] [⌕ Requête 1] [+]        Déposez un fichier…
```
(Icons from ui-cinematic-artist; glyphs above are placeholders.)
- Dirty: filled dot before the x (also text "modifié" in the accessible name; not colour only). Error/read-only: warning icon. Query result tab: magnifier icon + italic title, never "dirty" for the file, own close guard (`tab.query_close` only if unsaved SQL text).
- Pin: right-click or Ctrl+Alt+P; pinned tabs are icon+short name, left side, no x (close needs unpin or Ctrl+W then confirm). Reorder: drag within bar (4 px threshold), keyboard Alt+Shift+Left/Right. Overflow: scroll buttons + `Ctrl+Shift+T` tab list (searchable popup) when width < 8 tabs at 120 px min.
- Min tab width 120 px, max 220 px, ellipsis in middle (keeps extension). Tooltip = full path + size + mode label.
- Switch: Ctrl+Tab / Ctrl+Shift+Tab (MRU order), Ctrl+1..9, Ctrl+PgUp/PgDn (visual order).
- Close: Ctrl+W. Dirty tab -> **close guard**:
```
+ Enregistrer les modifications de orders.csv ? ---+
| 12 cellules modifiées. Annulation impossible après |
| fermeture (journal conservé 7 jours).              |
|  [Ne pas enregistrer]  [Annuler Esc]  [Enregistrer ⏎] |
+----------------------------------------------------+
```
  Default focus = Enregistrer (safe action); "Ne pas enregistrer" is leftmost, not focused. Quit with several dirty tabs: one list dialog with checkboxes (all checked), `Enregistrer tout / Ignorer / Annuler`.
- Middle-click closes; Cmd/Ctrl+Shift+W closes window.
- Split view: Ctrl+\ splits right with the same tab or the chosen one; Ctrl+Alt+\ vertical (stacked). Each pane has its own tab strip, active pane has 2 px accent top border; Ctrl+Alt+Arrows moves focus; the same file in 2 panes shares one model (edits in both). Min pane width 480 px, otherwise split is refused with toast.

## 5. Save, Save as, byte-exact promise (P1)
- Ctrl+S: file with dialect/encoding unchanged and no errors -> saves at once with no dialog, atomic (temp in same dir + fsync + rename), toast `save.done` "Enregistré · {n} cellules modifiées · octets d'origine conservés ailleurs". Permissions/read-only dir: error dialog with `Enregistrer sous…`.
- First save after a **dialect-changing** action (set_dialect, set_encoding, set_eol, always_quote) or Save as: **Save dialog**:
```
+ Enregistrer sous ------------------------------------------+
| Fichier  [~/data/orders_2026.csv        ] [Parcourir…]      |
| Séparateur  [ , v]   Guillemets [ " ]  Citer: (•) au besoin |
|                                              ( ) toujours   |
| Encodage [UTF-8 v]  BOM [ ] (présent à l'origine: oui)      |
| Fin de ligne [LF v]  (origine: LF 99,9 % · CRLF 12 lignes)  |
| Dernier saut de ligne [x]                                    |
| ----------------------------------------------------------- |
| Les cellules non modifiées gardent leurs octets d'origine.   |
| 12 modifiées seront réécrites. Écart d'octets: +0,0 %.       |
|                              [Annuler Esc] [Enregistrer ⏎]  |
+--------------------------------------------------------------+
```
  - "Citer: au besoin" = minimal; "toujours" = `always_quote` (then promise line changes to `save.promise_always` "Toutes les cellules seront citées: les octets changent.", warning colour + icon).
  - Changing EOL/encoding/quote rewrites everything: promise line is replaced by `save.rewrite_all`; Enter disabled until the user ticks "J'ai compris" (only for lossy conversion, e.g. UTF-8 -> Latin-1 with unmappable chars: list first 5 offending chars, option "Remplacer par ?" / Annuler).
  - Save with errors (SaveError::Errors): dialog `save.errors` "N erreurs de format bloquent l'enregistrement." buttons [Voir les erreurs] [Réparer…] (opens Errors mockup repair list) [Annuler].
- Save a copy of one tab never renames the tab; Save as renames it, updates recents, and re-arms the file watcher.
- Dirty-while-saving: edits are locked for the duration (<1 s typical); for >1 s a progress bar in status bar with Cancel (temp removed, original intact).

## 6. File changed on disk, auto-reload, journal (P2)
- Watcher (notify) per open tab, debounce 300 ms, plus size+mtime recheck on window focus. mmap UB caveat (API.md): the core must remap/copy; UX waits on core ("changed" is detected by watcher, never by crash).
- **Clean tab, file changed**: auto-reload silently if setting `files.auto_reload = true` (default true); keeps scroll, selection by row/col index, shows toast `reload.auto` "orders.csv rechargé (modifié sur le disque)" with [Annuler le rechargement] 8 s. Undo history is cleared (stated in toast tooltip).
- **Dirty tab, file changed** -> banner under tab bar (does not cover grid; pushes it down 36 px), no modal:
```
⚠ orders.csv a changé sur le disque (14:02).  [Recharger]  [Garder les miens]  [Comparer…]  [x]
```
  - Recharger: asks `Perdre 12 modifications ?` (default Annuler), then reloads.
  - Garder les miens: dismisses banner; next Ctrl+S shows overwrite confirm `save.overwrite` "Écraser les changements externes ?" [Annuler ⏎] [Écraser].
  - Comparer: opens Diff mockup, left = disk, right = mine; from there "Prendre ses lignes" per hunk (P3).
  - File deleted/renamed: banner `reload.gone` "Fichier supprimé ou déplacé" [Enregistrer sous…] [Fermer].
- **Persistent undo journal**: every edit appended to `<config>/journal/<hash>.jrnl` (fsync every 1 s); removed at clean close or save. Never beside the user's file.
- **Crash recovery** on next launch, before the empty window:
```
+ Restaurer la session ? ---------------------------------+
| csvedit s'est arrêté. 2 fichiers ont des modifications   |
| non enregistrées:                                        |
| [x] orders.csv   12 modifs   il y a 3 min   (disque: inchangé) |
| [x] refunds.csv   4 modifs   il y a 3 min   (disque: MODIFIÉ ⚠) |
|    [Tout rejeter]  [Voir le journal]  [Restaurer ⏎]      |
+----------------------------------------------------------+
```
  Disk MODIFIED = restore opens the tab dirty with the conflict banner at once. Rejected journals are kept 7 days ("Fichier > Récupérer…").

## 7. Export (P2)
Entry: Ctrl+Shift+E or File > Exporter…; the same dialog serves the query result tab.
```
+ Exporter ------------------------------------------------------+
| Format  ( ) CSV ( ) TSV (•) JSON ( ) JSONL ( ) Parquet ( ) XLSX |
|         ( ) Markdown ( ) SQL INSERT                             |
| Contenu (•) Vue actuelle: 1 204 lignes (filtre + tri), 8 col.   |
|         ( ) Sélection: 40 lignes × 3 col.   ( ) Fichier entier: 4,1 M lignes |
| Options JSON:  Forme [Tableau d'objets v | Tableau de tableaux] |
|                Types [x] nombres/booléens selon types détectés  |
|                Indenter [x]      Valeurs vides [null v]         |
| Fichier [~/data/orders_2026.json    ] [Parcourir…]              |
| Aperçu (5 premières lignes, instantané)                         |
|  [ {"id":1,"nom":"Ana","total":12.5},                           |
|    {"id":2, …                                          ]        |
|  Taille estimée ≈ 214 Mo        [Annuler Esc] [Exporter ⏎]      |
+-----------------------------------------------------------------+
```
Per-format options (preview refreshes on each change, debounced 150 ms, reads <=50 rows only):
| Format | Options (defaults) |
|---|---|
| CSV/TSV | delimiter, quote minimal/always, header [x], EOL, BOM [ ], encoding. "Sans modification" keeps raw bytes (`write_subset`). |
| JSON | shape: array of objects (default) / array of arrays / columns object; typed values from detected `ColType` (Int Float Bool Date Text); empty -> null / "" ; indent. Duplicate headers -> refuse, show rename. |
| JSONL | one object per line, same typing. |
| Parquet | per-column type table: name, detected type -> Parquet type (Int->INT64, Float->DOUBLE, Bool->BOOLEAN, Date->DATE, Text->UTF8, Empty->UTF8), editable dropdown; row group size 128 Mo; compression [zstd v]; a cell failing the type (e.g. "N/A" in Int) -> warning count + choice: "Mettre NULL" / "Forcer Texte" (default) / Annuler. Never silent. |
| XLSX | sheet name (default file stem, max 31 chars, no `[]:*?/\`), header bold [x], freeze header [x], text-force columns that look numeric with leading zeros [x] (default on). Hard limit 1 048 576 rows: if exceeded, offer split in sheets / limit; never truncate silently. |
| Markdown | alignment per column (auto: numbers right, else left), pipe escaping, header [x]; warns >10 000 rows. |
| SQL INSERT | table name (default stem, sanitised), dialect [PostgreSQL / MySQL / SQLite / DuckDB v] (quoting `"x"` vs `` `x` ``), CREATE TABLE from detected types [x], rows per INSERT 1000, empty -> NULL. |
- Scope rule: "Vue actuelle" is the default only when a filter/sort is active, otherwise "Fichier entier". Disabled options show reason in tooltip (Sélection greyed when empty).
- Progress for big export: modal-less. A bottom-right job card (does not cover status bar or grid cells under the cursor):
```
Export JSON  ▓▓▓▓▓░░░░░ 52 %  540 Mo/1,0 Go  310 Mo/s  reste 2 s  [Annuler]
```
  Written to `name.json.part`, renamed on success; Cancel deletes `.part`. Done: toast with [Afficher dans le dossier] [Ouvrir]. Several jobs stack (max 3 visible). Window close with a job running -> guard `job.quit`.
- Keys: `export.title`, `export.scope.view|selection|all`, `export.preview`, `export.estimate`, `export.cancel`, `export.done`.

## 8. Settings: themes and keymap (P2)
Ctrl+, opens a tab "Réglages" (not a modal; a normal tab, so it can sit in split next to a file). Left list: Général, Apparence, Raccourcis, Fichiers, Avancé. Right pane = form. A toggle `Éditer le TOML` shows `~/.config/csvedit/config.toml` in a text pane (same file; the form is the view).
- Live reload: file watched; on valid change the UI updates in <200 ms; invalid TOML -> banner "config.toml ligne 12: valeur inconnue" with the previous config kept; never crashes, never resets.
- Apparence: theme [Sombre / Clair / Contraste élevé / Système]; font size 11-20 (default 13); row height compact/normal/large; cell font mono toggle. Theme cards show a 4-row mini grid. Custom theme = `[theme.custom]` colour keys; the UI shows contrast ratio per text/bg pair; **below 4,5:1 (3:1 large) shows a warning badge, does not block** (owner decides thresholds).
- Raccourcis: table (Action | Raccourci | Contexte | Conflit), search box on top (focus on open), click row -> "Appuyez sur la combinaison…" capture, Esc cancels, Backspace clears, `Réinitialiser`. Conflict: row turns warning colour with text `Conflit avec « Fermer l'onglet »` and [Garder les deux / Remplacer]; a conflict never saves silently. Vim mode toggle `keys.vim` "Mode Vim" (normal/insert; status bar shows NORMAL/INSERT; hjkl, w b, gg G, dd, yy p, u Ctrl+R, / search, `:w` `:q` `:e`). Presets: Défaut, Excel, Vim.
- Fichiers: auto_reload [x], journal retention 7 j, recents max 20, default strictness fixed to STRICT (changing to LENIENT needs the owner's rule: not offered here), default EOL on new files, create `.bak` on save [ ] (default off, atomic rename is enough).
- Defaults keymap (files): Ctrl+O open, Ctrl+S save, Ctrl+Shift+S save as, Ctrl+Shift+E export, Ctrl+W close tab, Ctrl+Tab next tab, Ctrl+\ split, Ctrl+, settings. Cmd replaces Ctrl on macOS.

## 9. Responsiveness and a11y (all)
- Desktop GPU app; verify at 1280x800, 1024x640 (tab bar overflow, dialogs fit with scroll) and 360/375 px width only if a web/touch build exists (then: dialogs become full-screen sheets, tab bar = dropdown, buttons >= 44 px, drop = Open button only). Nothing covers the grid header, tab bar or status bar (banner pushes content; job card sits above status bar and never over the active cell: it moves left if the active cell is under it).
- Keyboard: every action has a menu entry + shortcut + command palette (Ctrl+Shift+P) entry; all dialogs trap focus, Tab/Shift+Tab, Esc; radio groups with arrows; drag and drop has keyboard equivalents (Alt+Shift arrows reorder, "Ouvrir à côté" / "Comparer" / "Joindre" commands).
- Contrast: text #d9dde4 on #14161a = 13:1; muted #8a919e on #14161a ≈ 5.6:1 (ok); muted on #1a1d23 ≈ 5.2:1 (ok); accent button #0d1226 on #6c8cff ≈ 6:1. Measure again after tokens.toml lands (compliance-accessibility-tester).
- Never colour only: dirty = dot + "modifié" name; conflict = icon + text; progress = % text. Min text 12 px; hit targets desktop >= 28 px height.
- Screen reader: tab = "orders.csv, modifié, onglet 2 sur 4"; progress announced every 10 % (polite); banners role=alert; toasts role=status.

## 10. GUI state machine and acceptance tests (full TDD, write first)
State: `App { tabs: Vec<Tab>, active, panes, dialog: Option<Dialog>, jobs: Vec<Job>, banner_per_tab }`; `Tab { file_state, dirty, load: Idle|Indexing{pct}|Ready|Failed, disk: InSync|Changed|Gone, pinned, kind: File|Query }`. Pure reducer `update(state, Event) -> (state, Vec<Effect>)`, no GPU needed; all tests headless.

Open/load
1. `open_single_ok`: Open(path) -> tab added, active, load=Indexing, effect ReadFile; IndexProgress(100) -> Ready.
2. `open_same_file_focuses`: open twice -> 1 tab, active set.
3. `open_unconfirmed_delimiter_shows_dialect_prompt`: no tab until prompt confirmed; Esc -> no tab.
4. `open_utf16_prompt_preselects_encoding`.
5. `open_many_parallel_limit_4`: 10 files -> max 4 Indexing at once, last opened active.
6. `load_cancel_closes_tab_no_guard`; `load_readonly_until_ready`: edit during Indexing rejected.
7. `load_errors_make_tab_readonly_and_show_count`.
8. `first_screen_before_index_done`: Rows(1..N) event makes grid renderable while Indexing.

Drop
9. `drop_one`, `drop_n`, `drop_folder_ignored_with_toast`, `drop_on_tab_hover_400ms_offers_split_compare_join`, `drop_on_tab_release_quick_opens_new_tab`, `drop_esc_cancels`.

Tabs
10. `dirty_dot_after_edit_and_cleared_after_save_or_undo_to_clean`.
11. `close_dirty_shows_guard_default_focus_save`; `close_guard_discard_closes_and_removes_journal`; `close_guard_cancel_keeps`.
12. `quit_multi_dirty_lists_all_checked`.
13. `pin_moves_left_and_hides_close`; `reorder_keyboard`; `mru_switch_order`; `close_active_activates_mru_neighbour`.
14. `split_shares_model`, `split_refused_below_480px`, `query_tab_not_dirty_for_file`.

Save
15. `save_clean_dialect_no_dialog_atomic_effect` (Effect WriteAtomic{temp,rename}).
16. `save_after_set_dialect_opens_dialog_with_original_values`.
17. `save_always_quote_changes_promise_text`.
18. `save_lossy_encoding_blocks_enter_until_ack`.
19. `save_with_errors_shows_errors_dialog_not_write`.
20. `save_cancel_during_write_leaves_original_and_removes_temp`.
21. `save_as_renames_tab_updates_recents_rearms_watcher`.
22. `edits_locked_while_saving`.

Disk changes
23. `clean_changed_auto_reload_true -> reload + toast`; `auto_reload_false -> banner`.
24. `dirty_changed_banner_no_modal`; `reload_confirm_default_cancel`; `keep_mine_then_save_asks_overwrite`; `gone_banner_offers_save_as`.
25. `watcher_debounce_300ms_coalesces`.
26. `journal_append_on_edit`, `journal_removed_on_save_and_clean_close`.
27. `recovery_prompt_on_launch_lists_journals`; `recovery_disk_modified_opens_with_conflict_banner`; `recovery_reject_keeps_7_days`.

Export
28. `export_default_scope_view_when_filter_active_else_all`; `selection_disabled_when_empty`.
29. `export_preview_max_50_rows_debounced`.
30. `parquet_type_map_from_coltype` (Int->INT64...), `parquet_type_violation_forces_choice`.
31. `xlsx_sheet_name_validation` (>31, forbidden chars), `xlsx_over_1048576_rows_offers_split`.
32. `sql_table_name_sanitised`, `sql_dialect_quoting`.
33. `json_duplicate_headers_refused`.
34. `export_writes_part_then_renames`; `export_cancel_removes_part`; `quit_with_job_guards`.

Settings
35. `config_live_reload_applies`; `config_invalid_keeps_previous_with_banner_line_number`.
36. `keymap_conflict_flagged_not_saved_silently`; `keymap_capture_esc_cancels`; `vim_toggle_changes_status_indicator`; `strict_default_not_changeable_in_ui`.
37. `contrast_below_threshold_warns_not_blocks`.

A11y/layout (golden at 1280x800 and 1024x640): `no_overlay_covers_tabbar_statusbar`, `job_card_avoids_active_cell`, `all_dialogs_focus_trap_and_esc`, `tab_accessible_names`.

## Dependencies on other agents
- csv-core-fast: first-screen-then-index API, progress callback, cancel token, safe remap on external change, `ColType` per column (exists), lossy-encoding report on save.
- csv-gui: implements reducer per section 10; mockups for Open/Save/Export dialogs to be made as `design/Files.dc.html` after approval.
- csv-query: export crates (Parquet/XLSX/SQL/Markdown) with the options table above and `write_subset`-style raw copy for CSV.
- compliance-accessibility-tester: contrast values in section 9 to verify.

## Left out (Pareto)
Real screenshots/mockup file (no GUI build yet; ASCII only), touch layouts (no touch build), per-hunk merge in Diff, cloud/remote files, password-protected XLSX, drag of a cell range out as a file.
