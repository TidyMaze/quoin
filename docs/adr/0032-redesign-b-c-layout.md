# 0032. Redesign B + C: calm document look on an editor layout

- Status: Proposed (tokens done; layout in progress, T39)
- Date: 2026-12-16
- Deciders: owner (choice of B + C), gui (layout details below)

## Context

The owner chose redesign B + C (design/redesign/README.md): a calm document look on a code-editor layout. Mockups: design/redesign/Hybrid.dc.html (light) and HybridDark.dc.html (dark). The app today is a grid with a toolbar, an inspector and dockable panels (egui_dock, `dock.rs`) under the grid.

## Decision

Colours (design/tokens.toml v2)
- Every colour the mockups use is a token, light and dark: backgrounds (app, side bar/status bar `bg_panel`, `bg_hover`, `bg_chip`, `bg_bottom`), text (`fg`, `fg_muted`), `accent`, status pills (`strict`, `warning`/`lenient`, `info`, `error` with their `_bg`), `error_line` (wavy underline), SQL syntax (`syntax_*`). check_contrast.py passes unchanged; new pairs were added for the new tokens, none removed.
- Departures, each because a contrast pair failed or the mockup has no such colour: light `bg_hover` #eceae7 instead of #e8e7e3 (`fg_muted` on it was 4.38:1); dark `on_accent` #191919 (white on the dark accent #4a9eff is 2.8:1), so the mockup's white-on-blue Run button uses new tokens `accent_strong` #2f6fd0 / `on_accent_strong` #fff (4.88:1); `border` (3:1 boundary) #8a8884 light / #73726e dark, since the mockups only draw decorative lines (`border_subtle`); dark `bg_raised` #252525; chart colours kept from v1.

Layout (tokens.toml [layout] v2)
- Left side bar, 240 px, `bg_panel`: app mark and ⌘K, the folder's files (30 px rows, open file in `bg_hover` with an accent icon), then the open file's columns (26 px rows: type icon, name, type word in `fg_muted`). The existing inspector content moves under the columns list; no feature is removed.
- File tabs (34 px) on top of the main area, one per open file, the active tab joined to the page.
- File header: file name as a 24 px bold title, chips 24 px high (Strict with check icon, `encoding · delimiter · line ends`, row count), then Filter / Group / Stats buttons on the right that open the existing panels.
- Grid: row numbers in `fg_muted`, 32 px rows (density `comfortable` becomes the default), `grid_line` separators and no zebra, selected cell outlined 2 px in `accent` on an `accent_bg` row, a bad row number in `error` and its bad value underlined in `error_line`.
- Bottom panel (`bg_bottom`, default 280 px): the existing egui_dock bottom group becomes a fixed tab strip SQL / Problems (count badge in `error` on `error_bg`) / Stats / Compare; other registry panels keep opening as extra tabs in the same strip. Active tab = 2 px underline in `fg`. The SQL tab keeps its editor left and result right with a Run ⌘↵ button in `accent_strong`.
- Status bar (28 px, `bg_panel`): ✓ Strict, ✕ N problems, cell position, "Unchanged cells keep their bytes", Saved. Status is always colour + icon + word.

## Consequences

- `theme.rs` reads the same values as tokens.toml; a test checks the two agree so they cannot drift.
- Snapshot tests and the README screenshots are regenerated in light and dark; QUOIN_SCRIPT click coordinates in qa/readme-shots.sh move with the new layout.
- More vertical space per row: fewer rows visible at the same window size (32 px instead of 24 px); density remains a setting.

## Implementation notes (T39, 2026-12-16 20:29 UTC)

- Pills: cells of an enumeration column are drawn as labelled pills (12 px text, 4 px radius) on the neutral `bg_chip`. They are not coloured by meaning, because the app cannot know whether "cancelled" is good or bad. Colouring by value is left to the owner (tests/redesign.rs `enumeration_cells_are_pills`).
- Bottom strip: tabs keep the order SQL, Problems, Stats, Compare, then the other panels, whatever order they were opened in (`bottom_tabs_follow_the_mockup_order`). A tab is still only present while its panel is open; the strip is not fixed. The Problems count is a badge in `error` on `error_bg`. The default split stays at half the dock height.
- SQL tab: editor on the left and result on the right when the panel is at least 760 px wide, stacked below that. Run stays in the panel, not in the tab strip.
- The side bar does not show ⌘K: the app has no command palette yet, so the hint would be false.
- Checked only headless (egui_kittest, T41): tests/app_redesign.rs snapshots in light and dark, compared by eye with the mockups. README shots come from qa/readme-shots.sh, also headless.

## Design review notes (ui-judge round 1, 2026-12-16 21:07 UTC)

- Bad ragged row: the error names no field, so the wavy line goes under the row's last field (the first extra one, or the last present one), as wide as the value (tests/redesign.rs `a_ragged_row_underlines_its_last_field`, `the_wavy_line_spans_the_value_not_the_cell`).
- Narrow windows: below 720 px (`layout::SIDEBAR_FOLD_W`) the side bar folds away; below 760 px (`HEADER_WRAP_W`) the file header wraps (chips stay on one line, Filter / Group / Stats on their own row); the menu bar wraps; the status note "Unchanged cells keep their bytes" is dropped when it would overlap (tests/app_review.rs `narrow_360/375_*`).
- Keyboard focus: after Tab, the focused control gets a 2 px `accent` ring; a pointer press hides it (like CSS :focus-visible) (`tab_reaches_filter_and_shows_a_focus_ring`).
- Open for the owner: pills are drawn on every enumeration column; the mockup shows them only on a status column.

## Owner decisions after the review (2026-12-16 21:25 UTC, T52-T54)

- Pills: only on columns the user marks with "Show as labels" in the column menu (right click on a header). No column is marked by default, whatever its type. The mark is saved in the sidecar (`labels`, column names) with the other column view settings. Pills stay neutral grey (tests/redesign.rs `enumeration_cells_are_pills`, tests/app_review.rs `the_column_menu_marks_a_column_as_labels`).
- Accessibility: kittest's accessibility check is on again. The built-in check cannot exempt one node, so the harness runs the same check (`Harness::unnamed_widgets`) after every scripted run, and only egui_dock's splitter is exempt (no name API). The SQL editor, the cell editor, the group-by "+" lists and a nameless column's key checkbox now have names (`every_input_widget_has_an_accessible_name`).
- Minimum window 900 x 600 (`app::base_viewport`, `layout::MIN_WINDOW`; `the_window_has_a_900_by_600_minimum`). Checked headless at that size (review_900x600_light.png).
- Kept as they are: neutral grey pills, bottom tabs present only while their panel is open, no ⌘K hint.
