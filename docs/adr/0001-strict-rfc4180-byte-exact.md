# 0001. Strict RFC 4180 by default, byte-exact round trip

- Status: Accepted
- Date: 2026-12-13
- Deciders: owner

## Context

A CSV editor that fixes data silently corrupts files without telling the user. Owner decision (TEAM-BRIEF): strict by default (RFC 4180 / IANA TSV), never silent fixes.

## Decision

Parse strictly; any violation is a typed error with line, column and byte offset and the table opens read-only. Unchanged cells keep their exact bytes (raw quoting, EOL, BOM, final newline); edited cells are re-serialized minimally. Leniency is explicit and visible (badge TOLERANT, `LENIENT(a,b)` in tooltip, CLI and logs). Repairs are explicit, previewed, undoable (except Accept*).

## Consequences

Good: no surprise on save, diffable output. Cost: many files open read-only until repaired or lenient flags are chosen; parser must keep a raw/unquoted duality. Proof: `strict-format.md` S1-S14.

## Notes

Reason for strictness is in the owner brief; alternatives considered: not recorded.
