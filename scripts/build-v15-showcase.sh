#!/usr/bin/env bash
# v1.5.0 showcase: hard-surface brushes, editable deformers, shell extraction and the thickness
# and cavity check, rendered with the real release binaries (editor screenshots in both Primer
# themes, 1440 x 900, llvmpipe). Run from the repository root after
# `cargo build --release --locked -p gouge-cli -p gouge-app`.
# Usage: bash scripts/build-v15-showcase.sh [out_dir]
set -euo pipefail
if [ -f "$HOME/mesa/env.sh" ]; then source "$HOME/mesa/env.sh"; fi
G=./target/release/gouge
E=./target/release/gouge-editor
tmp=/tmp/gouge-v15-showcase
out="${1:-examples/renders}"
mkdir -p "$tmp" "$out"
rm -rf "$tmp"/*

echo "== hard-surface scene: head res 64 with raised clay detail, before and after the new brushes"
python3 - "$G" "$tmp" <<'PY'
import json, shutil, subprocess, sys
G, tmp = sys.argv[1], sys.argv[2]
def run(*a):
    return subprocess.run([G, *a], check=True, capture_output=True, text=True).stdout
def js(*a):
    return json.loads(run(*a, "--json"))
p = f"{tmp}/hard-before.gouge"
run("new", p, "--shape", "head", "--res", "64", "--name", "Hard-surface head", "--force")
run("paint-fill", p, "--color", "#b0715a")
# Raised detail the hard-surface brushes can cut and polish.
run("brush", p, "--brush", "draw", "--points=0.0,0.20,0.44;0.09,0.18,0.43;0.16,0.15,0.42", "--radius", "0.10", "--strength", "1.0")
run("brush", p, "--brush", "clay", "--points=-0.15,0.12,0.42;-0.05,0.14,0.435", "--radius", "0.09", "--strength", "1.0")
run("brush", p, "--brush", "draw", "--points=0.06,-0.06,0.49;0.14,-0.03,0.47", "--radius", "0.08", "--strength", "0.9")
b = js("info", p)
print(f"base head: vertices={b['vertices']} triangles={b['triangles']}")
shutil.copy(p, f"{tmp}/hard-after.gouge")
for brush, pts, radius in (
    ("hpolish", "0.0,0.20,0.45;0.07,0.185,0.44;0.14,0.16,0.43", "0.11"),
    ("trim-outer", "-0.15,0.12,0.43;-0.09,0.13,0.44;-0.03,0.14,0.44", "0.10"),
    ("flatten-plane", "0.06,-0.06,0.50;0.10,-0.045,0.49;0.14,-0.03,0.48", "0.09"),
):
    d = js("brush", f"{tmp}/hard-after.gouge", "--brush", brush, f"--points={pts}", "--radius", radius, "--strength", "1.0")
    s = d["strokes"][0]
    print(f"{brush}: dabs={s['dabs']} blocks={s['blocks_changed']} stroke_ms={s['ms']:.2f}")
a = js("info", f"{tmp}/hard-after.gouge")
print(f"after hpolish + trim-outer + flatten-plane: vertices={a['vertices']} triangles={a['triangles']}")
shutil.copy(f"{tmp}/hard-after.gouge", f"{tmp}/clip.gouge")
d = js("brush", f"{tmp}/clip.gouge", "--brush", "clip-curve", "--points=-0.26,0.30,0.38;-0.09,0.33,0.40;0.09,0.33,0.40;0.26,0.30,0.38", "--radius", "0.10", "--strength", "1.0")
c = js("info", f"{tmp}/clip.gouge")
print(f"clip-curve: blocks={d['strokes'][0]['blocks_changed']} stroke_ms={d['strokes'][0]['ms']:.2f} vertices={c['vertices']} triangles={c['triangles']}")
PY
"$G" render "$tmp/hard-before.gouge" --out "$out/v15-hard-before.png" --width 1024 --height 1024 --supersample 1 \
  --material clay --yaw 0.36 --pitch 0.10 --view painted --preview --cavity 0.8 --curvature 0.8 >/dev/null
"$G" render "$tmp/hard-after.gouge" --out "$out/v15-hard-after.png" --width 1024 --height 1024 --supersample 1 \
  --material clay --yaw 0.36 --pitch 0.10 --view painted --preview --cavity 0.8 --curvature 0.8 >/dev/null
"$G" render "$tmp/clip.gouge" --out "$out/v15-clip-curve.png" --width 1024 --height 1024 --supersample 1 \
  --material clay --yaw 0.36 --pitch 0.10 --view painted --preview --cavity 0.8 --curvature 0.8 >/dev/null

echo "== deformer scene: head res 64, plain, four live deformers, then baked"
python3 - "$G" "$tmp" <<'PY'
import json, shutil, subprocess, sys
G, tmp = sys.argv[1], sys.argv[2]
def run(*a):
    return subprocess.run([G, *a], check=True, capture_output=True, text=True).stdout
def js(*a):
    return json.loads(run(*a, "--json"))
p = f"{tmp}/deform-plain.gouge"
run("new", p, "--shape", "head", "--res", "64", "--name", "Deformed head", "--force")
run("paint-fill", p, "--color", "#9aa7b8")
b = js("info", p)
print(f"plain: vertices={b['vertices']} triangles={b['triangles']} deformers={len(b['deformers'])}")
shutil.copy(p, f"{tmp}/deform-live.gouge")
for kind, axis, strength in (("bend", "x", 0.35), ("twist", "y", 0.45), ("taper", "y", 0.25), ("squash", "z", -0.20)):
    d = js("deform", f"{tmp}/deform-live.gouge", "--kind", kind, "--axis", axis, "--strength", str(strength))
    print(f"add {kind} {axis} {strength:+.2f}: count={len(d['deformers'])} ms={d['ms']:.2f}")
l = js("info", f"{tmp}/deform-live.gouge")
print(f"live: vertices={l['vertices']} triangles={l['triangles']} deformers={len(l['deformers'])}")
shutil.copy(f"{tmp}/deform-live.gouge", f"{tmp}/deform-baked.gouge")
d = js("deform", f"{tmp}/deform-baked.gouge", "--bake")
k = js("info", f"{tmp}/deform-baked.gouge")
print(f"baked: baked={d['baked']} active_blocks={d['active_blocks']} ms={d['ms']:.2f} vertices={k['vertices']} triangles={k['triangles']} deformers={len(k['deformers'])}")
PY
"$G" render "$tmp/deform-plain.gouge" --out "$out/v15-deform-plain.png" --width 1024 --height 1024 --supersample 1 \
  --material clay --yaw 0.36 --pitch 0.10 --view painted >/dev/null
"$G" render "$tmp/deform-live.gouge" --out "$out/v15-deform-live.png" --width 1024 --height 1024 --supersample 1 \
  --material clay --yaw 0.36 --pitch 0.10 --view painted >/dev/null
"$G" render "$tmp/deform-baked.gouge" --out "$out/v15-deform-baked.png" --width 1024 --height 1024 --supersample 1 \
  --material clay --yaw 0.36 --pitch 0.10 --view painted >/dev/null

echo "== shell scene: sphere res 64, masked cap, extracted shell and thin-cell mask"
python3 - "$G" "$tmp" <<'PY'
import json, shutil, subprocess, sys
G, tmp = sys.argv[1], sys.argv[2]
def run(*a):
    return subprocess.run([G, *a], check=True, capture_output=True, text=True).stdout
def js(*a):
    return json.loads(run(*a, "--json"))
p = f"{tmp}/shell-base.gouge"
run("new", p, "--shape", "sphere", "--res", "64", "--name", "Shell sphere", "--force")
run("paint-fill", p, "--color", "#8fa88f")
run("brush", p, "--brush", "mask", "--points=0,0.47,0;0.1,0.45,0;0.2,0.4,0", "--radius", "0.2", "--strength", "0.95")
run("mask-blur", p, "--steps", "2")
shutil.copy(p, f"{tmp}/shell.gouge")
d = js("extract-shell", f"{tmp}/shell.gouge", "--thickness", "0.08", "--smooth", "2", "--source", "mask")
print(f"extract-shell 0.08 smooth 2: region_cells={d['region_cells']} blocks={d['active_blocks']} triangles={d['triangles']} ms={d['ms']:.2f}")
run("subtool-select", f"{tmp}/shell.gouge", "--index", "1")
c = js("thickness-check", f"{tmp}/shell.gouge", "--min-thickness", "0.30", "--cavity-threshold", "1.0", "--max-regions", "8")
print(f"thickness-check 0.30: cells={c['cells_checked']} thin={c['thin_cells']} ({c['thin_percent']:.2f}%) cavity={c['cavity_cells']} regions={c['region_count']} min={c['min_measured']:.4f} ms={c['ms']:.2f}")
m = js("thickness-check", f"{tmp}/shell.gouge", "--min-thickness", "0.30", "--mark")
print(f"mark thin cells: masked={m['masked_cells']} ms={m['ms']:.2f}")
shutil.copy(f"{tmp}/shell.gouge", f"{tmp}/shell-marked.gouge")
PY
"$G" render "$tmp/shell.gouge" --out "$out/v15-shell.png" --width 1024 --height 1024 --supersample 1 \
  --material clay --yaw 0.36 --pitch 0.10 --view painted --preview --cavity 0.8 --curvature 0.8 >/dev/null
"$G" render "$tmp/shell-marked.gouge" --out "$out/v15-thickness-mask.png" --width 1024 --height 1024 --supersample 1 \
  --material clay --yaw 0.36 --pitch 0.10 --view mask >/dev/null

echo "== editor screenshots, dark and light Primer themes, 1440 x 900 (everything above the fold)"
shoot() {
  name="$1"; shift
  "$E" --screenshot "$out/$name" --width 1440 --height 900 "$@" >/dev/null
  echo "  $name"
}
shoot v15-editor-deform-dark.png --open "$tmp/deform-live.gouge" --tab deform --view painted --theme dark
shoot v15-editor-deform-light.png --open "$tmp/deform-live.gouge" --tab deform --view painted --theme light
shoot v15-editor-shell-dark.png --open "$tmp/shell-base.gouge" --tab shell --view painted --theme dark \
  --shell "0.08,2,mask" --thickness-check --thin-min 0.3 --mark-thin
shoot v15-editor-shell-light.png --open "$tmp/shell-base.gouge" --tab shell --view painted --theme light \
  --shell "0.08,2,mask" --thickness-check --thin-min 0.3 --mark-thin
shoot v15-editor-sculpt-dark.png --open "$tmp/hard-before.gouge" --tab sculpt --view painted --theme dark
shoot v15-editor-sculpt-light.png --open "$tmp/hard-before.gouge" --tab sculpt --view painted --theme light

if [ -d assets/showcase ]; then
  for f in "$out"/v15-*; do
    case "$f" in
      *.png|*.exr) cp "$f" assets/showcase/ ;;
    esac
  done
fi
echo "done: $(ls "$out"/v15-* | wc -l) v1.5.0 files in $out"
