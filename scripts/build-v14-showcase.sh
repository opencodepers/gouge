#!/usr/bin/env bash
# v1.4.0 showcase: curve sculpting, dynamic topology, painted mask export/import and material
# preview rendered with the real release binaries (editor screenshots in both Primer themes,
# 1440 wide, llvmpipe). Run from the repository root after
# `cargo build --release --locked -p gouge-cli -p gouge-app`.
# Usage: bash scripts/build-v14-showcase.sh [out_dir]
set -euo pipefail
if [ -f "$HOME/mesa/env.sh" ]; then source "$HOME/mesa/env.sh"; fi
G=./target/release/gouge
E=./target/release/gouge-editor
tmp=/tmp/gouge-v14-showcase
out="${1:-examples/renders}"
mkdir -p "$tmp" "$out"
rm -rf "$tmp"/*

echo "== scene: sculpted head res 64 (paint, three layers, brow curve, unwrap, cavity mask)"
python3 - "$G" "$tmp" <<'PY'
import json, os, shutil, subprocess, sys
G, tmp = sys.argv[1], sys.argv[2]
p = f"{tmp}/head.gouge"
brow = "-0.26,0.16,0.24;-0.12,0.20,0.26;0.02,0.21,0.27;0.16,0.19,0.25;0.28,0.14,0.22"
def run(*a):
    return subprocess.run([G, *a], check=True, capture_output=True, text=True).stdout
def js(*a):
    return json.loads(run(*a, "--json"))
run("new", p, "--shape", "head", "--res", "64", "--name", "Stone head", "--force")
run("paint-fill", p, "--color", "#b0715a")
run("layer-add", p, "--name", "brow ridge")
run("brush", p, "--brush", "clay", "--points=-0.16,0.16,0.24;0.16,0.16,0.24", "--radius", "0.08", "--strength", "0.8")
run("layer-add", p, "--name", "eye sockets")
run("brush", p, "--brush", "draw", "--points=-0.12,0.10,0.24;-0.08,0.10,0.24", "--radius", "0.05", "--strength", "0.55")
run("brush", p, "--brush", "draw", "--points=0.12,0.10,0.24;0.08,0.10,0.24", "--radius", "0.05", "--strength", "0.55")
run("layer-add", p, "--name", "cheek detail")
run("brush", p, "--brush", "clay", "--points=0.02,-0.10,0.24;0.07,-0.09,0.24", "--radius", "0.06", "--strength", "0.7")
# The brow curve is stored on the document (not sculpted yet): the editor shots draw its handles.
c = js("curve", p, "--points", brow, "--brush", "clay", "--radius", "0.07", "--strength", "0.7",
       "--samples", "16", "--name", "brow arc")
print("curve:", {k: c["curve"][k] for k in ("name", "points", "closed", "samples", "sample_points", "length")})
run("unwrap", p)
m = js("mask-cavity", p)
print("mask-cavity:", {"protected_cells": m["protected_cells"], "mask_blocks": m["mask_blocks"]})
PY

BROW="-0.26,0.16,0.24;-0.12,0.20,0.26;0.02,0.21,0.27;0.16,0.19,0.25;0.28,0.14,0.22"

echo "== curve sculpt: render before and after sculpting along the stored brow curve"
cp "$tmp/head.gouge" "$tmp/curve.gouge"
"$G" render "$tmp/curve.gouge" --out "$out/v14-curve-before.png" --width 768 --height 768 --supersample 1 \
  --material clay --yaw 0.30 --pitch 0.12 >/dev/null
"$G" curve "$tmp/curve.gouge" --apply 0 --json > "$tmp/curve-apply.json"
"$G" render "$tmp/curve.gouge" --out "$out/v14-curve-after.png" --width 768 --height 768 --supersample 1 \
  --material clay --yaw 0.30 --pitch 0.12 --preview --cavity 0.8 --curvature 0.8 >/dev/null
python3 - "$tmp/curve-apply.json" <<'PY'
import json, sys
d = json.load(open(sys.argv[1]))
s = d["stroke"]
print("curve --apply:", {"dabs": s["dabs"], "blocks_changed": s["blocks_changed"], "ms": round(s["ms"], 1)})
PY

echo "== dynamic topology: head res 48, layer 'wrinkle', a radius 0.03 clay stroke refines on the fly"
"$G" new "$tmp/dyn.gouge" --shape head --res 48 --name "Wrinkle pass" --force >/dev/null
"$G" layer-add "$tmp/dyn.gouge" --name wrinkle >/dev/null
"$G" brush "$tmp/dyn.gouge" --brush draw --points="0.0,0.02,0.24" --radius 0.12 --strength 0.6 >/dev/null
"$G" brush "$tmp/dyn.gouge" --brush clay --points="0.0,0.02,0.26" --radius 0.03 --strength 0.8 --dyn-topo --json |
  python3 -c 'import json,sys; d=json.load(sys.stdin); s=d["strokes"][0]; print("dyn-topo stroke:", {"dyn_topo_steps": s["dyn_topo_steps"], "res": d["resolution"], "dabs": s["dabs"], "blocks_changed": s["blocks_changed"], "ms": round(s["ms"],1)})'

echo "== painted mask map: export 1024 px through the UV layout, then import into a cleared copy"
"$G" mask-export "$tmp/head.gouge" --out "$tmp/mask" --res 1024 --json > "$tmp/mask-export.json"
cp "$tmp/mask/mask.png" "$out/v14-mask-1024.png"
cp "$tmp/head.gouge" "$tmp/masked.gouge"
"$G" mask-export "$tmp/head.gouge" --out "$tmp/mask" --res 1024 >/dev/null
"$G" mask-clear "$tmp/masked.gouge" >/dev/null
"$G" mask-import "$tmp/masked.gouge" --png "$tmp/mask/mask.png" --json > "$tmp/mask-import.json"
python3 - "$tmp/mask-export.json" "$tmp/mask-import.json" <<'PY'
import json, sys
e = json.load(open(sys.argv[1])); i = json.load(open(sys.argv[2]))
print("mask-export:", {k: e[k] for k in ("resolution", "bytes", "masked_cells", "mask_blocks")}, "ms", round(e["ms"], 1))
print("mask-import:", {k: i[k] for k in ("protected_cells", "mask_blocks", "cells")}, "ms", round(i["ms"], 1))
PY

echo "== material preview renders: head res 64, 1024 x 1024, clay, 1x supersample"
"$G" render "$tmp/head.gouge" --out "$out/v14-render-plain.png" --width 1024 --height 1024 --supersample 1 \
  --material clay --yaw 0.36 --pitch 0.10 >/dev/null
"$G" render "$tmp/head.gouge" --out "$out/v14-render-preview-clay.png" --width 1024 --height 1024 --supersample 1 \
  --material clay --yaw 0.36 --pitch 0.10 --preview --cavity 0.8 --curvature 0.8 >/dev/null
cp "$tmp/head.gouge" "$tmp/stone.gouge"
"$G" subtool-material "$tmp/stone.gouge" --index 0 --material stone >/dev/null
"$G" render "$tmp/stone.gouge" --out "$out/v14-render-preview-stone.png" --width 1024 --height 1024 --supersample 1 \
  --yaw 0.36 --pitch 0.10 --preview --cavity 0.8 --curvature 0.8 >/dev/null

echo "== editor screenshots, dark and light Primer themes, 1440 wide, llvmpipe"
shoot() {
  name="$1"; shift
  "$E" --screenshot "$out/$name" --width 1440 "$@" >/dev/null
  echo "  $name"
}
shoot v14-editor-curves-dark.png --open "$tmp/head.gouge" --height 900 --tab sculpt --view clay --theme dark --curve "$BROW"
shoot v14-editor-curves-light.png --open "$tmp/head.gouge" --height 900 --tab sculpt --view clay --theme light --curve "$BROW"
shoot v14-editor-preview-dark.png --open "$tmp/head.gouge" --height 1200 --tab sculpt --view clay --theme dark --preview --cavity 0.8 --curvature 0.8
shoot v14-editor-preview-light.png --open "$tmp/head.gouge" --height 1200 --tab sculpt --view clay --theme light --preview --cavity 0.8 --curvature 0.8
shoot v14-editor-dyntopo-dark.png --open "$tmp/dyn.gouge" --height 1200 --tab sculpt --view clay --theme dark --dyn-topo
shoot v14-editor-mask-dark.png --open "$tmp/masked.gouge" --height 1200 --tab paint --view mask --theme dark --import-mask "$tmp/mask/mask.png"
shoot v14-editor-mask-light.png --open "$tmp/masked.gouge" --height 1200 --tab paint --view mask --theme light --import-mask "$tmp/mask/mask.png"

if [ -d assets/showcase ]; then
  for f in "$out"/v14-*; do
    case "$f" in
      *.png|*.exr) cp "$f" assets/showcase/ ;;
    esac
  done
fi

echo "done: $(ls "$out"/v14-* | wc -l) v1.4.0 files in $out"
