#!/usr/bin/env bash
# v1.0.0 benchmark run on the named 4 vCPU / 8 GiB VM with llvmpipe. Run from the repository root.
# Usage: bash scripts/bench-v10.sh [layers|split|prop|insert|retopo|all]
set -euo pipefail
source ~/mesa/env.sh
G=./target/release/gouge
E=./target/release/gouge-editor
tmp=/tmp/gouge-bench-v10
what="${1:-all}"
mkdir -p "$tmp"

run() { [ "$what" = all ] || [ "$what" = "$1" ]; }

if run vm; then
  echo "== VM"
  lscpu | grep -E "Model name|^CPU\(s\)" || true
  free -m | head -2
  uname -srm
  "$G" --version
  python3 -c "import os; print('python cpu_count', os.cpu_count())"
fi

if run layers; then
  echo "== layers: stone head res 224 + stone strokes + remesh 256"
  "$G" new "$tmp/head.gouge" --shape head --res 224 --name "Stone head" --force | grep -E "build_ms|file_bytes"
  "$G" brush "$tmp/head.gouge" --stroke examples/strokes/stone.json | grep -E "ms|blocks_changed" | head -2
  "$G" remesh "$tmp/head.gouge" --res 256 | grep -E "remeshed|blocks"
  "$G" info "$tmp/head.gouge" --json | python3 -c "import json,sys; d=json.load(sys.stdin); print('info', {'triangles': d['triangles'], 'res': d['resolution'], 'blocks': d['volume']['active_blocks'], 'extract_ms': round(d['extraction_ms'],1), 'format_version': d.get('format_version'), 'load_ms': round(d['load_ms'],1)})"
  python3 - "$G" "$tmp" <<'PY'
import json, subprocess, sys, time, shutil
G, tmp = sys.argv[1], sys.argv[2]
def cli(*a):
    t = time.time()
    out = subprocess.run([G, *a], check=True, capture_output=True, text=True).stdout
    return (time.time() - t) * 1000.0, out
base = f"{tmp}/head.gouge"
p = f"{tmp}/layers.gouge"
shutil.copy(base, p)
ms, out = cli("layer-add", p, "--name", "brow lift", "--json")
info = json.loads(out)
print("layer-add ms", round(ms,1), "layers", len(info["layers"]), "recording", info["layers"][0]["recording"])
ms, out = cli("brush", p, "--brush", "inflate", "--points", "0.0,0.20,0.44;0.08,0.22,0.42;0.16,0.20,0.41;0.0,0.0,0.50", "--radius", "0.14", "--strength", "0.6", "--json")
st = json.loads(out)
s0 = st["strokes"][0]
print("layer stroke ms", round(s0["ms"],1), "blocks_changed", s0["blocks_changed"], "triangles", st["triangles"], "file_bytes", st["saved_bytes"], "extraction_ms", round(st["extraction_ms"],1))
ms, out = cli("layers", p, "--json")
lay = json.loads(out)["layers"][0]
print("layer info", {"name": lay["name"], "strength": lay["strength"], "muted": lay["muted"], "blocks": lay["blocks"]})
for s in (0.5, 0.25, 1.0):
    ms, out = cli("layer-strength", p, "--layer", "0", "--strength", str(s), "--json")
    print(f"layer-strength {s} ms", round(ms,1))
for m in ("true", "false"):
    ms, out = cli("layer-mute", p, "--layer", "0", "--muted", m, "--json")
    print(f"layer-mute {m} ms", round(ms,1))
ms, out = cli("layer-bake", p, "--layer", "0", "--json")
print("layer-bake ms", round(ms,1), "layers_left", len(json.loads(out)["layers"]))
ms, out = cli("layer-add", p, "--name", "second", "--json")
ms, out = cli("layer-remove", p, "--layer", "0", "--json")
print("layer-remove ms", round(ms,1), "layers_left", len(json.loads(out)["layers"]))
import os
print("layered-head bytes before bake? saved file", os.path.getsize(p))
PY
fi

if run split; then
  echo "== split by polygroup: sphere res 192 (single level, same as v0.5.0) and 3-level sphere 96/192/384"
  python3 - "$tmp" <<'PY'
