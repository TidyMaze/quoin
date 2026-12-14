# Themes, keys, settings, language

Purpose: themes (dark, light, high contrast, system), configurable keymap (default, Excel preset; no Vim mode, ADR 0029), French UI with English keys.
Design: [../../../design/global.md](../../../design/global.md) 6, [../../../design/tokens.toml](../../../design/tokens.toml), [../../../design/identity.md](../../../design/identity.md), [../../../design/consistency.md](../../../design/consistency.md). tokens.toml and global.md win over feature specs.

## Behaviour
Config is TOML (keymap overrides, theme, `ai`, `control` switches, both off by default). Status is never colour alone (icon + word). Contrast checked by `design/check_contrast.py` (4.5:1). UI strings via `t()` keys (French now, `en.toml` later).

## Acceptance criteria
| # | Criterion | Test | Status |
|---|---|---|---|
| K1 | default bindings; TOML overrides and theme | gui `keymap::{default_bindings,toml_overrides_and_theme}` | done |
| K2 | bad TOML and unknown action are errors | gui `keymap::bad_toml_and_unknown_action_are_errors` | done |
| K3 | help lists bindings, with French action labels (Vim mode removed, ADR 0029) | gui `keymap::help_text_lists_bindings`, `panels_i18n::every_action_has_a_french_label_that_differs_from_the_english_one` | done |
| K4 | ai and attached mode off unless config | gui `keymap::{ai_is_off_unless_the_config_turns_it_on,attached_mode_is_off_unless_the_config_turns_it_on}` | done |
| K5 | contrast of tokens | `design/check_contrast.py` (owned by design) | partial: result not recorded here |
| K6 | high-contrast and system theme in GUI | theme.rs has Dark/Light only | not done |
| K7 | English locale file | none | not done (planned) |
| K8 | settings panel: AI and agent control off by default and toggles land in the config; key capture (a conflict is flagged and nothing is written until Replace/Keep; Esc cancels, Backspace clears; a plain letter cannot be bound); reset all; TOML view applies or keeps the previous config with the line number | gui `panels_settings::*` (8) | done |
| K9 | egui 0.38 panics on a character no font has: panels use none of U+2192, 2139, 25B6, 25C0, 26A0, 2715 | gui `panels_glyphs::every_special_character_in_the_panels_has_a_glyph` | done |
| K10 | every panel string is French (keys English) | gui `panels_i18n` (1 test) | done (panels only; other screens not covered by this test) |
| K11 | key bindings have contexts (global, grid, cell editor, SQL editor, panel, dialog), most specific wins, `none` masks; while a text widget or a dialog has the keyboard only context-specific bindings fire; settings panel has the context selector and "Garder les deux" | gui `keymap::*` (contexts, `in_a_text_editor_only_the_context_specific_bindings_apply`), `panels_settings::*` (5); real app: `CSVEDIT_KEYLOG=1` run, grid and cell editor only | done (sql_editor, panel, dialog contexts: unit tests only) |
| K12 | SQL result columns whose values are all numbers are right-aligned, the text is shown as the engine returned it | gui `sql_session::a_result_column_is_numeric_when_every_value_on_the_page_is_a_number`; screenshot 03-sql | done (judged on the loaded page only) |
| K13 | counts are written the French way, groups of three digits separated by a narrow no-break space (142 460 000), in the status bar, the panels and the SQL result count; completion popup sized to its longest item; group-by preview right-aligns numbers like the SQL result | gui `panels_glyphs::french_thousands_separator_has_a_glyph_and_groups_by_three`, `panels_i18n::no_panel_passes_a_raw_count_to_a_french_text`, `completion::the_cell_completion_popup_is_as_wide_as_its_longest_item_between_160_and_half_the_window`, `panels::numeric_result_columns_are_found_by_the_shared_helper`; screenshots docs/screenshots 02, 05, 09 | done |
