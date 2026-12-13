# 0023. SQL completion: strict ranking rules win over the example lists in design/sql-join.md 7.1

- Status: Accepted
- Date: 2026-12-13
- Deciders: lead (proposed by query)

## Context

design/sql-join.md 7.1 gives example candidate lists for completion cases C1-C20. Six of them contradict the ranking and legality rules in the same document (frequency then strict alphabetical order; illegal items are not shown; castable types first).

## Decision

The implementation in csvedit-query::completion follows the rules, not the example lists, on six cases:
- C3 and C13 list `note` where the doc listed `status` (strict alphabetical order after frequency).
- C5 and C8 hide aggregates such as `avg(` in WHERE, because they are illegal there.
- C11 drops `*` after `o.` in an ON clause.
- C20 lists DOUBLE, BIGINT, VARCHAR, DECIMAL, FLOAT for a Float column ("castable from Float first"), not BIGINT/DOUBLE/VARCHAR/DATE/BOOLEAN.

## Consequences

The design examples for these six cases are out of step with the code and should be corrected by design. Tests: crates/csvedit-query/tests/completion.rs (37 tests). Owner confirmation: not recorded (accepted by the lead).
