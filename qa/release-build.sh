#!/bin/bash
# Release build without compiling DuckDB: links the OFFICIAL static archives of DuckDB 2.0.1 into one standalone binary each.
# Usage: qa/release-build.sh <amd64|arm64> <sha256 of duckdb-static-libs-osx-<arch>.tar.gz> [tag]
# CI (.github/workflows/release.yml) runs it on macos-15-intel with amd64; the same script runs locally with arm64 (CARGO_TARGET_DIR may be set).
# Output: dist/quoin, dist/quoin-gui and dist/quoin-<tag>-macos-<arch>.tar.gz. DUCKDB_LIB_DIR set here wins over .cargo/config.toml (dev, Homebrew).
set -euo pipefail
cd "$(dirname "$0")/.."
arch="$1"; sha="$2"; tag="${3:-${GITHUB_REF_NAME:-dev}}"
ver=v2.0.1
work="$(mktemp -d)"; trap 'rm -rf "$work"' EXIT
tgz="duckdb-static-libs-osx-$arch.tar.gz"
curl -fsSL --retry 3 -o "$work/$tgz" "https://github.com/duckdb/duckdb/releases/download/$ver/$tgz"
echo "$sha  $work/$tgz" | shasum -a 256 -c -
mkdir -p "$work/duckdb" && tar -xzf "$work/$tgz" -C "$work/duckdb"
export DUCKDB_STATIC=1 DUCKDB_LIB_DIR="$work/duckdb" DUCKDB_INCLUDE_DIR="$work/duckdb"
cargo build --release -p quoin-cli -p quoin-gui --features quoin-cli/sql,quoin-gui/sql
rel="${CARGO_TARGET_DIR:-target}/release"
name="quoin-$tag-macos-$arch"
rm -rf dist && mkdir -p "dist/$name"
cp "$rel/quoin" "$rel/quoin-gui" "dist/$name/"
cp README.md LICENSE THIRD-PARTY.md "dist/$name/"
# the binaries must be standalone: no library outside the system
for b in quoin quoin-gui; do
  bad="$(otool -L "dist/$name/$b" | tail -n +2 | awk '{print $1}' | grep -Ev '^(/usr/lib/|/System/Library/)' || true)"
  [ -z "$bad" ] || { echo "$b links a non-system library: $bad"; exit 1; }
done
cd "dist/$name"
./quoin --version
printf 'id,city,price\n1,Turin,2.5\n2,Cork,3\n3,Cork,1\n' > "$work/t.csv"
got="$(./quoin query "$work/t.csv" "SELECT city, sum(price) AS s FROM t_typed GROUP BY city ORDER BY city" | tr -d '\r')"
[ "$got" = "$(printf 'city,s\nCork,4.0\nTurin,2.5')" ] || { echo "query check failed: $got"; exit 1; }
cd ../..
cp "dist/$name/quoin" "dist/$name/quoin-gui" dist/
tar -C dist -czf "dist/$name.tar.gz" "$name"
ls -la dist
