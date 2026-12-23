#!/usr/bin/env bash
# v1.7.0 benchmark run on the build VM with release binaries (default threads = all cores the VM
# reports; llvmpipe for rendering). Every measured operation runs 3 times; the script prints each
# run and the median. Run from the repository root after
# `cargo build --release --locked -p gouge-cli -p gouge-app`.
# Usage: bash scripts/bench-v17.sh [vm|select|seams|cage|multi|turntable|all]
set -euo pipefail
if [ -f "$HOME/mesa/env.sh" ]; then source "$HOME/mesa/env.sh"; fi
G=./target/release/gouge
E=./target/release/gouge-editor
tmp=/tmp/gouge-bench-v17
what="${1:-all}"
rm -rf "$tmp"
mkdir -p "$tmp"
run() { [ "$what" = all ] || [ "$what" = "$1" ]; }

if run vm; then
  echo "== VM"
  lscpu | grep -E "Model name|^CPU\\(s\\)" || true
  free -m | head -2
  uname -srm
  "$G" --version
  "$E" --version
  df -h . | tail -1
fi

if run select; then
  echo "== Lasso and soft selection (release binary, 3 runs each): head res 48, a closed loop on the front"
  python3 - "$G" "$tmp" <<'PY'
import json, statistics, subprocess, sys
G, tmp = sys.argv[1], sys.argv[2]
def call(args):
    return subprocess.run([G, *args], check=True, capture_output=True, text=True).stdout
def js(args):
    return json.loads(call([*args, "--json"]))
loop = "0.2,0.0,0.36;0.141,0.141,0.36;0.0,0.2,0.36;-0.141,0.141,0.36;-0.2,0.0,0.36;-0.141,-0.141,0.36;0.0,-0.2,0.36;0.141,-0.141,0.36"
p = f"{tmp}/sel.gouge"
call(["new", p, "--shape", "head", "--res", "48", "--force"])
base = js(["info", p])
print(f"doc: head res 48, {base['vertices']} vertices, {base['triangles']} triangles, {base['volume']['active_blocks']} blocks")
def three(label, args, keys):
    rows = []
    for _ in range(3):
        d = js(args)
        rows.append(d)
    ms = [r["ms"] for r in rows] if "ms" in rows[0] else [r.get("call_ms", 0.0) for r in rows]
    first = rows[-1]
    extra = " ".join(f"{k}={first[k]}" for k in keys if k in first)
    print(f"{label}: " + " | ".join(f"{r['ms']:.2f}" for r in rows) + f" ms, median {statistics.median([r['ms'] for r in rows]):.2f}; {extra}")
# Timings are the whole CLI call measured by the shell; the JSON bake/brush fields carry inner ms.
import time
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
timed("select lasso replace feather 0", ["select", p, f"--points={loop}", "--mode", "replace", "--feather", "0"], ["action"])
timed("select lasso replace feather 0.05", ["select", p, f"--points={loop}", "--mode", "replace", "--feather", "0.05"])
d = js(["select", p, f"--points={loop}", "--mode", "replace", "--feather", "0.05"])
print(f"soft selection: selected={d['selection']['selected_cells']} full={d['selection']['full_cells']} band={d['selection']['band_cells']} partial={d['selection']['selected_cells'] - d['selection']['full_cells']}")
timed("select lasso add", ["select", p, f"--points={loop}", "--mode", "add"])
timed("select lasso subtract", ["select", p, f"--points={loop}", "--mode", "subtract"])
timed("select all", ["select", p, "--all"])
timed("selection to mask", ["select", p, "--to-mask"], ["result"])
timed("mask to selection", ["select", p, "--from-mask"])
d = js(["select", p, "--from-mask"])
print(f"mask copy back: selected={d['selection']['selected_cells']}")
PY
fi

if run seams; then
  echo "== Painted seams and UV sets (release binary, 3 runs each): head res 48, equator ring of 24 points snapped, radius 0.02"
  python3 - "$G" "$tmp" <<'PY'
import json, math, statistics, subprocess, sys, time
G, tmp = sys.argv[1], sys.argv[2]
def call(args):
    return subprocess.run([G, *args], check=True, capture_output=True, text=True).stdout
def js(args):
    return json.loads(call([*args, "--json"]))
