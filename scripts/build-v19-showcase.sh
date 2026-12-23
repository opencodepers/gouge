#!/usr/bin/env bash
# v1.9.0 showcase: chart merging and edge stitching with island counts against the 448 limit,
# cross-tile packing and per-tile resolution, painted per-vertex bake margins, editable cage
# mesh, bilateral AO denoise and cone AO presets, compressed and tiled EXR, LZ77 WebP, with the
# real release binaries (editor screenshots in both Primer themes, 1440 x 900, llvmpipe).
# Run from the repository root after `cargo build --release --locked -p gouge-cli -p gouge-app`.
# Usage: bash scripts/build-v19-showcase.sh [out_dir]
set -euo pipefail
if [ -f "$HOME/mesa/env.sh" ]; then source "$HOME/mesa/env.sh"; fi
G=./target/release/gouge
E=./target/release/gouge-editor
tmp=/tmp/gouge-v19-showcase
out="${1:-examples/renders}"
mkdir -p "$tmp" "$out"
rm -rf "$tmp"/*

echo "== chart scene: head res 24 + res 48 high level; unwrap, merge, stitch, cross-tile pack, per-tile res bake"
python3 - "$G" "$tmp" <<'PY'
import json, subprocess, sys
G, tmp = sys.argv[1], sys.argv[2]
def call(*a, ok=True):
    r = subprocess.run([G, *a], capture_output=True, text=True)
    if ok and r.returncode != 0:
        raise RuntimeError(f"gouge {a} failed: {r.stdout}{r.stderr}")
    return r
def run(*a):
    return call(*a).stdout
def js(*a):
    return json.loads(run(*a, "--json"))
p = f"{tmp}/charts.gouge"
run("new", p, "--shape", "head", "--res", "24", "--name", "v19 charts", "--force")
run("paint-fill", p, "--color", "#9aa7b8")
run("subdivide", p)
run("set-level", p, "--level", "1")
run("brush", p, "--brush", "draw", "--points=0.0,0.30,0.28;0.05,0.30,0.28", "--radius", "0.16", "--strength", "0.85")
run("brush", p, "--brush", "draw", "--points=0.05,0.20,0.36;0.10,0.20,0.35", "--radius", "0.12", "--strength", "0.8")
run("set-level", p, "--level", "0")
u = js("unwrap", p)
print(f"unwrap: islands={u['island_count']} limit={u['island_limit']} mean_distortion={u['angle_distortion']:.4f} coverage={u['coverage']:.3f}")
n = u["island_count"]; ntri = u["triangles"]
base = open(p, "rb").read()
merge_pair = stitch_pair = None
for b in range(1, n):
    if merge_pair is None:
        open(p, "wb").write(base)
        r = call("uv-merge", p, "--island-a", "0", "--island-b", str(b), "--json", ok=False)
        if r.returncode == 0:
            merge_pair = (0, b)
for t in range(1, ntri, 17):
    if stitch_pair is None:
        open(p, "wb").write(base)
        r = call("uv-stitch", p, "--edge-a", "0:0", "--edge-b", f"{t}:0", "--json", ok=False)
        if r.returncode == 0:
            stitch_pair = (t, 0)
if merge_pair is None or stitch_pair is None:
    raise RuntimeError(f"no pair found: merge={merge_pair} stitch={stitch_pair}")
open(p, "wb").write(base)
m = js("uv-merge", p, "--island-a", str(merge_pair[0]), "--island-b", str(merge_pair[1]))
print(f"merge islands {merge_pair[0]}+{merge_pair[1]}: {m['islands_before']} -> {m['islands_after']} of limit {m['island_limit']}, triangles_merged={m['triangles_merged']} mesh_edge={m['mesh_edge']} scale={m['uv_scale']:.4f} rot={m['uv_rotation_deg']:.2f} deg")
open(p, "wb").write(base)
s = js("uv-stitch", p, "--edge-a", "0:0", "--edge-b", f"{stitch_pair[0]}:{stitch_pair[1]}")
print(f"stitch edges 0:0 and {stitch_pair[0]}:{stitch_pair[1]}: {s['islands_before']} -> {s['islands_after']} of limit {s['island_limit']}, triangles_merged={s['triangles_merged']} scale={s['uv_scale']:.4f} rot={s['uv_rotation_deg']:.2f} deg")
open(p, "wb").write(base)
isl = js("uv", p, "--islands")["islands"]
target = sorted(isl, key=lambda i: i["uv_area"])[-2]["index"]
js("uv", p, "--tile", str(target), "--udim", "1002")
pk = js("uv", p, "--pack", "--margin-px", "4", "--cross-tile")
sp = [i for i in js("uv", p, "--islands")["islands"] if i.get("spans_tiles")]
print(f"cross-tile pack: tiles={pk['tiles']} fill_ratio={pk['fill_ratio']:.4f} islands spanning tile borders={len(sp)} of {pk['islands']}")
b = js("bake", p, "--out", f"{tmp}/charts", "--space", "uv", "--res", "512", "--maps", "normal,ao", "--tile-res", "1001=512", "--tile-res", "1002=256", "--ao-cone", "--ao-preset", "quality", "--ao-denoise-mode", "bilateral")
print("per-tile bake: " + ", ".join(f"{f['file']} {f['width']}x{f['height']} {f['bytes']}B" for f in b["files"]))
print("coverage: " + ", ".join(f"{c['map']} {1001 + c['tile']}={c['coverage']:.3f}" for c in b["map_coverage"]))
PY
for f in "$tmp"/charts/*; do cp "$f" "$out/v19-charts-$(basename "$f")"; done

echo "== margin and cage scene: painted margins, editable cage mesh, ray / offset shell / cage mesh bakes, EXR zip and tiles"
python3 - "$G" "$tmp" <<'PY'
import json, subprocess, sys
G, tmp = sys.argv[1], sys.argv[2]
def call(*a, ok=True):
    r = subprocess.run([G, *a], capture_output=True, text=True)
    if ok and r.returncode != 0:
        raise RuntimeError(f"gouge {a} failed: {r.stdout}{r.stderr}")
    return r
def run(*a):
    return call(*a).stdout
def js(*a):
    return json.loads(run(*a, "--json"))
p = f"{tmp}/cage.gouge"
run("new", p, "--shape", "head", "--res", "24", "--name", "v19 cage", "--force")
run("paint-fill", p, "--color", "#9aa7b8")
run("subdivide", p)
run("set-level", p, "--level", "1")
run("brush", p, "--brush", "draw", "--points=0.0,0.30,0.28;0.05,0.30,0.28", "--radius", "0.16", "--strength", "0.85")
run("brush", p, "--brush", "draw", "--points=0.05,0.20,0.36;0.10,0.20,0.35", "--radius", "0.12", "--strength", "0.8")
run("set-level", p, "--level", "0")
run("unwrap", p)
pts = "0.0,0.30,0.28"
pa = js("margin", p, "--points", pts, "--radius", "0.2", "--value", "0.1", "--fallback", "0.0")
print(f"margin paint: touched={pa['touched']} painted={pa['painted']} of {pa['vertices']} mean={pa['mean']:+.3f}")
env = ["--envelope", "0.08", "--fallback-margin", "0.0"]
for label, extra in (
    ("push", ["--push", "--points", pts, "--radius", "0.2", "--delta", "0.02"]),
    ("smooth", ["--smooth", "--iterations", "2", "--factor", "0.5"]),
    ("inflate", ["--inflate", "--delta", "0.01"]),
    ("deflate", ["--deflate", "--delta", "0.01"]),
):
    c = js("cage", p, *extra, *env)
    print(f"cage {label}: enabled={c['enabled']} vertices={c['vertices']} moved={c.get('moved')}")
base = ["bake", p, "--space", "cage", "--res", "512", "--envelope", "0.08"]
for tag, extra in (
    ("ray", ["--cage-mode", "ray"]),
    ("offset", ["--cage-mode", "offset", "--margin", "0.0", "--cage-rays", "5", "--cage-cone", "20"]),
    ("mesh", ["--cage-mode", "mesh", "--cage-rays", "5", "--cage-cone", "20"]),
):
    d = js(*base, "--out", f"{tmp}/cage-{tag}", *extra)
    print(f"cage bake {tag}: mode={d['cage_mode']} source={d.get('cage_mesh_source')} margin_source={d.get('margin_source')} bake_ms={d['bake_ms']:.1f} coverage={d['coverage']:.3f} " +
          ", ".join(f"{c['map']}={c['coverage']:.3f}" for c in d["map_coverage"]))
e = js(*base, "--out", f"{tmp}/cage-exr", "--cage-mode", "mesh", "--format", "exr32", "--exr-compression", "zip", "--exr-tiles", "64",
       "--ao-cone", "--ao-preset", "default", "--ao-denoise-mode", "bilateral")
print("cage exr32 zip tile64: " + ", ".join(f"{f['file']} {f['bytes']}B" for f in e["files"]))
eo = js(*base, "--out", f"{tmp}/cage-exr-none", "--cage-mode", "mesh", "--format", "exr32", "--exr-compression", "none",
        "--ao-cone", "--ao-preset", "default", "--ao-denoise-mode", "bilateral")
print("cage exr32 none: " + ", ".join(f"{f['file']} {f['bytes']}B" for f in eo["files"]))
PY
cp "$tmp/cage-ray/ao.png" "$out/v19-cage-ray-ao.png"
cp "$tmp/cage-offset/ao.png" "$out/v19-cage-offset-painted-margin-ao.png"
cp "$tmp/cage-mesh/ao.png" "$out/v19-cage-mesh-ao.png"
cp "$tmp/cage-mesh/normal.png" "$out/v19-cage-mesh-normal.png"
cp "$tmp/cage-exr/normal.exr" "$out/v19-cage-mesh-zip-tile64-normal.exr"
cp "$tmp/cage-exr/ao.exr" "$out/v19-cage-mesh-zip-tile64-ao.exr"
cp "$tmp/cage-exr-none/normal.exr" "$out/v19-cage-mesh-uncompressed-normal.exr"

echo "== cone AO presets and bilateral denoise against blur: head res 48, 512 px"
python3 - "$G" "$tmp" <<'PY'
import json, subprocess, sys
G, tmp = sys.argv[1], sys.argv[2]
def run(*a):
    return subprocess.run([G, *a], check=True, capture_output=True, text=True).stdout
def js(*a):
    return json.loads(run(*a, "--json"))
p = f"{tmp}/ao.gouge"
run("new", p, "--shape", "head", "--res", "48", "--name", "v19 AO", "--force")
run("unwrap", p)
for tag, extra in (
    ("blur32", ["--ao-cone", "--ao-preset", "default", "--ao-denoise-mode", "blur"]),
    ("bilateral32", ["--ao-cone", "--ao-preset", "default", "--ao-denoise-mode", "bilateral"]),
    ("bilateral64", ["--ao-cone", "--ao-preset", "quality", "--ao-denoise-mode", "bilateral"]),
    ("bilateral128", ["--ao-cone", "--ao-preset", "high", "--ao-denoise-mode", "bilateral"]),
):
    d = js("bake", p, "--out", f"{tmp}/ao-{tag}", "--space", "uv", "--res", "512", "--maps", "ao", *extra)
    print(f"ao {tag}: samples={d['ao_samples']} denoise={d['ao_denoise_mode']} bake_ms={d['bake_ms']:.1f} bytes={d['files'][0]['bytes']}")
PY
cp "$tmp/ao-blur32/ao.png" "$out/v19-ao-blur-32samples.png"
cp "$tmp/ao-bilateral32/ao.png" "$out/v19-ao-bilateral-32samples.png"
cp "$tmp/ao-bilateral64/ao.png" "$out/v19-ao-bilateral-64samples.png"
cp "$tmp/ao-bilateral128/ao.png" "$out/v19-ao-bilateral-128samples.png"

echo "== animated WebP (LZ77, colour cache, transforms) against GIF: sphere res 32 painted, 12 frames 256 px"
python3 - "$G" "$tmp" <<'PY'
import json, subprocess, sys
G, tmp = sys.argv[1], sys.argv[2]
def run(*a):
    return subprocess.run([G, *a], check=True, capture_output=True, text=True).stdout
p = f"{tmp}/turn.gouge"
run("new", p, "--shape", "sphere", "--res", "32", "--name", "v19 turn", "--force")
run("paint-fill", p, "--color", "#9aa7b8")
t = json.loads(run("turntable", p, "--out", f"{tmp}/turn", "--frames", "12", "--res", "256", "--fps", "12",
                   "--axis", "y", "--gif-palette", "global", "--view", "painted", "--json"))
print(f"turntable: gif={t['gif_bytes']}B webp={t['webp_bytes']}B ratio={t['webp_bytes']/t['gif_bytes']:.2f}x render_ms={t['ms']:.1f}")
PY
cp "$tmp/turn/turntable.gif" "$out/v19-turntable.webp.gif"
cp "$tmp/turn/turntable.webp" "$out/v19-turntable.webp"
mv "$out/v19-turntable.webp.gif" "$out/v19-turntable.gif"

echo "== editor screenshots, dark and light Primer themes, 1440 x 900 (every new control above the fold)"
shoot() {
  name="$1"; shift
  "$E" --screenshot "$out/$name" --width 1440 --height 900 "$@" >/dev/null
  echo "  $name"
}
for theme in dark light; do
  shoot "v19-uv-$theme.png" --open "$tmp/charts.gouge" --tab uv --view painted --theme "$theme" \
    --unwrap --uv-island 1 --uv-island-b 2 --uv-cross-tile --uv-pack-margin 3
  shoot "v19-bake-$theme.png" --open "$tmp/charts.gouge" --tab export --view painted --theme "$theme" \
    --unwrap --bake "$tmp/shot-bake-$theme" --bake-space uv --bake-format exr32 --bake-res 256 --bake-maps normal,ao \
    --ao-cone --ao-samples 32 --ao-denoise-mode bilateral --exr-compression zip --exr-tiles 64 \
    --tile-res 1001:128 --tile-res 1002:128
  shoot "v19-cage-$theme.png" --open "$tmp/cage.gouge" --tab export --view painted --theme "$theme" \
    --unwrap --bake "$tmp/shot-cage-$theme" --bake-space cage --bake-format exr32 --bake-res 256 \
    --cage-envelope 0.08 --cage-mode mesh --cage-mesh-op inflate,push \
    --margin-brush paint --margin-value 0.1 --margin-radius 1.2 --margin-points "0,0,0;0.01,0,0" \
    --ao-cone --ao-samples 32 --ao-denoise-mode bilateral --exr-compression zips --exr-tiles 64 \
    --tile-res 1002:128
done

if [ -d assets/showcase ]; then
  for f in "$out"/v19-*; do
    case "$f" in
      *.png|*.exr|*.gif|*.webp) cp "$f" assets/showcase/ ;;
    esac
  done
fi
echo "done: $(ls "$out"/v19-* | wc -l) v1.9.0 files in $out"
