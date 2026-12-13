# STRICT mode, validation and repair: UX spec (v1, ux-strict, 2026-12-13)

Refs: API.md (ErrorKind, Allow, Repair), design/Errors.dc.html (visual base: bad cell `#3a1d22` + 2px `#ff6b6b` underline, accent `#6c8cff`). Tokens: use names from design/tokens.toml when it lands; hex here are the mockup values (not yet checked against tokens.toml, which did not exist at writing).
Pareto order: P1 banner + panel + marks + save refusal; P2 repair preview flow (PadRagged, FixQuotes, NormalizeEol); P3 delimiter/encoding dialog; P4 lenient switch; P5 streamed validation; P6 minimap polish, filter.

## 1. Principles (owner decisions turned into rules)
1. The file always opens. With errors: read-only, banner, panel. Nothing is fixed silently.
2. Every repair = preview diff -> Apply -> one undo step (except Accept*, see 6.4).
3. Mode label is in the status bar at all times and never hidden: `STRICT` or `LENIENT(a,b)` (from `mode_label()`), plus `LECTURE SEULE` while `is_read_only()`.
4. Delimiter is never guessed: propose + confirm. Encoding UTF-16: explicit action.
5. Every error shows `LIGNE:COL`, byte offset, class, a plain sentence, and the RFC rule.

## 2. Layout (1280x800 reference; panel docks bottom, 220 px, resizable; at <900 px width it becomes a full-height sheet)
```
+--------------------------------------------------------------------------+
| tabs                                  [Enregistrer (off)] [Annuler] [Réparer…] |
+--------------------------------------------------------------------------+
| ! Lecture seule : 5 erreurs strictes. Rien n'a été corrigé en silence.   |  banner (40px, not dismissible)
|   Enregistrement refusé tant qu'une erreur reste.  [Voir les erreurs] [Réparer…] |
+----------------------------------------------------------------------+---+
| #  order_id  customer      amount   comment                         |▒  | scrollbar + minimap
| 2  A-1002    jon "JK" k    64.00    stray   <- red underline cell    |▒  | ticks = error rows
| 5  A-1005    nora.b        [  ]     [  ]    <- ragged: missing cells |   |
+----------------------------------------------------------------------+---+
| Erreurs 5 | Tout 5  Guillemets 2  Lignes 1  Fin de ligne 1  En-tête 0 | filtre: [____]  |
| 2:12  stray_quote   Guillemet dans un champ non protégé   octet 61  [Aller] [Réparer…] |
| 5:1   ragged        3 champs trouvés, 5 attendus          octet 118 [Aller] [Réparer…] |
+--------------------------------------------------------------------------+
| STRICT  ✕ 5 erreurs · LECTURE SEULE | , · UTF-8 · LF/CRLF mélangés | 9 lignes × 4 |
+--------------------------------------------------------------------------+
```
Banner never covers grid: it takes layout height (grid shrinks). The status bar is the only place the mode lives permanently; the banner is contextual. Colour is never the only cue: errors also carry a glyph (`✕`) and text.

