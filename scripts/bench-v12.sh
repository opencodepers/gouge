#!/usr/bin/env bash
# v1.2.0 benchmark run on the build VM with llvmpipe. Run from the repository root after
# `cargo build --release --locked -p gouge-cli -p gouge-app`.
# Usage: bash scripts/bench-v12.sh [vm|brushes|mask|multires|bake|all]
set -euo pipefail
source ~/mesa/env.sh
G=./target/release/gouge
E=./target/release/gouge-editor
tmp=/tmp/gouge-bench-v12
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
  echo "== brushes and falloff curve: sphere res 128, one dab (radius 0.1, strength 0.6)"
  "$G" new "$tmp/s.gouge" --shape sphere --res 128 --name "Brush sphere" --force >/dev/null
  python3 - "$G" "$tmp" <<'PY'
import json, shutil, subprocess, sys, time
G, tmp = sys.argv[1], sys.argv[2]
base = f"{tmp}/s.gouge"
def run(*args):
    out = subprocess.run([G, *args], check=True, capture_output=True, text=True).stdout
    return json.loads(out)
settings = [
    ("draw smooth", ["--brush", "draw", "--falloff", "smooth"]),
    ("clay smooth", ["--brush", "clay", "--falloff", "smooth"]),
    ("trim smooth", ["--brush", "trim", "--falloff", "smooth"]),
    ("polish smooth", ["--brush", "polish", "--falloff", "smooth"]),
    ("inflate linear", ["--brush", "inflate", "--falloff", "linear"]),
    ("inflate curve linear", ["--brush", "inflate", "--falloff", "curve", "--falloff-curve", "0:1,1:0"]),
    ("inflate curve default", ["--brush", "inflate", "--falloff", "curve", "--falloff-curve", "0:1,0.25:0.879,0.5:0.5625,0.75:0.191,1:0"]),
    ("inflate curve narrow", ["--brush", "inflate", "--falloff", "curve", "--falloff-curve", "0:1,0.2:0,1:0"]),
    ("inflate curve 9pt", ["--brush", "inflate", "--falloff", "curve", "--falloff-curve", "0:1,0.125:0.97,0.25:0.88,0.375:0.74,0.5:0.56,0.625:0.38,0.75:0.19,0.875:0.05,1:0"]),
]
for name, extra in settings:
    for rep in range(2):
        p = f"{tmp}/b.gouge"
        shutil.copy(base, p)
        t = time.time()
        st = run("brush", p, "--points", "0.25,0.35,0.25", "--radius", "0.1", "--strength", "0.6", *extra, "--json")
        wall = (time.time() - t) * 1000.0
        s = st["strokes"][0]
        if rep == 1:
            print(f"brush {name:24s} dabs={s['dabs']:2d} blocks_changed={s['blocks_changed']:4d} "
                  f"stroke_ms={s['ms']:.1f} cli_wall_ms={wall:.1f}")
PY
fi

if run mask; then
  echo "== masks: head res 128, 15-dab mask brush, then grow / blur / mask all (in-process batch)"
  "$G" new "$tmp/head.gouge" --shape head --res 128 --name "Mask head" --force >/dev/null
  "$G" brush "$tmp/head.gouge" --stroke examples/strokes/stone.json >/dev/null
  python3 - "$G" "$tmp" <<'PY'
import subprocess, sys, time
G, tmp = sys.argv[1], sys.argv[2]
p = f"{tmp}/head.gouge"
pts = ";".join(f"{-0.25 + 0.5*i/14:.3f},0.05,{0.2}" for i in range(15))
t = time.time()
st = subprocess.run([G, "brush", p, "--brush", "mask", "--points=" + pts, "--radius", "0.09",
                     "--strength", "1", "--json"], check=True, capture_output=True, text=True).stdout
