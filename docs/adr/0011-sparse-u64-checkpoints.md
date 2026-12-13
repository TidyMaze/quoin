# 0011. Sparse u64 checkpoints for 10 GB files

- Status: Accepted
- Date: 2026-12-13
- Deciders: lead (performance measured)

## Context

A 4-byte per-row offset cannot address beyond 4 GB; 142 M rows still need a small index.

## Decision

Index stores a u64 byte offset every k = 1024 rows (`KCP`), about 8 bytes per k rows (1 MB for 150 M rows); row r = checkpoint r/k + a short quote-aware scan of at most k-1 rows; sequential access is O(1) through a cursor.

## Consequences

Random row access costs a short scan; 10 GB file open 12-14 s, peak RSS 33-50 MB (loaded, README-mcp). The earlier 4-byte-per-row `u32` layout is superseded by this (API.md has been updated by core).

## Notes

k choice measured? not recorded.