## 3. Error panel
- Groups (collapsible, header = class label + count), order of severity: Encodage (Utf16Bom, InvalidUtf8, EncodingMismatch) > Guillemets (UnterminatedQuote, StrayQuote, TextAfterQuote) > Structure (Ragged, MixedEol) > En-tête (DuplicateHeader, EmptyHeader). Chips on top filter by class; text filter matches message/position.
- Row: `LINE:COL`, class chip, message, `octet N`, buttons Aller / Réparer…. Monospace for position.
- Count rule: `error_count()` is the truth; list holds first 1000. Footer when truncated: `1000 affichées sur 48 213` and the repair preview (section 6) works on all, not just listed.
- Keyboard: `F8` / `Shift+F8` next/prev error anywhere (grid or panel), `Ctrl+Shift+M` toggle panel, in panel `Up/Down` select, `Enter` jump (focus returns to grid at the cell, grid scrolls to centre it), `R` open repair for the selected class, `/` focus filter, `Esc` back to grid. Touch: rows 44 px min height, Aller = tap on the row, Réparer… = 44 px button; swipe not required.
- Jump: selects the cell (row,field) of the error; for UnterminatedQuote the cell of the opening quote; for ragged the first missing/extra field; MixedEol the line-end position (row's last cell).
- Screen reader: panel is a list, each row `Erreur 2 sur 5, ligne 2 colonne 12, guillemet parasite`; count changes announced politely.

## 4. In-grid marks and minimap
- Bad cell: bg `#3a1d22` + 2px bottom `#ff6b6b` (mockup). Ragged: missing fields drawn as empty hatched cells, extra fields beyond header with a red left rule. Header errors (duplicate/empty): the header cell marked. MixedEol: small `⏎` glyph at row end with tooltip. Encoding errors: no cell mark, banner only (file level).
- Tooltip on hover/focus/long-press: class label + sentence (section 8).
- Scrollbar minimap: 8 px strip beside the vertical scrollbar, one 2 px tick per error row (clustered by pixel), current error brighter. Click a tick = jump. Works while streaming (ticks appear as found).
- Read-only editing attempt (typing in a cell): no silent drop. Brief inline toast at the cell: `Lecture seule : corrigez ou réparez d'abord` with [Réparer…]. Toast 4 s, not blocking.

## 5. Save refusal
- `Enregistrer` stays visible, disabled look (opacity .45) but focusable and clickable: click or Ctrl+S opens a small dialog, not a silent no-op:
```
 Enregistrement refusé
 5 erreurs strictes subsistent. Rien n'est écrit sur le disque.
 [Voir les erreurs]  [Réparer…]  [Enregistrer une copie réparée…]  [Annuler]
```
"Copie réparée" = open the repair flow ending in save-as; original untouched. After all errors resolved the button becomes primary again.

## 6. Repair flows
Entry: banner [Réparer…], panel row [Réparer…], toolbar [Réparer…], `R`. Opens the **Repair sheet** (modal, 720x520, Esc cancels, focus trapped, first focus = class list).
```
+- Réparer · guillemet parasite (2 erreurs) ----------------------------+
| Classe: (•) Guillemets parasites 2   ( ) Lignes irrégulières 1  …     |
| Pourquoi : RFC 4180 §2.5 : un champ non protégé ne contient pas de " |
| Proposition : doubler le guillemet ("" ) et protéger le champ.        |
| Aperçu (2 modifications)         avant                  après         |
|  L2:12   jon "JK" k             "jon ""JK"" k"                         |
|  L9:3    5" pipe                "5"" pipe"                             |
| [ ] Appliquer seulement la sélection (par défaut: toutes de la classe)|
|                      [Annuler]            [Appliquer et annuler possible] |
+-----------------------------------------------------------------------+
```
6.1 Rules: one class per application; preview always shown, side by side, max 200 rows virtualized, each row individually uncheckable; Apply disabled until preview is computed; result = one undo step (`repair()` return value shown: `2 corrigées`, toast with [Annuler]). No "Tout réparer" button without preview; a "Tout réparer" entry only chains the class previews one after another (each needs Apply).
6.2 Per class (action, RFC rule, plain sentence):
| Class | Action | Rule cited |
|---|---|---|
| StrayQuote, TextAfterQuote | FixQuotes: double the quote / quote the field | RFC 4180 §2.5-2.7 |
| UnterminatedQuote | FixQuotes needs a choice (radio): close at end of that line / close at end of file / ouvrir en copie sans réparer. No default selected, since swallowing to EOF is the parser's reading, not a fix | §2.6-2.7 |
| Ragged | PadRagged: add empty fields (short rows); long rows: no auto-fix, propose "Voir la ligne" only (data would be lost) | §2.4 (même nombre de champs) |
| MixedEol | NormalizeEol: radio LF / CRLF, default = majority from `eol_counts()` shown as `LF 9 812 · CRLF 3` | §2.1 |
| DuplicateHeader, EmptyHeader | RenameHeaders: preview `nom` -> `nom_2`, `` -> `colonne_3`; each new name editable inline | §2.3 (en-tête, noms distincts: convention du projet) |
| InvalidUtf8, EncodingMismatch | AcceptLossy / AcceptEncoding (6.4), no data rewrite | n/a |
| Utf16Bom | dialog 7, `Utiliser UTF-16` | n/a |
6.3 Not repairable by tool: Ragged long rows and UnterminatedQuote when user declines: stay as errors; user edits nothing (read-only), so the escape is "Ouvrir en mode indulgent…" (section 9) or fix in another tool. Say so in plain text, no dead end.
6.4 Accept* (AcceptLossy, AcceptEncoding): a mode flag on the tab, one undo step (owner/lead decision: nothing irreversible). Sheet asks a checkbox `J'ai compris : des octets seront lus de façon approximative` before Apply. Result: label `LENIENT(lossy)` / `LENIENT(encoding)`; switching back to STRICT (section 9) revalidates and shows the errors again.

## 7. Delimiter / encoding / dialect confirmation dialog
Triggered by `OpenError::DelimiterUnconfirmed{proposed}` (file does not open until confirmed: the only case where it does not open, since no table exists) and by `Utf16Bom` (opens read-only with the same dialog offered).
```
+- Ouvrir « export.txt » : confirmer le format ----------------------+
| Séparateur   ( ) , virgule  (•) ; point-virgule (proposé)  ( ) TAB  |
|              ( ) | barre     ( ) autre: [_]                         |
| Guillemet    ["]     Encodage [UTF-8 ▾]   En-tête [x] 1re ligne     |
| Aperçu (5 premières lignes avec ce séparateur, colonnes alignées)   |
|  id   nom       montant                                             |
|  1    Amélie    19,90                                               |
| « ; » donne 3 colonnes sur 100 % des 200 premières lignes ; « , »  |
| en donne 1.  (indice, pas une certitude)                            |
|                         [Annuler]                [Ouvrir avec ;]    |
+---------------------------------------------------------------------+
```
- Proposal preselected but dialog always shown, default button = proposal, Enter confirms (keyboard path 1 key). Preview re-renders on each change (debounced 150 ms, first 200 lines). Never remembered silently; optional checkbox `Retenir pour ce fichier` (stored per path).
- UTF-16: text `Fichier UTF-16 (BOM détecté). Le mode strict n'ouvre que l'UTF-8.` Buttons `Utiliser UTF-16 (LE|BE)` (sets `encoding`) and `Annuler`. No "ignorer".
- CLI parity: `csvedit validate` prints the same hint; GUI string keys shared.

## 8. Copy (FR, key EN). Keys `strict.<key>`
| key | FR |
|---|---|
| banner.readonly | Lecture seule : {n} erreurs strictes dans ce fichier. Rien n'a été corrigé en silence. |
| banner.save | L'enregistrement est refusé tant qu'une erreur reste ou qu'une réparation n'est pas choisie. |
| class.stray_quote | Guillemet parasite : un champ non protégé contient un guillemet ("). RFC 4180 §2.5 |
| class.text_after_quote | Texte après guillemet fermant : un champ protégé se termine à son guillemet fermant. RFC 4180 §2.6-2.7 |
| class.unterminated_quote | Guillemet jamais fermé : le champ avale le reste du fichier. RFC 4180 §2.6 |
| class.mixed_eol | Fins de ligne mélangées : {a} et {b} dans le même fichier. RFC 4180 §2.1 |
| class.invalid_utf8 | Octets non valides en UTF-8 à l'octet {off}. |
| class.encoding_mismatch | L'encodage déclaré ne correspond pas au contenu. |
| class.utf16_bom | Fichier UTF-16 (BOM). Choisissez « Utiliser UTF-16 » pour l'ouvrir. |
| class.ragged | Ligne irrégulière : {found} champs trouvés, {expected} attendus. RFC 4180 §2.4 |
| class.duplicate_header | Nom d'en-tête en double : « {name} » (colonnes {a} et {b}). |
| class.empty_header | Nom d'en-tête vide à la colonne {c}. |
| pos | Ligne {l}, colonne {c} · octet {o} |
| toast.readonly | Lecture seule : corrigez ou réparez d'abord. |
| save.refused | Enregistrement refusé : {n} erreurs subsistent. Rien n'est écrit. |
| repair.applied | {n} corrigées. Annuler |
| mode.strict | STRICT |
| mode.lenient | INDULGENT({features}) |
| delim.proposed | Séparateur proposé : « {d} ». À confirmer. |
| stream.progress | {n} erreurs jusqu'ici · analyse {pct} % |
| stream.done | Analyse terminée : {n} erreurs. |
Status bar mode label: show core `mode_label()` verbatim `STRICT` / `LENIENT(a,b)` even in French UI (it is a technical label shared with the CLI); the tooltip translates: `Mode indulgent : ragged, lossy`.

## 9. Mode switching (strict -> lenient)
- Status-bar mode chip is a button (also menu `Fichier > Mode`). Opens a popover with one checkbox per `Allow` flag, each with a one-line risk (`ragged` : lignes de longueurs différentes acceptées ; `stray_quotes`, `text_after_quote`, `unterminated`, `mixed_eol`, `lossy`, `encoding`, `header_names`). Default all off. Preset button `Tout indulgent` (= `Allow::all()`) needs one extra confirmation.
- Applying re-opens/revalidates (`revalidate()`): errors of allowed classes disappear from the list; counts update; the tab shows a pill `INDULGENT(2)`. Mode is per tab, never global, never persisted as default (strict stays the default for every new file).
- Each switch to a looser mode is logged in the status tooltip only; no nagging after confirmation. Returning to strict: same popover, unchecking everything (revalidates; errors can reappear and the file becomes read-only again).

## 10. Large file (1 GB) while the index builds
- File shows immediately (first screen as soon as available); read-only is assumed until validation ends (`Validation en cours…` replaces the green state), so edit/save are disabled with reason: `Analyse en cours`.
- Status bar: `STRICT · analyse 37 % · 1 204 erreurs jusqu'ici` (updates at most 4/s, tabular digits so it doesn't jitter). Banner changes to info tone (not red) until the first error is found; first error => red banner appears (no layout jump: banner slot reserved).
- Panel streams rows in (appended, selection stays, no auto-scroll); counts per class live. List capped at 1000 rows, count continues. Minimap ticks appear as found; unscanned zone drawn lighter with a hatched tail.
- Cancel analysis: `Esc` in progress popover; file stays read-only with `analyse partielle` label; save disabled.
- Finish: toast `Analyse terminée : 0 erreur` and edits unlock (zero errors) or stay locked with the banner. Note API.md says core currently parses the whole file at open (no streaming): spec is the target, GUI shows a plain spinner until streaming exists.

## 11. Acceptance tests (GUI state machine, headless; state names are the contract)
States: `Opening, DelimiterDialog, Validating, Clean, ErrorsReadOnly, Repairing(class), RepairPreview(class), Lenient(flags), SaveRefused`. Events: open, confirmDelimiter, errorsFound(n), validationDone, jump(i), edit, save, openRepair(class), preview, apply, cancel, undo, setAllow(flags).
| # | Given / When / Then |
|---|---|
| A1 | open valid file -> Clean; mode label `STRICT`; Enregistrer enabled |
| A2 | open file with 5 errors -> ErrorsReadOnly; banner shown; panel count 5; status `STRICT ✕ 5 erreurs · LECTURE SEULE`; grid still shows data |
| A3 | edit in ErrorsReadOnly -> state unchanged, toast `toast.readonly`, no model change (`EditError::ReadOnly`) |
| A4 | save in ErrorsReadOnly -> SaveRefused dialog; file on disk byte-identical; `SaveError::Errors` |
| A5 | no delimiter, unknown ext -> DelimiterDialog with proposal preselected; no table until confirm; Cancel -> no tab; Enter -> opens with proposed delimiter |
| A6 | strict never auto-picks: assert `DelimiterUnconfirmed` always produces the dialog, never a silent open |
| A7 | Utf16Bom -> dialog with `Utiliser UTF-16`; confirm -> encoding set, re-validate, errors recomputed |
| A8 | empty file -> Clean (0 errors); blank line in 3-col file -> Ragged error only (not a distinct "blank line" error) |
| A9 | jump(i) selects cell (row,field) of error i and scrolls it into view; focus on grid; F8 cycles with wrap; Shift+F8 reverse |
| A10 | filter chip class=ragged -> list only ragged, chip count unchanged; filter text matches `5:1` |
| A11 | openRepair(ragged) -> RepairPreview shows N rows = ragged count; Apply disabled until preview ready; Cancel leaves model untouched |
| A12 | apply PadRagged -> errors of class gone, count decrements by fixed; ONE undo restores errors and read-only |
| A13 | unchecking a preview row excludes it: after apply that error remains |
| A14 | UnterminatedQuote repair has no preselected radio; Apply disabled until a choice |
| A15 | AcceptLossy requires `J'ai compris`; label `LENIENT(lossy)`; one undo reverts it; strict popover returns to STRICT, revalidates, errors reappear |
| A16 | setAllow({ragged}) -> ragged errors vanish; label `LENIENT(ragged)`; other classes still errors, still read-only if any remain |
| A17 | mode label visible in status bar in every state (Clean, ErrorsReadOnly, Repairing, SaveRefused, Validating) |
| A18 | after all errors fixed -> Clean; Enregistrer enabled; save writes; `error_count()==0` |
| A19 | 1 GB stream: Validating shows `n erreurs jusqu'ici` monotonic non-decreasing; edit/save disabled; first error flips banner; done -> final count equals `error_count()` |
| A20 | error list truncated at 1000 with total from `error_count()` shown |
| A21 | duplicate/empty header -> errors; RenameHeaders preview shows proposed names editable; apply -> renamed, one undo |
| A22 | every message key in section 8 exists in FR and EN tables (no missing key); positions render `LIGNE:COL` and byte offset |
| A23 | layouts 360, 375, 1280 px: banner + panel do not cover the grid's first row or the status bar; every button reachable by Tab and 44 px touch target (screenshot proof to attach once GUI exists) |
| A24 | contrast: error text `#ff8f8f` on panel bg and `#ff6b6b` underline vs `#3a1d22`: measure >= 4.5:1 text, 3:1 graphics; a failure is reported, threshold never loosened |

## 12. Decisions from lead and open points
- `duplicate_key` is not a strict error: it is an optional user-declared "key column must be unique" constraint (ux-types owns it), shown in the same panel with a distinct `contrainte` tag, outside the strict default list and counts.
- Accept* is reversible (see 6.4). Streamed validation: csv-core-fast is building it; section 10 is the target, GUI codes to the API when it lands.
- Per-file "Retenir le séparateur" storage: owner/platform choice.
- Not done: tokens.toml pass (replace hex with tokens when it exists), measured contrast, screenshots.
