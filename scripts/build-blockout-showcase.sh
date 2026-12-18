#!/usr/bin/env bash
# Regenerate the v0.6.0 blockout showcase images in examples/renders from the real engine.
# Usage: bash scripts/build-blockout-showcase.sh [output-dir]
# Run from the repository root after `cargo build --release --locked -p gouge-cli -p gouge-app`.
# Needs a Vulkan device; on a machine without a GPU, Mesa lavapipe (llvmpipe) is enough.
set -euo pipefail

out="${1:-examples/renders}"
tmp="${RUNNER_TEMP:-/tmp}/gouge-blockout-showcase"
rm -rf "$tmp"
mkdir -p "$out" "$tmp"

G=./target/release/gouge
E=./target/release/gouge-editor

echo "== v0.6.0 prompt blockout: mushroom house (offline shape grammar, seed 7, res 96)"
"$G" blockout "$tmp/mushroom.gouge" --prompt "mushroom house" --seed 7 --res 96 --smooth 1
"$G" render "$tmp/mushroom.gouge" --out "$out/v06-mushroom-blockout.png" \
  --width 1200 --height 1200 --supersample 2 --material clay --yaw 0.55 --pitch 0.12

echo "== v0.6.0 prompt blockout refined with real brush strokes and polypaint"
# Brush strokes on the blockout: draw a ridge along the cap front, build up the cap top,
# then smooth the cap edge. Each call is a real brush pass on the generated volume.
"$G" brush "$tmp/mushroom.gouge" --brush draw \
  --points="-0.24,0.28,0.32;-0.10,0.34,0.38;0.06,0.35,0.38;0.22,0.29,0.33" --radius 0.085 --strength 0.65
"$G" brush "$tmp/mushroom.gouge" --brush draw \
  --points="-0.16,0.42,0.06;-0.06,0.46,0.10;0.08,0.45,0.10;0.18,0.40,0.05" --radius 0.10 --strength 0.55
"$G" brush "$tmp/mushroom.gouge" --brush inflate \
  --points="0.0,-0.30,0.15;0.02,-0.18,0.16;0.0,-0.08,0.16" --radius 0.10 --strength 0.45
"$G" brush "$tmp/mushroom.gouge" --brush smooth \
  --points="-0.30,0.26,0.26;-0.20,0.30,0.33;-0.10,0.32,0.36" --radius 0.09 --strength 0.5
# Polypaint: warm red cap, pale stem, dark door.
"$G" paint "$tmp/mushroom.gouge" --color "#c24a32" --radius 0.24 \
  --points="-0.30,0.30,0.20;-0.16,0.36,0.28;0.0,0.38,0.30;0.16,0.36,0.28;0.30,0.30,0.20"
"$G" paint "$tmp/mushroom.gouge" --color "#c24a32" --radius 0.20 \
  --points="-0.14,0.44,0.02;0.0,0.47,0.04;0.14,0.44,0.02"
"$G" paint "$tmp/mushroom.gouge" --color "#d9c6a4" --radius 0.13 \
  --points="0.0,-0.48,0.16;0.0,-0.36,0.17;0.0,-0.24,0.17;0.0,-0.14,0.16"
"$G" paint "$tmp/mushroom.gouge" --color "#3a2a24" --radius 0.08 \
  --points="0.0,-0.45,0.22;0.0,-0.37,0.23;0.0,-0.30,0.23"
"$G" render "$tmp/mushroom.gouge" --out "$out/v06-mushroom-refined.png" \
  --width 1200 --height 1200 --supersample 2 --material clay --view painted --yaw 0.55 --pitch 0.12

echo "== v0.6.0 prompt blockout: dragon skull (seed 0, res 96)"
"$G" blockout "$tmp/dragon.gouge" --prompt "dragon skull" --seed 0 --res 96 --smooth 1
"$G" render "$tmp/dragon.gouge" --out "$out/v06-dragon-skull-blockout.png" \
  --width 1200 --height 1200 --supersample 2 --material stone --yaw 0.72 --pitch 0.10

echo "== v0.6.0 image blockout: checked-in mushroom silhouette PNG (64 x 64, res 96, depth 0.45)"
"$G" blockout "$tmp/image-mushroom.gouge" --image examples/blockout/mushroom.png \
  --res 96 --smooth 1 --depth-scale 0.45
"$G" render "$tmp/image-mushroom.gouge" --out "$out/v06-image-mushroom-blockout.png" \
  --width 1200 --height 1200 --supersample 2 --material terracotta --yaw 0.80 --pitch 0.14

echo "== v0.6.0 image blockout: asymmetric arrow PNG mirrored across X = 0 (res 96, depth 0.45)"
"$G" blockout "$tmp/image-arrow.gouge" --image examples/blockout/arrow.png \
  --res 96 --smooth 1 --depth-scale 0.45 --mirror-x
"$G" render "$tmp/image-arrow.gouge" --out "$out/v06-image-arrow-mirrored.png" \
  --width 1200 --height 1200 --supersample 2 --material clay --yaw 0.85 --pitch 0.16

echo "== v0.6.0 editor: Blockout section in the Subtools tab after a prompt blockout"
"$E" --screenshot "$out/v06-editor-blockout.png" --open "$tmp/mushroom.gouge" \
  --tab subtools --view painted --width 1440 --height 900

rm -rf "$tmp"
ls -la "$out" | grep v06
