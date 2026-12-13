#!/bin/bash
# GUI perf harness (owner: gui). Usage: qa/gui-perf.sh LABEL [files...]   (default: qa/data/200mb.csv qa/data/10gb.csv)
# Needs a release build in $GUI_TARGET (default target-gui). Appends one block to qa/perf-results.md. Run it ALONE; load1 >= 3 labels the block LOADED.
# Measures per file: open-to-first-grid-frame ms (window + gpu ready is reported separately), index-complete ms, frame cpu ms p50/p99 and wall ms p50/p99
# over 300 scripted PageDown frames, max RSS and peak footprint (/usr/bin/time -l), plus release binary size.
export LC_ALL=C
Q="$(cd "$(dirname "$0")" && pwd)"; R="$Q/perf-results.md"; LABEL="${1:?label}"; shift
T="${GUI_TARGET:-$Q/../target-gui}"; BIN="$T/release/csvedit-gui"; [ -x "$BIN" ] || { echo "no $BIN"; exit 2; }
FILES=("$@"); [ ${#FILES[@]} -eq 0 ] && FILES=("$Q/data/200mb.csv" "$Q/data/10gb.csv")
LOAD=$(sysctl -n vm.loadavg | tr -d '{}' | awk '{print $1}'); LOADED=""; awk "BEGIN{exit !($LOAD>=3)}" && LOADED=" LOADED"
SIZE=$(stat -f %z "$BIN")
SC=$(yes pagedown | head -300 | paste -sd';' -)
{ echo; echo "## $(date -u +%Y-%m-%dT%H:%MZ) gui-perf '$LABEL' load1=$LOAD$LOADED binary=$((SIZE/1024)) KB"
  echo "| file | win+gpu ready ms | first grid frame ms | index done ms | cpu ms p50/p99 | wall ms p50/p99 | max RSS MB | footprint MB |"; echo "|---|---|---|---|---|---|---|---|"; } >> "$R"
for f in "${FILES[@]}"; do
  L=$(mktemp)
  CSVEDIT_TIMING=1 CSVEDIT_SCRIPT="wait:30;waitjob;$SC;right;right;exit:" timeout 600 /usr/bin/time -l "$BIN" "$f" >"$L" 2>&1
  g() { grep -E "$1" "$L" | head -1; }
  ready=$(g "App::new" | awk '{print $2}'); first=$(g "first grid frame" | awk '{print $2}'); idx=$(g "index complete" | awk '{print $2}')
  fr=$(g "grid frames"); cpu=$(echo "$fr" | sed -E 's/.*cpu_ms p50=([0-9.]+) .* p99=([0-9.]+) max.*/\1\/\2/'); wall=$(echo "$fr" | sed -E 's/.*wall_ms p50=([0-9.]+) .* p99=([0-9.]+)$/\1\/\2/')
  rss=$(awk '/maximum resident/{printf "%.0f", $1/1048576}' "$L"); fp=$(awk '/peak memory footprint/{printf "%.0f", $1/1048576}' "$L")
  echo "| $(basename "$f") | $ready | $first | $idx | $cpu | $wall | $rss | $fp |" | tee -a "$R"; rm -f "$L"
done
