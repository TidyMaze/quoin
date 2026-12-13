# 0026. Key bindings have contexts; the most specific wins

- Status: Accepted
- Date: 2026-12-13
- Deciders: owner

## Context

A single flat keymap forces the same key to mean one thing everywhere. design/files.md needs a "Garder les deux" action (keep both versions) that clashes with existing bindings.

## Decision

Key bindings are scoped to contexts: global, grid, cell editor, SQL editor, panel, dialog. When several contexts match, the most specific wins. This enables "Garder les deux" in design/files.md.

## Consequences

keymap.rs and the settings panel (conflict detection) must resolve per context; the settings key capture already flags clashes (see themes-keys K8). Implementation and tests for contexts: not evidenced yet (not done). Conflict rules between contexts: not recorded.
