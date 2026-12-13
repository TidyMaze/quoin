# csvedit: global UX (owner: ux-global). Tokens: tokens.toml (checked by check_contrast.py)

Principles: strict by default, never silently fix data; first screen at once; keyboard first; status is never colour alone (colour + icon + word).
UI strings are French; keys are English (`status.strict`), stored in `i18n/fr.toml`, `en.toml` later.

## 1. Window anatomy (min 640x400, default 1280x800)
```
+--------------------------------------------------------------------------------+
| [x] ventes.csv  | clients.tsv *  | + |                       [STRICT v] [Theme] |  tab_h 32
+--------------------------------------------------------------------------------+
| [Ouvrir][Enreg.][Annuler][Rétablir] | [Filtrer][Trier] | [SQL][Diff][Export] | Cmd-K |  toolbar 36
+--------------------------------------------------------------------------------+
| B7 | fx | =valeur de la cellule (éditeur avec complétion)                      |  formula 28
+------------------------------------------------------------+-------------------+
|   | A id | B nom      | C prix  | D date     |             | INSPECTEUR  280   |
| 1 | 1    | Dupont     | 12,50   | 2026-01-02 |             | Cellule / Colonne |
| 2 | 2    | Martin     | 9,00    | 2026-01-03 |             | Type, erreurs,    |
| ...                                                         | dialecte, fichier |
+------------------------------------------------------------+-------------------+
| [SQL] [Erreurs 3] [Diff]   panneau bas (redimensionnable, min 120)              |
+--------------------------------------------------------------------------------+
| (o) STRICT | UTF-8 | , | CRLF | 1 204 332 lignes x 12 | B7 | Index 63 % [====  ] |  status 24
+--------------------------------------------------------------------------------+
```
Rules: nothing overlaps the grid or status bar (panels dock, never float over). Inspector and bottom panel toggle (Cmd-I, Cmd-J), state persisted. Under 900 px width the inspector becomes a bottom-panel tab. Toolbar overflows into a `...` menu (all items also in palette). The mode badge (STRICT/LENIENT) lives in two places: tab strip right (action) and status bar left (always visible).

## 2. Information architecture
- File: ouvrir, récents, enregistrer, enregistrer sous, exporter (CSV, TSV, Parquet, XLSX), fermer.
- Édition: annuler/rétablir, copier/coller, remplir, rechercher/remplacer, insérer/supprimer ligne/colonne.
- Données: trier, filtrer, types de colonnes, dédoublonner, valider.
- Requête: panneau SQL (spec ux-sql), historique.
- Comparer: Diff (spec feature designer).
- Affichage: thème, densité, zoom, volets, figer colonnes.
- Fichier > Dialecte: séparateur, guillemet, encodage, en-tête, mode.
Every item = a command with id (`edit.undo`), label FR, key, enabled-predicate. Menus, toolbar, palette, context menu all read one command registry (single source of truth).

## 3. Command palette (Cmd/Ctrl-K, also Cmd-Shift-P)
```
+--------------------------------------------------+
| > tri|                                           |
| Trier la colonne B croissant          Cmd-Alt-Up |
| Trier la colonne B décroissant                   |
| Aller à la colonne "tri..."           (colonnes) |
| SQL: ORDER BY ...                     (requêtes) |
+--------------------------------------------------+
```
One fuzzy search over: commands, columns (jump), recent files, SQL history, settings. Prefixes: `>` commands only, `@` columns, `:` go to row, `/` search in data, `?` help. Shows key hint, disabled items greyed with reason ("aucune sélection"). Enter runs, Esc closes, focus returns to the grid. Opens under 50 ms (registry in memory).

