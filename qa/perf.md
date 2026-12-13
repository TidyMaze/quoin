# csvedit perf protocol
Files: qa/data/200mb.csv (200.3 MB, ~2.9M rows), qa/data/1gb.csv (1000.8 MB, ~14.5M rows), qa/data/one_100mb_field.csv (100 MB, 1 field) from `python3 -I qa/gen.py all` (seeded, same sha256 each run; never committed).
Metrics (CLI proxies; wall seconds + peak RSS from `/usr/bin/time -l`):
- first_rows = `select --limit 100 FILE` (proxy for time-to-first-paint: must NOT scan the whole file)
- index = `info FILE` (full row index/scan)
- validate = `validate FILE` (open + strict validation)
Real GUI time-to-first-paint is not measurable from the CLI: needs a GUI hook (e.g. CSVEDIT_TIMING=1 logging window-shown ms); not done.
Protocol: release build only; machine alone (no builds, agents, dev servers, spotlight); `qa/perf.sh` runs 3 runs per (file, op), file cache warm after run 1 (run 1 = cold-ish, report all 3); load1 recorded, >2 marks the block LOADED and its numbers are not published.
A surprising number (>20 % off the previous block or run-to-run spread >15 %) is rerun alone before any conclusion. Results append to qa/perf-results.md with `date -u`.
Also run: `validate qa/data/one_100mb_field.csv` (memory must not blow up past a few x the field size; not in perf.sh defaults, pass it as a file arg).

## 10 GB case (data/10gb.csv, shared by all agents; sha256 in data/10gb.sha256; generate once: `python3 -I qa/gen.py 10gb`, refuses < 30 GB free)
`perf.sh data/10gb.csv` (needs target/release/csvedit): first_rows, index, validate x3, then edit_save x1: `csvedit edit FILE -o data/edit.tmp.csv --set R:C=V` x3 (records 1, mid, last; col 0 = id -> EDIT1..3), `editcheck.py verify` streams a 64 MB-chunk compare: all unedited bytes identical (with the offset shift), the 3 cells changed. Skipped if free disk < file size + 2 GB. Refuses to run at load1 >= 3 (exit 3) unless FORCE=1. edit_save runs for 1gb too (EDIT=0 disables). Peak RSS and wall time are reported per op; a file-cache-cold run is not forced (needs sudo purge): run 1 after a boot or other big IO is the coldest.