import json, sys
tmp = sys.argv[1]
steps3 = [
    {"cmd": "new", "shape": "sphere", "res": 96, "name": "three levels", "path": f"{tmp}/split3.gouge"},
    {"cmd": "subdivide"},
    {"cmd": "subdivide"},
    {"cmd": "set_level", "level": 1},
    {"cmd": "group_paint", "points": [[0.45, 0.12, 0.0], [0.42, 0.2, 0.0]], "radius": 0.12, "group": 3},
    {"cmd": "paint", "points": [[0.45, 0.12, 0.0], [0.42, 0.2, 0.0]], "radius": 0.12, "color": "#c94a35"},
    {"cmd": "mask_group", "group": 3},
    {"cmd": "subtool_split", "group": 3},
    {"cmd": "subtool_select", "index": 1},
    {"cmd": "note", "text": "split3 done"},
]
steps1 = [
    {"cmd": "new", "shape": "sphere", "res": 192, "name": "single level", "path": f"{tmp}/split1.gouge"},
    {"cmd": "group_paint", "points": [[0.45, 0.12, 0.0], [0.42, 0.2, 0.0]], "radius": 0.12, "group": 3},
    {"cmd": "subtool_split", "group": 3},
    {"cmd": "subtool_select", "index": 1},
    {"cmd": "note", "text": "split1 done"},
]
open(f"{tmp}/split1.json", "w").write(json.dumps({"steps": steps1}))
open(f"{tmp}/split3.json", "w").write(json.dumps({"steps": steps3}))
PY
  for n in 1 3; do
    echo "-- split$n batch"
    "$G" batch "$tmp/split$n.json" | grep -E "subdivide|subtool_split|subtool_select|note"
    "$G" info "$tmp/split$n.gouge" --json | python3 -c "import json,sys; d=json.load(sys.stdin); print('split$n new part', {'subtools': d['subtools']['count'], 'active_subtool': d['active_subtool'], 'triangles': d['triangles'], 'levels': d['level_count'], 'groups': [(g['group'], g['cells']) for g in d['groups']], 'mask_blocks': d['volume']['mask_blocks'], 'color_blocks': d['volume']['color_blocks'], 'group_blocks': d['volume']['group_blocks']})"
  done
fi

if run prop; then
  echo "== low-level propagation: head 64 -> 128 -> 256, level 0 inflate (same as v0.5.0)"
  "$G" new "$tmp/prop.gouge" --shape head --res 64 --name "Multires head" --force | grep -E "build_ms"
  "$G" subdivide "$tmp/prop.gouge" | grep -E "ms|blocks" | head -2
  "$G" subdivide "$tmp/prop.gouge" | grep -E "ms|blocks" | head -2
  "$G" set-level "$tmp/prop.gouge" --level 0 | head -2
  for i in 1 2 3; do
    cp "$tmp/prop.gouge" "$tmp/prop-$i.gouge"
    "$G" brush "$tmp/prop-$i.gouge" --brush inflate --points "0.0,-0.35,0.35;0.1,-0.3,0.38" --radius 0.22 --strength 0.6 --json | python3 -c "import json,sys; d=json.load(sys.stdin); s=d['strokes'][0]; print('prop run $i', {'ms': round(s['ms'],1), 'blocks_changed': s['blocks_changed'], 'triangles': d['triangles'], 'history_bytes': d['history_bytes'], 'file_bytes': d['saved_bytes']})"
  done
  ls -l "$tmp/prop-1.gouge" | awk '{print "prop file bytes:", $5}'
fi

