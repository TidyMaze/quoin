# 0016. DuckDB gets typed TRY_CAST views from our ColType

- Status: Accepted
- Date: 2026-12-13
- Deciders: owner

## Context

DuckDB's own type sniffing would disagree with our validator.

## Decision

The query layer builds `t_typed` views casting each column by our `ColType` with TRY_CAST; a non-conforming cell becomes NULL, not an error.

## Consequences

SQL sees our types. Proof: query `typed::*`.
