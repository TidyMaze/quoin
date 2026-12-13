#!/bin/bash
export LC_ALL=C
# Usage: qa/perf.sh [binary] [files...]   default files: data/200mb.csv data/1gb.csv ; 3 runs each ; appends to qa/perf-results.md
# Run ALONE (no builds, agents, dev servers). Load average is recorded; load1>2 marks the block "LOADED".
Q="$(cd "$(dirname "$0")" && pwd)"; BIN="${1:-}"
if [ -z "$BIN" ]; then for c in "$Q/../target/release/csvedit"; do [ -x "$c" ] && BIN="$c"; done; fi
[ -x "$BIN" ] || { echo "no release binary (perf needs target/release/csvedit)"; exit 2; }
shift; FILES=("$@"); [ ${#FILES[@]} -eq 0 ] && FILES=("$Q/data/200mb.csv" "$Q/data/1gb.csv")
R="$Q/perf-results.md"; LOAD=$(sysctl -n vm.loadavg | tr -d '{}' | awk '{print $1}')
[ "${FORCE:-}" != 1 ] && awk "BEGIN{exit !($LOAD>=3)}" && { echo "machine not quiet: load1=$LOAD (>=3); set FORCE=1 to run anyway"; exit 3; }
LOADED=""; awk "BEGIN{exit !($LOAD>2)}" && LOADED=" LOADED"
{ echo; echo "## $(date -u +%Y-%m-%dT%H:%MZ) bin=$BIN load1=$LOAD$LOADED $($BIN --version 2>&1 | head -1)"
  echo "| file | op | run | wall s | peak RSS MB |"; echo "|---|---|---|---|---|"; } >> "$R"
t() { # op, args...  -> wall s, rss MB
  local tf; tf=$(mktemp); /usr/bin/time -l "$@" >/dev/null 2>"$tf"; local rc=$?
  local w; w=$(awk '/ real /{print $1}' "$tf"); [ -z "$w" ] && w=$(awk 'NR==1{print $1}' "$tf")
  local m; m=$(awk '/maximum resident/{printf "%.0f", $1/1048576}' "$tf"); rm -f "$tf"; echo "$w|$m|$rc"; }
for f in "${FILES[@]}"; do
  for op in "first_rows:select --limit 100" "index:info" "validate:validate"; do
    name="${op%%:*}"; sub="${op#*:}"
    for i in 1 2 3; do
      sync; r=$(t "$BIN" $sub "$f")
      IFS='|' read -r w m rc <<<"$r"
      echo "| $(basename "$f") | $name | $i | $w | $m${rc:+ (rc=$rc)} |" | tee -a "$R"
    done
  done
  case "$f" in *10gb*|*1gb*) [ "${EDIT:-1}" = 1 ] || continue
    free=$(df -k "$Q/data" | awk 'NR==2{print int($4/1048576)}'); sz=$(( $(stat -f %z "$f") / 1073741824 + 2 ))
    if [ "$free" -lt "$sz" ]; then echo "| $(basename "$f") | edit_save | - | SKIPPED: ${free} GB free < ${sz} GB | - |" | tee -a "$R"; continue; fi
    out="$Q/data/edit.tmp.csv"; args=(); while read -r a; do args+=(--set "$a"); done < <(python3 -I "$Q/editcheck.py" plan "$f")
    r=$(t "$BIN" edit "$f" -o "$out" "${args[@]}"); IFS='|' read -r w m rc <<<"$r"
    echo "| $(basename "$f") | edit_save (3 cells, 1 run) | 1 | $w | $m (rc=$rc) |" | tee -a "$R"
    v=$(python3 -I "$Q/editcheck.py" verify "$f" "$out" 2>&1 | tail -1); echo "| $(basename "$f") | edit_verify | - | $v | - |" | tee -a "$R"; rm -f "$out";;
  esac
done
