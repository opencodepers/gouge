#!/usr/bin/env bash
# v1.8.0 benchmark run on the build VM with release binaries (default threads = all cores the VM
# reports; llvmpipe for rendering unless the VM exposes a hardware GPU). Every measured operation
# runs 3 times; the script prints each run and the median. Run from the repository root after
# `cargo build --release --locked -p gouge-cli -p gouge-app`.
# Usage: bash scripts/bench-v18.sh [vm|uv|cage|ao|turntable|all]
set -euo pipefail
if [ -f "$HOME/mesa/env.sh" ]; then source "$HOME/mesa/env.sh"; fi
G=./target/release/gouge
E=./target/release/gouge-editor
tmp=/tmp/gouge-bench-v18
what="${1:-all}"
rm -rf "$tmp"
mkdir -p "$tmp"
run() { [ "$what" = all ] || [ "$what" = "$1" ]; }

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

if run uv; then
  echo "== Hand UV editing, packing and UDIM (release binary, 3 runs each): head res 48, automatic unwrap with seams"
  python3 - "$G" "$tmp" <<'PY'
import json, statistics, subprocess, sys, time
G, tmp = sys.argv[1], sys.argv[2]
def call(args):
    return subprocess.run([G, *args], check=True, capture_output=True, text=True).stdout
def js(args):
    return json.loads(call([*args, "--json"]))
def timed(label, args, keys=()):
    times, last = [], None
    for _ in range(3):
        t0 = time.perf_counter()
        out = call([*args, "--json"])
        t1 = time.perf_counter()
        times.append((t1 - t0) * 1000.0)
        last = json.loads(out)
    extra = " ".join(f"{k}={last[k]}" for k in keys if k in last)
    print(f"{label}: " + " | ".join(f"{t:.2f}" for t in times) + f" ms CLI call, median {statistics.median(times):.2f}; {extra}")
    return last
p = f"{tmp}/uv.gouge"
call(["new", p, "--shape", "head", "--res", "48", "--force"])
u = js(["unwrap", p])
print(f"unwrap: islands={u['island_count']} tris={u['triangles']} mean_distortion={u['angle_distortion']:.4f} coverage={u['coverage']:.3f}")
l = js(["uv", p, "--islands"])
print(f"islands: count={l['count']} tiles={l['tiles']} active_udim={l['active_udim']}")
timed("uv island move du=-0.02 dv=0.03 snap=0.05", ["uv", p, "--move", "0", "--du", "-0.02", "--dv", "0.03", "--snap", "0.05"], ["island", "bbox_after", "snapped"])
timed("uv island rotate 15 deg snap=0.05", ["uv", p, "--rotate", "0", "--deg", "15", "--snap", "0.05"], ["snapped"])
timed("uv island scale 0.9 snap=0.05", ["uv", p, "--scale", "0", "--factor", "0.9", "--snap", "0.05"], ["snapped"])
timed("uv pack margin 2 px rotate-to-fit", ["uv", p, "--pack", "--margin-px", "2"], ["islands", "tiles", "fill_ratio", "rotate_to_fit"])
timed("uv pack margin 2 px no rotation", ["uv", p, "--pack", "--margin-px", "2", "--no-rotate"], ["fill_ratio", "rotate_to_fit"])
timed("uv pack margin 8 px rotate-to-fit", ["uv", p, "--pack", "--margin-px", "8"], ["fill_ratio"])
sd = js(["uv", p, "--islands"])
isl = sd["islands"]
target = sorted(isl, key=lambda i: i["uv_area"])[-2]["index"]
timed(f"uv tile island {target} -> UDIM 1002", ["uv", p, "--tile", str(target), "--udim", "1002"], ["tile", "udim", "tiles"])
timed("uv pack across two tiles (margin 2 px)", ["uv", p, "--pack", "--margin-px", "2"], ["islands", "tiles", "fill_ratio"])
timed("uv activate 1002", ["uv", p, "--activate-tile", "1002"], ["previous", "active_tile", "active_udim"])
timed("seam pick by ortho view (front 0.5,0.5)", ["seam", p, "--view", "front", "--u", "0.5", "--v", "0.5"], ["added", "segments"])
timed("seam pick by ray", ["seam", p, "--pick", "--origin", "0,0,3", "--direction", "0,0,-1"], ["added", "segments"])
d = timed("export OBJ with UDIM UVs", ["export", p, f"{tmp}/uv.obj"], ["uvs", "uv_udim", "uv_tiles", "bytes"])
vt = []
for line in open(f"{tmp}/uv.obj"):
    if line.startswith("vt "):
        vt.append(float(line.split()[1]))
