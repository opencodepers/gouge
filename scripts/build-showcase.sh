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

echo "== close-up detail of the stone head"
"$G" render "$tmp/stone-head.gouge" --out "$out/stone-head-detail.png" \
  --width 1200 --height 1200 --supersample 2 --material stone --yaw 0.34 --pitch 0.06 --distance 1.75

echo "== before and after remesh (coarse field, then remesh with one smoothing pass)"
"$G" new "$tmp/remesh.gouge" --shape head --res 64 --name "Remesh test" --force
"$G" brush "$tmp/remesh.gouge" --stroke examples/strokes/stone.json
"$G" render "$tmp/remesh.gouge" --out "$out/remesh-before.png" \
  --width 1200 --height 1200 --supersample 2 --material clay --yaw 0.42 --pitch 0.08 --distance 2.35
"$G" remesh "$tmp/remesh.gouge" --voxel-size-mm 0.4 --smooth 1
"$G" render "$tmp/remesh.gouge" --out "$out/remesh-after.png" \
  --width 1200 --height 1200 --supersample 2 --material clay --yaw 0.42 --pitch 0.08 --distance 2.35

echo "== multires: head 64 -> 128 -> 256, stone detail at level 2, low stroke at base, back to level 2"
"$G" new "$tmp/multires.gouge" --shape head --res 64 --name "Multires head" --force
"$G" subdivide "$tmp/multires.gouge"
"$G" subdivide "$tmp/multires.gouge"
"$G" brush "$tmp/multires.gouge" --stroke examples/strokes/stone.json
"$G" render "$tmp/multires.gouge" --out "$out/multires-high.png" \
  --width 1200 --height 1200 --supersample 2 --material stone --yaw 0.42 --pitch 0.08 --distance 2.35
"$G" set-level "$tmp/multires.gouge" --level 0
"$G" brush "$tmp/multires.gouge" --brush inflate --points "0.0,-0.35,0.35;0.1,-0.3,0.38" --radius 0.22 --strength 0.6
"$G" render "$tmp/multires.gouge" --out "$out/multires-low.png" \
  --width 1200 --height 1200 --supersample 2 --material stone --yaw 0.42 --pitch 0.08 --distance 2.35
"$G" set-level "$tmp/multires.gouge" --level 2
"$G" render "$tmp/multires.gouge" --out "$out/multires-high-after-low.png" \
  --width 1200 --height 1200 --supersample 2 --material stone --yaw 0.42 --pitch 0.08 --distance 2.35

echo "== remesh polish: same coarse head remeshed plain and with --project"
"$G" new "$tmp/project.gouge" --shape head --res 64 --name "Project test" --force
"$G" brush "$tmp/project.gouge" --stroke examples/strokes/stone.json
"$G" remesh "$tmp/project.gouge" --voxel-size-mm 0.4 --smooth 1
"$G" render "$tmp/project.gouge" --out "$out/remesh-project-plain.png" \
  --width 1200 --height 1200 --supersample 2 --material clay --yaw 0.42 --pitch 0.08 --distance 2.35
"$G" new "$tmp/project.gouge" --shape head --res 64 --name "Project test" --force
"$G" brush "$tmp/project.gouge" --stroke examples/strokes/stone.json
"$G" remesh "$tmp/project.gouge" --voxel-size-mm 0.4 --smooth 1 --project
"$G" render "$tmp/project.gouge" --out "$out/remesh-project-projected.png" \
  --width 1200 --height 1200 --supersample 2 --material clay --yaw 0.42 --pitch 0.08 --distance 2.35

echo "== v0.4.0 retopology wireframe of the stone head"
"$G" render "$tmp/stone-head.gouge" --retopo 2500 --wireframe --out "$out/retopo-head.png" \
  --width 1200 --height 1200 --supersample 2 --material stone --yaw 0.42 --pitch 0.08

echo "== v0.4.0 subtools: split-by-polygroup part and a two-subtool document"
"$G" new "$tmp/split.gouge" --shape sphere --res 96 --name "Split demo" --force
"$G" group-paint "$tmp/split.gouge" --points "0.42,0.10,0.0;0.40,0.18,0.0" --radius 0.2 --group 2
"$G" subtool-split "$tmp/split.gouge" --group 2
"$G" subtool-visible "$tmp/split.gouge" --index 0 --visible false
"$G" subtool-select "$tmp/split.gouge" --index 1
"$G" render "$tmp/split.gouge" --out "$out/subtool-split.png" \
  --width 1200 --height 1200 --supersample 2 --material terracotta --yaw 0.55 --pitch 0.12
