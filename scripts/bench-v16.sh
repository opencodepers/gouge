#!/usr/bin/env bash
# v1.6.0 benchmark run on the build VM with release binaries (default threads = all cores the VM
# reports; llvmpipe for rendering).
# Run from the repository root after `cargo build --release --locked -p gouge-cli -p gouge-app`.
# Usage: bash scripts/bench-v16.sh [vm|clip|bake|shell|thickness|all]
set -euo pipefail
if [ -f "$HOME/mesa/env.sh" ]; then source "$HOME/mesa/env.sh"; fi
G=./target/release/gouge
E=./target/release/gouge-editor
tmp=/tmp/gouge-bench-v16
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

if run clip; then
  echo "== Clip-curve plane against stroke dabs (release binary): sphere res 64 with a draw bump, head res 64 with a clay bump and a carved dent"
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
clip_sphere = "-0.28,0.4,0;-0.1,0.455,0;0.1,0.455,0;0.28,0.4,0"
clip_head = "-0.26,0.30,0.38;-0.09,0.33,0.40;0.09,0.33,0.40;0.26,0.30,0.38"
print("shape/res  mode   vertices_before triangles_before  vertices_after triangles_after  mesh_changed  dabs blocks  stroke_ms  extract_ms  undo_depth")
for shape, res, radius, clip in (("sphere", 64, 0.18, clip_sphere), ("head", 64, 0.10, clip_head)):
    for mode in ("plane", "stroke"):
        p = f"{tmp}/clip-{mode}-{shape}.gouge"
        call(["new", p, "--shape", shape, "--res", str(res), "--force"])
        if shape == "sphere":
            call(["brush", p, "--brush", "draw", "--points", arc, "--radius", "0.18", "--strength", "0.9"])
        else:
            call(["brush", p, "--brush", "clay", "--points", "0.02,0.14,0.24;0.10,0.12,0.24", "--radius", "0.10", "--strength", "0.8"])
            call(["brush", p, "--brush", "inflate", "--points", "0.02,0.14,0.24;0.10,0.12,0.24", "--radius", "0.10", "--strength=-0.9"])
        b = js(["info", p])
        call(["export", p, f"{tmp}/before.obj"])
        h0 = digest(f"{tmp}/before.obj")
        d = js(["brush", p, "--brush", "clip-curve", "--clip-mode", mode, f"--points={clip}", "--radius", str(radius), "--strength", "1.0"])
        s = d["strokes"][0]
        a = js(["info", p])
        call(["export", p, f"{tmp}/after.obj"])
        h1 = digest(f"{tmp}/after.obj")
        print(f"{shape}/{res:<3d}  {mode:6s}  {b['vertices']:7d}       {b['triangles']:7d}          "
              f"{a['vertices']:7d}        {a['triangles']:7d}     {'yes' if h0 != h1 else 'no ':3s}           "
              f"{s['dabs']:4d} {s['blocks_changed']:5d}  {s['ms']:9.2f}  {d['extraction_ms']:10.2f}  {d['undo_depth']:10d}")
print("clip-curve stroke with dynamic topology: sphere res 24, radius 0.10, min radius 4 voxels, max res 96")
p = f"{tmp}/clip-dyn.gouge"
call(["new", p, "--shape", "sphere", "--res", "24", "--force"])
d = js(["brush", p, "--brush", "clip-curve", "--clip-mode", "stroke", f"--points={clip_sphere}", "--radius", "0.10", "--strength", "0.9", "--dyn-topo", "--dyn-min-radius-voxels", "4", "--dyn-max-res", "96"])
s = d["strokes"][0]
i = js(["info", p])
print(f"res 24 -> {d['resolution']:.0f}: dyn_topo_steps={s['dyn_topo_steps']} dabs={s['dabs']} blocks={s['blocks_changed']} "
      f"stroke_ms={s['ms']:.2f} vertices={i['vertices']} triangles={i['triangles']} level_count={i['level_count']}")
PY
fi

if run bake; then
  echo "== Deformer bake keeps higher multires levels and layers (release binary): sphere res 24 with three levels, a layer stroke and two deformers"
  python3 - "$G" "$tmp" <<'PY'
import json, subprocess, sys, time
G, tmp = sys.argv[1], sys.argv[2]
def call(args):
    return subprocess.run([G, *args], check=True, capture_output=True, text=True).stdout
def js(args):
    return json.loads(call([*args, "--json"]))
p = f"{tmp}/bake.gouge"
call(["new", p, "--shape", "sphere", "--res", "24", "--force"])
call(["subdivide", p]); call(["subdivide", p])
call(["set-level", p, "--level", "0"])
call(["layer-add", p, "--name", "morph"])
call(["brush", p, "--brush", "draw", "--points=-0.05,0.5,0;0.08,0.495,0", "--radius", "0.16", "--strength", "0.6"])
lv0 = js(["levels", p]); l0 = js(["layers", p])
b = js(["info", p])
print(f"before bake: levels={lv0['count']} res={[l['res'] for l in lv0['levels']]} active_level={lv0['active_level']} "
      f"layer_blocks={l0['layers'][0]['blocks']} vertices={b['vertices']} triangles={b['triangles']}")