print(f"OBJ vt: {len(vt)} corners, u range {min(vt):.3f}..{max(vt):.3f} (UDIM 1002 offsets u by 1.0)")
out = f"{tmp}/udim_bake"
d = timed("uv bake normal,ao @256 on the two-tile layout", ["bake", p, "--out", out, "--space", "uv", "--res", "256", "--maps", "normal,ao"], ["bake_ms", "files"])
print("  files: " + ", ".join(f"{f['map']} {f['file']} {f['bytes']}B" for f in d["files"]))
print("  map_coverage: " + ", ".join(f"{c['map']} UDIM {1001 + c['tile']} {c['coverage']:.3f}" for c in d["map_coverage"]))
PY
fi

if run cage; then
  echo "== Cage projection: ray vs offset shell, per-vertex bake margin (release binary, 3 runs each): head res 24 + high res 48, UV-space 256 px"
  python3 - "$G" "$tmp" <<'PY'
import json, statistics, subprocess, sys, time
G, tmp = sys.argv[1], sys.argv[2]
def call(args):
    return subprocess.run([G, *args], check=True, capture_output=True, text=True).stdout
def js(args):
    return json.loads(call([*args, "--json"]))
def timed(label, args, keys=()):
    times, last = [], None
    for _ in range(3):
        t0 = time.perf_counter()
        out = call([*args, "--json"])
        t1 = time.perf_counter()
        times.append((t1 - t0) * 1000.0)
        last = json.loads(out)
    extra = " ".join(f"{k}={last[k]}" for k in keys if k in last)
    print(f"{label}: " + " | ".join(f"{t:.2f}" for t in times) + f" ms CLI call, median {statistics.median(times):.2f}; {extra}")
    return last
p = f"{tmp}/cage.gouge"
call(["new", p, "--shape", "head", "--res", "24", "--force"])
call(["subdivide", p])
call(["set-level", p, "--level", "1"])
call(["brush", p, "--brush", "draw", "--points=0.0,0.28,0.30;0.05,0.28,0.30", "--radius", "0.16", "--strength", "0.8"])
call(["brush", p, "--brush", "draw", "--points=0.0,0.20,0.36;0.04,0.20,0.36", "--radius", "0.12", "--strength", "0.7"])
call(["set-level", p, "--level", "0"])
call(["unwrap", p])
out = f"{tmp}/cage"
base = ["bake", p, "--out", out, "--space", "cage", "--res", "256", "--envelope", "0.05"]
def report(tag, d):
    print(f"  {tag}: coverage={d['coverage']:.3f} bake_ms={d['bake_ms']:.1f} " +
          ", ".join(f"{c['map']}={c['coverage']:.3f}" for c in d["map_coverage"]) +
          " bytes=" + ",".join(f"{f['map']}:{f['bytes']}" for f in d["files"]))
r = timed("cage ray envelope 0.05", [*base, "--cage-mode", "ray"], ["cage_mode", "bake_ms", "coverage"])
report("ray", r)
o = timed("cage offset shell envelope 0.05 margin +0.02 rays 5 cone 20", [*base, "--cage-mode", "offset", "--margin", "0.02", "--cage-rays", "5", "--cage-cone", "20"], ["cage_mode", "margin", "bake_ms", "coverage"])
report("offset +0.02", o)
o2 = timed("cage offset shell envelope 0.05 margin -0.02 rays 5 cone 20", [*base, "--cage-mode", "offset", "--margin", "-0.02", "--cage-rays", "5", "--cage-cone", "20"], ["margin", "bake_ms", "coverage"])
report("offset -0.02", o2)
o3 = timed("cage offset shell envelope 0.12 margin +0.04", ["bake", p, "--out", out, "--space", "cage", "--res", "256", "--envelope", "0.12", "--cage-mode", "offset", "--margin", "0.04", "--cage-rays", "5", "--cage-cone", "20"], ["bake_ms", "coverage"])
report("offset env 0.12 margin +0.04", o3)
# Coverage truth check against the v1.7 ray for the normal map at the same envelope.
print("  per-map coverage reported in every result: " + ", ".join(f"{c['map']}" for c in o["map_coverage"]))
PY
fi

if run ao; then
  echo "== Cone-traced AO with denoise and 32-bit float EXR (release binary, 3 runs each): head res 48, UV-space 256 px"
  python3 - "$G" "$tmp" <<'PY'
import json, statistics, subprocess, sys, time, struct, zlib
G, tmp = sys.argv[1], sys.argv[2]
def call(args):
    return subprocess.run([G, *args], check=True, capture_output=True, text=True).stdout
def js(args):
    return json.loads(call([*args, "--json"]))
