#!/usr/bin/env bash
# v1.5.0 benchmark run on the build VM with release binaries (default threads = all cores the VM
# reports; llvmpipe for rendering).
# Run from the repository root after `cargo build --release --locked -p gouge-cli -p gouge-app`.
# Usage: bash scripts/bench-v15.sh [vm|brushes|deformers|shell|all]
set -euo pipefail
if [ -f "$HOME/mesa/env.sh" ]; then source "$HOME/mesa/env.sh"; fi
G=./target/release/gouge
E=./target/release/gouge-editor
tmp=/tmp/gouge-bench-v15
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

if run brushes; then
  echo "== Hard-surface brushes (release binary): sphere res 64 with a draw bump; head res 64 with a clay bump and a carved dent"
  python3 - "$G" "$tmp" <<'PY'
import hashlib, json, subprocess, sys
G, tmp = sys.argv[1], sys.argv[2]
def call(args):
    return subprocess.run([G, *args], check=True, capture_output=True, text=True).stdout
def js(args):
    return json.loads(call([*args, "--json"]))
def digest(path):
    return hashlib.sha256(open(path, "rb").read()).hexdigest()[:12]
arc = "0,0.5,0;0.1,0.49,0;0.2,0.46,0"
clip = "0.05,0.48,0;0.15,0.46,0;0.25,0.4,0"
print("brush        shape/res  vertices_before triangles_before  vertices_after triangles_after  mesh_changed  obj_sha      dabs blocks  stroke_ms  extract_ms  undo_depth")
for shape, res, radius in (("sphere", 64, 0.18), ("head", 64, 0.10)):
    for brush in ("hpolish", "planar", "trim-outer", "trim-inner", "flatten-plane", "clip-curve"):
        p = f"{tmp}/{brush}-{shape}.gouge"
        call(["new", p, "--shape", shape, "--res", str(res), "--force"])
        if shape == "sphere":
            call(["brush", p, "--brush", "draw", "--points", arc, "--radius", "0.18", "--strength", "0.9"])
        else:
            call(["brush", p, "--brush", "clay", "--points", "0.02,0.14,0.24;0.10,0.12,0.24", "--radius", "0.10", "--strength", "0.8"])
            call(["brush", p, "--brush", "inflate", "--points", "0.02,0.14,0.24;0.10,0.12,0.24", "--radius", "0.10", "--strength=-0.9"])
        b = js(["info", p])
        call(["export", p, f"{tmp}/before.obj"])
        h0 = digest(f"{tmp}/before.obj")
        if brush == "clip-curve":
            pts = clip
        elif shape == "head" and brush == "trim-inner":
            pts = "0.02,0.14,0.24;0.10,0.12,0.24"
        else:
            pts = arc
        d = js(["brush", p, "--brush", brush, "--points", pts, "--radius", str(radius), "--strength", "1.0"])
        s = d["strokes"][0]
        a = js(["info", p])
        call(["export", p, f"{tmp}/after.obj"])
        h1 = digest(f"{tmp}/after.obj")
        print(f"{brush:12s} {shape}/{res:<3d}  {b['vertices']:7d}       {b['triangles']:7d}          "
              f"{a['vertices']:7d}        {a['triangles']:7d}     {'yes' if h0 != h1 else 'no ':3s}           {h1}  "
              f"{s['dabs']:4d} {s['blocks_changed']:5d}  {s['ms']:9.2f}  {d['extraction_ms']:10.2f}  {d['undo_depth']:10d}")
PY
fi

if run deformers; then
  echo "== Deformers (release binary): head res 64, non-destructive modifiers then bake"
  python3 - "$G" "$tmp" <<'PY'
import json, math, subprocess, sys, time
G, tmp = sys.argv[1], sys.argv[2]
def call(args):
    return subprocess.run([G, *args], check=True, capture_output=True, text=True).stdout
def run(args):
    return json.loads(call(args))
def js(args):
    return run([*args, "--json"])
def wall(args):
    t = time.time(); d = js(args); return d, (time.time() - t) * 1000.0
def obj_stats(path):
    n = 0; sx = sy = sz = 0.0; lo = [1e9]*3; hi = [-1e9]*3
    for line in open(path):
        if line.startswith("v "):
            _, x, y, z = line.split()[:4]
            x, y, z = float(x), float(y), float(z)
            n += 1; sx += x; sy += y; sz += z
            for i, v in enumerate((x, y, z)):
                lo[i] = min(lo[i], v); hi[i] = max(hi[i], v)
    return n, (sx/n, sy/n, sz/n), lo, hi

p = f"{tmp}/deform.gouge"
call(["new", p, "--shape", "head", "--res", "64", "--force"])
info0 = js(["info", p]); call(["export", p, f"{tmp}/plain.obj"])
print(f"base: vertices={info0['vertices']} triangles={info0['triangles']} deformers={len(info0['deformers'])}")
for kind, axis, strength in (("bend", "x", 0.4), ("twist", "y", 0.5), ("taper", "y", 0.3), ("squash", "z", -0.2)):
    d, ms = wall(["deform", p, "--kind", kind, "--axis", axis, "--strength", str(strength)])
    print(f"add {kind:6s} axis {axis} strength {strength:+.2f}: count={len(d['deformers'])} undo_depth={d['undo_depth']} ms={ms:.2f}")
