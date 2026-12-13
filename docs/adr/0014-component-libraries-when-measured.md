# 0014. Component libraries allowed when measured

- Status: Accepted
- Date: 2026-12-13
- Deciders: owner

## Context

Hand-building every widget costs time; libraries can cost frame time and memory.

## Decision

A UI component library may be used. If it adds more than 5 % p99 frame time or more than 20 MB RSS, the decision goes to the owner. Measurement protocol: qa/perf-results.md (gui-perf), load1 checked, loaded numbers labelled.

## Consequences

Current GUI uses egui plus rfd and notify; no extra widget library found in Cargo.toml.

## Notes

Owner confirmed the thresholds ('ok'), 2026-12-13.

First case: egui_dock 0.23, see ADR 0024 (Proposed).
