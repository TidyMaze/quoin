# 0012. Copy-on-write edit overlay and streaming atomic save

- Status: Accepted
- Date: 2026-12-13
- Deciders: lead

## Context

Materializing a 10 GB file to edit it is impossible under 1 GB RAM.

## Decision

The mapping is never modified or copied. Edits live in an overlay (edited rows by file row; a piece order after structural edits). Save streams unchanged ranges plus overlay rows to a temp file then renames (atomic), keeps permissions, supports cancel and progress. Operations that must touch every row refuse above 5 M rows (`MAT_LIMIT_ROWS`).

## Consequences

Undo memory is edits only. Some whole-table operations are refused on huge files with advice. Proof: core `overlay::*`, `sort::*`.
