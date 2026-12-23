#!/usr/bin/env bash
# v1.8.0 showcase: hand UV editing with snapping, packing fill ratio and UDIM tiles, per-edge
# seam picking, offset-shell cage projection with a per-vertex bake margin and per-map coverage,
# cone-traced AO with denoise and 32-bit float EXR, and the camera-orbit turntable with
# per-frame GIF palettes and animated WebP, with the real release binaries (editor screenshots in
# both Primer themes, 1440 x 900, llvmpipe).
# Run from the repository root after `cargo build --release --locked -p gouge-cli -p gouge-app`.
# Usage: bash scripts/build-v18-showcase.sh [out_dir]
set -euo pipefail
if [ -f "$HOME/mesa/env.sh" ]; then source "$HOME/mesa/env.sh"; fi
G=./target/release/gouge
E=./target/release/gouge-editor
tmp=/tmp/gouge-v18-showcase
out="${1:-examples/renders}"
mkdir -p "$tmp" "$out"
rm -rf "$tmp"/*

echo "== UV scene: head res 24 with a res-48 high level; unwrap, hand edits, pack, UDIM 1002, edge pick, UDIM bake"
python3 - "$G" "$tmp" <<'PY'
import json, subprocess, sys
G, tmp = sys.argv[1], sys.argv[2]
def run(*a):
    return subprocess.run([G, *a], check=True, capture_output=True, text=True).stdout
def js(*a):
    return json.loads(run(*a, "--json"))
p = f"{tmp}/uv-base.gouge"
run("new", p, "--shape", "head", "--res", "24", "--name", "v18 head", "--force")
run("paint-fill", p, "--color", "#9aa7b8")
run("subdivide", p)
run("set-level", p, "--level", "1")
run("brush", p, "--brush", "draw", "--points=0.0,0.30,0.28;0.05,0.30,0.28", "--radius", "0.16", "--strength", "0.85")
run("brush", p, "--brush", "draw", "--points=0.05,0.20,0.36;0.10,0.20,0.35", "--radius", "0.12", "--strength", "0.8")
run("set-level", p, "--level", "0")
u = js("unwrap", p)
print(f"unwrap: islands={u['island_count']} mean_distortion={u['angle_distortion']:.4f} coverage={u['coverage']:.3f}")
s = js("seam", p, "--view", "front", "--u", "0.5", "--v", "0.35")
print(f"edge pick: triangle={s['pick']['triangle']} edge={s['pick']['edge']} length={s['pick']['length']:.3f} segments={s['segments']}")
m = js("uv", p, "--islands")
isl = m["islands"]
target = sorted(isl, key=lambda i: i["uv_area"])[-2]["index"]
js("uv", p, "--move", str(target), "--du", "-0.02", "--dv", "0.03", "--snap", "0.05")
js("uv", p, "--rotate", str(target), "--deg", "15", "--snap", "0.05")
js("uv", p, "--scale", str(target), "--factor", "0.9", "--snap", "0.05")
pack = js("uv", p, "--pack", "--margin-px", "2")
print(f"pack: islands={pack['islands']} tiles={pack['tiles']} fill_ratio={pack['fill_ratio']:.4f}")
t = js("uv", p, "--tile", str(target), "--udim", "1002")
pk = js("uv", p, "--pack", "--margin-px", "2")
js("uv", p, "--activate-tile", "1002")
print(f"repack across tiles: tiles={pk['tiles']} fill_ratio={pk['fill_ratio']:.4f}")
print(f"tiles: used={t['tiles']} active=1002")
e = js("export", p, f"{tmp}/uv.obj")
print(f"obj export: uvs={e['uvs']} uv_udim={e['uv_udim']} uv_tiles={e['uv_tiles']}")
for tile in ("1001", "1002"):
    b = js("bake", p, "--out", f"{tmp}/uvmap", "--space", "uv", "--res", "512", "--maps", "normal,ao", "--ao-cone", "--ao-samples", "64", "--ao-denoise", "1")
print("udim bake files: " + ", ".join(f"{f['file']}:{f['bytes']}B" for f in b["files"]))
print("udim coverage: " + ", ".join(f"{c['map']} {1001 + c['tile']}={c['coverage']:.3f}" for c in b["map_coverage"]))
PY
for f in "$tmp"/uvmap/*.png; do
  n=$(basename "$f")
  cp "$f" "$out/v18-uv-udim-$n"
done

echo "== cage scene: ray against offset shell with positive and negative margins, cone AO, EXR 32"
python3 - "$G" "$tmp" <<'PY'
import json, subprocess, sys
G, tmp = sys.argv[1], sys.argv[2]
def run(*a):
    return subprocess.run([G, *a], check=True, capture_output=True, text=True).stdout
def js(*a):
    return json.loads(run(*a, "--json"))
p = f"{tmp}/cage.gouge"
run("new", p, "--shape", "head", "--res", "24", "--name", "v18 cage", "--force")
run("paint-fill", p, "--color", "#9aa7b8")
run("subdivide", p)
run("set-level", p, "--level", "1")
run("brush", p, "--brush", "draw", "--points=0.0,0.30,0.28;0.05,0.30,0.28", "--radius", "0.16", "--strength", "0.85")
run("brush", p, "--brush", "draw", "--points=0.05,0.20,0.36;0.10,0.20,0.35", "--radius", "0.12", "--strength", "0.8")
run("set-level", p, "--level", "0")
run("unwrap", p)
base = ["bake", p, "--space", "cage", "--res", "512", "--envelope", "0.08"]
for tag, extra in (
    ("ray", ["--cage-mode", "ray"]),
    ("offset-plus", ["--cage-mode", "offset", "--margin", "0.02", "--cage-rays", "5", "--cage-cone", "20"]),
    ("offset-minus", ["--cage-mode", "offset", "--margin", "-0.02", "--cage-rays", "5", "--cage-cone", "20"]),
):
    d = js(*base, "--out", f"{tmp}/cage-{tag}", *extra)
    print(f"cage {tag}: mode={d['cage_mode']} margin={d['margin']:+.2f} bake_ms={d['bake_ms']:.1f} coverage={d['coverage']:.3f} " +
          ", ".join(f"{c['map']}={c['coverage']:.3f}" for c in d["map_coverage"]))
d = js(*base, "--out", f"{tmp}/cage-exr32", "--cage-mode", "offset", "--margin", "0.02", "--format", "exr32",
       "--ao-cone", "--ao-samples", "64", "--ao-denoise", "1")
print("cage exr32: " + ", ".join(f"{f['file']}:{f['bytes']}B" for f in d["files"]))
PY
cp "$tmp/cage-ray/ao.png" "$out/v18-cage-ray-ao.png"
cp "$tmp/cage-offset-plus/ao.png" "$out/v18-cage-offset-margin-plus-ao.png"
cp "$tmp/cage-offset-minus/ao.png" "$out/v18-cage-offset-margin-minus-ao.png"
cp "$tmp/cage-offset-plus/normal.png" "$out/v18-cage-offset-normal.png"
cp "$tmp/cage-exr32/normal.exr" "$out/v18-cage-offset-normal-exr32.exr"
cp "$tmp/cage-exr32/ao.exr" "$out/v18-cage-offset-ao-exr32.exr"

echo "== cone AO and EXR 32: head res 48; baseline hemisphere AO against cone AO with and without denoise"
python3 - "$G" "$tmp" <<'PY'
import json, subprocess, sys
G, tmp = sys.argv[1], sys.argv[2]
def run(*a):
    return subprocess.run([G, *a], check=True, capture_output=True, text=True).stdout
def js(*a):
    return json.loads(run(*a, "--json"))
p = f"{tmp}/ao.gouge"
run("new", p, "--shape", "head", "--res", "48", "--name", "v18 AO", "--force")
run("unwrap", p)
for tag, extra in (
    ("baseline", []),
    ("cone64-denoise", ["--ao-cone", "--ao-samples", "64", "--ao-cone-deg", "60", "--ao-denoise", "1"]),
    ("cone64-raw", ["--ao-cone", "--ao-samples", "64", "--ao-cone-deg", "60", "--ao-denoise", "0"]),
):
    d = js("bake", p, "--out", f"{tmp}/ao-{tag}", "--space", "uv", "--res", "512", "--maps", "ao", *extra)
    print(f"ao {tag}: bake_ms={d['bake_ms']:.1f} coverage={d['coverage']:.3f} bytes={d['files'][0]['bytes']} " +
          ", ".join(f"{c['map']}={c['coverage']:.3f}" for c in d["map_coverage"]))
e = js("bake", p, "--out", f"{tmp}/ao-exr32", "--space", "uv", "--res", "512", "--maps", "ao,curvature", "--format", "exr32",
       "--ao-cone", "--ao-samples", "64", "--ao-denoise", "1")
print("exr32: " + ", ".join(f"{f['file']}:{f['bytes']}B" for f in e["files"]))
PY
cp "$tmp/ao-baseline/ao.png" "$out/v18-ao-baseline.png"
cp "$tmp/ao-cone64-raw/ao.png" "$out/v18-ao-cone64-raw.png"
cp "$tmp/ao-cone64-denoise/ao.png" "$out/v18-ao-cone64-denoised.png"
cp "$tmp/ao-exr32/ao.exr" "$out/v18-ao-cone64.exr"
cp "$tmp/ao-exr32/curvature.exr" "$out/v18-curvature.exr"

echo "== orbit turntable: head res 32 painted, 24 frames around Y, camera orbit 0->360 at elevation 20, per-frame GIF palettes and WebP"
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
t = js("turntable", p, "--out", f"{tmp}/turn-orbit", "--frames", "24", "--res", "512", "--fps", "12",
       "--path", "orbit", "--end", "360", "--elevation", "20", "--gif-palette", "frame",
       "--material", "clay", "--view", "painted", "--supersample", "1")
print(f"orbit turntable: frames={t['frames']} {t['width']}x{t['height']} fps={t['fps']} path={t['path']} palette={t['gif_palette']} "
      f"end={t['end_deg']} elev={t['elevation_deg']} radius={t['radius']:.2f} png_bytes={t['png_bytes']} "
      f"gif_bytes={t['gif_bytes']} webp_bytes={t['webp_bytes']} ms={t['ms']:.1f}")
s = js("turntable", p, "--out", f"{tmp}/turn-spin", "--frames", "24", "--axis", "y", "--res", "512", "--fps", "12",
       "--start", "20", "--gif-palette", "global", "--material", "clay", "--view", "painted", "--supersample", "1")
print(f"spin turntable: palette={s['gif_palette']} png_bytes={s['png_bytes']} gif_bytes={s['gif_bytes']} webp_bytes={s['webp_bytes']} ms={s['ms']:.1f}")
PY
cp "$tmp/turn-orbit/turntable_000.png" "$out/v18-orbit-frame-000.png"
cp "$tmp/turn-orbit/turntable_012.png" "$out/v18-orbit-frame-012.png"
cp "$tmp/turn-orbit/turntable.gif" "$out/v18-orbit-turntable.gif"
cp "$tmp/turn-orbit/turntable.webp" "$out/v18-orbit-turntable.webp"

echo "== editor screenshots, dark and light Primer themes, 1440 x 900 (every new control above the fold)"
shoot() {
  name="$1"; shift
  "$E" --screenshot "$out/$name" --width 1440 --height 900 "$@" >/dev/null
  echo "  $name"
}
for theme in dark light; do
  shoot "v18-editor-uv-$theme.png" --open "$tmp/uv-base.gouge" --tab uv --view painted --theme "$theme" \
    --uv-island 1 --uv-snap 0.05 --uv-pick-edge --uv-pack-margin 3
  shoot "v18-editor-cage-$theme.png" --open "$tmp/cage.gouge" --tab export --view painted --theme "$theme" \
    --bake "$tmp/shot-cage-$theme" --bake-space cage --bake-res 256 --bake-format exr32 --cage-envelope 0.08 \
    --cage-mode offset --bake-margin 0.02 --cage-rays 6 --cage-cone 25 --ao-cone --ao-samples 32
  shoot "v18-editor-orbit-$theme.png" --open "$tmp/uv-base.gouge" --tab export --view painted --theme "$theme" \
    --unwrap --bake "$tmp/shot-orbit-$theme" --bake-space uv --bake-res 64 --bake-maps ao --ao-cone --ao-samples 16 \
    --turntable --turntable-orbit --turntable-end 240 --turntable-elevation 25 --turntable-radius 1.2 --gif-per-frame
done

if [ -d assets/showcase ]; then
  for f in "$out"/v18-*; do
    case "$f" in
      *.png|*.exr|*.gif|*.webp) cp "$f" assets/showcase/ ;;
    esac
  done
fi
echo "done: $(ls "$out"/v18-* | wc -l) v1.8.0 files in $out"
