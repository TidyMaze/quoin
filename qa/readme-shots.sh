#!/bin/bash
# README screenshots, regenerable: `qa/readme-shots.sh [OUT_DIR]`.
# Headless (T41, owner 2026-12-16): the whole app runs in an egui_kittest harness with wgpu offscreen (crates/quoin-gui/tests/readme_shots.rs):
# no window, no focus, works with the screen locked. Shots are 2x (pixels of the PNG = 2 x logical pixels). Needs python3 and cargo.
# Data: qa/readme-demo.py writes a neutral generated file (invented customers and products), nothing from qa/data and no personal path ever shows.
# Coordinates in QUOIN_SCRIPT are logical pixels = pixels of the PNG / 2. Changing a panel layout means re-checking them.
set -u
HERE="$(cd "$(dirname "$0")/.." && pwd)"
OUT="${1:-$HERE/docs/screenshots}"
case "$OUT" in /*) ;; *) OUT="$PWD/$OUT" ;; esac
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
mkdir -p "$OUT"
# the side bar shows the folder name (redesign B+C): a neutral "data" folder, never the temp name
mkdir -p "$WORK/data" || exit 1
python3 "$HERE/qa/readme-demo.py" "$WORK/data" || exit 1
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-4}" CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$HERE/target-gui}" CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0
TESTBIN="$(cd "$HERE" && timeout 300 cargo test --release -p quoin-gui --test readme_shots --no-run --message-format=json 2>/dev/null | python3 -c 'import sys,json
for l in sys.stdin:
    m=json.loads(l)
    if m.get("reason")=="compiler-artifact" and m.get("executable") and m["target"]["name"]=="readme_shots": print(m["executable"])' | tail -1)"
[ -x "$TESTBIN" ] || { echo "readme_shots test binary not built"; exit 1; }
fail=0
FILE="$WORK/data/orders.csv"; LIMIT=280
shot() { # name size script [dark|light]; FILE and LIMIT (seconds) are read from the variables of the same name
  local name="$1" size="$2" script="$3" theme="${4:-dark}"
  QUOIN_HEADLESS_FILE="$FILE" QUOIN_SIZE="$size" QUOIN_THEME="$theme" QUOIN_PPP=2 QUOIN_LIMIT="$LIMIT" QUOIN_SCRIPT="focus:;wait:30;${script};shot:$OUT/$name.png;wait:30;exit:" \
    timeout 300 "$TESTBIN" --ignored --exact scripted_run >"$WORK/$name.log" 2>&1 || { echo "FAILED $name:"; tail -5 "$WORK/$name.log"; }
  python3 - "$OUT/$name.png" <<'PY' || fail=1
import struct, sys
p = sys.argv[1]
try:
    d = open(p, "rb").read(24)
    w, h = struct.unpack(">II", d[16:24])
except Exception as e:
    print("MISSING", p, e); sys.exit(1)
print(p, w, "x", h)
sys.exit(0 if w >= 2000 else 1)
PY
}
click() { echo "click:$1,$2;wait:5;release:$1,$2;wait:20;sleep:400;wait:30"; }
# T39 layout (side bar 240 px, file header, bottom panel half the dock): clicks re-measured headless; group-by shots are 1200x960 (key city, measure Row count)
GROUP="panel:groupby;sleep:800;wait:60;$(click 357 618);$(click 333 715);$(click 388 650);$(click 385 683);sleep:1500;wait:200"
SQLQ="sql:SELECT city, count(*) AS orders, round(sum(CAST(quantity AS INT)*CAST(unit_price AS DOUBLE)),2) AS revenue FROM orders GROUP BY city ORDER BY revenue DESC;sleep:2500;wait:100"

shot 01-grid            1200x520 "down;down;right;right;right;sleep:300;wait:30"
shot 02-cell-completion 1200x520 "down;down;right;right;text:Po;wait:5;sleep:1000;wait:30"
shot 03-sql             1200x760 "$SQLQ;sqledit:SELECT city, ord;wait:30;$(click 700 540);text:e;wait:5;sleep:1200;wait:6"
shot 04-stats           1200x700 "right;right;right;right;right;panel:stats;sleep:1500;wait:300;sleep:500;wait:200"
shot 05-groupby         1200x960 "$GROUP"
shot 06-replace         1200x640 "panel:replace;sleep:500;wait:60;$(click 486 420);text:Ghent;wait:5;$(click 486 452);text:Gent;wait:5;$(click 352 548);sleep:2500;wait:200"
shot 07-light-groupby   1200x960 "$GROUP" light
shot 08-light-sql       1200x760 "$SQLQ;sqledit:SELECT city, ord;wait:30;$(click 700 540);text:e;wait:5;sleep:1200;wait:6" light
# 09: the big file of the repo (qa/data/10gb.csv, made by qa/gen.py), once indexed. The tab shows the file name only. Skipped when the file is absent.
BIG="$HERE/qa/data/10gb.csv"
if [ -f "$BIG" ]; then FILE="$BIG"; LIMIT=280; shot 09-big-file 1200x520 "waitjob;wait:60;down;down;right;right;right;sleep:300;wait:60"; else echo "SKIP 09-big-file: $BIG missing"; fi
exit $fail
