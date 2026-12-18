#!/usr/bin/env bash
# Regenerate the v1.0.0 showcase images in examples/renders from the real engine and the real editor.
# Usage: bash scripts/build-v10-showcase.sh [output-dir]
# Run from the repository root after `cargo build --release --locked -p gouge-cli -p gouge-app`.
# Needs a Vulkan device; on a machine without a GPU, Mesa lavapipe (llvmpipe) is enough.
set -euo pipefail

out="${1:-examples/renders}"
tmp="${RUNNER_TEMP:-/tmp}/gouge-showcase-v10"
rm -rf "$tmp"
mkdir -p "$out" "$tmp"

G=./target/release/gouge
E=./target/release/gouge-editor

echo "== stone head at res 128 with the stone strokes"
"$G" new "$tmp/head.gouge" --shape head --res 128 --name "Parity head" --force >/dev/null
"$G" brush "$tmp/head.gouge" --stroke examples/strokes/stone.json >/dev/null
"$G" render "$tmp/head.gouge" --out "$out/v10-layers-base.png" \
  --width 1200 --height 1200 --supersample 2 --material clay --yaw 0.42 --pitch 0.08 >/dev/null

echo "== morph layer: brow ridge recorded on its own layer, applied then muted"
"$G" layer-add "$tmp/head.gouge" --name "brow ridge" >/dev/null
"$G" brush "$tmp/head.gouge" --brush inflate \
  --points "0.02,0.22,0.43;0.10,0.24,0.41;0.18,0.21,0.40;0.06,0.10,0.47" \
  --radius 0.12 --strength 0.7 >/dev/null
"$G" render "$tmp/head.gouge" --out "$out/v10-layers-applied.png" \
  --width 1200 --height 1200 --supersample 2 --material clay --yaw 0.42 --pitch 0.08 >/dev/null
"$G" layer-mute "$tmp/head.gouge" --layer 0 --muted true >/dev/null
"$G" render "$tmp/head.gouge" --out "$out/v10-layers-muted.png" \
  --width 1200 --height 1200 --supersample 2 --material clay --yaw 0.42 --pitch 0.08 >/dev/null
"$G" layer-mute "$tmp/head.gouge" --layer 0 --muted false >/dev/null

echo "== split by polygroup: painted group 2 on the brow, split, render both parts in polygroup view"
cp "$tmp/head.gouge" "$tmp/split.gouge"
"$G" layer-select "$tmp/split.gouge" >/dev/null
"$G" group-paint "$tmp/split.gouge" --points "0.06,0.20,0.44;0.14,0.22,0.42;0.0,0.22,0.45" \
  --radius 0.12 --group 2 >/dev/null
"$G" paint-fill "$tmp/split.gouge" --group 2 --color "#c94a35" >/dev/null
"$G" subtool-split "$tmp/split.gouge" --group 2 >/dev/null
# Render shows every visible subtool, so hide the other part for each view.
"$G" subtool-select "$tmp/split.gouge" --index 0 >/dev/null
"$G" subtool-visible "$tmp/split.gouge" --index 1 --visible false >/dev/null
"$G" render "$tmp/split.gouge" --out "$out/v10-split-source.png" \
  --width 1200 --height 1200 --supersample 2 --material clay --view polygroup \
  --yaw 0.42 --pitch 0.08 --distance 3.2 >/dev/null
"$G" subtool-select "$tmp/split.gouge" --index 1 >/dev/null
"$G" subtool-visible "$tmp/split.gouge" --index 0 --visible false >/dev/null
"$G" subtool-visible "$tmp/split.gouge" --index 1 --visible true >/dev/null
"$G" render "$tmp/split.gouge" --out "$out/v10-split-part.png" \
  --width 1200 --height 1200 --supersample 2 --material clay --view polygroup \
  --yaw 0.42 --pitch 0.08 --distance 3.2 >/dev/null

echo "== retopology with edge-loop guidance (wireframe)"
"$G" render "$tmp/head.gouge" --out "$out/v10-retopo-loops.png" \
  --width 1200 --height 1200 --supersample 2 --material clay --yaw 0.42 --pitch 0.08 \
  --retopo 2500 --wireframe >/dev/null

echo "== editor: Subtools tab with the morph-layer controls"
"$E" --screenshot "$out/v10-editor-layers.png" --open "$tmp/head.gouge" \
  --tab subtools --width 1440 --height 900

echo "done: $(ls "$out"/v10-*.png | wc -l) v10.0.0 images in $out"
