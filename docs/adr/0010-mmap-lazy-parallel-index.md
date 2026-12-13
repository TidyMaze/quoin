# 0010. mmap and a lazy parallel row index

- Status: Accepted
- Date: 2026-12-13
- Deciders: lead (performance measured)

## Context

Eager parse of 1 GB took 28-39 s and 1.1-1.3 GB RSS (qa/perf-results.md).

## Decision

Memory-map the file; return after the first screen (about 256 KB); a background rayon indexer cuts the text in 1 MB chunks with speculated starts verified by a sequential walk, so the result equals a sequential parse. Rows are located by offset; cells are scanned on demand; scanned pages are released (MAP_FIXED remap, because madvise DONTNEED did not lower RSS on macOS: 197 to 197 MB measured, remap 197 to 1.7 MB).

## Consequences

First rows in about 1 ms; 1 GB peak RSS 69-90 MB (loaded run). Caveat: truncation of the file by another process while mapped is undefined behaviour. Single 100 MB field gains nothing. Proof: `open-and-large-files.md` O1-O8.
