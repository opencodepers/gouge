#!/usr/bin/env bash
# v1.3.0 showcase: real UV unwrap, UV-space map bakes and editor screenshots in both Primer
# themes (dark and light). Run from the repository root after
# `cargo build --release --locked -p gouge-cli -p gouge-app`.
# Usage: bash scripts/build-v13-showcase.sh [out_dir]
set -euo pipefail
if [ -f "$HOME/mesa/env.sh" ]; then source "$HOME/mesa/env.sh"; fi
G=./target/release/gouge
E=./target/release/gouge-editor
tmp=/tmp/gouge-v13-showcase
out="${1:-examples/renders}"
mkdir -p "$tmp" "$out"
rm -rf "$tmp"/*

echo "== scene: head res 64, polypaint fill and two paint strokes, two sculpt layers, then unwrap"
python3 - "$G" "$tmp" <<'PY'
import json, math, subprocess, sys
G, tmp = sys.argv[1], sys.argv[2]
p = f"{tmp}/head.gouge"
def run(*a):
    return subprocess.run([G, *a], check=True, capture_output=True, text=True).stdout
def on_head(x, y):
    # Front of the head: find z by raycast-free approximation from the starter shape.
    return f"{x:.3f},{y:.3f},0.24"
run("new", p, "--shape", "head", "--res", "64", "--name", "Stone head", "--force")
run("paint-fill", p, "--color", "#b0715a")
# Two rosy paint strokes across the cheeks (front of the head, z ~ 0.2).
pts1 = ";".join(on_head(-0.26 + 0.20 * i / 8, 0.02 + 0.03 * math.sin(i / 8 * math.pi)) for i in range(9))
pts2 = ";".join(on_head(0.06 + 0.20 * i / 8, 0.02 + 0.03 * math.sin(i / 8 * math.pi)) for i in range(9))
run("paint", p, "--points=" + pts1, "--color", "#c46a5a", "--radius", "0.07", "--strength", "0.75")
run("paint", p, "--points=" + pts2, "--color", "#c46a5a", "--radius", "0.07", "--strength", "0.75")
# Two sculpt layers with recorded strokes.
run("layer-add", p, "--name", "brow ridge")
run("brush", p, "--brush", "clay", "--points=-0.16,0.16,0.24;0.16,0.16,0.24", "--radius", "0.08", "--strength", "0.8")
run("layer-add", p, "--name", "cheek detail")
run("brush", p, "--brush", "draw", "--points=0.0,-0.10,0.24;0.05,-0.09,0.24", "--radius", "0.06", "--strength", "0.8")
d = json.loads(run("unwrap", p, "--json"))
print("unwrap:", {k: d[k] for k in ("island_count", "fallback_islands", "angle_distortion", "max_angle_distortion", "coverage", "ms")})
PY

echo "== UV-space baked maps: 6 maps at 1024, PNG 8-bit, tangent normals"
mkdir -p "$tmp/maps"
"$G" bake "$tmp/head.gouge" --out "$tmp/maps" --space uv --res 1024 --maps all --format png >/dev/null
for m in normal ao cavity curvature thickness color; do
  cp "$tmp/maps/$m.png" "$out/v13-map-$m.png"
done
echo "== 16-bit PNG and EXR samples"
"$G" bake "$tmp/head.gouge" --out "$tmp/maps16" --space uv --res 512 --maps normal,curvature --format png16 >/dev/null
"$G" bake "$tmp/head.gouge" --out "$tmp/mapsexr" --space uv --res 512 --maps normal --format exr >/dev/null
cp "$tmp/maps16/normal_16.png" "$out/v13-map-normal-16.png"
cp "$tmp/mapsexr/normal.exr" "$out/v13-map-normal.exr"

echo "== editor screenshots, dark and light Primer themes, 1440 x 900, llvmpipe"
shoot() {
  name="$1"; shift
  "$E" --screenshot "$out/$name" --open "$tmp/head.gouge" --width 1440 --height 900 "$@" >/dev/null
  echo "  $name"
}
shoot v13-editor-uv-dark.png --tab uv --view painted --theme dark --unwrap
shoot v13-editor-uv-light.png --tab uv --view painted --theme light --unwrap
shoot v13-editor-bake-dark.png --tab export --view painted --theme dark --bake "$tmp/ed-bake-dark" --bake-space uv --bake-res 512 --bake-maps all
shoot v13-editor-bake-light.png --tab export --view painted --theme light --bake "$tmp/ed-bake-light" --bake-space uv --bake-res 512 --bake-maps all
shoot v13-editor-layers-dark.png --tab subtools --view clay --theme dark
shoot v13-editor-layers-light.png --tab subtools --view clay --theme light
shoot v13-editor-paint-light.png --tab paint --view painted --theme light
shoot v13-editor-sculpt-dark.png --tab sculpt --view clay --theme dark

echo "done: $(ls "$out"/v13-* | wc -l) v1.3.0 files in $out"
