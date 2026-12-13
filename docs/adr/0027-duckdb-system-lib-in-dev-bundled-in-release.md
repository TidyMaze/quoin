# 0027. DuckDB: system library in dev builds, bundled in release builds

- Status: Accepted
- Date: 2026-12-13
- Deciders: owner (proposed by query)

## Context

Compiling bundled DuckDB took tens of GB of target directory and many minutes (reason given by query). The owner said "ok bascule sur le duckdb de homebrew" (switch dev builds to Homebrew DuckDB) and then chose `brew upgrade duckdb` (2.0.1), 2026-12-13.

## Decision

Dev builds link the system DuckDB (Homebrew 2.0.1, same version as the duckdb crate 1.20001.0) through `.cargo/config.toml` (`DUCKDB_LIB_DIR=/opt/homebrew/lib`, `DUCKDB_INCLUDE_DIR=/opt/homebrew/include`; `brew install duckdb`). Release and publish builds enable cargo feature `duckdb-bundled` (compiles DuckDB in, no system dependency); the feature is forwarded by csvedit-query, -export, -control, -mcp, -cli and -gui. This refines ADR 0008: DuckDB stays behind feature `sql`; `bundled` is no longer the default for dev.

## Consequences

Dev builds are fast but depend on a matching Homebrew version; a version mismatch between the system library and the duckdb crate is a build risk. Measured memory numbers (ADR 0013) were taken with the bundled build before this change; whether the system library changes them: not measured; the re-measure with the system library goes into the quiet perf window (lead). Release artifact must be built with `duckdb-bundled` before publication: not done.
