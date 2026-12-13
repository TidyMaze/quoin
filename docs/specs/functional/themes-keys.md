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
| K3 | help lists bindings (Vim mode removed, ADR 0029) | gui `keymap::help_text_lists_bindings`; `keymap::vim_mode` still exists until gui removes the feature | done |
| K4 | ai and attached mode off unless config | gui `keymap::{ai_is_off_unless_the_config_turns_it_on,attached_mode_is_off_unless_the_config_turns_it_on}` | done |
| K5 | contrast of tokens | `design/check_contrast.py` (owned by design) | partial: result not recorded here |
| K6 | high-contrast and system theme in GUI | theme.rs has Dark/Light only | not done |
| K7 | English locale file | none | not done (planned) |
| K8 | settings panel: AI and agent control off by default and toggles land in the config; key capture (a conflict is flagged and nothing is written until Replace/Keep; Esc cancels, Backspace clears; a plain letter cannot be bound); reset all; TOML view applies or keeps the previous config with the line number | gui `panels_settings::*` (8) | done |
| K9 | egui 0.38 panics on a character no font has: panels use none of U+2192, 2139, 25B6, 25C0, 26A0, 2715 | gui `panels_glyphs::every_special_character_in_the_panels_has_a_glyph` | done |
| K10 | every panel string is French (keys English) | gui `panels_i18n` (1 test) | done (panels only; other screens not covered by this test) |
| K11 | key bindings have contexts (global, grid, cell editor, SQL editor, panel, dialog), most specific wins; enables 'Garder les deux' | none yet | not done (owner decision, ADR 0026) |
