#!/usr/bin/env bash
# v1.9.0 benchmark run on the build VM with release binaries (default threads = all cores the VM
# reports; llvmpipe for rendering unless the VM exposes a hardware GPU). Every measured operation
# runs 3 times; the script prints each run and the median. Run from the repository root after
# `cargo build --release --locked -p gouge-cli -p gouge-app`.
# Usage: bash scripts/bench-v19.sh [vm|charts|margin|cage|ao|exr|webp|all]
set -euo pipefail
if [ -f "$HOME/mesa/env.sh" ]; then source "$HOME/mesa/env.sh"; fi
G=./target/release/gouge
E=./target/release/gouge-editor
tmp=/tmp/gouge-bench-v19
what="${1:-all}"
rm -rf "$tmp"
mkdir -p "$tmp"
run() { [ "$what" = all ] || [ "$what" = "$1" ]; }
COMMON='import json, shutil, statistics, subprocess, sys, time, struct, zlib

def call(args, ok=True):
    r = subprocess.run([G, *args], capture_output=True, text=True)
    if ok and r.returncode != 0:
        raise RuntimeError(f"gouge {args} failed: {r.stdout}{r.stderr}")
    return r

def js(args):
    return json.loads(call([*args, "--json"]).stdout)

def timed(label, args, keys=(), snapshot=None):
    times, last = [], None
    for _ in range(3):
        if snapshot is not None:
            open(args[1], "wb").write(snapshot)
        t0 = time.perf_counter()
        out = call([*args, "--json"]).stdout
        t1 = time.perf_counter()
        times.append((t1 - t0) * 1000.0)
        last = json.loads(out)
    extra = " ".join(f"{k}={last[k]}" for k in keys if k in last)
    print(f"{label}: " + " | ".join(f"{t:.2f}" for t in times) + f" ms CLI call, median {statistics.median(times):.2f}; {extra}")
    return last