p = f"{tmp}/uv.gouge"
call(["new", p, "--shape", "head", "--res", "48", "--force"])
ring = ";".join(f"{0.5*math.cos(i*math.tau/24):.4f},{0.04:.4f},{0.5*math.sin(i*math.tau/24):.4f}" for i in range(24))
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
timed("seam paint ring", ["seam", p, f"--points={ring}", "--radius", "0.02"], ["segments", "total_length"])
seam = js(["seam", p, "--list"])
print(f"painted seams: segments={seam['segments']} total_length={seam['total_length']:.3f}")
a = timed("unwrap --no-seams", ["unwrap", p, "--no-seams"], ["island_count", "angle_distortion", "texel_density", "ms"])
with_seams = timed("unwrap with painted seams", ["unwrap", p], ["island_count", "angle_distortion", "texel_density", "ms", "painted_seams"])
print(f"compare: automatic islands={a['island_count']} mean_distortion={a['angle_distortion']:.4f} density={a['texel_density']:.1f}; "
      f"painted seams islands={with_seams['island_count']} mean_distortion={with_seams['angle_distortion']:.4f} density={with_seams['texel_density']:.1f}")
timed("unwrap --add-set", ["unwrap", p, "--add-set"], ["uv_set", "uv_set_count"])
timed("uv --list", ["uv", p, "--list"])
d = js(["uv", p])
print(f"active UV set: {d['uv_set']} of {d['uv_set_count']}")
PY
fi

if run cage; then
  echo "== Cage high-to-low bake (release binary, 3 runs each): head res 24 with a res-48 high level; detail sculpted on the high level, low level active"
  python3 - "$G" "$tmp" <<'PY'
import json, statistics, subprocess, sys, time
G, tmp = sys.argv[1], sys.argv[2]
def call(args):
    return subprocess.run([G, *args], check=True, capture_output=True, text=True).stdout
def js(args):
    return json.loads(call([*args, "--json"]))
p = f"{tmp}/cage.gouge"
call(["new", p, "--shape", "head", "--res", "24", "--force"])
call(["subdivide", p])
call(["set-level", p, "--level", "1"])
call(["brush", p, "--brush", "draw", "--points=0.0,0.28,0.30;0.05,0.28,0.30", "--radius", "0.16", "--strength", "0.8"])
call(["brush", p, "--brush", "draw", "--points=0.0,0.20,0.36;0.04,0.20,0.36", "--radius", "0.12", "--strength", "0.7"])
call(["set-level", p, "--level", "0"])
call(["unwrap", p])
i = js(["info", p])
print(f"doc: levels={i['level_count']} active_level={i['active_level']} low mesh {i['vertices']} vertices / {i['triangles']} triangles")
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
out = f"{tmp}/cage"
d = timed("cage bake normal+ao+curvature @256 env 0.05", ["bake", p, "--out", out, "--space", "cage", "--res", "256", "--envelope", "0.05"], ["bake_ms", "coverage", "high", "files"])
print(f"cage result: space={d['space']} high={d['high']} coverage={d['coverage']:.3f}")
for f in d["files"]:
    print(f"  {f['map']}: {f['file']} {f['width']}x{f['height']} {f['bytes']} B")
d = timed("cage bake normal+ao+curvature @256 env 0.12", ["bake", p, "--out", out, "--space", "cage", "--res", "256", "--envelope", "0.12"], ["bake_ms", "coverage"])
# Separate high mesh (OBJ) supports the normal map only.
obj = f"{tmp}/high.obj"
call(["export", p, obj])
d = timed("cage bake normal @256 from high mesh (OBJ)", ["bake", p, "--out", f"{tmp}/cage_mesh", "--space", "cage", "--high-mesh", obj, "--maps", "normal", "--res", "256"], ["bake_ms", "coverage", "high"])
print(f"high mesh result: high={d['high']} normal {d['files'][0]['bytes']} B")
PY
fi

if run multi; then
  echo "== Multi-scale and selective UV bake (release binary, 3 runs each): head res 48, UV-space 256 px, reads the same layout"
  python3 - "$G" "$tmp" <<'PY'
import json, statistics, subprocess, sys, time
G, tmp = sys.argv[1], sys.argv[2]
def call(args):
    return subprocess.run([G, *args], check=True, capture_output=True, text=True).stdout
def js(args):
    return json.loads(call([*args, "--json"]))
