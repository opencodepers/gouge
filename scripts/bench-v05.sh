#!/usr/bin/env bash
# v0.5.0 benchmark run on the named 4 vCPU / 8 GiB VM with llvmpipe. Run from the repository root.
set -euo pipefail
source ~/mesa/env.sh
G=./target/release/gouge
tmp=/tmp/gouge-bench-v05
rm -rf "$tmp"; mkdir -p "$tmp"

echo "== VM"
lscpu | grep -E "Model name|^CPU\(s\)" || true
free -m | head -2
uname -srm
"$G" --version
python3 -c "import os; print('python cpu_count', os.cpu_count())"

echo "== stone head: new 224, stone strokes, remesh 256"
"$G" new "$tmp/head.gouge" --shape head --res 224 --name "Stone head" --force | grep -E "build_ms|file_bytes"
"$G" brush "$tmp/head.gouge" --stroke examples/strokes/stone.json | grep -E "ms|blocks_changed" | head -2
"$G" remesh "$tmp/head.gouge" --res 256 | grep -E "remeshed|blocks"
"$G" info "$tmp/head.gouge" --json | python3 -c "import json,sys; d=json.load(sys.stdin); print('info', {'triangles': d['triangles'], 'vertices': d['vertices'], 'res': d['resolution'], 'blocks': d['volume']['active_blocks'], 'extract_ms': round(d['extraction_ms'],1), 'load_ms': round(d['load_ms'],1)})"

echo "== polypaint on the stone head res 256 (several strokes, fill, group fill, clear, pick)"
cp "$tmp/head.gouge" "$tmp/paint.gouge"
p="$tmp/paint.gouge"
"$G" paint "$p" --points "0.17,0.055,0.43;0.18,0.05,0.42;0.12,0.10,0.44;0.08,-0.02,0.47" --radius 0.13 --color "#c94a35" --json | python3 -c "import json,sys; d=json.load(sys.stdin); print('paint red', {'cells': d['cells'], 'blocks': d['blocks_changed'], 'ms': round(d['ms'],1)})"
"$G" paint "$p" --points "0.05,0.05,0.47;0.10,0.00,0.46" --radius 0.10 --color "#3d7fb8" --json | python3 -c "import json,sys; d=json.load(sys.stdin); print('paint blue', {'cells': d['cells'], 'blocks': d['blocks_changed'], 'ms': round(d['ms'],1)})"
"$G" pick-color "$p" --point "0.0,0.0,0.5" --json
"$G" group-paint "$p" --points "0.0,0.0,0.5;0.03,-0.02,0.49" --radius 0.14 --group 2 --json | python3 -c "import json,sys; d=json.load(sys.stdin); print('group paint', {'cells': d['cells'], 'blocks': d['blocks_changed'], 'ms': round(d.get('ms',0),1)})"
"$G" paint-fill "$p" --color "#d9a441" --group 2 --json | python3 -c "import json,sys; d=json.load(sys.stdin); print('fill group colour', {'cells': d['cells'], 'blocks': d['blocks_changed'], 'ms': round(d['ms'],1)})"
ls -l "$p" | awk '{print "painted head file bytes:", $5}'
"$G" info "$p" --json | python3 -c "import json,sys; d=json.load(sys.stdin); print('paint info', d['paint'], 'color_blocks', d['volume']['color_blocks'], 'load_ms', round(d['load_ms'],1), 'extract_ms', round(d['extraction_ms'],1))"
"$G" paint-clear "$p" --json | python3 -c "import json,sys; d=json.load(sys.stdin); print('clear colour', {'blocks_changed': d['blocks_changed'], 'ms': round(d['ms'],1)})"
cp "$tmp/head.gouge" "$tmp/fill.gouge"
"$G" paint-fill "$tmp/fill.gouge" --color "#c94a35" --json | python3 -c "import json,sys; d=json.load(sys.stdin); print('fill whole head', {'cells': d['cells'], 'blocks_changed': d['blocks_changed'], 'ms': round(d['ms'],1)})"
cp "$tmp/fill.gouge" "$tmp/filled-head.gouge"

