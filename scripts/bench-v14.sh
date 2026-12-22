#!/usr/bin/env bash
# v1.4.0 benchmark run on the build VM with release binaries (2 threads; llvmpipe for rendering).
# Run from the repository root after `cargo build --release --locked -p gouge-cli -p gouge-app`.
# Usage: bash scripts/bench-v14.sh [vm|curves|dyntopo|masks|preview|all]
set -euo pipefail
source ~/mesa/env.sh
G=./target/release/gouge
E=./target/release/gouge-editor
tmp=/tmp/gouge-bench-v14
what="${1:-all}"
rm -rf "$tmp"
mkdir -p "$tmp"
run() { [ "$what" = all ] || [ "$what" = "$1" ]; }

if run vm; then
  echo "== VM"
  lscpu | grep -E "Model name|^CPU\(s\)" || true
  free -m | head -2
  uname -srm
  "$G" --version
  "$E" --version
fi

if run curves; then
  echo "== Curve and spline sculpting (release binary, 2 threads)"
  python3 - "$G" "$tmp" <<'PY'
import json, math, shutil, subprocess, sys, time
G, tmp = sys.argv[1], sys.argv[2]
def call(args):
    return subprocess.run([G, *args], check=True, capture_output=True, text=True).stdout
def run(args):
    return json.loads(call(args))
def wall(args):
    t = time.time()
    d = run(args)
    return d, (time.time() - t) * 1000.0
def arc(xs):
    return ";".join(f"{x:.3f},{math.sqrt(0.25 - x * x):.4f},0" for x in xs)

# Sphere res 64: the same 5-point arc over the top, sampled at 12 and 48 points per segment.
base = f"{tmp}/curve-base.gouge"
call(["new", base, "--shape", "sphere", "--res", "64", "--name", "Curve bench", "--force"])
pts = arc([-0.3, -0.15, 0.0, 0.15, 0.3])
for samples in (12, 48):
    p = f"{tmp}/curve-{samples}.gouge"
    shutil.copy(base, p)
    d, ms = wall(["curve", p, "--points", pts, "--brush", "draw", "--radius", "0.1", "--strength", "0.6",
                  "--samples", str(samples), "--apply", "--json"])
    c, s = d["curve"], d["stroke"]
    print(f"sphere res 64, 5 points, samples/segment {samples:2d}: sample_points={c['sample_points']} length={c['length']:.3f} "
          f"dabs={s['dabs']} blocks_changed={s['blocks_changed']} stroke_ms={s['ms']:.1f} cli_wall_ms={ms:.1f}")

# Head res 96: clay along a brow arc with a handle edit before the sculpt.
p = f"{tmp}/curve-head.gouge"
call(["new", p, "--shape", "head", "--res", "96", "--name", "Curve head", "--force"])
brow = "-0.26,0.16,0.24;-0.12,0.20,0.26;0.02,0.21,0.27;0.16,0.19,0.25;0.28,0.14,0.22"
d, ms = wall(["curve", p, "--points", brow, "--brush", "clay", "--radius", "0.08", "--strength", "0.7",
              "--samples", "16", "--apply", "--json"])
c, s = d["curve"], d["stroke"]
print(f"head res 96, 5 points, clay radius 0.08, samples 16: sample_points={c['sample_points']} length={c['length']:.3f} "
      f"dabs={s['dabs']} blocks_changed={s['blocks_changed']} stroke_ms={s['ms']:.1f} cli_wall_ms={ms:.1f}")

# Handle editing: add a curve (no sculpt), drag point 1 with an out handle, close it, then sculpt along it.
p = f"{tmp}/curve-edit.gouge"
shutil.copy(base, p)
add, add_ms = wall(["curve", p, "--points", pts, "--brush", "inflate", "--radius", "0.09", "--strength", "0.5", "--json"])
edit, edit_ms = wall(["curve", p, "--edit", "0", "--point", "1", "--pos", "-0.15,0.53,0.0", "--out", "0.04,0.10,0.0",
                      "--closed", "true", "--samples", "20", "--name", "brow arc", "--json"])
apply, apply_ms = wall(["curve", p, "--apply", "0", "--json"])
c = edit["curve"]
print(f"handles: add cli_wall_ms={add_ms:.1f} edit cli_wall_ms={edit_ms:.1f} -> closed={c['closed']} samples={c['samples']} "
      f"sample_points={c['sample_points']} length={c["length"]:.3f} name={edit["curve"]["name"]!r} "
      f"apply dabs={apply['stroke']['dabs']} blocks_changed={apply['stroke']['blocks_changed']} "
      f"stroke_ms={apply['stroke']['ms']:.1f} cli_wall_ms={apply_ms:.1f}")
PY
fi