info1 = js(["info", p]); call(["export", p, f"{tmp}/deformed.obj"])
n0, c0, lo0, hi0 = obj_stats(f"{tmp}/plain.obj")
n1, c1, lo1, hi1 = obj_stats(f"{tmp}/deformed.obj")
move = math.dist(c0, c1)
maxd = max(math.dist(c0, c1), *(abs(lo1[i]-lo0[i]) for i in range(3)), *(abs(hi1[i]-hi0[i]) for i in range(3)))
print(f"with 4 deformers: vertices={info1['vertices']} triangles={info1['triangles']} exported_obj_vertices={n1} "
      f"centroid_shift={move:.4f} max_bounds_shift={maxd:.4f} deformers={len(info1['deformers'])}")
up, um = wall(["deform", p, "--set", "0", "--kind", "twist", "--axis", "y", "--strength", "0.6"])
print(f"edit deformer 0 to twist y +0.60: ms={um:.2f} undo_depth={up['undo_depth']}")
baked, bm = wall(["deform", p, "--bake"])
info2 = js(["info", p])
print(f"bake 4 deformers: baked={baked['baked']} active_blocks={baked['active_blocks']} ms={bm:.2f} "
      f"deformers_after={len(info2['deformers'])} vertices={info2['vertices']} triangles={info2['triangles']}")
call(["export", p, f"{tmp}/baked.obj"])
nb, cb, lob, hib = obj_stats(f"{tmp}/baked.obj")
print(f"baked mesh export vs deformed export: vertices={nb} centroid_diff={math.dist(cb, c1):.4f}")
PY
fi

if run shell; then
  echo "== Shell extraction and thickness check (release binary): sphere res 64, masked top cap"
  python3 - "$G" "$tmp" <<'PY'
import json, shutil, subprocess, sys
G, tmp = sys.argv[1], sys.argv[2]
def call(args):
    return subprocess.run([G, *args], check=True, capture_output=True, text=True).stdout
def js(args):
    return json.loads(call([*args, "--json"]))
for res in (48, 64):
    base = f"{tmp}/shell-base-{res}.gouge"
    call(["new", base, "--shape", "sphere", "--res", str(res), "--force"])
    call(["brush", base, "--brush", "mask", "--points", "0,0.47,0;0.1,0.45,0;0.2,0.4,0", "--radius", "0.18", "--strength", "0.9"])
    for thickness, smooth in ((0.05, 0), (0.05, 2), (0.10, 1), (0.20, 2)):
        p = f"{tmp}/shell-{res}-{thickness}-{smooth}.gouge"
        shutil.copy(base, p)
        d = js(["extract-shell", p, "--thickness", str(thickness), "--smooth", str(smooth), "--source", "mask"])
        info = js(["info", p])
        print(f"res {res} thickness {thickness:.2f} smooth {smooth}: region_cells={d['region_cells']} "
              f"blocks={d['active_blocks']} triangles={d['triangles']} vertices={info['vertices']} "
              f"subtools={info['subtools']['count']} ms={d['ms']:.2f} undo_depth={d['undo_depth']}")
    p = f"{tmp}/shell-{res}-0.05-1.gouge"
    shutil.copy(base, p)
    js(["extract-shell", p, "--thickness", "0.05", "--smooth", "1", "--source", "mask"])
    for minimum in (0.04, 0.20, 0.30):
        c = js(["thickness-check", p, "--min-thickness", str(minimum), "--cavity-threshold", "1.0", "--max-regions", "8"])
        print(f"res {res} shell 0.05 check min {minimum:.2f}: cells={c['cells_checked']} thin={c['thin_cells']} "
              f"({c['thin_percent']:.2f}%) cavity={c['cavity_cells']} thin_cavity={c['thin_cavity_cells']} "
              f"regions={c['region_count']} min={c['min_measured']:.4f} mean={c['mean_thickness']:.4f} ms={c['ms']:.2f}")
    c = js(["thickness-check", p, "--min-thickness", "0.30", "--mark"])
    print(f"res {res} mark thin at 0.30: masked_cells={c['masked_cells']} array={c['thin_cells']} undo_depth={c['undo_depth']} ms={c['ms']:.2f}")
    sp = f"{tmp}/sphere-check-{res}.gouge"
    shutil.copy(base, sp)
    c = js(["thickness-check", sp, "--min-thickness", "0.04"])
    print(f"res {res} sphere (no shell) check min 0.04: cells={c['cells_checked']} thin={c['thin_cells']} "
          f"cavity={c['cavity_cells']} regions={c['region_count']} min={c['min_measured']:.4f} mean={c['mean_thickness']:.4f} ms={c['ms']:.2f}")
PY
fi