echo "== render views on the painted stone head 1200x1200 ss2 (three runs each)"
cp "$tmp/head.gouge" "$tmp/rh.gouge"
"$G" paint "$tmp/rh.gouge" --points "0.17,0.055,0.43;0.18,0.05,0.42;0.12,0.10,0.44;0.08,-0.02,0.47" --radius 0.13 --color "#c94a35" >/dev/null
"$G" paint "$tmp/rh.gouge" --points "0.02,0.10,0.46;0.05,0.15,0.44" --radius 0.11 --color "#d9a441" >/dev/null
"$G" paint "$tmp/rh.gouge" --points "-0.14,0.04,0.42;-0.18,0.02,0.41" --radius 0.10 --color "#3d7fb8" >/dev/null

"$G" group-paint "$tmp/rh.gouge" --points "0.0,0.0,0.5;0.03,-0.02,0.49" --radius 0.14 --group 2 >/dev/null
"$G" mask-group "$tmp/rh.gouge" --group 2 >/dev/null
for view in clay painted mask polygroup; do
  for i in 1 2 3; do
    "$G" render "$tmp/rh.gouge" --out "$tmp/view-$view.png" --width 1200 --height 1200 --supersample 2 --material stone --yaw 0.42 --pitch 0.08 --view "$view" --json | python3 -c "import json,sys; d=json.load(sys.stdin); print('view $view run $i', {'triangles': d['triangles'], 'vertex_color': d['vertex_color'], 'render_ms': round(d['render_ms'],1), 'extraction_ms': round(d['extraction_ms'],1)})"
  done
done