if run dyntopo; then
  echo "== Dynamic topology (release binary, 2 threads): in-place refinement keeping sculpt layers"
  python3 - "$G" "$tmp" <<'PY'
import json, subprocess, sys, time
G, tmp = sys.argv[1], sys.argv[2]
def call(args):
    return subprocess.run([G, *args], check=True, capture_output=True, text=True).stdout
def run(args):
    return json.loads(call(args))
def wall(args):
    t = time.time()
    d = run(args)
    return d, (time.time() - t) * 1000.0

# Sphere res 64 with a sculpt layer, then two explicit refinements 64 -> 128 -> 256.
p = f"{tmp}/dyntopo.gouge"
call(["new", p, "--shape", "sphere", "--res", "64", "--name", "Dyn topo bench", "--force"])
call(["layer-add", p, "--name", "detail"])
call(["brush", p, "--brush", "draw", "--points", "0,0.5,0", "--radius", "0.12", "--strength", "0.6"])
blocks0 = run(["layers", p, "--json"])["layers"][0]["blocks"]
print(f"start: res 64, layer 'detail' blocks={blocks0}")
prev = 64.0
for step in range(1, 3):
    d, ms = wall(["dyn-topo", p, "--refine", "--json"])
    blocks = run(["layers", p, "--json"])["layers"][0]["blocks"]
    print(f"refine step {step}: res {prev:.0f} -> {d['res']:.0f}, layer_blocks={blocks}, cli_wall_ms={ms:.1f}")
    prev = d["res"]

# Sphere res 32: a tiny stroke (radius 0.04 = 1.28 voxels at res 32) with --dyn-topo refines the
# active level on the fly and records the stroke into the layer.
p2 = f"{tmp}/tiny.gouge"
call(["new", p2, "--shape", "sphere", "--res", "32", "--name", "Tiny stroke", "--force"])
call(["layer-add", p2, "--name", "detail"])
call(["brush", p2, "--brush", "draw", "--points", "0,0.5,0", "--radius", "0.12", "--strength", "0.6"])
b1 = run(["layers", p2, "--json"])["layers"][0]["blocks"]
d, ms = wall(["brush", p2, "--brush", "draw", "--points", "0,0,0.5", "--radius", "0.04", "--strength", "0.8",
              "--dyn-topo", "--json"])
s = d["strokes"][0]
b2 = run(["layers", p2, "--json"])["layers"][0]["blocks"]
print(f"sphere res 32, radius 0.04, --dyn-topo: dyn_topo_steps={s['dyn_topo_steps']} final_res={d['resolution']:.0f} "
      f"dabs={s['dabs']} blocks_changed={s['blocks_changed']} stroke_ms={s['ms']:.1f} cli_wall_ms={ms:.1f} "
      f"layer_blocks={b1} -> {b2} saved_bytes={d['saved_bytes']}")

# Same tiny stroke with dynamic topology off (for comparison).
p3 = f"{tmp}/tiny-off.gouge"
call(["new", p3, "--shape", "sphere", "--res", "32", "--name", "Tiny stroke off", "--force"])
d, ms = wall(["brush", p3, "--brush", "draw", "--points", "0,0,0.5", "--radius", "0.04", "--strength", "0.8", "--json"])
s = d["strokes"][0]
print(f"sphere res 32, radius 0.04, dynamic topology off: dyn_topo_steps={s['dyn_topo_steps']} final_res={d['resolution']:.0f} "
      f"blocks_changed={s['blocks_changed']} stroke_ms={s['ms']:.1f} cli_wall_ms={ms:.1f}")

# Head res 64, a clay stroke of radius 0.03 (1.92 voxels at res 64): refines 64 -> 128 -> 256.
p4 = f"{tmp}/head-tiny.gouge"
call(["new", p4, "--shape", "head", "--res", "64", "--name", "Head tiny", "--force"])
call(["layer-add", p4, "--name", "wrinkle"])
call(["brush", p4, "--brush", "draw", "--points", "0.0,0.02,0.24", "--radius", "0.12", "--strength", "0.6"])
d, ms = wall(["brush", p4, "--brush", "clay", "--points", "0.0,0.02,0.26", "--radius", "0.03", "--strength", "0.8",
              "--dyn-topo", "--json"])
s = d["strokes"][0]
lb = run(["layers", p4, "--json"])["layers"][0]["blocks"]
print(f"head res 64, clay radius 0.03, --dyn-topo: dyn_topo_steps={s['dyn_topo_steps']} final_res={d['resolution']:.0f} "
      f"dabs={s['dabs']} blocks_changed={s['blocks_changed']} stroke_ms={s['ms']:.1f} cli_wall_ms={ms:.1f} "
      f"layer_blocks={lb} triangles={d['triangles']}")
