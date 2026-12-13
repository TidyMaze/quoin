# Consistency pass (ux-global). Authority: tokens.toml + global.md. Spec files were not edited.
Names: key = global.md "Mod" (Cmd on macOS, Ctrl elsewhere). Write `Mod-...` in specs, not Cmd/Ctrl.

## Cross-spec key decisions (all specs apply)
| Key | Owner / meaning | Moves |
|---|---|---|
| F8 / Shift-F8 | next/prev error anywhere (strict) | types-stats F8 -> Alt-F8 (error in current column); drop Ctrl-F8 (macOS system key); ai F8 (focus prompt) -> Mod-Alt-I |
| Mod-Alt-E | grid: select equal values in column. Checked free in global + 7 specs, added to registry | none |
| Mod-Alt-. | ai: kill switch. Free, added to registry | none |
| Mod-Shift-M | strict: toggle errors panel. Free, added | none |
| Mod-Shift-L | STRICT/LENIENT toggle (reserved) | search header filter Cmd-Shift-L -> Alt-Down only (+ palette "Filtrer") ; grid Ctrl+Shift+L -> Mod-Alt-E (done) |
| Mod-G / Mod-Shift-G | find next / prev | types-stats Ctrl+Shift+G (group-by) -> Mod-Alt-G ; grid Ctrl+G -> Mod-L go to |
| Mod-Shift-P | palette alias | types-stats pivot Ctrl+Shift+P -> Mod-Alt-V |
| Mod-I | inspector | types-stats Ctrl+I ok (use Mod); ai already ok |
| Mod-J | bottom panel | sql-join Ctrl+J (accept 1st item) -> remove, keep Alt-/ |
| F3 / Shift-F3 | alias of find next/prev in grid | sql-join diff F3 -> remove, keep `]` / `[` (diff tab only) |
| Ctrl-Space | completion in text editors; select column in grid | scoped by focus, both keep; macOS: grid select column also Ctrl-Space (documented limitation, Mod-Space free for none) |
| Mod-Shift-E | export (files) | types-stats uses Ctrl+Shift+E in its list: check it is the same export, else drop |

## grid.md
- Hex `#6c8cff` accent -> `accent`; sel `#243049` -> `accent_bg`; active bg `#1b2338` -> `info_bg` (or `bg_hover`); grid lines `#232730` -> `border_subtle` (decor only); ok `#5fd4a0` -> `strict`.
- Row 28 / header 32 -> `density.normal.row` 24 (compact 20, comfortable 32); header = row + 8. Cell h-padding `pad_x` 8.
- Keys: Ctrl+G -> Mod-L (go to; Mod-G = find next); Ctrl+Shift+L -> Mod-Alt-E; the rest (Mod-D/R, Alt+arrows, Ctrl+Alt+Z, Ctrl+Shift+D, F8 owner is strict) no conflict. Write Mod, not Ctrl.
- Banner, toast, dialog, listbox: use [component.*] tokens.

## strict.md
- `#3a1d22` -> `error_bg`; `#ff6b6b` underline -> `error` (#ff9a9a dark / #8a1c1c light); `#ff8f8f` text -> `error`; accent `#6c8cff` -> `accent`. A24 contrast test: use check_contrast.py pairs error/bg_app, error/error_bg.
- Wording: status label `LENIENT(a,b)` verbatim (strict.md L9, L128) vs global `TOLÉRANT`. Decision: badge shows `TOLÉRANT` (key status.lenient) + chip `(a,b)`; the technical string `LENIENT(a,b)` stays in tooltip, CLI and logs. Replace the 7 `LENIENT` UI mentions accordingly. Shield/triangle icon + colour from global section 5.
- Keys: F8 owner (keep); Ctrl+Shift+M -> Mod-Shift-M; Ctrl+S -> Mod-S.

## search.md
- Header palette line: accent `#6c8cff` -> `accent`; ok `#5fd4a0` -> `strict`; line `#2a2e36` -> `border_subtle` for decor, `border` for any control outline.
- Keys: Cmd-Shift-L (filter) -> Alt-Down (+ palette); Cmd-Opt-F = replace alias OK; Cmd-L go to (matches); Cmd-G/Cmd-Shift-G match; write `Mod-`. F1..F19 in tables are test ids, not keys (no conflict).

## types-stats.md
- `#6b2c33` -> `error_bg`; `#ff8f8f` -> `error`. Inspector 260 px -> `layout.inspector_w` 280. Type-error colours: add icon, not colour alone.
- Keys: see table (F8, Ctrl+F8, Ctrl+Shift+G, Ctrl+Shift+P, Ctrl+Shift+E). Ctrl+Enter / Ctrl+Shift+Enter ok (context: group-by builder).
- Charts: use chart_1..chart_8 (+ marker shapes), never ad-hoc hex.

## sql-join.md
- Hex: no unknown values (all in tokens). Verify names used are token names, not literals.
- Keys: Ctrl+J remove; F3 in diff remove; Mod-Enter run = ok; Ctrl+Space / Ctrl+Shift+Space ok; Esc cancel ok. Completion: Enter/Tab accept only on highlighted item, matches global section 4 (popup open: Enter/Tab accept, Esc closes popup first).

## files.md
- `#6c8cff` -> `accent`; muted `#8a919e` -> `fg_muted` (#aab1bd); text `#d9dde4` -> `fg` (#e6e9ee). Re-state the L181 contrast figures from check_contrast.py (new values higher).
- Keys: Ctrl+O/S/Shift+S/W/Tab/Shift+Tab/Ctrl+, ok as Mod-; Ctrl+Shift+E export = Mod-Shift-E ok; Ctrl+Shift+O reopen closed tab, Ctrl+Alt+R recents, Ctrl+Alt+P pin, Ctrl+\ split, Ctrl+1..9, Ctrl+PgUp/PgDn: free, registered. Ctrl+Shift+P palette = alias ok. Settings tab "Raccourcis" uses the conflict check from global section 4.
- Drop-zone, toasts: global section 9 wording ("Déposer pour ouvrir", key drop.hint).

## ai.md
- No hex: ok. Use `accent` / `info` for AI chip, never a new colour; AI-origin must carry an icon + word "IA".
- Keys: F8 -> Mod-Alt-I (focus AI prompt); Mod-Alt-. kill switch kept; Mod-I inspector, Mod-K palette ok; Cmd+Enter accept = Mod-Enter in SQL context only.