if run insert; then
  echo "== insert mesh join remesh, keeping attrs and higher levels: sphere 96 + cylinder (2 levels: 96, 192)"
  "$G" new "$tmp/ins.gouge" --shape sphere --res 96 --name "two levels" --force | grep -E "build_ms"
  "$G" subdivide "$tmp/ins.gouge" | grep -E "ms|blocks" | head -2
  "$G" set-level "$tmp/ins.gouge" --level 0 | head -1
  "$G" group-paint "$tmp/ins.gouge" --points "0.45,0.12,0.0;0.42,0.2,0.0" --radius 0.12 --group 3 | head -1
  "$G" paint "$tmp/ins.gouge" --points "0.45,0.12,0.0;0.42,0.2,0.0" --radius 0.12 --color "#c94a35" | head -1
  "$G" mask-group "$tmp/ins.gouge" --group 3 | head -1
  cp "$tmp/ins.gouge" "$tmp/ins-nr.gouge"
  "$G" insert-mesh "$tmp/ins.gouge" --shape cylinder --at "0.55,0.0,0.0" --size 0.4 --rotation "0,0,25" --json | python3 -c "import json,sys; d=json.load(sys.stdin); print('insert + join remesh', {k: d[k] for k in d if k in ('triangles','blocks','active_blocks','remesh','remesh_ms','ms','mirrored','higher_levels_kept','masks_kept','groups_kept','colors_kept','levels_after','resampled','source')})"
  "$G" info "$tmp/ins.gouge" --json | python3 -c "import json,sys; d=json.load(sys.stdin); print('after info', {'levels': d.get('level_count'), 'triangles': d['triangles'], 'paint': d.get('paint'), 'mask': d.get('mask')})"
  "$G" set-level "$tmp/ins.gouge" --level 1 >/dev/null
  "$G" info "$tmp/ins.gouge" --json | python3 -c "import json,sys; d=json.load(sys.stdin); print('level 1 after', {'triangles': d['triangles'], 'res': d['resolution']})"
  echo "== v0.5.0 comparison: sphere res 192 + cylinder join remesh (single level, old cost 4,706.2 ms)"
  "$G" new "$tmp/ins192.gouge" --shape sphere --res 192 --force >/dev/null
  "$G" info "$tmp/ins192.gouge" --json | python3 -c "import json,sys; d=json.load(sys.stdin); print('insert base', {'triangles': d['triangles'], 'blocks': d['volume']['active_blocks']})"
  "$G" insert-mesh "$tmp/ins192.gouge" --shape cylinder --at "0.55,0.0,0.0" --size 0.4 --rotation "0,0,25" --json | python3 -c "import json,sys; d=json.load(sys.stdin); print('insert 192 + join remesh run', {k: d[k] for k in d if k in ('triangles','blocks','active_blocks','remesh','remesh_ms','ms','mirrored')})"
fi

if run retopo; then
  echo "== retopology loops vs plain: stone head res 128, target 2000 quads"
  "$G" new "$tmp/rt.gouge" --shape head --res 128 --name "Retopo head" --force >/dev/null
  "$G" brush "$tmp/rt.gouge" --stroke examples/strokes/stone.json >/dev/null
  "$G" info "$tmp/rt.gouge" --json | python3 -c "import json,sys; d=json.load(sys.stdin); print('retopo source', {'triangles': d['triangles'], 'res': d['resolution']})"
  for mode in loops plain; do
    extra=""; [ "$mode" = plain ] && extra="--no-loops"
    "$G" retopo "$tmp/rt.gouge" --target-quads 2000 $extra --json | python3 -c "import json,sys; d=json.load(sys.stdin); keys=['quad_percent','quad_percent_baseline','edge_loops','loops','mean_loop_length','loop_quad_percent','mean_surface_distance_before','max_surface_distance_before','mean_surface_distance','max_surface_distance','ms','quads','tris','vertices']; print('retopo 2000 $mode', {k: (round(d[k],3) if isinstance(d[k],float) else d[k]) for k in keys if k in d})"
  done
  for mode in loops plain; do
    extra=""; [ "$mode" = plain ] && extra="--no-loops"
    "$G" retopo "$tmp/rt.gouge" --target-quads 5000 $extra --json | python3 -c "import json,sys; d=json.load(sys.stdin); keys=['quad_percent','edge_loops','loops','mean_loop_length','loop_quad_percent','mean_surface_distance_before','max_surface_distance_before','mean_surface_distance','max_surface_distance','ms']; print('retopo 5000 $mode', {k: (round(d[k],3) if isinstance(d[k],float) else d[k]) for k in keys if k in d})"
  done
fi

if run editor; then
  echo "== editor screenshot 1440x900, Subtools tab with layers"
  python3 - "$E" "$tmp" <<'PY'
import subprocess, sys, time
E, tmp = sys.argv[1], sys.argv[2]
t = time.time()
subprocess.run([E, "--screenshot", f"{tmp}/editor-layers.png", "--open", f"{tmp}/layers.gouge", "--tab", "subtools", "--width", "1440", "--height", "900"], check=True, stdout=subprocess.DEVNULL)
print("editor_screenshot_ms:", round((time.time() - t) * 1000.0, 1))
PY
fi
echo "== done"