p = f"{tmp}/multi.gouge"
call(["new", p, "--shape", "head", "--res", "48", "--force"])
call(["unwrap", p])
loop = "0.2,0.0,0.36;0.141,0.141,0.36;0.0,0.2,0.36;-0.141,0.141,0.36;-0.2,0.0,0.36;-0.141,-0.141,0.36;0.0,-0.2,0.36;0.141,-0.141,0.36"
call(["select", p, f"--points={loop}", "--feather=0.08"])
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
base = timed("uv bake normal,ao,curvature @256", ["bake", p, "--out", f"{tmp}/m_base", "--space", "uv", "--res", "256", "--maps", "normal,ao,curvature"], ["bake_ms"])
wide = timed("uv bake ao_wide,curvature_wide @256", ["bake", p, "--out", f"{tmp}/m_wide", "--space", "uv", "--res", "256", "--maps", "ao_wide,curvature_wide"], ["bake_ms"])
both = timed("uv bake normal,ao,curvature,ao_wide,curvature_wide @256", ["bake", p, "--out", f"{tmp}/m_both", "--space", "uv", "--res", "256", "--maps", "normal,ao,curvature,ao_wide,curvature_wide"], ["bake_ms"])
allm = timed("uv bake all 8 maps @256", ["bake", p, "--out", f"{tmp}/m_all", "--space", "uv", "--res", "256", "--maps", "all"], ["bake_ms"])
sel = timed("uv bake selective normal,ao,curvature,ao_wide,curvature_wide @256", ["bake", p, "--out", f"{tmp}/m_sel", "--space", "uv", "--res", "256", "--maps", "normal,ao,curvature,ao_wide,curvature_wide", "--select"], ["bake_ms", "select_only"])
for tag, d in (("base", base), ("wide", wide), ("both", both), ("sel", sel)):
    print(f"  {tag}: " + ", ".join(f"{f['map']}={f['bytes']}B" for f in d["files"]))
# Check unselected regions stay neutral in the selective AO.
import struct, zlib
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
    vals = [row[x*bpp] for row in rows for x in range(w)]
    nz = [v for v in vals if v != 0]
    return (min(nz) if nz else 0, max(nz) if nz else 0, round(sum(nz)/max(1,len(nz)), 1), len(nz))
for name, path in (("base ao", f"{tmp}/m_base/ao.png"), ("wide ao", f"{tmp}/m_wide/ao_wide.png"),
                   ("base curvature", f"{tmp}/m_base/curvature.png"), ("wide curvature", f"{tmp}/m_wide/curvature_wide.png"),
                   ("selective ao", f"{tmp}/m_sel/ao.png"), ("selective curvature", f"{tmp}/m_sel/curvature.png")):
    mn, mx, mean, nz = stats(path)
    print(f"  {name}: min={mn} max={mx} mean={mean} covered_px={nz}")
PY
fi

if run turntable; then
  echo "== Turntable export (release binary, llvmpipe, 3 runs each): sphere res 32, 12 frames, 256 px, y axis, 12 fps"
  python3 - "$G" "$tmp" <<'PY'
import json, statistics, subprocess, sys, time
G, tmp = sys.argv[1], sys.argv[2]
def call(args):
    return subprocess.run([G, *args], check=True, capture_output=True, text=True).stdout
def js(args):
    return json.loads(call([*args, "--json"]))
p = f"{tmp}/turn.gouge"
call(["new", p, "--shape", "sphere", "--res", "32", "--force"])
call(["paint-fill", p, "--color", "#9aa7b8"])
out = f"{tmp}/turn"
times, last = [], None
for _ in range(3):
    t0 = time.perf_counter()
    outtxt = call(["turntable", p, "--out", out, "--frames", "12", "--axis", "y", "--res", "256", "--fps", "12", "--view", "painted", "--json"])
    t1 = time.perf_counter()
    times.append((t1 - t0) * 1000.0)
    last = json.loads(outtxt)
print("turntable sphere 12 frames 256px: " + " | ".join(f"{t:.2f}" for t in times) + f" ms CLI call, median {statistics.median(times):.2f}")
print(f"  frames={last['frames']} axis={last['axis']} {last['width']}x{last['height']} fps={last['fps']} png_count={last['png_count']} png_bytes={last['png_bytes']} gif_bytes={last['gif_bytes']} render_ms={last['ms']:.2f}")
PY
fi