echo "== mask ops on sphere res 256 (polygroup mask, grow/shrink/invert/clear)"
python3 - "$tmp" <<'PY' > "$tmp/groups.json"
import json, sys
steps = [
  {"cmd": "new", "shape": "sphere", "res": 256, "name": "groups"},
  {"cmd": "group_paint", "points": [[0.4, 0.0, 0.0], [0.42, 0.06, 0.0], [0.42, 0.12, 0.0]], "radius": 0.18, "group": 2},
  {"cmd": "mask_group", "group": 2},
  {"cmd": "mask_grow", "steps": 1},
  {"cmd": "mask_grow", "steps": 1},
  {"cmd": "mask_grow", "steps": 1},
  {"cmd": "mask_grow", "steps": 1},
  {"cmd": "mask_shrink", "steps": 1},
  {"cmd": "mask_invert"},
  {"cmd": "mask_group", "group": 2, "invert": True},
  {"cmd": "mask_cavity", "threshold": 1.0},
  {"cmd": "mask_cavity_inv", "threshold": 1.0},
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

echo "== mask by cavity on the stone head res 256 (three runs)"
for i in 1 2 3; do
  cp "$tmp/head.gouge" "$tmp/cav.gouge"
  "$G" mask-cavity "$tmp/cav.gouge" --threshold 1.0 --json | python3 -c "import json,sys; d=json.load(sys.stdin); print('cavity run $i', {'protected_cells': d['protected_cells'], 'mask_blocks': d['mask_blocks'], 'ms': round(d['ms'],1)})"
done

echo "== insert mesh on sphere res 192 (shape with/without join remesh, mirror X, saved OBJ)"
"$G" new "$tmp/ins.gouge" --shape sphere --res 192 --force >/dev/null
"$G" info "$tmp/ins.gouge" --json | python3 -c "import json,sys; d=json.load(sys.stdin); print('insert base', {'triangles': d['triangles'], 'blocks': d['volume']['active_blocks']})"
cp "$tmp/ins.gouge" "$tmp/ins-nr.gouge"
"$G" insert-mesh "$tmp/ins.gouge" --shape cylinder --at "0.55,0.0,0.0" --size 0.4 --rotation "0,0,25" --json | python3 -c "import json,sys; d=json.load(sys.stdin); print('insert cylinder + remesh', {'triangles': d['triangles'], 'blocks': d['active_blocks'], 'scale': round(d['scale'],3), 'ms': round(d['ms'],1), 'remesh_ms_summary': {k: d['remesh'][k] for k in ('old_res','new_res','new_active_blocks')} if d.get('remesh') else None})"
"$G" insert-mesh "$tmp/ins-nr.gouge" --shape cylinder --at "0.55,0.0,0.0" --size 0.4 --rotation "0,0,25" --no-remesh --json | python3 -c "import json,sys; d=json.load(sys.stdin); print('insert cylinder no remesh', {'triangles': d['triangles'], 'blocks': d['active_blocks'], 'ms': round(d['ms'],1)})"
cp "$tmp/ins.gouge" "$tmp/ins-mirror.gouge"
"$G" insert-mesh "$tmp/ins-mirror.gouge" --shape cone --at "0.6,0.2,0.0" --size 0.35 --mirror-x --no-remesh --json | python3 -c "import json,sys; d=json.load(sys.stdin); print('insert cone mirror_x', {'triangles': d['triangles'], 'mirrored': d['mirrored'], 'ms': round(d['ms'],1)})"
"$G" new "$tmp/cube.gouge" --shape cube --res 48 --force >/dev/null
"$G" export "$tmp/cube.gouge" "$tmp/cube.obj" >/dev/null
cp "$tmp/ins.gouge" "$tmp/ins-obj.gouge"
"$G" insert-mesh "$tmp/ins-obj.gouge" --file "$tmp/cube.obj" --at "0.0,0.55,0.0" --size 0.35 --json | python3 -c "import json,sys; d=json.load(sys.stdin); print('insert OBJ + remesh', {'source': d['source'], 'triangles': d['triangles'], 'blocks': d['active_blocks'], 'ms': round(d['ms'],1)})"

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

echo "== quickstart: new blob 128, info"
python3 - "$tmp" <<'PY'
import subprocess, sys, time
tmp = sys.argv[1]
t = time.time()
subprocess.run(["./target/release/gouge", "new", f"{tmp}/q.gouge", "--shape", "blob", "--res", "128", "--force"], check=True, stdout=subprocess.DEVNULL)
print("quickstart_new_wall_ms:", round((time.time() - t) * 1000.0, 1))
PY
"$G" new "$tmp/q.gouge" --shape blob --res 128 --force | grep -E "build_ms|file_bytes"
"$G" info "$tmp/q.gouge" --json | python3 -c "import json,sys; d=json.load(sys.stdin); print('quickstart_info', {'load_ms': round(d['load_ms'],1), 'extract_ms': round(d['extraction_ms'],1), 'triangles': d['triangles']})"

echo "== remesh 600 -> 800 (sphere with one draw stroke)"
"$G" new "$tmp/r.gouge" --shape sphere --res 600 --force | grep -E "build_ms"
"$G" brush "$tmp/r.gouge" --brush draw --points "0.3,0.1,0.3;0.4,0.15,0.2" --radius 0.1 --strength 0.6 | grep -E "ms|blocks_changed" | head -2
"$G" remesh "$tmp/r.gouge" --res 800 | grep -E "remeshed|blocks"

echo "== editor screenshot 1440x900 in painted view"
python3 - "$tmp" <<'PY'
import subprocess, sys, time
tmp = sys.argv[1]
t = time.time()
subprocess.run(["./target/release/gouge-editor", "--screenshot", f"{tmp}/editor.png", "--open", f"{tmp}/rh.gouge", "--view", "painted", "--tab", "paint", "--width", "1440", "--height", "900"], check=True, stdout=subprocess.DEVNULL)
print("editor_screenshot_ms:", round((time.time() - t) * 1000.0, 1))
PY
ls -l "$tmp/subs.json" >/dev/null
echo "== done"