def read_png_gray(path):
    data = open(path, "rb").read()
    pos = 8; chunks = []
    while pos < len(data):
        ln = struct.unpack(">I", data[pos:pos+4])[0]; typ = data[pos+4:pos+8]
        body = data[pos+8:pos+8+ln]; pos += 12 + ln
        if typ == b"IHDR": w, h, depth, ctype = struct.unpack(">IIBB", body[:10])
        if typ == b"IDAT": chunks.append(body)
    raw = zlib.decompress(b"".join(chunks)); bpp = {0:1, 2:3, 6:4}[ctype]
    stride = w * bpp; rows = []; prev = bytearray(stride); i = 0
    for _ in range(h):
        ft = raw[i]; i += 1; line = bytearray(raw[i:i+stride]); i += stride
        for x in range(stride):
            a = line[x-bpp] if x >= bpp else 0; b = prev[x]; c = prev[x-bpp] if x >= bpp else 0
            if ft == 1: line[x] = (line[x] + a) & 255
            elif ft == 2: line[x] = (line[x] + b) & 255
            elif ft == 3: line[x] = (line[x] + (a + b) // 2) & 255
            elif ft == 4:
                p = a + b - c; pa, pb, pc = abs(p-a), abs(p-b), abs(p-c)
                line[x] = (line[x] + (a if pa <= pb and pa <= pc else b if pb <= pc else c)) & 255
        rows.append(bytes(line)); prev = line
    return w, h, bpp, rows

def ao_stats(path):
    w, h, bpp, rows = read_png_gray(path)
    vals = []
    for y in range(h):
        row = rows[y]
        for x in range(w):
            if bpp >= 3 and row[x*bpp] == 0 and row[x*bpp+1] == 0 and row[x*bpp+2] == 0:
                continue
            vals.append(row[x*bpp] if bpp == 1 else row[x*bpp])
    mean = sum(vals) / len(vals)
    std = (sum((v - mean) ** 2 for v in vals) / len(vals)) ** 0.5
    diffs = []
    for y in range(h):
        row = rows[y]
        for x in range(w - 1):
            a = row[x*bpp]; b = row[(x+1)*bpp]
            if bpp >= 3 and (row[x*bpp+1] == 0 or row[(x+1)*bpp+1] == 0):
                continue
            if bpp == 1 and (a == 0 and b == 0):
                continue
            diffs.append(abs(a - b))
    rough = sum(diffs) / max(1, len(diffs))
    return (min(vals), max(vals), round(mean, 2), round(std, 2), round(rough, 2), len(vals))
'

if run vm; then
  echo "== VM and renderer"
  lscpu | grep -E "Model name|^CPU\\(s\\)" || true
  free -m | head -2
  uname -srm
  "$G" --version
  "$E" --version
  grep -m1 "model name" /proc/cpuinfo || true
  df -h . | tail -1
  "$G" new "$tmp/vm.gouge" --shape sphere --res 16 --force >/dev/null
  "$G" render "$tmp/vm.gouge" --out "$tmp/vm.png" --width 64 --height 64 --supersample 1 --json | python3 -c "import json,sys; d=json.load(sys.stdin); print('render adapter: ' + d['adapter'])"
fi

if run charts; then
  echo "== Chart merge/stitch, cross-tile packing and per-tile resolution (release binary, 3 runs each): head res 48, automatic unwrap"
  python3 - "$G" "$tmp" <<PY
$COMMON
G, tmp = sys.argv[1], sys.argv[2]
p = f"{tmp}/charts.gouge"
call(["new", p, "--shape", "head", "--res", "48", "--force"])
u = js(["unwrap", p])
n = u["island_count"]
print(f"unwrap: islands={n} limit={u['island_limit']} tris={u['triangles']} coverage={u['coverage']:.3f}")
# Find a pair of islands that share a 3D mesh edge for merge, and two picked edges for stitch.
merge_pair = None; stitch_edges = None
base = open(p, "rb").read()
for b in range(1, min(n, 24)):
    if merge_pair is None:
        open(p, "wb").write(base)
        r = call(["uv-merge", p, "--island-a", "0", "--island-b", str(b), "--json"], ok=False)
        if r.returncode == 0:
            merge_pair = (0, b)
for t in range(1, u["triangles"], 29):
    if stitch_edges is None:
        open(p, "wb").write(base)
        r = call(["uv-stitch", p, "--edge-a", "0:0", "--edge-b", f"{t}:0", "--json"], ok=False)
        if r.returncode == 0:
            d = json.loads(r.stdout)
            stitch_edges = ((0, 0), (t, 0), d)
if merge_pair is None or stitch_edges is None:
    raise RuntimeError(f"no merge/stitch pair found: merge={merge_pair} stitch={bool(stitch_edges)}")
print(f"merge pair islands {merge_pair[0]}+{merge_pair[1]}; stitch edges {stitch_edges[0]} and {stitch_edges[1]}")
open(p, "wb").write(base)
m = js(["uv-merge", p, "--island-a", str(merge_pair[0]), "--island-b", str(merge_pair[1])])
print(f"  merge: islands {m['islands_before']} -> {m['islands_after']} (limit {m['island_limit']}), triangles_merged={m['triangles_merged']} mesh_edge={m['mesh_edge']} scale={m['uv_scale']:.4f} rot={m['uv_rotation_deg']:.2f} deg")
timed("uv-merge pair", ["uv-merge", p, "--island-a", str(merge_pair[0]), "--island-b", str(merge_pair[1])], ["islands_before", "islands_after", "triangles_merged"], snapshot=base)
open(p, "wb").write(base)
s = js(["uv-stitch", p, "--edge-a", f"{stitch_edges[0][0]}:{stitch_edges[0][1]}", "--edge-b", f"{stitch_edges[1][0]}:{stitch_edges[1][1]}"])
print(f"  stitch: islands {s['islands_before']} -> {s['islands_after']} (limit {s['island_limit']}), triangles_merged={s['triangles_merged']}")
open(p, "wb").write(base)
timed("uv-stitch picked edges", ["uv-stitch", p, "--edge-a", f"{stitch_edges[0][0]}:{stitch_edges[0][1]}", "--edge-b", f"{stitch_edges[1][0]}:{stitch_edges[1][1]}"], ["islands_before", "islands_after", "triangles_merged"], snapshot=base)
open(p, "wb").write(base)
isl = js(["uv", p, "--islands"])["islands"]
target = sorted(isl, key=lambda i: i["uv_area"])[-2]["index"]
timed(f"uv tile island {target} -> UDIM 1002", ["uv", p, "--tile", str(target), "--udim", "1002"], ["tile", "udim", "tiles"], snapshot=base)
s1 = open(p, "rb").read()
timed("uv pack across two tiles per-tile", ["uv", p, "--pack", "--margin-px", "2"], ["islands", "tiles", "fill_ratio", "cross_tile"], snapshot=s1)
c = timed("uv pack cross-tile (islands may span tiles)", ["uv", p, "--pack", "--margin-px", "2", "--cross-tile"], ["islands", "tiles", "fill_ratio", "cross_tile"], snapshot=s1)
sp = [i for i in js(["uv", p, "--islands"])["islands"] if i.get("spans_tiles")]
print(f"  cross-tile pack: islands spanning tiles={len(sp)} of {c['islands']}, fill_ratio={c['fill_ratio']:.4f}")
out = f"{tmp}/tile_res"
d = timed("uv bake normal,ao per-tile resolution 1001=192 1002=128", ["bake", p, "--out", out, "--space", "uv", "--res", "256", "--maps", "normal,ao", "--tile-res", "1001=192", "--tile-res", "1002=128"], ["bake_ms", "coverage"])
print("  files: " + ", ".join(f"{f['map']} {f['file']} {f['width']}x{f['height']} {f['bytes']}B" for f in d["files"]))
print("  map_coverage: " + ", ".join(f"{x['map']} UDIM {1001 + x['tile']} {x['coverage']:.3f}" for x in d["map_coverage"]))
PY
fi

if run margin; then
  echo "== Painted per-vertex bake margins and editable cage mesh (release binary, 3 runs each): head res 24 + high res 48, 256 px"
  python3 - "$G" "$tmp" <<PY
$COMMON
G, tmp = sys.argv[1], sys.argv[2]
p = f"{tmp}/mc.gouge"
call(["new", p, "--shape", "head", "--res", "24", "--force"])
call(["subdivide", p]); call(["set-level", p, "--level", "1"])
call(["brush", p, "--brush", "draw", "--points=0.0,0.28,0.30;0.05,0.28,0.30", "--radius", "0.16", "--strength", "0.8"])
call(["brush", p, "--brush", "draw", "--points=0.0,0.20,0.36;0.04,0.20,0.36", "--radius", "0.12", "--strength", "0.7"])
call(["set-level", p, "--level", "0"])
call(["unwrap", p])
pts = "0.0,0.30,0.28"
snap = open(p, "rb").read()
r = timed("margin paint (radius 0.2, value +0.1)", ["margin", p, "--points", pts, "--radius", "0.2", "--value", "0.1", "--fallback", "0.0"], ["action", "touched", "painted", "unpainted"], snapshot=snap)
print(f"  info: painted={r['painted']} unpainted={r['unpainted']} of {r['vertices']}, range {r['min']:+.3f}..{r['max']:+.3f}, mean {r['mean']:+.3f}, fallback {r['fallback']:+.3f}")
snap = open(p, "rb").read()
e = timed("margin erase (radius 0.15)", ["margin", p, "--points", pts, "--radius", "0.15", "--erase", "--fallback", "0.0"], ["action", "touched", "erased", "painted", "unpainted"], snapshot=snap)
print(f"  after erase: painted={e['painted']} unpainted={e['unpainted']} erased={e['erased']} of {e['touched']} touched")
call(["margin", p, "--clear"])
r = js(["margin", p, "--fallback", "0.0"])
print(f"  after clear: painted={r['painted']} unpainted={r['unpainted']}")
# Cage mesh edit timings.
env = ["--envelope", "0.05", "--fallback-margin", "0.0"]
snap = open(p, "rb").read()
timed("cage push (radius 0.2, delta +0.02)", ["cage", p, "--push", "--points", pts, "--radius", "0.2", "--delta", "0.02", *env], ["action", "enabled", "vertices", "moved"], snapshot=snap)
snap = open(p, "rb").read()
timed("cage Laplacian smooth (2 iterations, factor 0.5)", ["cage", p, "--smooth", "--iterations", "2", "--factor", "0.5", *env], ["action", "enabled", "vertices"], snapshot=snap)
snap = open(p, "rb").read()
timed("cage inflate (+0.01)", ["cage", p, "--inflate", "--delta", "0.01", *env], ["action", "enabled", "vertices"], snapshot=snap)
snap = open(p, "rb").read()
timed("cage deflate (-0.01)", ["cage", p, "--deflate", "--delta", "0.01", *env], ["action", "enabled", "vertices"], snapshot=snap)
r = js(["cage", p, "--info"])
print(f"  cage info: enabled={r['enabled']} vertices={r['vertices']}")
timed("cage reset to auto", ["cage", p, "--reset"], ["action", "enabled"])
# Cage bakes: ray, offset shell, cage mesh (edited cage), and painted margin on the offset shell.
out = f"{tmp}/cage"
base = ["bake", p, "--out", out, "--space", "cage", "--res", "256", "--envelope", "0.05"]
def bake(tag, extra):
    d = timed(f"cage bake {tag}", [*base, *extra], ["cage_mode", "bake_ms", "coverage"])
    print("  " + tag + ": coverage=" + f"{d['coverage']:.3f} " + ", ".join(f"{c['map']}={c['coverage']:.3f}" for c in d["map_coverage"]) + " bytes=" + ",".join(f"{f['map']}:{f['bytes']}" for f in d["files"]))
    return d
bake("ray", ["--cage-mode", "ray"])
bake("offset shell fallback 0.0", ["--cage-mode", "offset", "--margin", "0.0", "--cage-rays", "5", "--cage-cone", "20"])
call(["margin", p, "--points", pts, "--radius", "0.2", "--value", "0.1", "--fallback", "0.0"])
d = bake("offset shell painted margin +0.1 (fallback 0.0)", ["--cage-mode", "offset", "--margin", "0.0", "--cage-rays", "5", "--cage-cone", "20"])
print(f"  painted margin source: {d.get('margin_source')} painted={d.get('painted_margins')}")
# Store an edited cage (push, smooth, inflate, deflate) and bake with it.
call(["cage", p, "--push", "--points", pts, "--radius", "0.2", "--delta", "0.02", *env])
call(["cage", p, "--smooth", "--iterations", "2", "--factor", "0.5", *env])
call(["cage", p, "--inflate", "--delta", "0.01", *env])
call(["cage", p, "--deflate", "--delta", "0.01", *env])
d = bake("cage mesh (auto cage -> push +0.02, smooth, inflate +0.01, deflate -0.01)", ["--cage-mode", "mesh"])
print(f"  cage mesh source: {d.get('cage_mesh_source')}")
PY
fi

if run ao; then
  echo "== Cone AO presets (32 default / 64 / 128) and blur vs bilateral denoise (release binary, 3 runs each): head res 48, UV-space 256 px"
  python3 - "$G" "$tmp" <<PY
$COMMON
G, tmp = sys.argv[1], sys.argv[2]
p = f"{tmp}/ao.gouge"
call(["new", p, "--shape", "head", "--res", "48", "--force"])
call(["unwrap", p])
def ao_bake(tag, extra):
    out = f"{tmp}/ao_{tag}"
    d = timed(f"ao {tag}", ["bake", p, "--out", out, "--space", "uv", "--res", "256", "--maps", "ao", *extra], ["bake_ms", "ao_samples", "ao_denoise_mode", "coverage"])
    st = ao_stats(f"{out}/ao.png")
    print(f"  {tag}: samples={d['ao_samples']} denoise={d['ao_denoise_mode']} file={d['files'][0]['bytes']}B mean={st[2]} std={st[3]} roughness={st[4]} px={st[5]}")
    return d
ao_bake("cone_default32_blur", ["--ao-cone", "--ao-preset", "default", "--ao-denoise-mode", "blur"])
ao_bake("cone_default32_bilateral", ["--ao-cone", "--ao-preset", "default", "--ao-denoise-mode", "bilateral"])
ao_bake("cone_quality64_bilateral", ["--ao-cone", "--ao-preset", "quality", "--ao-denoise-mode", "bilateral"])
ao_bake("cone_high128_bilateral", ["--ao-cone", "--ao-preset", "high", "--ao-denoise-mode", "bilateral"])
PY
fi

if run exr; then
  echo "== 32-bit float EXR compression and tiles (release binary, 3 runs each): head res 48, UV-space 512 px, maps ao,curvature"
  python3 - "$G" "$tmp" <<PY
$COMMON
import os
G, tmp = sys.argv[1], sys.argv[2]
p = f"{tmp}/exr.gouge"
call(["new", p, "--shape", "head", "--res", "48", "--force"])
call(["unwrap", p])
for tag, extra in [("none", []), ("zip", ["--exr-compression", "zip"]), ("zips", ["--exr-compression", "zips"]), ("zip_tile64", ["--exr-compression", "zip", "--exr-tiles", "64"]), ("zip_tile128", ["--exr-compression", "zip", "--exr-tiles", "128"])]:
    out = f"{tmp}/exr_{tag}"
    d = timed(f"exr32 512 ao,curvature {tag}", ["bake", p, "--out", out, "--space", "uv", "--res", "512", "--maps", "ao,curvature", "--format", "exr32", *extra], ["bake_ms", "exr_compression", "exr_tiles"])
    sizes = ", ".join(f"{f['file']} {f['bytes']}B" for f in d["files"])
    print(f"  {tag}: {sizes} total={sum(f['bytes'] for f in d['files'])}B")
PY
fi

if run webp; then
  echo "== Animated WebP (LZ77 + colour cache + transforms) against GIF (release binary, llvmpipe, 3 runs each)"
  python3 - "$G" "$tmp" <<PY
$COMMON
G, tmp = sys.argv[1], sys.argv[2]
p = f"{tmp}/turn.gouge"
call(["new", p, "--shape", "sphere", "--res", "32", "--force"])
call(["paint-fill", p, "--color", "#9aa7b8"])
def timed_turn(label, frames, res, extra):
    times, last = [], None
    for _ in range(3):
        t0 = time.perf_counter()
        out = call(["turntable", p, "--out", f"{tmp}/turn_{frames}_{res}", "--frames", str(frames), "--res", str(res), "--fps", "12", "--view", "painted", "--json", *extra]).stdout
        t1 = time.perf_counter()
        times.append((t1 - t0) * 1000.0)
        last = json.loads(out)
    print(f"{label}: " + " | ".join(f"{t:.2f}" for t in times) + f" ms CLI call, median {statistics.median(times):.2f}; gif={last['gif_bytes']}B webp={last['webp_bytes']}B ratio={last['webp_bytes']/last['gif_bytes']:.2f}x png={last['png_bytes']}B render_ms={last['ms']:.1f}")
timed_turn("spin y 12 frames 256 px global GIF palette", 12, 256, ["--axis", "y", "--gif-palette", "global"])
timed_turn("spin y 12 frames 256 px per-frame GIF palette", 12, 256, ["--axis", "y", "--gif-palette", "frame"])
timed_turn("orbit 0->360 elev 20 12 frames 256 px global GIF palette", 12, 256, ["--path", "orbit", "--end", "360", "--elevation", "20", "--gif-palette", "global"])
timed_turn("spin y 24 frames 512 px global GIF palette", 24, 512, ["--axis", "y", "--gif-palette", "global"])
PY
fi