import json
s = json.loads(st)["strokes"][0]
print(f"mask stroke dabs={s['dabs']} blocks_changed={s['blocks_changed']} ms={s['ms']:.1f}")
script = '{"steps":[{"cmd":"open","path":"%s"}' % p
for cmd, extra in [("mask_grow", '"steps":1'), ("mask_blur", '"steps":1'), ("mask_blur", '"steps":4'),
                   ("mask_blur", '"steps":1'), ("mask_all", ""), ("mask_invert", ""), ("mask_clear", "")]:
    script += ',{"cmd":"%s"%s}' % (cmd, ("," + extra) if extra else "")
script += "]}"
open(f"{tmp}/mask-batch.json", "w").write(script)
out = subprocess.run([G, "batch", f"{tmp}/mask-batch.json"], check=True, capture_output=True, text=True).stdout
for line in out.splitlines():
    if line.startswith("["):
        print(line.rstrip())
print(f"mask batch total wall ms={(time.time()-t)*1000:.1f}")
PY
fi

if run multires; then
  echo "== multires: sphere res 64 -> subdivide -> sculpt level 1 -> step down -> sculpt base -> step up (batch)"
  "$G" new "$tmp/mr.gouge" --shape sphere --res 64 --name "Multires" --force >/dev/null
  python3 - "$G" "$tmp" <<'PY'
import subprocess, sys
G, tmp = sys.argv[1], sys.argv[2]
p = f"{tmp}/mr.gouge"
script = {
  "steps": [
    {"cmd": "open", "path": p},
    {"cmd": "subdivide"},
    {"cmd": "brush", "brush": "inflate", "points": [[0.0, 0.5, 0.0], [0.05, 0.49, 0.02]], "radius": 0.12, "strength": 0.9},
    {"cmd": "set_level", "level": 0},
    {"cmd": "brush", "brush": "inflate", "points": [[0.45, 0.1, 0.0]], "radius": 0.18, "strength": 0.9},
    {"cmd": "set_level", "level": 1},
    {"cmd": "levels"},
    {"cmd": "brush", "brush": "clay", "points": [[0.0, -0.5, 0.0]], "radius": 0.15, "strength": 0.8},
    {"cmd": "levels"},
    {"cmd": "save", "path": p}
  ]
}
import json
open(f"{tmp}/mr-batch.json", "w").write(json.dumps(script))
out = subprocess.run([G, "batch", f"{tmp}/mr-batch.json"], check=True, capture_output=True, text=True).stdout
for line in out.splitlines():
    if line.startswith("["):
        print(line.rstrip())
PY
fi

if run bake; then
  echo "== bake: stone head res 128 (188,080 triangles) baked from the front view, 2 worker threads"
  "$G" new "$tmp/bake.gouge" --shape head --res 128 --name "Bake head" --force >/dev/null
  "$G" brush "$tmp/bake.gouge" --stroke examples/strokes/stone.json >/dev/null
  python3 - "$G" "$tmp" <<'PY'
import json, subprocess, sys, time
G, tmp = sys.argv[1], sys.argv[2]
p = f"{tmp}/bake.gouge"
def bake(name, *extra):
    for rep in range(2):
        t = time.time()
        out = subprocess.run([G, "bake", p, "--out", f"{tmp}/{name}", "--json", *extra],
                             check=True, capture_output=True, text=True).stdout
        wall = (time.time() - t) * 1000.0
        v = json.loads(out)
    sizes = " ".join(f"{f['map']}={f['bytes']}B" for f in v["files"])
    print(f"bake {name:16s} res={v['resolution']:4d} maps={len(v['files'])} hits={v['hits']} "
          f"coverage={v['coverage']*100:.1f}% bake_ms={v['bake_ms']:.1f} cli_wall_ms={wall:.1f} load_ms={v['load_ms']:.1f} {sizes}")
    return v
bake("all-256", "--res", "256")
bake("all-512", "--res", "512")
bake("all-1024", "--res", "1024")
bake("normal-1024", "--res", "1024", "--maps", "normal")
bake("ao-1024", "--res", "1024", "--maps", "ao")
bake("cavity-1024", "--res", "1024", "--maps", "cavity")
bake("all-1024-1t", "--res", "1024", "--threads", "1")
PY
fi
echo "== done"
