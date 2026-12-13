# 0004. An empty file is valid

- Status: Accepted
- Date: 2026-12-13
- Deciders: owner

## Context

An empty file has no records and violates no rule of the grammar.

## Decision

0 bytes opens as a table with 0 rows, valid and editable.

## Consequences

Proof: core `strict::empty_file_valid_and_editable`, qa `empty_file`. Note: a file with only a newline gives an `empty_header` error (owner rule, qa 17:51Z).