## 4. Default keymap (Cmd on macOS = Ctrl elsewhere; "Mod")
| Action | Key | Action | Key |
|---|---|---|---|
| Ouvrir | Mod-O | Enregistrer | Mod-S |
| Enregistrer sous | Mod-Shift-S | Fermer l'onglet | Mod-W |
| Onglet suivant/préc. | Ctrl-Tab / Ctrl-Shift-Tab | Palette | Mod-K |
| Annuler / Rétablir | Mod-Z / Mod-Shift-Z (Ctrl-Y win) | Couper/Copier/Coller | Mod-X/C/V |
| Tout sélectionner | Mod-A | Rechercher / Remplacer | Mod-F / Mod-H |
| Suivant / précédent | Mod-G / Mod-Shift-G | Aller à | Mod-L |
| Éditer la cellule | F2 or Enter | Valider, descendre | Enter |
| Valider, droite | Tab | Annuler l'édition | Esc |
| Remplir bas / droite | Mod-D / Mod-R | Effacer le contenu | Delete |
| Sélectionner ligne / colonne | Shift-Space / Ctrl-Space | Étendre | Shift-flèches |
| Début/fin de données | Mod-flèches | A1 / dernière cellule | Mod-Home / Mod-End |
| Page | PageUp/PageDown | Insérer ligne/col | Mod-Shift-+ |
| Supprimer ligne/col | Mod-Backspace | Panneau SQL | Mod-J then S, or Mod-Enter in it runs |
| Inspecteur | Mod-I | Basculer STRICT/LENIENT | Mod-Shift-L (confirm dialog) |
| Zoom + / - / 100 % | Mod-= / Mod-- / Mod-0 | Plein écran | Ctrl-Mod-F |
| Aide raccourcis | F1 or ? (grid) | Compléter | Tab or Enter on suggestion, Ctrl-Space opens |
Conflict table (resolved):
| Conflict | Resolution |
|---|---|
| Mod-minus delete row/col vs zoom out | Delete = Mod-Backspace; zoom out = Mod-minus |
| Enter: commit vs accept suggestion | Popup open: Enter accepts; popup closed: commits. Esc closes popup first, then cancels edit |
| Tab: next cell vs accept suggestion | Popup open: Tab accepts; else next cell |
| Mod-Z in cell editor vs grid | Inside editor = text undo; Esc then Mod-Z = data undo (one history, status shows "Annuler: ...") |
| Mod-K vs vim | Palette wins in both modes |
| Mod-G macOS find-next vs Excel go to | Mod-G = find next (macOS), go to = Mod-L |
Vim mode (opt-in, Réglages > Clavier, off by default; badge `VIM N/I/V` in status bar): h j k l move, w b word, gg G ends, 0 $ row ends, i/a/Enter edit, Esc normal, v visual select, y/p yank/paste, dd delete row, u / Ctrl-R undo/redo, / search, : command line = palette. Arrow keys still work. All keys remappable (`keymap.toml`, user overrides; conflict detected at load, shown in Réglages).
Gamepad: not supported (desktop). Touch: out of scope v1 (min target 44 px token exists for later; trackpad gestures: pinch zoom, two-finger scroll).

## 5. STRICT / LENIENT (signature element)
Always visible: badge in status bar + tab strip. Shape + colour + word:
- STRICT: shield-check icon, green (`strict`), "STRICT".
- LENIENT: warning triangle, amber (`lenient`), "TOLÉRANT", plus a 2 px amber top border on the tab so it is seen peripherally.
```
[ (✓) STRICT ]  [ (!) TOLÉRANT ]
```
Behaviour: file opens STRICT. A problem (ambiguous delimiter, UTF-16, ragged rows, bad quote) never auto-repairs: it opens the **problem screen** (see Errors mockup) with the exact error, byte offset, and choices: "Corriger le réglage" (e.g. confirm delimiter `;`) or "Ouvrir en mode tolérant". Switching to LENIENT requires a confirm dialog naming each tolerance enabled (`Allow` fields as checkboxes, off by default) and is per file, never global. In LENIENT every touched/repaired cell gets a visible marker (amber corner + inspector line "réparé: ...") and the status bar shows the count ("14 réparations"); save asks whether to write repaired or original bytes (default original). Returning to STRICT re-validates and lists what would fail.

## 6. Themes and density
Dark (default, follows OS), light, auto. Tokens only; no hard-coded colours. High-contrast variant = border and fg_muted raised to fg (v2). Density compact/normal/comfortable (tokens `density`), switch in palette ("Densité: compacte"); zoom 50-300 % independent. Grid font mono 13 px, tabular numerals, numbers right-aligned, text left, header sticky, row numbers sticky.

## 7. Accessibility
- Keyboard-only: every command has a palette entry; F6 / Shift-F6 cycles regions (tabs, toolbar, formula, grid, inspector, bottom panel, status); Tab inside a region moves between controls; grid is one tab stop with arrow navigation (roving). Focus ring 2 px `accent`, never removed. No keyboard traps; Esc returns to grid.
- Screen reader: the GPU grid is mirrored by an accessibility tree (AccessKit): role `grid`, `rowcount`/`colcount` = real totals (virtualised), only visible rows +/- 2 materialised as `row`/`gridcell` with `rowindex`, `colindex`, column header as name. Label of focused cell: "B7, Prix, 12,50, ligne 7 sur 1 204 332". Edits, errors and progress announced via polite live region ("Index 63 %", 1 per 5 s max); errors assertive. Mode badge label: "Mode strict, aucune correction automatique".
- Reduced motion (OS flag + setting): all motion tokens 0, no smooth scroll, progress shown as text %.
- Colour-blind safe: every status = icon shape (circle-x error, triangle warning, circle-i info, shield strict) + word; diff = marker +/-/~ plus colour; palette checked >= 4.5:1 both themes by `check_contrast.py`.
- Targets: desktop min 24x24 px (compact), default 28; text min 11 px, body 13 px; UI zoom to 300 %. Never convey by hover only.

