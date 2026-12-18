#!/usr/bin/env bash
# v0.4.0 benchmark run on the named 2 vCPU VM with llvmpipe. Run from the repository root.
set -euo pipefail
source ~/mesa/env.sh
G=./target/release/gouge
tmp=/tmp/gouge-bench-v04
rm -rf "$tmp"; mkdir -p "$tmp"

echo "== VM"
lscpu | grep -E "Model name|^CPU\(s\)" || true
free -m | head -2
uname -srm
"$G" --version
"$G" render --help >/dev/null

echo "== retopo sphere res 256 (target 1000, three runs)"
"$G" new "$tmp/s.gouge" --shape sphere --res 256 --force >/dev/null
for i in 1 2 3; do "$G" retopo "$tmp/s.gouge" --target-quads 1000 --out "$tmp/s1000.obj"; done
for i in 1 2 3; do "$G" retopo "$tmp/s.gouge" --target-quads 4000 --out "$tmp/s4000.ply"; done

echo "== stone head: new 224, stone strokes, remesh 256"
"$G" new "$tmp/head.gouge" --shape head --res 224 --name "Stone head" --force | grep -E "build_ms|file_bytes"
"$G" brush "$tmp/head.gouge" --stroke examples/strokes/stone.json | grep -E "ms|blocks_changed" | head -2
"$G" remesh "$tmp/head.gouge" --res 256 | grep -E "remeshed|blocks"
"$G" info "$tmp/head.gouge" --json | python3 -c "import json,sys; d=json.load(sys.stdin); print('info', {'triangles': d['triangles'], 'vertices': d['vertices'], 'res': d['resolution'], 'blocks': d['volume']['active_blocks'], 'extract_ms': round(d['extraction_ms'],1), 'load_ms': round(d['load_ms'],1)})"
echo "== retopo stone head res 256 (target 2000, three runs)"
for i in 1 2 3; do "$G" retopo "$tmp/head.gouge" --target-quads 2000 --out "$tmp/h2000.obj"; done
echo "== retopo stone head res 256 (target 4000, three runs)"
for i in 1 2 3; do "$G" retopo "$tmp/head.gouge" --target-quads 4000 --out "$tmp/h4000.ply"; done
echo "== retopo stone head with two guides (target 2000)"
"$G" retopo "$tmp/head.gouge" --target-quads 2000 --curvature 0.5 --guides "0.05,0.05,0.47;0.12,0.22,0.40;0.10,0.36,0.28" --guides "0.10,-0.05,0.46;0.20,-0.20,0.36;0.16,-0.34,0.26"
echo "== retopo render (wireframe of the retopo PLY conversion: OBJ -> no import; render the head with --wireframe for reference)"
"$G" render "$tmp/head.gouge" --out "$tmp/head-wire.png" --width 1200 --height 1200 --material stone --yaw 0.42 --pitch 0.08 --wireframe --json | python3 -c "import json,sys; d=json.load(sys.stdin); print({k: d[k] for k in ('triangles','render_ms','extraction_ms','wireframe')})" || true

echo "== polygroups and mask ops batch on sphere res 256"
python3 - "$tmp" <<'PY' > "$tmp/groups.json"
import json, sys
tmp = sys.argv[1]
steps = [
  {"cmd": "new", "shape": "sphere", "res": 256, "name": "groups"},
  {"cmd": "group_paint", "points": [[0.4, 0.0, 0.0], [0.42, 0.06, 0.0], [0.42, 0.12, 0.0]], "radius": 0.18, "group": 2},
  {"cmd": "mask_group", "group": 2},
  {"cmd": "mask_grow", "steps": 1},
  {"cmd": "mask_grow", "steps": 4},
  {"cmd": "mask_shrink", "steps": 1},
  {"cmd": "mask_invert"},
  {"cmd": "mask_group", "group": 2, "invert": True},
  {"cmd": "mask_clear"},
  {"cmd": "group_fill", "seed": [[0.5, 0.0, 0.0]], "group": 1},
  {"cmd": "mask_group", "group": 1},
  {"cmd": "mask_invert"},
  {"cmd": "mask_clear"},
  {"cmd": "group_clear"},
  {"cmd": "note", "text": "groups done"}
]
print(json.dumps({"steps": steps}))
PY
"$G" batch "$tmp/groups.json"

echo "== subtools: sphere res 192 + cube res 128, switch, split, merge"
python3 - "$tmp" <<'PY' > "$tmp/subs.json"
import json, sys
steps = [
  {"cmd": "new", "shape": "sphere", "res": 192, "name": "two parts"},
  {"cmd": "subtool_add", "shape": "cube", "res": 128, "name": "block", "material": "stone"},
  {"cmd": "subtool_select", "index": 0},
  {"cmd": "subtool_select", "index": 1},
  {"cmd": "subtool_select", "index": 0},
  {"cmd": "group_paint", "points": [[0.45, 0.12, 0.0], [0.42, 0.2, 0.0]], "radius": 0.12, "group": 3},
  {"cmd": "subtool_split", "group": 3},
  {"cmd": "subtool_select", "index": 1},
  {"cmd": "subtool_select", "index": 0},
  {"cmd": "subtool_merge", "index": 1},
  {"cmd": "subtool_duplicate"},
  {"cmd": "subtool_rename", "index": 1, "name": "copy"},
  {"cmd": "subtool_visible", "index": 1, "visible": False},
  {"cmd": "subtool_remove", "index": 1},
  {"cmd": "note", "text": "subtools done"}
]
print(json.dumps({"steps": steps}))
PY
"$G" batch "$tmp/subs.json"

echo "== save/load with polygroups and subtools"
"$G" subtool-add "$tmp/head.gouge" --shape sphere --res 64 --name ball --material terracotta >/dev/null
"$G" group-paint "$tmp/head.gouge" --points "0.05,0.05,0.47;0.12,0.22,0.40" --radius 0.15 --group 2 >/dev/null
ls -l "$tmp/head.gouge" | awk '{print "head multi-subtool file bytes:", $5}'
"$G" info "$tmp/head.gouge" --json | python3 -c "import json,sys; d=json.load(sys.stdin); print('multi info', {'subtools': d['subtools']['count'], 'active_subtool': d['active_subtool'], 'groups': len(d['groups']), 'load_ms': round(d['load_ms'],1), 'extract_ms': round(d['extraction_ms'],1)})"
"$G" subtools "$tmp/head.gouge"

echo "== quickstart: new blob 128, info"
/usr/bin/time -f "quickstart_new_wall_ms: %e" "$G" new "$tmp/q.gouge" --shape blob --res 128 --force | grep -E "build_ms|file_bytes"
"$G" info "$tmp/q.gouge" --json | python3 -c "import json,sys; d=json.load(sys.stdin); print('quickstart_info', {'load_ms': round(d['load_ms'],1), 'extract_ms': round(d['extraction_ms'],1), 'triangles': d['triangles'], 'file': d})" 2>/dev/null || true

echo "== remesh 600 -> 800 (sphere with one draw stroke)"
"$G" new "$tmp/r.gouge" --shape sphere --res 600 --force | grep -E "build_ms"
"$G" brush "$tmp/r.gouge" --brush draw --points "0.3,0.1,0.3;0.4,0.15,0.2" --radius 0.1 --strength 0.6 | grep -E "ms|blocks_changed" | head -2
"$G" remesh "$tmp/r.gouge" --res 800 | grep -E "remeshed|blocks"
echo "== done"
