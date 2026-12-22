#!/usr/bin/env bash
# v1.6.0 showcase: clip-curve stroke mode, deformer bake keeping higher levels, shell copies and
# the multi-ray thickness check, rendered with the real release binaries (editor screenshots in
# both Primer themes, 1440 x 900, llvmpipe). Run from the repository root after
# `cargo build --release --locked -p gouge-cli -p gouge-app`.
# Usage: bash scripts/build-v16-showcase.sh [out_dir]
set -euo pipefail
if [ -f "$HOME/mesa/env.sh" ]; then source "$HOME/mesa/env.sh"; fi
G=./target/release/gouge
E=./target/release/gouge-editor
tmp=/tmp/gouge-v16-showcase
out="${1:-examples/renders}"
mkdir -p "$tmp" "$out"
rm -rf "$tmp"/*

echo "== clip scene: sphere res 64, plane cut against stroke dabs along a curved path"
python3 - "$G" "$tmp" <<'PY'
import json, shutil, subprocess, sys
G, tmp = sys.argv[1], sys.argv[2]
def run(*a):
    return subprocess.run([G, *a], check=True, capture_output=True, text=True).stdout
def js(*a):
    return json.loads(run(*a, "--json"))
p = f"{tmp}/clip-base.gouge"
run("new", p, "--shape", "sphere", "--res", "64", "--name", "Clip sphere", "--force")
run("paint-fill", p, "--color", "#9aa7b8")
run("brush", p, "--brush", "draw", "--points=0.0,0.48,0.04;0.11,0.46,0.06;0.2,0.4,0.08", "--radius", "0.12", "--strength", "0.8")
pts = "-0.28,0.4,0.02;-0.1,0.455,0.02;0.1,0.455,0.02;0.28,0.4,0.02"
for mode in ("plane", "stroke"):
    q = f"{tmp}/clip-{mode}.gouge"
    shutil.copy(p, q)
    d = js("brush", q, "--brush", "clip-curve", "--clip-mode", mode, f"--points={pts}", "--radius", "0.18", "--strength", "1.0")
    s = d["strokes"][0]
    i = js("info", q)
    print(f"clip-curve {mode}: dabs={s['dabs']} blocks={s['blocks_changed']} ms={s['ms']:.2f} vertices={i['vertices']} triangles={i['triangles']}")
PY
"$G" render "$tmp/clip-plane.gouge" --out "$out/v16-clip-plane.png" --width 1024 --height 1024 --supersample 1 \
  --material clay --yaw 0.40 --pitch 0.12 --view painted >/dev/null
"$G" render "$tmp/clip-stroke.gouge" --out "$out/v16-clip-stroke.png" --width 1024 --height 1024 --supersample 1 \
  --material clay --yaw 0.40 --pitch 0.12 --view painted >/dev/null

echo "== bake scene: sphere res 24 with three levels, a layer stroke and two deformers, live and baked"
python3 - "$G" "$tmp" <<'PY'
import json, shutil, subprocess, sys
G, tmp = sys.argv[1], sys.argv[2]
def run(*a):
    return subprocess.run([G, *a], check=True, capture_output=True, text=True).stdout
def js(*a):
    return json.loads(run(*a, "--json"))
p = f"{tmp}/bake-live.gouge"
run("new", p, "--shape", "sphere", "--res", "24", "--name", "Baked sphere", "--force")
run("paint-fill", p, "--color", "#8fa88f")
run("subdivide", p); run("subdivide", p)
run("set-level", p, "--level", "0")
run("layer-add", p, "--name", "morph")
run("brush", p, "--brush", "draw", "--points=-0.05,0.5,0;0.08,0.495,0", "--radius", "0.16", "--strength", "0.6")
run("deform", p, "--kind", "bend", "--axis", "x", "--strength", "0.35")
run("deform", p, "--kind", "taper", "--axis", "y", "--strength", "0.4")
b = js("info", p)
print(f"live: levels={b['level_count']} vertices={b['vertices']} triangles={b['triangles']} layer_blocks={js('layers', p)['layers'][0]['blocks']}")
shutil.copy(p, f"{tmp}/bake-baked.gouge")
d = js("deform", f"{tmp}/bake-baked.gouge", "--bake")
a = js("info", f"{tmp}/bake-baked.gouge")
print(f"baked: levels_baked={d['levels_baked']} higher_levels_kept={d['higher_levels_kept']} layers_resampled={d['layers_resampled']} ms={d['ms']:.2f} levels={a['level_count']} vertices={a['vertices']} triangles={a['triangles']}")
PY
"$G" render "$tmp/bake-live.gouge" --out "$out/v16-bake-live.png" --width 1024 --height 1024 --supersample 1 \
  --material clay --yaw 0.40 --pitch 0.12 --view painted >/dev/null
"$G" render "$tmp/bake-baked.gouge" --out "$out/v16-bake-baked.png" --width 1024 --height 1024 --supersample 1 \
  --material clay --yaw 0.40 --pitch 0.12 --view painted >/dev/null

echo "== shell scene: sphere res 64 with colour, a polygroup, a masked cap and a layer stroke; copy and no-copy, 9-ray check"
python3 - "$G" "$tmp" <<'PY'
import json, shutil, subprocess, sys
G, tmp = sys.argv[1], sys.argv[2]
def run(*a):
    return subprocess.run([G, *a], check=True, capture_output=True, text=True).stdout
def js(*a):
    return json.loads(run(*a, "--json"))
p = f"{tmp}/shell-base.gouge"
run("new", p, "--shape", "sphere", "--res", "64", "--name", "Shell sphere", "--force")
run("paint-fill", p, "--color", "#b0715a")
run("group-paint", p, "--points=0,0.45,0;0.1,0.43,0", "--radius", "0.25", "--group", "2")
run("brush", p, "--brush", "mask", "--points=0,0.47,0;0.1,0.45,0;0.2,0.4,0", "--radius", "0.18", "--strength", "0.9")
run("mask-blur", p, "--steps", "1")
run("layer-add", p, "--name", "morph")
run("brush", p, "--brush", "draw", "--points=0.42,0.25,0.1;0.38,0.32,0.15", "--radius", "0.12", "--strength", "0.6")
q = f"{tmp}/shell.gouge"
shutil.copy(p, q)
d = js("extract-shell", q, "--thickness", "0.08", "--smooth", "2", "--source", "mask")
print(f"extract-shell copy: masks={d['masks_copied']} color={d['color_cells']} groups={d['groups_copied']} layers={d['layers_copied']} blocks={d['active_blocks']} triangles={d['triangles']} ms={d['ms']:.2f}")
c = js("thickness-check", q, "--min-thickness", "0.30", "--rays", "9", "--cone-deg", "60", "--mark")
print(f"thickness-check 9 rays 60 deg: cells={c['cells_checked']} thin={c['thin_cells']} void={c['void_cells']} min={c['min_measured']:.4f} ms={c['ms']:.2f}")
shutil.copy(q, f"{tmp}/shell-marked.gouge")
r = f"{tmp}/shell-nocopy.gouge"
shutil.copy(p, r)
n = js("extract-shell", r, "--thickness", "0.08", "--smooth", "2", "--source", "mask", "--no-copy")
print(f"extract-shell no-copy: masks={n['masks_copied']} color={n['color_cells']} groups={n['groups_copied']} layers={n['layers_copied']} blocks={n['active_blocks']}")
PY
"$G" render "$tmp/shell.gouge" --out "$out/v16-shell-copy.png" --width 1024 --height 1024 --supersample 1 \
  --material clay --yaw 0.40 --pitch 0.12 --view painted --preview --cavity 0.8 --curvature 0.8 >/dev/null
"$G" render "$tmp/shell-marked.gouge" --out "$out/v16-thickness-multiray.png" --width 1024 --height 1024 --supersample 1 \
  --material clay --yaw 0.40 --pitch 0.12 --view mask >/dev/null

echo "== editor screenshots, dark and light Primer themes, 1440 x 900 (everything above the fold)"
shoot() {
  name="$1"; shift
  "$E" --screenshot "$out/$name" --width 1440 --height 900 "$@" >/dev/null
  echo "  $name"
}
shoot v16-editor-clip-dark.png --open "$tmp/clip-base.gouge" --tab sculpt --view painted --theme dark --brush clip-curve --clip-mode stroke
shoot v16-editor-clip-light.png --open "$tmp/clip-base.gouge" --tab sculpt --view painted --theme light --brush clip-curve --clip-mode stroke
shoot v16-editor-shell-dark.png --open "$tmp/shell-base.gouge" --tab shell --view painted --theme dark \
  --shell "0.08,2,mask" --thickness-check --thin-min 0.3 --rays 9 --cone-deg 60 --mark-thin
shoot v16-editor-shell-light.png --open "$tmp/shell-base.gouge" --tab shell --view painted --theme light \
  --shell "0.08,2,mask" --thickness-check --thin-min 0.3 --rays 9 --cone-deg 60 --mark-thin
shoot v16-editor-deform-dark.png --open "$tmp/bake-live.gouge" --tab deform --view painted --theme dark
shoot v16-editor-deform-light.png --open "$tmp/bake-live.gouge" --tab deform --view painted --theme light

if [ -d assets/showcase ]; then
  for f in "$out"/v16-*; do
    case "$f" in
      *.png|*.exr) cp "$f" assets/showcase/ ;;
    esac
  done
fi
echo "done: $(ls "$out"/v16-* | wc -l) v1.6.0 files in $out"
