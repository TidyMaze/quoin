#!/bin/bash
# Usage: [CSVEDIT_BIN=path] qa/run.sh [case-substring ...]   e.g. qa/run.sh bad_stray   (no arg = whole corpus)
# Exit: 0 all pass, 1 a non-ambiguous FAIL, 2 binary missing / no case matches.
Q="$(cd "$(dirname "$0")" && pwd)"
BIN="${CSVEDIT_BIN:-}"
if [ -z "$BIN" ]; then for c in "$Q/../target/release/csvedit" "$Q/../target/debug/csvedit"; do [ -x "$c" ] && { BIN="$c"; break; }; done; fi
[ -x "$BIN" ] || { echo "binary missing: build csvedit (target/{release,debug}/csvedit) or set CSVEDIT_BIN"; exit 2; }
python3 -I "$Q/mkcorpus.py" >/dev/null || exit 2
echo "binary: $BIN"
python3 -I "$Q/check.py" "$BIN" "$Q/corpus" "$@"
