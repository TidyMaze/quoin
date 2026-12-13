#!/bin/bash
# Paired, interleaved A/B of two prebuilt csvedit-gui release binaries (owner: gui).
# Usage: qa/gui-ab.sh PAIRS LABEL_A BIN_A LABEL_B BIN_B [file]     (PAIRS >= 5; default file qa/data/200mb.csv)
# Runs A B A B ... (one A and one B per pair), refuses to start if load1 >= 3 (no override), and appends per-pair rows and the
# medians per variant to qa/perf-results.md. Per run: first grid frame ms, cpu ms p50/p99, wall ms p99, max RSS MB, footprint MB.
# Build the binaries beforehand, each from its own tree and its own CARGO_TARGET_DIR (never overwrite another agent's target).
export LC_ALL=C
Q="$(cd "$(dirname "$0")" && pwd)"; R="$Q/perf-results.md"
N="${1:?pairs}"; LA="${2:?label A}"; BA="${3:?bin A}"; LB="${4:?label B}"; BB="${5:?bin B}"; F="${6:-$Q/data/200mb.csv}"
[ "$N" -ge 5 ] || { echo "need at least 5 pairs"; exit 2; }
[ -x "$BA" ] && [ -x "$BB" ] && [ -f "$F" ] || { echo "binary or file missing"; exit 2; }
LOAD=$(sysctl -n vm.loadavg | tr -d '{}' | awk '{print $1}')
awk "BEGIN{exit !($LOAD>=3)}" && { echo "machine not quiet: load1=$LOAD (>=3): refusing to start"; exit 3; }
SC=$(yes pagedown | head -300 | paste -sd';' -)
run() { # label bin -> "first|p50|p99|wallp99|rss|fp"
  local L; L=$(mktemp)
  CSVEDIT_TIMING=1 CSVEDIT_SCRIPT="wait:30;waitjob;$SC;right;right;exit:" timeout 300 /usr/bin/time -l "$2" "$F" >"$L" 2>&1
  local fr first rss fp
  fr=$(grep -E "grid frames" "$L" | head -1); first=$(grep -E "first grid frame" "$L" | head -1 | awk '{print $2}')
  rss=$(awk '/maximum resident/{printf "%.0f", $1/1048576}' "$L"); fp=$(awk '/peak memory footprint/{printf "%.0f", $1/1048576}' "$L")
  echo "$first|$(echo "$fr" | sed -E 's/.*cpu_ms p50=([0-9.]+) .* p99=([0-9.]+) max.*/\1|\2/')|$(echo "$fr" | sed -E 's/.*wall_ms p50=[0-9.]+ p95=[0-9.]+ p99=([0-9.]+)$/\1/')|$rss|$fp"; rm -f "$L"; }
OUT=$(mktemp); { echo; echo "## $(date -u +%Y-%m-%dT%H:%MZ) gui-ab $N pairs, $(basename "$F"), load1=$LOAD at start: A='$LA' vs B='$LB'"
  echo "| pair | variant | first frame ms | cpu p50 | cpu p99 | wall p99 | max RSS MB | footprint MB |"; echo "|---|---|---|---|---|---|---|---|"; } > "$OUT"
DA=$(mktemp); DB=$(mktemp)
for i in $(seq 1 "$N"); do
  for v in A B; do
    if [ $v = A ]; then L=$LA; B=$BA; D=$DA; else L=$LB; B=$BB; D=$DB; fi
    sync; r=$(run "$L" "$B"); echo "$r" >> "$D"
    IFS='|' read -r a b c d e f <<<"$r"; echo "| $i | $L | $a | $b | $c | $d | $e | $f |" >> "$OUT"
  done
done
med() { awk -F'|' -v c="$2" '{print $c}' "$1" | sort -n | awk '{a[NR]=$1} END{print (NR%2)?a[(NR+1)/2]:(a[NR/2]+a[NR/2+1])/2}'; }
for v in A B; do if [ $v = A ]; then L=$LA; D=$DA; else L=$LB; D=$DB; fi
  echo "| median | $L | $(med $D 1) | $(med $D 2) | $(med $D 3) | $(med $D 4) | $(med $D 5) | $(med $D 6) |" >> "$OUT"; done
LOAD2=$(sysctl -n vm.loadavg | tr -d '{}' | awk '{print $1}'); echo "load1 at end: $LOAD2" >> "$OUT"
cat "$OUT" >> "$R"; cat "$OUT"; rm -f "$OUT" "$DA" "$DB"