"$G" new "$tmp/subtools.gouge" --shape sphere --res 96 --name "Two parts" --force
"$G" subtool-add "$tmp/subtools.gouge" --shape sphere --res 96 --name "stone orb" --material stone --offset "0.78,0.24,0.0"
"$G" subtool-select "$tmp/subtools.gouge" --index 0
"$G" subtool-rename "$tmp/subtools.gouge" --index 0 --name "clay body"
"$G" render "$tmp/subtools.gouge" --out "$out/subtools.png" \
  --width 1200 --height 1200 --supersample 2 --material clay --yaw 0.35 --pitch 0.12

echo "== v0.5.0 polypaint: painted stone head in colour, mask overlay, polygroup view"
cp "$tmp/stone-head.gouge" "$tmp/paint-head.gouge"
"$G" paint "$tmp/paint-head.gouge" --points "0.17,0.055,0.43;0.18,0.05,0.42;0.12,0.10,0.44;0.08,-0.02,0.47" --radius 0.13 --color "#c94a35"
"$G" paint "$tmp/paint-head.gouge" --points "-0.17,0.055,0.43;-0.18,0.05,0.42;-0.12,0.10,0.44;-0.08,-0.02,0.47" --radius 0.13 --color "#c94a35"
"$G" paint "$tmp/paint-head.gouge" --points "0.14,0.14,0.42;0.20,0.15,0.38" --radius 0.055 --color "#2f6fae"
"$G" paint "$tmp/paint-head.gouge" --points "-0.14,0.14,0.42;-0.20,0.15,0.38" --radius 0.055 --color "#2f6fae"
"$G" paint "$tmp/paint-head.gouge" --points "0.0,0.30,0.38;0.10,0.27,0.37;0.19,0.22,0.35" --radius 0.09 --color "#d9a441"
"$G" paint "$tmp/paint-head.gouge" --points "0.0,0.30,0.38;-0.10,0.27,0.37;-0.19,0.22,0.35" --radius 0.09 --color "#d9a441"
"$G" paint "$tmp/paint-head.gouge" --points "0.0,0.02,0.49;0.0,-0.05,0.48" --radius 0.06 --color "#7a4a9c"
"$G" render "$tmp/paint-head.gouge" --out "$out/polypaint-head.png" \
  --width 1200 --height 1200 --supersample 2 --material clay --yaw 0.42 --pitch 0.08 --view painted
cp "$tmp/paint-head.gouge" "$tmp/mask-head.gouge"
"$G" group-paint "$tmp/mask-head.gouge" --points "0.0,0.18,0.42;0.07,0.24,0.39;0.14,0.16,0.39" --radius 0.17 --group 2
"$G" mask-group "$tmp/mask-head.gouge" --group 2
"$G" mask-grow "$tmp/mask-head.gouge" --steps 1
"$G" render "$tmp/mask-head.gouge" --out "$out/mask-overlay.png" \
  --width 1200 --height 1200 --supersample 2 --material clay --yaw 0.42 --pitch 0.08 --view mask
cp "$tmp/stone-head.gouge" "$tmp/groups-head.gouge"
"$G" group-paint "$tmp/groups-head.gouge" --points "0.35,0.18,0.30;0.38,0.26,0.24" --radius 0.16 --group 1
"$G" group-paint "$tmp/groups-head.gouge" --points "-0.35,0.18,0.30;-0.38,0.26,0.24" --radius 0.16 --group 2
"$G" group-paint "$tmp/groups-head.gouge" --points "0.0,0.36,0.28;0.08,0.38,0.24" --radius 0.18 --group 3
"$G" group-paint "$tmp/groups-head.gouge" --points "0.0,-0.55,0.20;0.10,-0.50,0.22" --radius 0.20 --group 4
"$G" render "$tmp/groups-head.gouge" --out "$out/polygroups.png" \
  --width 1200 --height 1200 --supersample 2 --material clay --yaw 0.42 --pitch 0.08 --view polygroup

echo "== v0.5.0 insert mesh: sphere with a rotated cylinder joined by remesh"
"$G" new "$tmp/insert.gouge" --shape sphere --res 192 --name "Insert demo" --force
"$G" insert-mesh "$tmp/insert.gouge" --shape cylinder --at "0.52,0.10,0.0" --size 0.42 --rotation "0,0,25"
"$G" render "$tmp/insert.gouge" --out "$out/insert-mesh.png" \
  --width 1200 --height 1200 --supersample 2 --material stone --yaw 0.35 --pitch 0.14

echo "== editor screenshot and social card"
"$E" --screenshot "$out/editor.png" --open "$tmp/paint-head.gouge" --view painted --tab paint --width 1440 --height 900
"$E" --screenshot "$out/social-card.png" --social-card --width 1280 --height 640

rm -rf "$tmp"
ls -la "$out"
