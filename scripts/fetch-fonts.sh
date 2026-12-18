#!/usr/bin/env bash
# Restore the bundled fonts (Inter and JetBrains Mono, SIL Open Font License) with checksums.
# The fonts are binary files; they live in opencodepers/muslin under the same paths, so the
# Showcase workflow downloads them from there (or from any mirror) and verifies the SHA-256.
# Usage: bash scripts/fetch-fonts.sh [base-url]
set -euo pipefail

dest="crates/gouge-app/assets/fonts"
base="${1:-https://raw.githubusercontent.com/opencodepers/muslin/main/crates/muslin-app/assets/fonts}"
mkdir -p "$dest"
curl -fsSL "$base/Inter.ttf" -o "$dest/Inter.ttf"
curl -fsSL "$base/JetBrainsMono.ttf" -o "$dest/JetBrainsMono.ttf"
echo "29160a80ff49ddcab2c97711247e08b1fab27a484a329ce8b813d820dc559031  $dest/Inter.ttf" | sha256sum -c -
echo "48715a42ec242c21e9f02692891e147d022299a52e48d5e413e1a942193ffeda  $dest/JetBrainsMono.ttf" | sha256sum -c -
