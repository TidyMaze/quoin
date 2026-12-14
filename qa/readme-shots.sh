#!/bin/bash
# README screenshots, regenerable: `qa/readme-shots.sh [BINARY] [OUT_DIR]`.
# Needs a window server (it opens the real app, 2x display) and python3. The binary defaults to target-gui/release/csvedit-gui
# (build it first: cargo build --release -p csvedit-gui). Data: qa/readme-demo.py writes a neutral generated file
# (invented customers and products), nothing from qa/data and no personal path ever shows (the diff panel is not in the set).
# Coordinates in CSVEDIT_SCRIPT are logical pixels = pixels of the PNG / 2. Changing a panel layout means re-checking them.
set -u
HERE="$(cd "$(dirname "$0")/.." && pwd)"
BIN="${1:-$HERE/target-gui/release/csvedit-gui}"
OUT="${2:-$HERE/docs/screenshots}"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
mkdir -p "$OUT"
python3 "$HERE/qa/readme-demo.py" "$WORK" || exit 1
cd "$WORK" || exit 1
fail=0
FILE=orders.csv; LIMIT=120
shot() { # name size script [extra args]; FILE and LIMIT (seconds) are read from the variables of the same name
  local name="$1" size="$2" script="$3"; shift 3
  CSVEDIT_SIZE="$size" CSVEDIT_SCRIPT="focus:;wait:300;${script};shot:$OUT/$name.png;wait:30;exit:" timeout "$LIMIT" "$BIN" "$@" "$FILE" >/dev/null 2>&1
  python3 - "$OUT/$name.png" <<'PY' || fail=1
import struct, sys
p = sys.argv[1]
try:
    d = open(p, "rb").read(24)
    w, h = struct.unpack(">II", d[16:24])
except Exception as e:
    print("MISSING", p, e); sys.exit(1)
print(p, w, "x", h)
sys.exit(0 if w >= 1600 else 1)
PY
}
click() { echo "click:$1,$2;wait:5;release:$1,$2;wait:20;sleep:400;wait:30"; }
GROUP="panel:groupby;sleep:800;wait:60;$(click 90 473);$(click 67 570);$(click 116 505);$(click 136 538);sleep:1500;wait:200"
SQLQ="sql:SELECT city, count(*) AS orders, round(sum(CAST(quantity AS INT)*CAST(unit_price AS DOUBLE)),2) AS revenue FROM orders GROUP BY city ORDER BY revenue DESC;sleep:2500;wait:100"

shot 01-grid            900x520 "down;down;right;right;right;sleep:300;wait:30"
shot 02-cell-completion 900x520 "down;down;right;right;text:Po;wait:5;sleep:1000;wait:30"
shot 03-sql             900x760 "$SQLQ;sqledit:SELECT city, ord;wait:30;$(click 300 490);text:e;wait:5;sleep:1200;wait:6"
shot 04-stats           900x700 "right;right;right;right;right;panel:stats;sleep:1500;wait:300;sleep:500;wait:200"
shot 05-groupby         900x760 "$GROUP"
shot 06-replace         900x640 "panel:replace;sleep:500;wait:60;$(click 225 373);text:Ghent;wait:5;$(click 225 397);text:Gent;wait:5;$(click 100 469);sleep:2500;wait:200"
shot 07-light-groupby   900x760 "$GROUP" --light
shot 08-light-sql       900x760 "$SQLQ;sqledit:SELECT city, ord;wait:30;$(click 300 490);text:e;wait:5;sleep:1200;wait:6" --light
# 09: the big file of the repo (qa/data/10gb.csv, made by qa/gen.py), once indexed. The tab shows the file name only. Skipped when the file is absent.
BIG="$HERE/qa/data/10gb.csv"
if [ -f "$BIG" ]; then FILE="$BIG"; LIMIT=900; shot 09-big-file 900x520 "waitjob;wait:60;down;down;right;right;right;sleep:300;wait:60"; else echo "SKIP 09-big-file: $BIG missing"; fi
exit $fail
