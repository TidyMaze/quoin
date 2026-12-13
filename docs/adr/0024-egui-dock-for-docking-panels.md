# 0024. egui_dock 0.23 for docking panels

- Status: Proposed
- Date: 2026-12-13
- Deciders: not recorded (landed by gui; owner or lead confirmation pending)

## Context

ADR 0014 allows component libraries when measured: more than 5 % p99 frame time or more than 20 MB RSS goes to the owner. csvedit-gui added egui_dock 0.23 (docking panels, default-features off).

## Decision

Keep egui_dock if the owner accepts the measured cost. Evidence so far (qa/perf-results.md, 200mb.csv, 3 runs each, LOADED, not paired): pre-dock cpu p99 2.03-2.05 ms, post-dock 2.05-2.10 ms; max RSS 247-278 MB before, 279 MB after; load1 differed between the two series (38.5 vs 22-24).

## Consequences

Whether the thresholds hold cannot be concluded from loaded, unpaired runs; a repeat alone on the machine is needed (global rule: repeat a surprising result alone before publishing). Reason for choosing egui_dock over a hand-built dock: not recorded.

## Notes

Lead decision: egui_dock and the egui 0.33 to 0.38 upgrade are measured together in one quiet perf window: paired runs, at least 5 each, load1 below 3; the numbers then go to the owner. This ADR stays Proposed until then. The egui upgrade changes ADR 0007's stack version (0.33) and is part of the same measurement.
