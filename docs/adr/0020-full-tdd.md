# 0020. Full TDD

- Status: Accepted
- Date: 2026-12-13
- Deciders: owner

## Context

Owner decision (TEAM-BRIEF).

## Decision

A failing test is seen red first, then minimal code, then green; one line per cycle appended to TDD.md (`time | what | red | green`). Cases where tests were written after the code are recorded honestly in TDD.md.

## Consequences

TDD.md is the evidence base of the specs' status. GUI drawing is not unit-testable headless: verified by scripted launches and screenshots (TDD 18:16).
