# 0013. 1 GB RAM cap per process, judged on max RSS

- Status: Accepted
- Date: 2026-12-13
- Deciders: owner

## Context

The tool must run on any machine with any file size.

## Decision

GUI, CLI and csvedit-mcp each stay under 1 GB RSS including DuckDB, on any file size; measured with `/usr/bin/time -l` max RSS. DuckDB gets memory_limit and a spill directory.

## Consequences

Every feature needs a bounded-memory design (bitmap RowSet, external sort, streamed stats with HyperLogLog, caps and refusals with advice). Measured on the 10 GB file (loaded runs, qa/perf-results.md): core 105-296 MB, DuckDB 107-522 MB, GUI 262 MB. Gap: DuckDB inside the GUI process on a 10 GB table is not measured together; GUI numbers are single loaded runs.
