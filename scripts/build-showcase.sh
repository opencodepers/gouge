#!/usr/bin/env bash
# Regenerate every image in assets/showcase from the real engine and the real editor UI.
# Usage: bash scripts/build-showcase.sh [output-dir]
# Run from the repository root after `cargo build --release --locked -p gouge-cli -p gouge-app`.
# Needs a Vulkan device; on a machine without a GPU, Mesa lavapipe (llvmpipe) is enough.
set -euo pipefail

out="${1:-assets/showcase}"
tmp="${RUNNER_TEMP:-/tmp}/gouge-showcase"
rm -rf "$tmp"
mkdir -p "$out" "$tmp"

G=./target/release/gouge
E=./target/release/gouge-editor

echo "== stone head (head at 224, stone.json strokes, remesh 256)"
"$G" new "$tmp/stone-head.gouge" --shape head --res 224 --name "Stone head" --force
"$G" brush "$tmp/stone-head.gouge" --stroke examples/strokes/stone.json
"$G" remesh "$tmp/stone-head.gouge" --res 256
"$G" render "$tmp/stone-head.gouge" --out "$out/stone-head.png" \
  --width 1200 --height 1200 --supersample 2 --material stone --yaw 0.42 --pitch 0.08
"$G" render "$tmp/stone-head.gouge" --out "$out/stone-head-clay.png" \
  --width 1200 --height 1200 --supersample 2 --material clay --yaw=-0.62 --pitch 0.10

echo "== 13M+ triangle sphere (res 1200, one draw stroke)"
"$G" new "$tmp/ten-million.gouge" --shape sphere --res 1200 --name "Ten million sphere" --force
"$G" brush "$tmp/ten-million.gouge" --brush draw \
  --points "0.10,0.30,0.38;0.22,0.24,0.36;0.30,0.10,0.33" --radius 0.12 --strength 0.8
"$G" render "$tmp/ten-million.gouge" --out "$out/ten-million.png" \
  --width 1024 --height 1024 --supersample 1 --yaw 0.5 --pitch 0.16 --material clay

echo "== editor screenshot and social card"
"$E" --screenshot "$out/editor.png" --demo stone --width 1440 --height 900
"$E" --screenshot "$out/social-card.png" --social-card --width 1280 --height 640

rm -rf "$tmp"
ls -la "$out"
