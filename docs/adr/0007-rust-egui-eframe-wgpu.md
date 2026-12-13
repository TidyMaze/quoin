# 0007. Rust with egui / eframe / wgpu for the GUI

- Status: Accepted
- Date: 2026-12-13
- Deciders: owner

## Context

The editor must be a native GPU app, fast on huge files. A scored comparison of GUI stacks was done by the lead (see Notes).

## Decision

Rust, egui 0.33 via eframe (wgpu backend, Metal on macOS), custom virtualized grid. Owner 2026-12-13: 'garde egui' (keep egui).

## Consequences

Immediate mode: the grid is ours (see ui.md), accessibility and text editing need care. Scores are in Notes. Reason for each individual score: not recorded (lead's judgement). Revisit only if a measurement fails.

## Notes: scored comparison (lead, 2026-12-13)

Weights (percent): grid perf 25, memory 15, maturity 15, native 10, text/IME/a11y 10, ecosystem 10, licence 5, migration 10. Scores out of 5 are the lead's judgement; GitHub stars measured via the GitHub API on 2026-12-13. Owner: 'ok garde egui'.

| Rank | Option | Weighted | Scores in weight order | Stars |
|---|---|---|---|---|
| 1 | egui | 4.55 | 5,5,4,5,3,4,5,5 | 32 813 |
| 2 | Slint | 3.90 | 4,5,4,5,4,3,3,2 | 24 983 |
| 3 | GPUI | 3.75 | 5,4,2,5,4,3,4,2 | 96 747 (in zed) |
| 4 | Iced | 3.70 | 4,4,3,5,3,4,5,2 | 32 276 |
| 5 | gtk4-rs | 3.50 | not given | 2 365 |
| 5 | cxx-qt | 3.50 | not given | 1 589 |
| 7 | Floem | 3.35 | not given | 4 379 |
| 8 | Makepad | 3.25 | not given | 7 660 |
| 8 | Tauri (webview) | 3.25 | not given | 113 589 |
| 10 | Dioxus | 3.20 | not given | 40 147 |
| 10 | Xilem | 3.20 | not given | 5 643 |
| 12 | Freya | 3.00 | not given | 3 510 |

Weighted totals for the top four were recomputed by docs and match.