call(["deform", p, "--kind", "bend", "--axis", "x", "--strength", "0.35"])
call(["deform", p, "--kind", "taper", "--axis", "y", "--strength", "0.4"])
t = time.time()
d = js(["deform", p, "--bake"])
ms = (time.time() - t) * 1000.0
lv1 = js(["levels", p]); l1 = js(["layers", p]); a = js(["info", p])
print(f"bake: baked={d['baked']} levels_baked={d['levels_baked']} higher_levels_kept={d['higher_levels_kept']} "
      f"layers_resampled={d['layers_resampled']} active_blocks={d['active_blocks']} memory_bytes={d['memory_bytes']} cli_ms={ms:.2f}")
print(f"after bake: levels={lv1['count']} res={[l['res'] for l in lv1['levels']]} active_level={lv1['active_level']} "
      f"layers={len(l1['layers'])} layer_blocks={l1['layers'][0]['blocks']} deformers={len(a['deformers'])} "
      f"vertices={a['vertices']} triangles={a['triangles']} undo_depth={a['undo_depth']}")
PY
fi

if run shell; then
  echo "== Shell extraction copies mask, colour, polygroups and layers (release binary): sphere res 64 with a masked cap, painted colour, a polygroup and a layer stroke"
  python3 - "$G" "$tmp" <<'PY'
import json, shutil, subprocess, sys
G, tmp = sys.argv[1], sys.argv[2]
def call(args):
    return subprocess.run([G, *args], check=True, capture_output=True, text=True).stdout
def js(args):
    return json.loads(call([*args, "--json"]))
base = f"{tmp}/shell-base.gouge"
call(["new", base, "--shape", "sphere", "--res", "64", "--force"])
call(["paint-fill", base, "--color", "#b0715a"])
call(["group-paint", base, "--points=0,0.45,0;0.1,0.43,0", "--radius", "0.25", "--group", "2"])
call(["brush", base, "--brush", "mask", "--points=0,0.47,0;0.1,0.45,0;0.2,0.4,0", "--radius", "0.18", "--strength", "0.9"])
call(["mask-blur", base, "--steps", "1"])
call(["layer-add", base, "--name", "morph"])
call(["brush", base, "--brush", "draw", "--points=0.42,0.25,0.1;0.38,0.32,0.15", "--radius", "0.12", "--strength", "0.6"])
for name, extra in (("copy", []), ("nocopy", ["--no-copy"])):
    p = f"{tmp}/shell-{name}.gouge"
    shutil.copy(base, p)
    d = js(["extract-shell", p, "--thickness", "0.08", "--smooth", "2", "--source", "mask", *extra])
    info = js(["info", p])
    layers = js(["layers", p])
    print(f"{name:6s}: copy={d['copy']} region_cells={d['region_cells']} masks_copied={d['masks_copied']} "
          f"color_cells={d['color_cells']} groups_copied={d['groups_copied']} layers_copied={d['layers_copied']} "
          f"blocks={d['active_blocks']} vertices={info['vertices']} triangles={info['triangles']} "
          f"mask_blocks={info['volume']['mask_blocks']} color_blocks={info['volume']['color_blocks']} "
          f"group_blocks={info['volume']['group_blocks']} layers={len(layers['layers'])} "
          f"layer_blocks={layers['layers'][0]['blocks'] if layers['layers'] else 0} ms={d['ms']:.2f}")
PY
fi

if run thickness; then
  echo "== Multi-ray thickness check and void cells (release binary): cube res 64 thin shell (floor 0.07) and sphere res 64 shell 0.05 (floor 0.30)"
  python3 - "$G" "$tmp" <<'PY'
import json, shutil, subprocess, sys
G, tmp = sys.argv[1], sys.argv[2]
def call(args):
    return subprocess.run([G, *args], check=True, capture_output=True, text=True).stdout
def js(args):
    return json.loads(call([*args, "--json"]))
for shape, minimum in (("cube", "0.07"), ("sphere", "0.30")):
    base = f"{tmp}/check-{shape}.gouge"
    call(["new", base, "--shape", shape, "--res", "64", "--force"])
    call(["mask-all", base])
    js(["extract-shell", base, "--thickness", "0.05", "--smooth", "1", "--source", "mask", "--no-copy"])
    print(f"{shape} res 64 thin shell 0.05, min_thickness {minimum}:")
    print("  rays cone  cells  thin  thin%   min_measured mean  void  ms")
    for rays, cone in ((1, 0), (5, 30), (9, 60)):
        c = js(["thickness-check", base, "--min-thickness", minimum, "--cavity-threshold", "1.0", "--max-regions", "8", "--rays", str(rays), "--cone-deg", str(cone)])
        print(f"  {rays:4d} {cone:4d}  {c['cells_checked']:5d} {c['thin_cells']:5d}  {c['thin_percent']:6.2f}  "
              f"{c['min_measured']:.4f}        {c['mean_thickness']:.4f}  {c['void_cells']:4d}  {c['ms']:.2f}")
PY
fi
