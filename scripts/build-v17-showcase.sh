#!/usr/bin/env bash
# v1.7.0 showcase: cage high-to-low bake with a real cage preview, smoothed tangent normals,
# lasso/soft selection and selective bakes, painted seams and UV sets, multi-scale AO and
# curvature maps, and turntable export (PNG sequence and GIF), with the real release binaries
# (editor screenshots in both Primer themes, 1440 x 900, llvmpipe).
# Run from the repository root after `cargo build --release --locked -p gouge-cli -p gouge-app`.
# Usage: bash scripts/build-v17-showcase.sh [out_dir]
set -euo pipefail
if [ -f "$HOME/mesa/env.sh" ]; then source "$HOME/mesa/env.sh"; fi
G=./target/release/gouge
E=./target/release/gouge-editor
tmp=/tmp/gouge-v17-showcase
out="${1:-examples/renders}"
loop_def="0.2,0.0,0.36;0.141,0.141,0.36;0.0,0.2,0.36;-0.141,0.141,0.36;-0.2,0.0,0.36;-0.141,-0.141,0.36;0.0,-0.2,0.36;0.141,-0.141,0.36"
mkdir -p "$tmp" "$out"
rm -rf "$tmp"/*

echo "== cage scene: head res 24 with a res-48 high level; detail on the high level, painted seams, unwrap, cage bake against field resample"
python3 - "$G" "$tmp" <<'PY'
import json, math, subprocess, sys
G, tmp = sys.argv[1], sys.argv[2]
def run(*a):
    return subprocess.run([G, *a], check=True, capture_output=True, text=True).stdout
def js(*a):
    return json.loads(run(*a, "--json"))
p = f"{tmp}/cage-base.gouge"
run("new", p, "--shape", "head", "--res", "24", "--name", "Cage head", "--force")
run("paint-fill", p, "--color", "#9aa7b8")
run("subdivide", p)
run("set-level", p, "--level", "1")
run("brush", p, "--brush", "draw", "--points=0.0,0.30,0.28;0.05,0.30,0.28", "--radius", "0.16", "--strength", "0.85")
run("brush", p, "--brush", "draw", "--points=0.05,0.20,0.36;0.10,0.20,0.35", "--radius", "0.12", "--strength", "0.8")
run("brush", p, "--brush", "inflate", "--points=-0.07,0.12,0.36;-0.14,0.12,0.34", "--radius", "0.10", "--strength=-0.8")
run("set-level", p, "--level", "0")
ring = ";".join(f"{0.5*math.cos(i*math.tau/24):.4f},{0.04:.4f},{0.5*math.sin(i*math.tau/24):.4f}" for i in range(24))
s = js("seam", p, f"--points={ring}", "--radius", "0.02")
print(f"painted seams: segments={s['segments']}")
u = js("unwrap", p)
print(f"unwrap with seams: islands={u['island_count']} painted_seams={u['painted_seams']} mean_distortion={u['angle_distortion']:.4f}")
run("unwrap", p, "--add-set")
i = js("info", p)
print(f"doc: levels={i['level_count']} active_level={i['active_level']} vertices={i['vertices']} triangles={i['triangles']}")
c = js("bake", p, "--out", f"{tmp}/cage", "--space", "cage", "--res", "512", "--envelope", "0.08")
print(f"cage bake: high={c['high']} envelope={c['envelope']} coverage={c['coverage']:.3f} bake_ms={c['bake_ms']:.1f} files=" + ", ".join(f"{f['map']}:{f['bytes']}B" for f in c['files']))
u2 = js("bake", p, "--out", f"{tmp}/field", "--space", "uv", "--res", "512", "--maps", "normal,ao,curvature,ao_wide,curvature_wide")
print(f"field resample: bake_ms={u2['bake_ms']:.1f} files=" + ", ".join(f"{f['map']}:{f['bytes']}B" for f in u2['files']))
PY
for m in normal ao curvature; do
  cp "$tmp/cage/$m.png" "$out/v17-cage-$m.png"
done
cp "$tmp/field/normal.png" "$out/v17-field-normal.png"

echo "== multi-scale and selective scene: head res 48, a soft lasso on the front, full against selective UV bake"
python3 - "$G" "$tmp" <<'PY'
import json, subprocess, sys
G, tmp = sys.argv[1], sys.argv[2]
def run(*a):
    return subprocess.run([G, *a], check=True, capture_output=True, text=True).stdout
def js(*a):
    return json.loads(run(*a, "--json"))
p = f"{tmp}/multi-base.gouge"
run("new", p, "--shape", "head", "--res", "48", "--name", "Multi-scale head", "--force")
run("paint-fill", p, "--color", "#b0715a")
u = js("unwrap", p)
print(f"unwrap: islands={u['island_count']} mean_distortion={u['angle_distortion']:.4f}")
loop = "0.2,0.0,0.36;0.141,0.141,0.36;0.0,0.2,0.36;-0.141,0.141,0.36;-0.2,0.0,0.36;-0.141,-0.141,0.36;0.0,-0.2,0.36;0.141,-0.141,0.36"
sel = js("select", p, f"--points={loop}", "--mode", "replace", "--feather=0.06")
print(f"lasso: selected={sel['selection']['selected_cells']} full={sel['selection']['full_cells']} band={sel['selection']['band_cells']}")
b = js("bake", p, "--out", f"{tmp}/m_base", "--space", "uv", "--res", "512", "--maps", "ao,curvature")
print(f"full uv bake: bake_ms={b['bake_ms']:.1f} " + ", ".join(f"{f['map']}:{f['bytes']}B" for f in b['files']))
s = js("bake", p, "--out", f"{tmp}/m_sel", "--space", "uv", "--res", "512", "--maps", "ao,curvature,ao_wide,curvature_wide", "--select")
print(f"selective uv bake: select_only={s['select_only']} bake_ms={s['bake_ms']:.1f} " + ", ".join(f"{f['map']}:{f['bytes']}B" for f in s['files']))
PY
cp "$tmp/m_base/ao.png" "$out/v17-multiscale-ao.png"
cp "$tmp/m_sel/ao_wide.png" "$out/v17-multiscale-ao-wide.png"
cp "$tmp/m_base/curvature.png" "$out/v17-multiscale-curvature.png"
cp "$tmp/m_sel/curvature_wide.png" "$out/v17-multiscale-curvature-wide.png"
cp "$tmp/m_sel/ao.png" "$out/v17-selective-ao.png"
cp "$tmp/m_sel/curvature.png" "$out/v17-selective-curvature.png"

echo "== viewport overlays: seams, cage wire and the select view"
"$G" render "$tmp/cage-base.gouge" --out "$out/v17-seams-cage.png" --width 1024 --height 1024 --supersample 1 \
  --material clay --yaw 0.55 --pitch 0.12 --view clay --seams --cage 0.08 >/dev/null
"$G" render "$tmp/multi-base.gouge" --out "$out/v17-selection.png" --width 1024 --height 1024 --supersample 1 \
  --material clay --yaw 0.0 --pitch 0.05 --view select >/dev/null

echo "== turntable: head res 32 painted, 24 frames around Y at 512 px, PNG sequence and GIF"
python3 - "$G" "$tmp" <<'PY'
import json, subprocess, sys
G, tmp = sys.argv[1], sys.argv[2]
def run(*a):
    return subprocess.run([G, *a], check=True, capture_output=True, text=True).stdout
def js(*a):
    return json.loads(run(*a, "--json"))
p = f"{tmp}/turn.gouge"
run("new", p, "--shape", "head", "--res", "32", "--name", "Turn head", "--force")
run("paint-fill", p, "--color", "#8fa88f")
run("brush", p, "--brush", "draw", "--points=0.0,0.30,0.28;0.05,0.30,0.28", "--radius", "0.16", "--strength", "0.7")
t = js("turntable", p, "--out", f"{tmp}/turn", "--frames", "24", "--axis", "y", "--res", "512", "--fps", "12",
       "--start", "20", "--material", "clay", "--view", "painted", "--supersample", "1")
print(f"turntable: frames={t['frames']} axis={t['axis']} {t['width']}x{t['height']} fps={t['fps']} "
      f"png_count={t['png_count']} png_bytes={t['png_bytes']} gif_bytes={t['gif_bytes']} ms={t['ms']:.1f}")
PY
cp "$tmp/turn/turntable_000.png" "$out/v17-turntable-frame.png"
cp "$tmp/turn/turntable.gif" "$out/v17-turntable.gif"

echo "== editor screenshots, dark and light Primer themes, 1440 x 900 (everything above the fold)"
shoot() {
  name="$1"; shift
  "$E" --screenshot "$out/$name" --width 1440 --height 900 "$@" >/dev/null
  echo "  $name"
}
for theme in dark light; do
  shoot "v17-editor-uv-$theme.png" --open "$tmp/cage-base.gouge" --tab uv --view painted --theme "$theme" --uv-new-set
  shoot "v17-editor-cage-$theme.png" --open "$tmp/cage-base.gouge" --tab export --view painted --theme "$theme" \
    --bake "$tmp/shot-cage-$theme" --bake-space cage --bake-res 64 --cage-envelope 0.08 --cage-preview --turntable
  shoot "v17-editor-field-$theme.png" --open "$tmp/multi-base.gouge" --tab export --view painted --theme "$theme" \
    --unwrap --bake "$tmp/shot-field-$theme" --bake-space uv --bake-res 64 --bake-maps "ao,curvature,ao_wide,curvature_wide" --bake-wide --bake-select
  shoot "v17-editor-lasso-$theme.png" --open "$tmp/multi-base.gouge" --tab paint --view select --theme "$theme" \
    --lasso "$loop_def" --lasso-feather 0.06
done

if [ -d assets/showcase ]; then
  for f in "$out"/v17-*; do
    case "$f" in
      *.png|*.exr|*.gif) cp "$f" assets/showcase/ ;;
    esac
  done
fi
echo "done: $(ls "$out"/v17-* | wc -l) v1.7.0 files in $out"
