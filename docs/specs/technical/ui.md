# UI

ADRs: 0007, 0014. Specs: design/*.md (owned by design; tokens.toml and global.md win, consistency.md resolves conflicts).

## Stack
egui 0.33 through eframe (features wgpu, default_fonts, x11, wayland), wgpu 27 (metal, wgsl). Immediate mode; UI strings in French through `t()` keys (`i18n.rs`), English keys. Window icon `quoin.icns` (assets/make_icon.py).

## Structure (`crates/csvedit-gui/src`)
`panels/` (replace, typing, stats, group-by/pivot, diff/join, export, settings panels as state machines; tests `panels_*.rs`) and `dock.rs` (egui_dock), `app.rs` (window, tabs, dialogs, panels), `grid.rs` (custom virtualized grid), `model.rs` (cursor, selection, edit, clipboard, row/col ops, jobs: UI-free so it is unit-tested), `rowset.rs` (bitmap + rank views), `view.rs` tests cover ViewInfo/apply_view (frozen, hidden, order, groups, sidecar restore), `keymap.rs` (actions, French labels, TOML overrides, contexts), `theme.rs` (Dark/Light palettes), `completion.rs` (popup state machine), `sql_session.rs` + `sql_panel.rs` (feature sql), `ai_flow.rs` + `ai_panel.rs` (feature ai), `control_host.rs` (feature control), `bin/spike.rs`.
Heavy work (open index, filter, find, sort, SQL) runs in background jobs with cancel; the UI thread only polls.

## Component libraries policy
Allowed when measured. Over 5 % p99 frame time or 20 MB RSS: decision goes to the owner (ADR 0014). csvedit-gui now depends on egui_dock 0.23 (docking panels; default-features off). gui-perf, loaded, 200mb.csv, 3 runs each (qa/perf-results.md): pre-dock (egui 0.38, 20:55Z, load1 38.5) cpu p99 2.03-2.05 ms, wall p99 2.37-2.41 ms, max RSS 247-278 MB; post-dock (21:01Z, load1 22-24) cpu p99 2.05-2.10 ms, wall p99 2.39-2.44 ms, max RSS 279 MB. Whether this meets the ADR 0014 thresholds (5 % p99 frame time, 20 MB RSS) is not judged here: runs are loaded and not paired; owner decision on the library not recorded (ADR 0024 Proposed).

## Testing
Model and state machines are unit-tested (`crates/csvedit-gui/tests`). `panels_ui.rs` holds 5 snapshots reviewed by eye (replace preview, types, stats histogram, export, settings): evidence for review, not an acceptance criterion. Drawing is verified by scripted launches (`CSVEDIT_SCRIPT`, `CSVEDIT_SHOT` screenshots) and by the art/design agents, not by unit tests (TDD 18:16). GUI perf baseline run: not recorded yet.
