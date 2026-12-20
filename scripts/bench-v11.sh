#!/usr/bin/env bash
# v1.1.0 benchmark run on the build VM with llvmpipe. Run from the repository root after
# `cargo build --release --locked -p gouge-cli -p gouge-app`.
# Usage: bash scripts/bench-v11.sh [vm|symmetry|lazy|materials|editor|all]
set -euo pipefail
source ~/mesa/env.sh
G=./target/release/gouge
E=./target/release/gouge-editor
tmp=/tmp/gouge-bench-v11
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

if run symmetry; then
  echo "== symmetry: sphere res 128, one inflate dab per setting (copy of the base file each time)"
  "$G" new "$tmp/s.gouge" --shape sphere --res 128 --name "Sym sphere" --force >/dev/null
  python3 - "$G" "$tmp" <<'PY'
import json, shutil, subprocess, sys, time
G, tmp = sys.argv[1], sys.argv[2]
base = f"{tmp}/s.gouge"
def run(*args):
    out = subprocess.run([G, *args], check=True, capture_output=True, text=True).stdout
    return json.loads(out)
settings = [
    ("plain", []),
    ("mirror X", ["--symmetry-x"]),
    ("mirror X+Y+Z", ["--symmetry-x", "--symmetry-y", "--symmetry-z"]),
    ("radial 4", ["--radial", "4"]),
    ("radial 8", ["--radial", "8"]),
    ("radial 8 + X", ["--radial", "8", "--symmetry-x"]),
    ("radial 16 + X+Y+Z", ["--radial", "16", "--symmetry-x", "--symmetry-y", "--symmetry-z"]),
]
for name, extra in settings:
    for rep in range(2):
        p = f"{tmp}/sym.gouge"
        shutil.copy(base, p)
        t = time.time()
        st = run("brush", p, "--brush", "inflate", "--points", "0.34,0.12,0.35",
                 "--radius", "0.09", "--strength", "0.6", *extra, "--json")
        wall = (time.time() - t) * 1000.0
        s = st["strokes"][0]
        if rep == 1:
            print(f"symmetry {name:18s} dabs={s['dabs']:4d} blocks_changed={s['blocks_changed']:5d} "
                  f"stroke_ms={s['ms']:.1f} cli_wall_ms={wall:.1f}")
PY
fi

if run lazy; then
  echo "== lazy mouse: sphere res 128, 49-point saw-tooth arc (+-0.04 in Z)"
  "$G" new "$tmp/l.gouge" --shape sphere --res 128 --name "Lazy sphere" --force >/dev/null
  python3 - "$G" "$tmp" <<'PY'
import json, math, shutil, subprocess, sys, time
G, tmp = sys.argv[1], sys.argv[2]
base = f"{tmp}/l.gouge"
pts = []
for i in range(49):
    t = i / 48.0
    x = -0.3 + 0.6 * t
    z = math.sqrt(max(0.25 - x * x, 0.0)) + (0.04 if i % 2 == 0 else -0.04)
    pts.append(f"{x:.4f},0.0,{z:.4f}")
points = ";".join(pts)
for name, lazy in [("lazy 0 (off)", "0"), ("lazy 0.05", "0.05"), ("lazy 0.12", "0.12")]:
    for rep in range(2):
        p = f"{tmp}/lazy.gouge"
        shutil.copy(base, p)
        t = time.time()
        out = subprocess.run([G, "brush", p, "--brush", "inflate", "--points=" + points,
                              "--radius", "0.05", "--strength", "0.8", "--lazy", lazy, "--json"],
                             check=True, capture_output=True, text=True).stdout
        wall = (time.time() - t) * 1000.0
        s = json.loads(out)["strokes"][0]
        if rep == 1:
            print(f"lazy {name:14s} dabs={s['dabs']:4d} blocks_changed={s['blocks_changed']:5d} "
                  f"stroke_ms={s['ms']:.1f} cli_wall_ms={wall:.1f}")
PY
fi

if run materials; then
  echo "== per-subtool materials: sphere (clay) + torus (terracotta) + cube (graphite), render 512"
  "$G" new "$tmp/m.gouge" --shape sphere --res 96 --name "Materials" --force >/dev/null
  "$G" subtool-add "$tmp/m.gouge" --shape torus --res 96 --name "torus" --material terracotta \
    --offset "1.0,0.0,0" >/dev/null
  "$G" subtool-add "$tmp/m.gouge" --shape cube --res 96 --name "cube" --material graphite \
    --offset "-1.0,0.0,0" >/dev/null
  python3 - "$G" "$tmp" <<'PY'
import json, subprocess, sys
G, tmp = sys.argv[1], sys.argv[2]
p = f"{tmp}/m.gouge"
for rep in range(2):
    r = json.loads(subprocess.run([G, "render", p, "--out", f"{tmp}/mixed.png", "--width", "512",
                                   "--height", "512", "--supersample", "1", "--yaw", "0.35",
                                   "--pitch", "0.15", "--json"], check=True, capture_output=True,
                                  text=True).stdout)
    if rep == 1:
        print("materials mixed  ", {k: r[k] for k in ["triangles", "subtool_materials", "extraction_ms",
                                                     "render_ms", "bytes"]})
for i in range(3):
    subprocess.run([G, "subtool-material", p, "--index", str(i), "--material", "clay"],
                   check=True, capture_output=True)
for rep in range(2):
    r = json.loads(subprocess.run([G, "render", p, "--out", f"{tmp}/clay.png", "--width", "512",
                                   "--height", "512", "--supersample", "1", "--yaw", "0.35",
                                   "--pitch", "0.15", "--json"], check=True, capture_output=True,
                                  text=True).stdout)
    if rep == 1:
        print("materials allclay", {k: r[k] for k in ["triangles", "subtool_materials", "extraction_ms",
                                                      "render_ms", "bytes"]})
PY
fi

if run editor; then
  echo "== editor screenshot 1440x900, Sculpt tab with symmetry, lazy mouse, camera presets"
  "$G" new "$tmp/head.gouge" --shape head --res 128 --name "Sculpt head" --force >/dev/null
  "$G" brush "$tmp/head.gouge" --stroke examples/strokes/stone.json >/dev/null
  python3 - "$E" "$tmp" <<'PY'
import subprocess, sys, time
E, tmp = sys.argv[1], sys.argv[2]
t = time.time()
subprocess.run([E, "--screenshot", f"{tmp}/editor-sculpt.png", "--open", f"{tmp}/head.gouge",
                "--tab", "sculpt", "--width", "1440", "--height", "900"],
               check=True, stdout=subprocess.DEVNULL)
print("editor_screenshot_ms:", round((time.time() - t) * 1000.0, 1))
PY
fi
echo "== done"
