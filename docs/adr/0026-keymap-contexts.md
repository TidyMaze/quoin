# 0026. Key bindings have contexts; the most specific wins

- Status: Accepted
- Date: 2026-12-13
- Deciders: owner

## Context

A single flat keymap forces the same key to mean one thing everywhere. design/files.md needs a "Garder les deux" action (keep both versions) that clashes with existing bindings.

## Decision

Key bindings are scoped to contexts: global, grid, cell editor, SQL editor, panel, dialog. When several contexts match, the most specific wins. This enables "Garder les deux" in design/files.md.

## Consequences

Implemented in `keymap.rs` (2026-12-14): `Context` (`global`, `grid`, `cell_editor`, `sql_editor`, `panel`, `dialog`) with a lookup chain, most specific first: cell editor, grid, global; SQL editor, panel and dialog each fall back to global only.
`Resolver::resolve_in(key, context)` returns the first binding along the chain; `none` in a context masks what the less specific contexts bind, there only. `resolve(key)` keeps its old meaning (grid, then global).
Config: the flat `[keys]` table of old configs is the `global` context and loads unchanged; other contexts are sub-tables (`[keys.grid]`, `[keys.cell_editor]`, ...). `Config.keys` stays the global map, `Config.contexts` holds the others. An unknown context or action is an error; `[keys.global]` is refused (global bindings stay directly under `[keys]`).
Conflicts are per context: `Resolver::binding_in(key, context)` looks at exactly one context, so overriding a global key in `grid` is not a clash, while binding a key twice in the same context is. All default bindings are global, so behaviour without a config is unchanged.
The app picks the context of a key press from the state: a dialog open, the cell editor, the SQL editor, a panel (focused text field or focused dock tab), else the grid.
While a text widget (cell editor, SQL editor, a panel field) or a dialog has the keyboard, the default bindings do not fire: only what the user set for that context, or inherited from `grid`, applies (`Resolver::resolve_specific`; a `none` masks). The settings panel has the "Contexte" selector and "Garder les deux" (T09). Not done: MCP `set_settings` sets global bindings only.
