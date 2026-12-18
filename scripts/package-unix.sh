#!/usr/bin/env bash
# Package built gouge and gouge-editor binaries for Linux or macOS.
# Usage: bash scripts/package-unix.sh <tag> <label>
# Run from the repository root after `cargo build --release --locked -p gouge-cli -p gouge-app`.
set -euo pipefail

tag="${1:?usage: package-unix.sh <tag> <label>}"
label="${2:?usage: package-unix.sh <tag> <label>}"

stage="dist/.stage"
rm -rf "$stage"
mkdir -p "$stage/examples/strokes" "$stage/examples/batch"
cp target/release/gouge "$stage/gouge"
cp target/release/gouge-editor "$stage/gouge-editor"
chmod +x "$stage/gouge" "$stage/gouge-editor"
cp README.md LICENSE "$stage/"
cp examples/README.md "$stage/examples/"
cp examples/strokes/*.json "$stage/examples/strokes/"
cp examples/batch/*.json "$stage/examples/batch/"

archive="gouge-${tag}-${label}.tar.gz"

tar -czf "dist/${archive}" -C "$stage" gouge gouge-editor README.md LICENSE examples
rm -rf "$stage"

if command -v sha256sum >/dev/null 2>&1; then
  hash="$(sha256sum "dist/${archive}" | awk '{print $1}')"
else
  hash="$(shasum -a 256 "dist/${archive}" | awk '{print $1}')"
fi
printf '%s  %s\n' "$hash" "$archive" > "dist/${archive}.sha256"

echo "Packaged dist/${archive}"
cat "dist/${archive}.sha256"