PY
fi

if run masks; then
  echo "== Painted mask export and import (release binary, 2 threads)"
  python3 - "$G" "$tmp" <<'PY'
import json, os, shutil, subprocess, sys, time
G, tmp = sys.argv[1], sys.argv[2]
def call(args):
    return subprocess.run([G, *args], check=True, capture_output=True, text=True).stdout
def run(args):
    return json.loads(call(args))
def wall(args):
    t = time.time()
    d = run(args)
    return d, (time.time() - t) * 1000.0

p = f"{tmp}/mask.gouge"
call(["new", p, "--shape", "head", "--res", "64", "--name", "Mask bench", "--force"])
call(["unwrap", p])
mc = run(["mask-cavity", p, "--json"])
print(f"scene: head res 64, unwrapped, mask by cavity (threshold 1.0): protected_cells={mc.get('protected_cells', mc.get('cells', 'n/a'))} mask_blocks={mc.get('mask_blocks', 'n/a')}")
for res in (512, 1024, 2048):
    out = f"{tmp}/mask-{res}"
    d, ms = wall(["mask-export", p, "--out", out, "--res", str(res), "--json"])
    print(f"export {res:4d} px: masked_cells={d['masked_cells']} mask_blocks={d['mask_blocks']} bytes={d['bytes']} "
          f"export_ms={d['ms']:.1f} cli_wall_ms={ms:.1f}")
# Import the 1024 px PNG into a copy of the same document (same UV layout, mask cleared first).
q = f"{tmp}/mask-import.gouge"
shutil.copy(p, q)
call(["mask-clear", q])
d, ms = wall(["mask-import", q, "--png", f"{tmp}/mask-1024/mask.png", "--json"])
print(f"import 1024 px into cleared doc: cells={d['cells']} protected_cells={d['protected_cells']} mask_blocks={d['mask_blocks']} "
      f"import_ms={d['ms']:.1f} cli_wall_ms={ms:.1f} saved_bytes={d['saved_bytes']}")
# Export the imported mask again to compare the cells round trip.
d2, ms2 = wall(["mask-export", q, "--out", f"{tmp}/mask-again", "--res", "1024", "--json"])
print(f"re-export imported mask: masked_cells={d2['masked_cells']} mask_blocks={d2['mask_blocks']} bytes={d2['bytes']} "
      f"export_ms={d2['ms']:.1f} cli_wall_ms={ms2:.1f}")
# Mask-aware Grab: the same grab stroke (nose, radius 0.12, strength 0.8) with every cell
# masked (Mask all) and with the mask cleared.
def sh(args):
    return subprocess.run([G, *args], check=True, capture_output=True, text=True).stdout
g1 = f"{tmp}/grab-protected.gouge"
g2 = f"{tmp}/grab-free.gouge"
sh(["new", g1, "--shape", "head", "--res", "64", "--force"])
sh(["mask-all", g1])
sh(["new", g2, "--shape", "head", "--res", "64", "--force"])
pts = "0.0,0.0,0.30;0.0,0.08,0.30"
d1, ms1 = wall(["brush", g1, "--brush", "grab", "--points=" + pts, "--radius", "0.12", "--strength", "0.8", "--json"])
d2, ms2 = wall(["brush", g2, "--brush", "grab", "--points=" + pts, "--radius", "0.12", "--strength", "0.8", "--json"])
s1, s2 = d1["strokes"][0], d2["strokes"][0]
print(f"mask-aware grab on head res 64 (radius 0.12, strength 0.8): mask all blocks_changed={s1['blocks_changed']} stroke_ms={s1['ms']:.1f} "
      f"cli_wall_ms={ms1:.1f} | mask cleared blocks_changed={s2['blocks_changed']} stroke_ms={s2['ms']:.1f} cli_wall_ms={ms2:.1f}")
# Errors: no UV layout and a stale layout.
r = f"{tmp}/mask-nouv.gouge"
call(["new", r, "--shape", "sphere", "--res", "48", "--name", "No UV", "--force"])
rc = subprocess.run([G, "mask-export", r, "--out", f"{tmp}/nope", "--json"], capture_output=True, text=True)
print(f"export without UV layout: exit={rc.returncode} message={rc.stderr.strip()[:90]!r}")
call(["brush", q, "--brush", "draw", "--points", "0.0,0.3,0.4", "--radius", "0.1", "--strength", "0.5"])
rc = subprocess.run([G, "mask-export", q, "--out", f"{tmp}/nope", "--json"], capture_output=True, text=True)
print(f"export with stale layout after a stroke: exit={rc.returncode} message={rc.stderr.strip()[:110]!r}")
PY
fi

if run preview; then
  echo "== Material preview (release binary, 2 threads, llvmpipe): head res 128, 1024 x 1024, 1x supersample"
  python3 - "$G" "$tmp" <<'PY'
