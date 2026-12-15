#!/bin/bash
# Usage: [QUOIN_BIN=path] qa/run.sh [case-substring ...]   e.g. qa/run.sh bad_stray   (no arg = whole corpus)
# Exit: 0 all pass, 1 a non-ambiguous FAIL, 2 binary missing / no case matches.
Q="$(cd "$(dirname "$0")" && pwd)"
BIN="${QUOIN_BIN:-}"
if [ -z "$BIN" ]; then for c in "$Q/../target/release/quoin" "$Q/../target/debug/quoin"; do [ -x "$c" ] && { BIN="$c"; break; }; done; fi
[ -x "$BIN" ] || { echo "binary missing: build quoin (target/{release,debug}/quoin) or set QUOIN_BIN"; exit 2; }
python3 -I "$Q/mkcorpus.py" >/dev/null || exit 2
echo "binary: $BIN"
python3 -I "$Q/check.py" "$BIN" "$Q/corpus" "$@"
