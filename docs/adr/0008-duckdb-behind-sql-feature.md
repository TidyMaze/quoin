# 0008. DuckDB as embedded compute engine behind the `sql` feature

- Status: Accepted
- Date: 2026-12-13
- Deciders: owner

## Context

SQL, group-by, pivot, join, diff and Parquet need a columnar engine; DuckDB bundled compiles slowly and is heavy.

## Decision

DuckDB (crate `duckdb`; dev builds link the system library, release builds bundle it: ADR 0027) lives only in csvedit-query; csvedit-export, csvedit-cli, csvedit-control, csvedit-mcp and csvedit-gui pull it only with feature `sql` (default off). Only the query agent builds it. Our strict validator is the authority; DuckDB gets typed TRY_CAST views from our `ColType` (ADR 0016). memory_limit 600 MB (max 800), 2 threads, spill to temp dir.

## Consequences

Default builds stay fast and contain no libduckdb-sys (TDD 19:22). Features that need SQL answer `Unsupported` without it. Proof: `sql-and-analytics.md` Q9, Q12.
