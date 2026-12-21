#!/usr/bin/env bash
# v1.3.0 benchmark run on the build VM with llvmpipe. Run from the repository root after
# `cargo build --release --locked -p gouge-cli -p gouge-app`.
# Usage: bash scripts/bench-v13.sh [vm|unwrap|uvbake|sculpt|all]
set -euo pipefail
source ~/mesa/env.sh
G=./target/release/gouge
E=./target/release/gouge-editor
tmp=/tmp/gouge-bench-v13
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

if run unwrap; then
  echo "== UV unwrap (release binary, 2 threads, default options: seam angle 66, padding 2, atlas 1024)"
  "$G" new "$tmp/sphere.gouge" --shape sphere --res 64 --name "UV sphere" --force >/dev/null
  "$G" new "$tmp/head.gouge" --shape head --res 64 --name "UV head" --force >/dev/null
  "$G" new "$tmp/head128.gouge" --shape head --res 128 --name "UV head 128" --force >/dev/null
  python3 - "$G" "$tmp" <<'PY'
import json, os, subprocess, sys, time
G, tmp = sys.argv[1], sys.argv[2]
for label, path, res in [("sphere res 64", f"{tmp}/sphere.gouge", 64), ("head res 64", f"{tmp}/head.gouge", 64), ("head res 128", f"{tmp}/head128.gouge", 128)]:
    best = None
    for rep in range(3):
        t = time.time()
        d = json.loads(subprocess.run([G, "unwrap", path, "--json"], check=True, capture_output=True, text=True).stdout)
        wall = (time.time() - t) * 1000.0
        row = d
        row["cli_wall_ms"] = wall
        if best is None or row["ms"] < best["ms"]:
            best = row
    print(f"{label}: islands={best['island_count']} fallback={best['fallback_islands']} triangles={best['triangles']} "
          f"mean_distortion={best['angle_distortion']:.4f} max_distortion={best['max_angle_distortion']:.4f} "
          f"density={best['texel_density']:.1f} [{best['texel_density_min']:.1f}..{best['texel_density_max']:.1f}] "
          f"coverage={best['coverage']*100:.1f}% unwrap_ms={best['ms']:.1f} extract_ms={best['extract_ms']:.1f} "
          f"cli_wall_ms={best['cli_wall_ms']:.1f} saved_bytes={best.get('saved_bytes', 0)}")
PY
fi

if run uvbake; then
  echo "== UV-space bake: head res 64 (46,856 triangles), 1024 px maps, 2 threads, llvmpipe VM"
  cp "$tmp/head.gouge" "$tmp/bake.gouge" 2>/dev/null || "$G" new "$tmp/bake.gouge" --shape head --res 64 --name "Bake head" --force >/dev/null
  "$G" paint-fill "$tmp/bake.gouge" --color "#b0715a" >/dev/null
  "$G" unwrap "$tmp/bake.gouge" >/dev/null
  python3 - "$G" "$tmp" <<'PY'
import json, subprocess, sys, time
G, tmp = sys.argv[1], sys.argv[2]
p = f"{tmp}/bake.gouge"
def bake(name, space, *extra):
    best = None
    for rep in range(2):
        t = time.time()
        out = subprocess.run([G, "bake", p, "--out", f"{tmp}/{name}", "--space", space, "--json", *extra], check=True, capture_output=True, text=True).stdout
        wall = (time.time() - t) * 1000.0
        d = json.loads(out)
        d["cli_wall_ms"] = wall
        if best is None or d["bake_ms"] < best["bake_ms"]:
            best = d
    sizes = " ".join(f"{f['file']}={f['width']}x{f['height']}/{f['bytes']}B" for f in best["files"])
    print(f"{name:22s} space={best['space']} maps={len(best['files'])} format={best['format']} normal_space={best['normal_space']} "
          f"bake_ms={best['bake_ms']:.1f} cli_wall_ms={best['cli_wall_ms']:.1f} coverage={best['coverage']*100:.1f}% | {sizes}")
bake("all6_png8_1024", "uv", "--res", "1024", "--maps", "all")
bake("all6_png16_1024", "uv", "--res", "1024", "--maps", "all", "--format", "png16")
bake("all6_exr_1024", "uv", "--res", "1024", "--maps", "all", "--format", "exr")
bake("normal_exr_2048", "uv", "--res", "1024", "--format", "exr", "--maps", "normal", "--map-res", "normal=2048")
bake("all6_png8_512", "uv", "--res", "512", "--maps", "all")
bake("normal_ao_cav_world", "world", "--res", "1024", "--maps", "normal,ao,cavity")
PY
fi

if run sculpt; then
  echo "== sculpting: head res 64, stone stroke spec (examples/strokes/stone.json), 2 threads"
  "$G" new "$tmp/sc.gouge" --shape head --res 64 --name "Sculpt head" --force >/dev/null
  python3 - "$G" "$tmp" <<'PY'
import json, subprocess, sys, time
G, tmp = sys.argv[1], sys.argv[2]
p = f"{tmp}/sc.gouge"
best = None
for rep in range(3):
    t = time.time()
    st = json.loads(subprocess.run([G, "brush", p, "--stroke", "examples/strokes/stone.json", "--json"], check=True, capture_output=True, text=True).stdout)
    wall = (time.time() - t) * 1000.0
    if best is None or wall < best["wall"]:
        best = {"wall": wall, **st}
dabs = sum(x["dabs"] for x in best["strokes"])
blocks = sum(x["blocks_changed"] for x in best["strokes"])
print(f"stone stroke: strokes={len(best['strokes'])} dabs={dabs} blocks_changed={blocks} "
      f"cli_wall_ms={best['wall']:.1f} extraction_ms={best['extraction_ms']:.1f} saved_bytes={best['saved_bytes']}")
PY
fi
