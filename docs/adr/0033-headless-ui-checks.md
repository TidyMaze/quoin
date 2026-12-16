# 0033. UI checks and README shots are headless (egui_kittest)

- Status: Accepted
- Date: 2026-12-16
- Deciders: owner

## Context

UI checks and the README screenshots launched the real quoin-gui window, driven by `QUOIN_SCRIPT`. A real window takes the owner's keyboard focus, even in the background mode of T40. It also gives no image while the screen is locked. The owner ruled (2026-12-16) that agents never launch a real window.

## Decision

- The whole app runs in an egui_kittest `Harness` rendered offscreen with wgpu. `build_eframe` builds the real `App::new`, so the layout, panels, fonts and theme are the shipped ones. Harness: crates/quoin-gui/tests/support/headless.rs.
- The harness reuses the `QUOIN_SCRIPT` steps. `App::set_script` loads them, and each frame goes through the app's own `raw_input_hook`, which handles clicks, keys, text, waits, panels, SQL and `shot:`. kittest answers the app's own Screenshot command, so `shot:` writes the PNG exactly as before. `exit:` ends the run, and an unknown step fails it.
- Frame time is 1/60 s (`with_step_dt`). kittest's default of 1/4 s puts a scripted press and release more than 0.8 s apart, so egui does not count them as a click. Menus and drop-downs then silently stay closed.
- No mouse arrow in the images (`with_render_cursor(false)`), as in a real window capture.
- kittest's accessibility check is off for the whole app: egui_dock's splitter has no accessible name. Whether it stays off is open for the owner.
- Whole-app snapshot tests: tests/app_headless.rs and tests/app_redesign.rs (light and dark). README shots: qa/readme-shots.sh runs tests/readme_shots.rs (`#[ignore]`, driven by environment variables) once per shot, 2x pixels.
- The only real-window run left is the release check's single smoke shot, run by the lead with `QUOIN_BACKGROUND=1` (T40).

## Consequences

- UI checks run with the screen locked and never take focus. The 9 README shots take about 45 s.
- Click coordinates in qa/readme-shots.sh are logical pixels of the harness. A layout change means re-measuring them with debug shots.
- Tests that spawn the GUI binary (tests/lang_flag.rs, tests/panels_sql_big.rs) are not run by agents until they are made headless.
