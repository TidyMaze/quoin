#!/bin/bash
export LC_ALL=C
# Usage: qa/perf_open.sh BEFORE_BIN AFTER_BIN [files...]  (bench_open binaries). 3 runs each, interleaved; appends a table to qa/perf-results.md.
# Columns: first100 ms (open_lazy + 100 rows read), full-index ms, peak RSS MB (/usr/bin/time -l). Run ALONE; load1 is recorded.
Q="$(cd "$(dirname "$0")" && pwd)"; B="$1"; A="$2"; shift 2; FILES=("$@")
[ ${#FILES[@]} -eq 0 ] && FILES=("$Q/data/200mb.csv" "$Q/data/1gb.csv" "$Q/data/one_100mb_field.csv")
R="$Q/perf-results.md"; LOAD=$(sysctl -n vm.loadavg | tr -d '{}' | awk '{print $1}' | tr , .)
LOADED=""; awk -v l="$LOAD" 'BEGIN{exit !(l>1.5)}' && LOADED=" LOADED"
{ echo; echo "## $(date -u +%Y-%m-%dT%H:%MZ) open benchmark, load1=$LOAD$LOADED"; echo "| file | bin | mode | run | first100 ms | full ms | peak RSS MB | rows | errors |"; echo "|---|---|---|---|---|---|---|---|---|"; } >> "$R"
run() { # bin mode file
  local tf; tf=$(mktemp); local out; out=$(/usr/bin/time -l "$1" "$3" "$2" 2>"$tf"); local m; m=$(awk '/maximum resident/{printf "%.0f", $1/1048576}' "$tf"); rm -f "$tf"
  local f1 f2 rows er
  f1=$(sed -n 's/.*first100_ms=\([0-9.]*\).*/\1/p' <<<"$out"); f2=$(sed -n 's/.*full_ms=\([0-9.]*\).*/\1/p' <<<"$out")
  rows=$(sed -n 's/.*rows=\([0-9]*\).*/\1/p' <<<"$out"); er=$(sed -n 's/.*errors=\([0-9]*\).*/\1/p' <<<"$out")
  echo "$f1|$f2|$m|$rows|$er"; }
for f in "${FILES[@]}"; do for i in 1 2 3; do
  for cfg in "before:$B:eager" "after:$A:eager" "after:$A:lazy"; do
    IFS=: read -r name bin mode <<<"$cfg"
    [ "$name" = before ] && [ "$mode" = lazy ] && continue
    IFS='|' read -r f1 f2 m rows er <<<"$(run "$bin" "$mode" "$f")"
    echo "| $(basename "$f") | $name | $mode | $i | $f1 | $f2 | $m | $rows | $er |" | tee -a "$R"
  done; done; done