import json, struct, subprocess, sys, time, zlib
G, tmp = sys.argv[1], sys.argv[2]
def call(args):
    return subprocess.run([G, *args], check=True, capture_output=True, text=True).stdout
def run(args):
    return json.loads(call(args))
def wall(args):
    t = time.time()
    d = run(args)
    return d, (time.time() - t) * 1000.0

def decode_png(path):
    data = open(path, "rb").read()
    assert data[:8] == b"\x89PNG\r\n\x1a\n"
    pos, idat, w, h, ctype = 8, b"", 0, 0, 0
    while pos < len(data):
        ln = struct.unpack(">I", data[pos:pos + 4])[0]
        typ = data[pos + 4:pos + 8]
        chunk = data[pos + 8:pos + 8 + ln]
        if typ == b"IHDR":
            w, h, depth, ctype = struct.unpack(">IIBB", chunk[:10])
            assert depth == 8 and ctype in (2, 6), (depth, ctype)
        elif typ == b"IDAT":
            idat += chunk
        pos += 12 + ln
    ch = 4 if ctype == 6 else 3
    raw = zlib.decompress(idat)
    stride = w * ch
    out = bytearray(h * stride)
    prev = bytearray(stride)
    p = 0
    for y in range(h):
        ft = raw[p]; p += 1
        line = bytearray(raw[p:p + stride]); p += stride
        for i in range(stride):
            a = line[i - ch] if i >= ch else 0
            b = prev[i]
            c = prev[i - ch] if i >= ch else 0
            if ft == 1: line[i] = (line[i] + a) & 255
            elif ft == 2: line[i] = (line[i] + b) & 255
            elif ft == 3: line[i] = (line[i] + ((a + b) >> 1)) & 255
            elif ft == 4:
                pa, pb, pc = abs(b - c), abs(a - c), abs(a + b - 2 * c)
                pr = a if (pa <= pb and pa <= pc) else (b if pb <= pc else c)
                line[i] = (line[i] + pr) & 255
        out[y * stride:(y + 1) * stride] = line
        prev = line
    return w, h, ch, out

def diff(a, b):
    w, h, ch, pa = decode_png(a)
    _, _, _, pb = decode_png(b)
    pix = w * h
    changed = 0
    total = 0
    for i in range(pix):
        o = i * ch
        d = max(abs(pa[o] - pb[o]), abs(pa[o + 1] - pb[o + 1]), abs(pa[o + 2] - pb[o + 2]))
        total += d
        if d > 2:
            changed += 1
    return changed, pix, total / (pix * 255.0)

p = f"{tmp}/preview.gouge"
call(["new", p, "--shape", "head", "--res", "128", "--name", "Preview bench", "--force"])
for f in (f"{tmp}/plain.png", f"{tmp}/preview0.png", f"{tmp}/preview.png"):
    if __import__("os").path.exists(f):
        __import__("os").remove(f)
common = ["render", p, "--width", "1024", "--height", "1024", "--supersample", "1", "--material", "clay", "--yaw", "0.42", "--json"]
plain, plain_ms = wall(common + ["--out", f"{tmp}/plain.png"])
prev0, prev0_ms = wall(common + ["--out", f"{tmp}/preview0.png", "--preview", "--cavity", "0", "--curvature", "0"])
prev, prev_ms = wall(common + ["--out", f"{tmp}/preview.png", "--preview", "--cavity", "0.8", "--curvature", "0.8"])
print(f"plain clay:      render_ms={plain['render_ms']:.1f} cli_wall_ms={plain_ms:.1f} png_bytes={__import__('os').path.getsize(f'{tmp}/plain.png')}")
print(f"preview 0 / 0:   render_ms={prev0['render_ms']:.1f} cli_wall_ms={prev0_ms:.1f} png_bytes={__import__('os').path.getsize(f'{tmp}/preview0.png')}")
print(f"preview 0.8/0.8: render_ms={prev['render_ms']:.1f} cli_wall_ms={prev_ms:.1f} png_bytes={__import__('os').path.getsize(f'{tmp}/preview.png')}")
c, n, frac = diff(f"{tmp}/plain.png", f"{tmp}/preview.png")
print(f"plain vs preview 0.8/0.8: pixels differing by more than 2/255 = {c} of {n} ({c / n * 100:.1f}%), mean abs difference={frac:.4f}")
c, n, frac = diff(f"{tmp}/preview0.png", f"{tmp}/preview.png")
print(f"preview 0/0 vs 0.8/0.8 (cavity+curvature alone): pixels differing = {c} of {n} ({c / n * 100:.1f}%), mean abs difference={frac:.4f}")
PY
fi
