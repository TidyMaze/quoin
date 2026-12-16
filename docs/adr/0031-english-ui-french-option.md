# 0031. English interface by default, French as an option

- Status: Accepted
- Date: 2026-12-16
- Deciders: owner

## Context

The interface was French only (menus, panels, status bar, dialogs, SQL diagnostics, engine error messages). The project is public, its README and screenshots are for an international audience, and a French user should still be able to run quoin in French.

## Decision

- Two languages: English (`en`, the default) and French (`fr`). One process-wide setting, `quoin_core::lang` (`Lang`, `lang()`, `set_lang()`), read by the GUI, the CLI and the SQL engine messages.
- Every user-visible text exists in both languages. The GUI tables are `i18n.rs` + `panels/i18n_panels.rs` (French) and `en.rs` (English), same ids; `t`/`tp`/`tf` answer in the current language. Engine and query texts (`QueryError::NoTempSpace`, SQL diagnostics, completion details) switch on `lang()`. Error `Display` for the control/MCP side stays English.
- Numbers: a count groups digits with `,` in English and with a narrow no-break space (U+202F) in French (`Lang::int`).
- Choosing: config `lang = "en" | "fr"`, the `--lang en|fr` flag of `quoin-gui`, a Language choice in the Settings panel, `QUOIN_LANG` / `--lang` on the `quoin` CLI, and the `lang` field of the control server's `get_settings` / `set_settings` (MCP tools of the same names). Priority: flag over config over default.
- Tests: `crates/quoin-gui/tests/i18n_langs.rs` walks every id and fails when a language is missing, when placeholders differ, when an English text holds French accents; one test proves English is the default (config and core). Tests that check French text switch to French for their own thread only (`set_thread_lang`), so they never disturb parallel tests.

## Consequences

A new user-visible string needs two texts. Strings the code builds at run time (error sentences with a row number, status messages) are keys with `{placeholders}`, not `format!` literals. Key names in the config file, the CLI flags and the MCP tool names stay English. The `.diff`/snapshot PNGs of the UI tests are English.
