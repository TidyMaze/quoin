# 0030. Parquet cache for big CSV files

- Status: Accepted
- Date: 2026-12-14
- Deciders: owner

## Context

On a 10 GB CSV every SQL operation parsed the whole file again: group-by with median 44-56 s, pivot 73-100 s, diff over 5 min, with the process held under 1 GB. The owner capped every test and measure at 5 min.

## Decision

- A file of 256 MiB or more is converted ONCE to Parquet (same row order, data rows only) when it is first registered for SQL. Every later operation scans the Parquet; pending edits are applied by the existing overlay on top (the overlay numbers rows with `row_number()` over the scan, which is the same over either source).
- The copy lives in the app cache directory (`~/Library/Caches/quoin`, `$XDG_CACHE_HOME/quoin`, or `QUOIN_CACHE_DIR`), never next to the user's file. Name: hash of the path, size, mtime. A changed file has a new name and the stale entry is deleted. A crashed conversion (`.part`) is deleted at the next tidy.
- The directory is capped at 10 GB (`QUOIN_CACHE_MAX_MB`), least recently used entries first.
- No conversion when free disk is under 2 x the estimate (a quarter of the CSV size): the CSV is read as before; `last_cache_event` says why so the GUI can show a French message.
- `QUOIN_PARQUET_CACHE=off` turns it off. `cache_progress()` gives bytes written for the status bar.

## Consequences

Disk use of about 20 % of the CSV per cached file. The first operation pays the conversion (measured on 10 GB: see qa/perf-results.md). Rows that do not parse as the CSV view did (a conversion error) fall back to the CSV.
