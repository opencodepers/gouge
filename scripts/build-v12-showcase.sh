#!/usr/bin/env bash
# Regenerate the v1.2.0 showcase images in examples/renders from the real engine and the real editor.
# Usage: bash scripts/build-v12-showcase.sh [output-dir]
# Run from the repository root after `cargo build --release --locked -p gouge-cli -p gouge-app`.
# Needs a Vulkan device; on a machine without a GPU, Mesa lavapipe (llvmpipe) is enough.
set -euo pipefail

out="${1:-examples/renders}"
tmp="${RUNNER_TEMP:-/tmp}/gouge-showcase-v12"
rm -rf "$tmp"
mkdir -p "$out" "$tmp"

G=./target/release/gouge
E=./target/release/gouge-editor

echo "== stone head: editor Sculpt tab with the falloff curve editor open"
"$G" new "$tmp/head.gouge" --shape head --res 128 --name "Sculpt head" --force >/dev/null
"$G" brush "$tmp/head.gouge" --stroke examples/strokes/stone.json >/dev/null
"$E" --screenshot "$out/v12-editor-falloff-curve.png" --open "$tmp/head.gouge" \
  --tab sculpt --curve --width 1440 --height 900

echo "== bake 1024 maps from the stone head (front view)"
mkdir -p "$tmp/maps"
"$G" bake "$tmp/head.gouge" --out "$tmp/maps" --res 1024 --view front \
  --maps normal,ao,cavity >/dev/null
cp "$tmp/maps/normal.png" "$out/v12-map-normal.png"
cp "$tmp/maps/ao.png" "$out/v12-map-ao.png"
cp "$tmp/maps/cavity.png" "$out/v12-map-cavity.png"

echo "== editor Export tab after baking 512 maps"
"$E" --screenshot "$out/v12-editor-bake.png" --open "$tmp/head.gouge" \
  --tab export --bake "$tmp/ed-bake" --width 1440 --height 900

echo "== multires: sphere 64 -> 128 -> 256, fine grooves at 256, ridge at 128, bulge at 64, render at 256"
python3 - "$G" "$tmp" <<'PY'
import math, subprocess, sys
G, tmp = sys.argv[1], sys.argv[2]
p = f"{tmp}/multires.gouge"
def run(*a):
    subprocess.run([G, *a], check=True, stdout=subprocess.DEVNULL)
def front(x, y):
    return f"{x:.4f},{y:.4f},{math.sqrt(max(0.25 - x * x - y * y, 0.0)):.4f}"
run("new", p, "--shape", "sphere", "--res", "64", "--name", "Multires sphere", "--force")
run("subdivide", p)
run("subdivide", p)
# Level 2 (res 256): four fine ridges on the lower left of the sphere.
for gx in (-0.20, -0.16, -0.12, -0.08):
    pts = ";".join(front(gx, -0.22 + 0.28 * i / 15) for i in range(16))
    run("brush", p, "--brush", "draw", "--points=" + pts, "--radius", "0.018", "--strength", "0.85")
# Level 1 (res 128): a broader ridge arc across the upper half.
run("set-level", p, "--level", "1")
pts = ";".join(front(-0.30 + 0.05 * i, 0.10 + 0.09 * math.sin(i / 12.0 * math.pi)) for i in range(13))
run("brush", p, "--brush", "inflate", "--points=" + pts, "--radius", "0.055", "--strength", "0.75")
# Level 0 (res 64): a large bulge under the fine ridges; they ride on it when you go back up.
run("set-level", p, "--level", "0")
run("brush", p, "--brush", "inflate", "--points=" + front(-0.16, -0.10), "--radius", "0.25", "--strength", "1.0")
run("brush", p, "--brush", "inflate", "--points=" + front(-0.16, -0.10), "--radius", "0.20", "--strength", "1.0")
run("set-level", p, "--level", "2")
run("render", p, "--out", f"{tmp}/multires.png", "--width", "1200", "--height", "900",
    "--supersample", "2", "--material", "clay", "--yaw", "0.32", "--pitch", "0.12")
