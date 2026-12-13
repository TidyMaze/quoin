# 0029. Vim keys feature removed

- Status: Accepted
- Date: 2026-12-13
- Deciders: owner

## Context

A Vim mode (opt-in, badge VIM/NORMAL/INSERT, hjkl, dd, yy, command line) was specified in design/global.md and design/files.md and implemented in csvedit-gui (keymap vim mode, settings toggle). Owner: "je n'utilise pas vim".

## Decision

The Vim keys feature is removed: no Vim mode, no Vim preset, no status indicator. The default and Excel presets and per-key remapping stay. design/global.md, design/files.md and design/control.md were updated by docs on the lead's instruction. README-mcp.md (owned by mcp) and the design mockup Settings.dc.html (owned by the lead) still mention it.

## Consequences

Code and tests still present when this ADR was written (to be removed by gui): references to vim in crates/csvedit-gui (keymap.rs, app.rs, control_host.rs, i18n, panels/settings.rs, main.rs) and tests (keymap, control_host, panels_settings, including `keymap::vim_mode`). The MCP settings view lists `config:vim` (README-mcp.md, owner mcp). Acceptance criterion K3 loses its vim part.