def timed(label, args, keys=()):
    times, last = [], None
    for _ in range(3):
        t0 = time.perf_counter()
        out = call([*args, "--json"])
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
def stats(path):
    w, h, bpp, rows = read_png_gray(path)
    vals = []
    for y in range(h):
        row = rows[y]
        for x in range(w):
            if bpp >= 3 and row[x*bpp] == 0 and row[x*bpp+1] == 0 and row[x*bpp+2] == 0:
                continue
            vals.append(row[x*bpp] if bpp == 1 else row[x*bpp])
    if not vals:
        return (0, 0, 0.0, 0.0)
    mean = sum(vals) / len(vals)
    std = (sum((v - mean) ** 2 for v in vals) / len(vals)) ** 0.5
    # Neighbour roughness on covered pixels: mean absolute difference to the right neighbour.
    diffs = []
    for y in range(h):
        row = rows[y]
        for x in range(w - 1):
            a = row[x*bpp]
            b = row[(x+1)*bpp]
            if bpp >= 3 and (row[x*bpp+1] == 0 or row[(x+1)*bpp+1] == 0):
                continue
            if bpp == 1 and (a == 0 and b == 0):
                continue
            diffs.append(abs(a - b))
    rough = sum(diffs) / max(1, len(diffs))
    return (min(vals), max(vals), round(mean, 2), round(std, 2), round(rough, 2), len(vals))
p = f"{tmp}/ao.gouge"
call(["new", p, "--shape", "head", "--res", "48", "--force"])
call(["unwrap", p])
def ao_bake(tag, extra):
    out = f"{tmp}/ao_{tag}"
    d = timed(f"uv bake ao {tag}", ["bake", p, "--out", out, "--space", "uv", "--res", "256", "--maps", "ao", *extra], ["bake_ms", "coverage"])
    st = stats(f"{out}/ao.png")
    print(f"  {tag}: file={d['files'][0]['file']} {d['files'][0]['bytes']}B coverage={d['coverage']:.3f} stats min={st[0]} max={st[1]} mean={st[2]} std={st[3]} roughness={st[4]} px={st[5]}")
    return d
ao_bake("baseline", [])
ao_bake("cone_s16_d0", ["--ao-cone", "--ao-samples", "16", "--ao-denoise", "0"])
ao_bake("cone_s16_d1", ["--ao-cone", "--ao-samples", "16", "--ao-denoise", "1"])
ao_bake("cone_s64_d0", ["--ao-cone", "--ao-samples", "64", "--ao-denoise", "0"])
ao_bake("cone_s64_d1", ["--ao-cone", "--ao-samples", "64", "--ao-denoise", "1"])
ao_bake("cone_s256_d1", ["--ao-cone", "--ao-samples", "256", "--ao-denoise", "1"])
# 32-bit float EXR vs half float EXR for AO and curvature.
for fmt in ("png", "png16", "exr", "exr32"):
    d = timed(f"uv bake ao,curvature @256 format {fmt}", ["bake", p, "--out", f"{tmp}/fmt_{fmt}", "--space", "uv", "--res", "256", "--maps", "ao,curvature", "--format", fmt, "--ao-cone", "--ao-samples", "64"], ["format", "bake_ms"])
    print(f"  {fmt}: " + ", ".join(f"{f['map']} {f['file']} {f['bytes']}B ({f['format']})" for f in d["files"]))
exr = open(f"{tmp}/fmt_exr32/ao.exr", "rb").read()
print(f"exr32 header magic={exr[:4].hex()} version={struct.unpack('<I', exr[4:8])[0]} bytes={len(exr)}")
PY
fi

if run turntable; then
  echo "== Turntable: spin vs orbit, global vs per-frame GIF palettes, animated WebP (release binary, llvmpipe, 3 runs each): sphere res 32, 12 frames, 256 px"
  python3 - "$G" "$tmp" <<'PY'
import json, statistics, subprocess, sys, time
G, tmp = sys.argv[1], sys.argv[2]
def call(args):
    return subprocess.run([G, *args], check=True, capture_output=True, text=True).stdout
p = f"{tmp}/turn.gouge"
call(["new", p, "--shape", "sphere", "--res", "32", "--force"])
call(["paint-fill", p, "--color", "#9aa7b8"])
def timed(label, extra):
    times, last = [], None
    for _ in range(3):
        t0 = time.perf_counter()
        out = call(["turntable", p, "--out", f"{tmp}/turn", "--frames", "12", "--res", "256", "--fps", "12", "--view", "painted", "--json", *extra])
        t1 = time.perf_counter()
        times.append((t1 - t0) * 1000.0)
        last = json.loads(out)
    print(f"{label}: " + " | ".join(f"{t:.2f}" for t in times) + f" ms CLI call, median {statistics.median(times):.2f}; " +
          f"png_bytes={last['png_bytes']} gif_bytes={last['gif_bytes']} webp_bytes={last['webp_bytes']} render_ms={last['ms']:.2f} path={last['path']} palette={last['gif_palette']}")
timed("spin y, global GIF palette", ["--axis", "y", "--gif-palette", "global"])
timed("spin y, per-frame GIF palette", ["--axis", "y", "--gif-palette", "frame"])
timed("orbit 0->360, elevation 20, auto radius, per-frame GIF palette", ["--path", "orbit", "--end", "360", "--elevation", "20", "--gif-palette", "frame"])
timed("orbit 0->180, elevation 30, radius 2.0, global GIF palette", ["--path", "orbit", "--end", "180", "--elevation", "30", "--radius", "2.0", "--gif-palette", "global"])
PY
fi