## 8. Empty / first run
```
+--------------------------------------------+
|        csvedit                             |
|  Déposez un fichier ici ou                 |
|  [Ouvrir un fichier...]  Mod-O             |
|  Récents: ventes.csv  clients.tsv          |
|  Mode strict: rien n'est corrigé en silence|
|  [Nouveau tableau]  [Coller depuis presse] |
+--------------------------------------------+
```
First run adds one dismissible line explaining STRICT and Mod-K. No tour, no modal.

## 9. Drag and drop
Whole window is a drop target; overlay border `accent` 2 px + "Déposer pour ouvrir" (overlay only a border and label at the edge, grid still visible). One file = new tab; several = one tab each (max 10, then ask); drop on an existing grid with a CSV = still opens (never imports silently into current data). Unsupported type: toast error "Type non pris en charge" with key `drop.unsupported`.

## 10. Large-file loading
1. Window + tab appear immediately; first screen (about 60 rows) renders from mmap as soon as the first block is parsed, target < 100 ms.
2. Status bar: "Index 63 %" + determinate bar + cancel (Esc in bar). Row count shows "~1,2 M lignes (estimation)" with `~` until exact; scrollbar thumb approximate then settles (no jump of the selected cell).
3. Until indexed, allowed: scroll, select, copy. Deferred (disabled with reason tooltip "index en cours"): sort, filter, SQL, save, jump to last row. Edit allowed on indexed region.
4. Done: bar disappears, "1 204 332 lignes" exact, polite announcement. Failure: bar becomes error chip, click opens Erreurs panel.

## 11. Error and status language
Format: what happened, where, what to do. No jargon, no blame. Keys English, text French.
| Key | FR |
|---|---|
| status.strict | STRICT |
| status.lenient | TOLÉRANT |
| error.delimiter_unconfirmed | Séparateur non confirmé: « ; » proposé. Confirmez-le pour ouvrir. |
| error.utf16_bom | Fichier UTF-16 détecté. Choisissez l'encodage pour l'ouvrir. |
| error.ragged_row | Ligne 482: 9 colonnes au lieu de 12. |
| error.bad_quote | Guillemet non fermé ligne 90 (octet 5 120). |
| action.open_lenient | Ouvrir en mode tolérant |
| action.fix_setting | Corriger le réglage |
| load.indexing | Index {pct} % |
| load.rows_estimate | ~{n} lignes (estimation) |
| save.written_original | Enregistré tel quel (aucune réparation écrite). |
| save.unsaved | Modifications non enregistrées |
| drop.hint | Déposer pour ouvrir |
Toasts: auto-dismiss 6 s except errors (stay until closed); never block the grid; all reachable in the Erreurs panel log.

## 12. Hand-offs
- platform-programmer: command registry as single source; AccessKit tree; F6 region cycle; keymap.toml override loader with conflict check; tokens.toml loaded at build into a Rust const table.
- ui-cinematic-artist: icons shield-check, triangle, circle-x, circle-i at 16 px, 1.5 px stroke; same shape set in light/dark.
- Feature designers: use tokens by name, add feature commands to the registry with ids and keys (check conflicts table), STRICT badge visible in your wireframes.

Not done: screenshot of mockup render, high-contrast theme, touch layouts, vim-mode details beyond table, i18n files.

## 13. Key registry notes (v1.1)
Ctrl+G is not free: Mod-G = find next. Mod-Shift-L = mode toggle (reserved). Free for features: F8, Alt-arrows (move row/col), Ctrl-Alt-Z (history), Mod-Shift-D. Mod-D/R = fill (as grid spec).
Registered (v1.2): Mod-Alt-E select equal values (grid); Mod-Alt-. AI kill switch; Mod-Shift-M errors panel; F8/Shift-F8 next/prev error; Alt-F8 next error in column; Mod-Alt-G group-by; Mod-Alt-V pivot; Mod-Alt-I focus AI prompt; Mod-Shift-E export; Mod-\ split; Mod-, settings; Mod-Alt-R recents; Mod-Alt-P pin tab. See consistency.md.
Chart colours: tokens `chart_1..8` (Okabe-Ito; light theme darkened), plus marker shapes.