PY
mv "$tmp/multires.png" "$out/v12-multires.png"

echo "== new brushes: rows of draw bumps, clay, trim (shaved bump row) and polish (rounded bump row)"
python3 - "$G" "$tmp" <<'PY'
import math, subprocess, sys
G, tmp = sys.argv[1], sys.argv[2]
p = f"{tmp}/brushes.gouge"
def run(*a):
    subprocess.run([G, *a], check=True, stdout=subprocess.DEVNULL)
def front(x, y):
    return f"{x:.4f},{y:.4f},{math.sqrt(max(0.25 - x * x - y * y, 0.0)):.4f}"
xs = [-0.30, -0.15, 0.0, 0.15, 0.30]
run("new", p, "--shape", "sphere", "--res", "144", "--name", "Brush rows", "--force")
# Row 1: draw bumps for reference.
for x in xs:
    run("brush", p, "--brush", "draw", "--points=" + front(x, 0.30), "--radius", "0.055", "--strength", "0.9")
# Row 2: clay discs (planar layer).
for x in xs:
    run("brush", p, "--brush", "clay", "--points=" + front(x, 0.10), "--radius", "0.075", "--strength", "0.9")
# Row 3: draw bumps, then trim each peak flat with a dab at the same point.
for x in xs:
    run("brush", p, "--brush", "draw", "--points=" + front(x, -0.10), "--radius", "0.055", "--strength", "0.9")
    run("brush", p, "--brush", "trim", "--points=" + front(x, -0.10), "--radius", "0.055", "--strength", "1.0")
# Row 4: draw bumps, then trim + smooth each one with polish.
for x in xs:
    run("brush", p, "--brush", "draw", "--points=" + front(x, -0.30), "--radius", "0.055", "--strength", "0.9")
    run("brush", p, "--brush", "polish", "--points=" + front(x, -0.30), "--radius", "0.055", "--strength", "1.0")
run("render", p, "--out", f"{tmp}/brushes.png", "--width", "1200", "--height", "1000",
    "--supersample", "2", "--material", "clay", "--yaw", "0.18", "--pitch", "0.08")
PY
mv "$tmp/brushes.png" "$out/v12-brushes.png"

echo "== mask: blurred mask band, then a row of inflate bumps that skips the masked surface"
python3 - "$G" "$tmp" <<'PY'
import math, subprocess, sys
G, tmp = sys.argv[1], sys.argv[2]
p = f"{tmp}/mask.gouge"
def run(*a):
    subprocess.run([G, *a], check=True, stdout=subprocess.DEVNULL)
def front(x, y):
    return f"{x:.4f},{y:.4f},{math.sqrt(max(0.25 - x * x - y * y, 0.0)):.4f}"
run("new", p, "--shape", "sphere", "--res", "128", "--name", "Masked sphere", "--force")
pts = ";".join(front(-0.36 + 0.72 * i / 24, 0.0) for i in range(25))
run("brush", p, "--brush", "mask", "--points=" + pts, "--radius", "0.11", "--strength", "1.0")
run("mask-grow", p, "--steps", "2")
run("mask-blur", p, "--steps", "4")
for y in (0.22, -0.22):
    for x in (-0.24, 0.0, 0.24):
        run("brush", p, "--brush", "inflate", "--points=" + front(x, y), "--radius", "0.09", "--strength", "0.9")
# This dab is inside the masked band: the mask protects it, so nothing changes here.
run("brush", p, "--brush", "inflate", "--points=" + front(0.0, 0.0), "--radius", "0.09", "--strength", "0.9")
run("render", p, "--out", f"{tmp}/mask.png", "--width", "1200", "--height", "900",
    "--supersample", "2", "--material", "clay", "--yaw", "0.30", "--pitch", "0.12", "--view", "mask")
PY
mv "$tmp/mask.png" "$out/v12-mask.png"

echo "done: $(ls "$out"/v12-*.png | wc -l) v1.2.0 images in $out"
