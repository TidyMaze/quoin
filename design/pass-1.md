# Pass 1: minimal changes toward the mockups (ui-ux-designer)
Values from design/tokens.toml. Order = impact per effort. Keep everything in the KEEP list (indexing banner, Partiel, cache %, join picker, U+202F, right-aligned numbers, contrast >= 3:1 UI / 4.5:1 text, ASCII glyphs only: use egui_phosphor `ph::` icons, never U+2192 or warning-sign chars).

## 1. Fonts and type scale (fonts.rs, app.rs:116 `App::new`)
- Bundle Inter (OFL, Regular + SemiBold) as Proportional first; IBM Plex Mono (OFL, Regular) as Monospace first. Files in crates/csvedit-gui/assets/fonts/ + OFL txt next to them (as NotoEmoji). Keep fallbacks, emoji and Phosphor after them.
- In `App::new` set `style.text_styles`: Small 11, Body 13, Button 13, Heading 16, Monospace 13 (grid cell = FONT 13, mono, tabular).
- `style.spacing`: item_spacing (8,4) [s3,s2], button_padding (10,4), interact_size.y 28 (density.normal.button), menu_margin 4.
- Do not use large text in menus/tabs: today everything renders at one big mono size.
- Check: `char_w` (grid) is re-measured from the new mono font.

## 2. One row of tabs, not two (app.rs:429 `ui_tabs`, dock.rs, `dock_title`)
- Hide the egui_dock tab bar of the Grid leaf when it holds only the Grid tab (tab bar height 0 in the dock Style for that leaf); show it only when SQL / Errors / panel tabs are docked. The file name then appears once, in `ui_tabs`.
- `ui_tabs` look: height 32 (layout.tab_h), bg_panel. Active = bg_app fill + 2 px accent line on top edge + text `fg`; inactive = `fg_muted`, no frame. Replace the stand-alone "x" button by an icon-only `ph::X` (16 px) shown on the active tab and on hover; modified dot (6 px, `warn`) + word "modifié" (Small 11, fg_muted) before the X. Keep drag-swap and middle click.

## 3. Column header shows the type (grid.rs:143-166)
- HEADER_H 28 -> 36. Line 1: name, Body 13 SemiBold (`header_text`, accent when active). Line 2: type, Small 11, `dim`: texte / entier / décimal / date / booléen (+ "?" suffix if inferred while indexing: label "Partiel" rule stays). Type text is plain, no colour-only meaning.
- Numeric columns: name and type right-aligned like their cells.
- Page-size maths using HEADER_H (`page_rows`, app.rs:585) must follow.

## 4. Status bar with segments (app.rs:481 `ui_status`)
- Height 24 (layout.status_h), bg_panel, 1 px top border `border_subtle`, text Small 12 `dim`, segments separated by ui.separator().
- Badge as a pill (radius 999, padding 8x2): `ph::SHIELD_CHECK` + "STRICT" + "0 erreur"/"N erreurs" in `ok`/`ok_bg`; error = `error`/`error_bg` + `ph::X_CIRCLE`; keep existing Indexing and Lenient variants.
- Add, left to right after the badge: type errors "N erreurs de type" (`warn` + `ph::WARNING`), existing rows x cols (U+202F), dialect, L/C.
- Right side (right_to_left layout): "Index N %" (hidden at 100 % when idle, shown while indexing), "modifié : N cellules" (only if > 0), then agent pill (existing, `info`/`info_bg`).

## 5. Primary vs secondary buttons (theme.rs)
- Add `pub fn primary(ui, label) -> Response`: `egui::Button::new(RichText(label).color(on_accent).strong()).fill(accent)`, no stroke, rounding 6 (radius.md), min height 28. Use for ONE action per dialog/panel: Appliquer, Enregistrer (Settings save bar), Exécuter (SQL), Comparer, Exporter.
- Secondary (all others) = current style: bg_raised + 1 px `border`, `visuals.widgets.*.corner_radius` 6. Disabled-while-indexing keeps `fg_disabled` and no fill change.
- Contrast: on_accent #0d1226 on accent #8fa8ff already passes (tokens contrast list).

## Left out this round
Toolbar/Cmd-K, inspector, formula bar, bottom tabbed panel, two-column Group-by, zebra tuning, density switch.

## 6. Column width fitted to content (added after lead review; before item 5 in order)
- Default width per column = max(header name width, type-line width + 8, widest of the visible page's cells) + 2 * pad_x (8), clamped to [64, 320] px; recomputed on open and when the type changes, not while scrolling (no jitter). A user-resized width always wins and is kept. Numeric columns fit tight (digits + U+202F). Use the 2000-row type sample for a cheap upper bound if the page is not loaded.
- Pass: 8-column demo (orders.csv) shows >= 7 columns in the 900 px window; no header or cell clipped.

## 7. Regression to fix: SQL menu icon
- Menu "SQL" must show `ph::DATABASE` again (was a database glyph; now a double arrow). Likely the new Inter/Plex fonts now answer the codepoint before Phosphor: keep Phosphor first for its private-use range or add it ahead of the text fonts.
