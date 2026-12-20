#!/usr/bin/env bash
# Regenerate the v1.1.0 showcase images in examples/renders from the real engine and the real editor.
# Usage: bash scripts/build-v11-showcase.sh [output-dir]
# Run from the repository root after `cargo build --release --locked -p gouge-cli -p gouge-app`.
# Needs a Vulkan device; on a machine without a GPU, Mesa lavapipe (llvmpipe) is enough.
set -euo pipefail

out="${1:-examples/renders}"
tmp="${RUNNER_TEMP:-/tmp}/gouge-showcase-v11"
rm -rf "$tmp"
mkdir -p "$out" "$tmp"

G=./target/release/gouge
E=./target/release/gouge-editor

echo "== radial + mirror symmetry: eight radial copies of a front stroke, mirrored top to bottom"
"$G" new "$tmp/radial.gouge" --shape sphere --res 144 --name "Radial sphere" \
  --radial 8 --symmetry-y --force >/dev/null
"$G" brush "$tmp/radial.gouge" --brush inflate \
  --points "0.14,-0.32,0.3578;0.14,-0.16,0.4525;0.14,0.0,0.48;0.14,0.16,0.4525;0.14,0.32,0.3578" \
  --radius 0.10 --strength 0.7 >/dev/null
"$G" render "$tmp/radial.gouge" --out "$out/v11-radial-symmetry.png" \
  --width 1200 --height 1200 --supersample 2 --material stone --yaw 0.55 --pitch 0.22 >/dev/null

echo "== lazy mouse: the same saw-tooth stroke on two spheres, plain (right) and lazy (left)"
python3 - "$G" "$tmp" <<'PY'
import math, subprocess, sys
G, tmp = sys.argv[1], sys.argv[2]
p = f"{tmp}/lazy.gouge"
subprocess.run([G, "new", p, "--shape", "sphere", "--res", "96", "--name", "Lazy mouse", "--force"],
               check=True, stdout=subprocess.DEVNULL)
subprocess.run([G, "subtool-add", p, "--shape", "sphere", "--res", "96", "--name", "lazy",
                "--material", "clay", "--offset", "1.15,0.0,0"], check=True, stdout=subprocess.DEVNULL)
def zigzag(dx):
    pts = []
    for i in range(17):
        x = -0.32 + 0.04 * i
        y = 0.06 if i % 2 == 0 else -0.06
        z = math.sqrt(max(0.25 - x * x - y * y, 0.0))
        pts.append(f"{x + dx:.4f},{y:.4f},{z:.4f}")
    return ";".join(pts)
# Active subtool 1 (left, x - 1.15): the same stroke with lazy mouse on.
subprocess.run([G, "brush", p, "--brush", "inflate", "--points=" + zigzag(-1.15),
                "--radius", "0.03", "--strength", "0.8", "--lazy", "0.12"],
               check=True, stdout=subprocess.DEVNULL)
# Subtool 0 (right, x 0): the same stroke with lazy mouse off.
subprocess.run([G, "subtool-select", p, "--index", "0"], check=True, stdout=subprocess.DEVNULL)
subprocess.run([G, "brush", p, "--brush", "inflate", "--points=" + zigzag(0.0),
                "--radius", "0.03", "--strength", "0.8"],
               check=True, stdout=subprocess.DEVNULL)
subprocess.run([G, "render", p, "--out", f"{tmp}/lazy.png", "--width", "1400", "--height", "800",
                "--supersample", "2", "--material", "clay", "--yaw", "0.0", "--pitch", "0.05"],
               check=True, stdout=subprocess.DEVNULL)
PY
mv "$tmp/lazy.png" "$out/v11-lazy-mouse.png"

echo "== per-subtool materials: one merged render with clay, terracotta and graphite subtools"
"$G" new "$tmp/mat.gouge" --shape sphere --res 96 --name "Materials" --force >/dev/null
"$G" subtool-add "$tmp/mat.gouge" --shape torus --res 96 --name "torus" \
  --material terracotta --offset "1.0,0.0,0" >/dev/null
"$G" subtool-add "$tmp/mat.gouge" --shape cube --res 96 --name "cube" \
  --material graphite --offset "-1.0,0.0,0" >/dev/null
"$G" render "$tmp/mat.gouge" --out "$out/v11-subtool-materials.png" \
  --width 1400 --height 700 --supersample 2 --yaw 0.35 --pitch 0.18 >/dev/null

echo "== editor: Sculpt tab with symmetry X/Y/Z, radial, lazy mouse and camera presets"
"$G" new "$tmp/head.gouge" --shape head --res 128 --name "Sculpt head" --force >/dev/null
"$G" brush "$tmp/head.gouge" --stroke examples/strokes/stone.json >/dev/null
"$E" --screenshot "$out/v11-editor-sculpt.png" --open "$tmp/head.gouge" \
  --tab sculpt --width 1440 --height 900

echo "done: $(ls "$out"/v11-*.png | wc -l) v1.1.0 images in $out"
