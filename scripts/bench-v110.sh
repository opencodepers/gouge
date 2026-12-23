#!/usr/bin/env bash
# v1.10.0 benchmark run on the build VM with release binaries (default threads = all cores the
# VM reports; llvmpipe for rendering unless the VM exposes a hardware GPU). Every measured
# operation runs 3 times; the script prints each run and the median. Run from the repository
# root after `cargo build --release --locked -p gouge-cli -p gouge-app` and
# `cargo build --release --locked -p gouge-mesh --example bench_mirror`.
# Usage: bash scripts/bench-v110.sh [vm|webp|resolve|pack|mirror|material|all]
set -euo pipefail
if [ -f "$HOME/mesa/env.sh" ]; then source "$HOME/mesa/env.sh"; fi
G=./target/release/gouge
tmp=/tmp/gouge-bench-v110
what="${1:-all}"
rm -rf "$tmp"
mkdir -p "$tmp"
run() { [ "$what" = all ] || [ "$what" = "$1" ]; }

if run vm; then
  echo "== VM and renderer"
  lscpu | grep -E "Model name|^CPU\\(s\\)" || true
  free -m | head -2
  uname -srm
  "$G" --version
  grep -m1 "model name" /proc/cpuinfo || true
  df -h . | tail -1
  "$G" new "$tmp/vm.gouge" --shape sphere --res 16 --force >/dev/null
  "$G" render "$tmp/vm.gouge" --out "$tmp/vm.png" --width 64 --height 64 --supersample 1 --json | python3 -c "import json,sys; d=json.load(sys.stdin); print('render adapter: ' + d['adapter'])"
fi

if run webp; then
  echo "== Animated WebP: GIF vs lossless WebP vs lossy VP8 WebP at Small (50), Web (75), Quality (90) in one run (release binary, llvmpipe, 3 runs each)"
  python3 - "$G" "$tmp" <<'PY'
import json, statistics, subprocess, sys, time
G, tmp = sys.argv[1], sys.argv[2]
p = f"{tmp}/turn.gouge"
def call(a, ok=True):
    r = subprocess.run([G, *a], capture_output=True, text=True)
    if ok and r.returncode != 0:
        raise RuntimeError(f"gouge {a} failed: {r.stdout}{r.stderr}")
    return r
def js(a):
    return json.loads(call([*a, "--json"]).stdout)

call(["new", p, "--shape", "sphere", "--res", "32", "--force"])
call(["paint-fill", p, "--color", "#9aa7b8"])

def report(label, frames, res, extra):
    times, last = [], None
    for _ in range(3):
        t0 = time.perf_counter()
        out = call(["turntable", p, "--out", f"{tmp}/turn_{frames}_{res}", "--frames", str(frames), "--res", str(res),
                    "--fps", "12", "--view", "painted", "--gif-palette", "global", "--webp-report", "--json", *extra]).stdout
        times.append((time.perf_counter() - t0) * 1000.0)
        last = json.loads(out)
    rep = last["webp_report"]
    print(f"{label}: " + " | ".join(f"{t:.2f}" for t in times) + f" ms CLI call, median {statistics.median(times):.2f}")
    print(f"  gif={rep['gif_bytes']}B lossless_webp={rep['lossless_webp_bytes']}B "
          f"(vs gif {rep['lossless_webp_bytes']/rep['gif_bytes']:.2f}x)")
    for pr in rep["presets"]:
        print(f"  lossy {pr['preset']:<7} q{pr['quality']}: {pr['bytes']}B  vs gif {pr['vs_gif']:.2f}x  vs lossless {pr['vs_lossless']:.2f}x")
    return rep

report("spin y 12 frames 256 px (global GIF palette)", 12, 256, ["--axis", "y"])
report("orbit 0->360 elev 20 12 frames 256 px (global GIF palette)", 12, 256, ["--path", "orbit", "--end", "360", "--elevation", "20"])
rep = js(["turntable", p, "--out", f"{tmp}/turn_lossy", "--frames", "12", "--res", "256", "--fps", "12", "--view", "painted",
          "--axis", "y", "--gif-palette", "global", "--webp-lossy", "--webp-preset", "web"])
print(f"lossy preset web + --webp-lossy: files {rep['webp']} ({rep['webp_bytes']}B) and {rep['webp_lossy']['file']} ({rep['webp_lossy']['bytes']}B, q{rep['webp_lossy']['quality']})")
PY
fi

if run resolve; then
  echo "== UV distortion report and automatic re-solve after merge and stitch (release binary, 3 runs each): head res 24, automatic unwrap"
  python3 - "$G" "$tmp" <<'PY'
import json, statistics, subprocess, sys, time
G, tmp = sys.argv[1], sys.argv[2]
def call(a, ok=True):
    r = subprocess.run([G, *a], capture_output=True, text=True)
    if ok and r.returncode != 0:
        raise RuntimeError(f"gouge {a} failed: {r.stdout}{r.stderr}")
    return r
def js(a):
    return json.loads(call([*a, "--json"]).stdout)
p = f"{tmp}/charts.gouge"
call(["new", p, "--shape", "head", "--res", "24", "--force"])
u = js(["unwrap", p])
n, ntri = u["island_count"], u["triangles"]
print(f"unwrap: islands={n} limit={u['island_limit']} tris={ntri} coverage={u['coverage']:.3f}")
base = open(p, "rb").read()
rep = js(["uv-resolve", p])["distortion"]
print(f"uv-resolve before edits: islands={len(rep['islands'])} total angle={rep['total_angle_mean']:.4f} total area={rep['total_area_mean']:.4f}")
# Prefer a merge/stitch pair whose automatic re-solve is accepted (before/after numbers).
merge_pair = merge_any = stitch_edges = stitch_any = None
for a in range(0, min(n, 8)):
    for b in range(a + 1, min(n, 24)):
        open(p, "wb").write(base)
        r = call(["uv-merge", p, "--island-a", str(a), "--island-b", str(b), "--json"], ok=False)
        if r.returncode != 0:
            continue
        d = json.loads(r.stdout)
        if merge_any is None:
            merge_any = (a, b)
        if d.get("resolve"):
            merge_pair = (a, b)
            break
    if merge_pair is not None:
        break
for t in range(1, ntri, 7):
    for ea in ("0:0", "0:1", "0:2"):
        open(p, "wb").write(base)
        r = call(["uv-stitch", p, "--edge-a", ea, "--edge-b", f"{t}:0", "--json"], ok=False)
        if r.returncode != 0:
            continue
        d = json.loads(r.stdout)
        if stitch_any is None:
            stitch_any = (ea, f"{t}:0")
        if d.get("resolve"):
            stitch_edges = (ea, f"{t}:0")
            break
    if stitch_edges is not None:
        break
merge_pair = merge_pair or merge_any
stitch_edges = stitch_edges or stitch_any
if merge_pair is None or stitch_edges is None:
    raise RuntimeError(f"no pair found: merge={merge_pair} stitch={stitch_edges}")
def timed_resolve(label, args):
    times, last = [], None
    for _ in range(3):
        open(p, "wb").write(base)
        t0 = time.perf_counter()
        last = js(args)
        times.append((time.perf_counter() - t0) * 1000.0)
    rs = last.get("resolve")
    print(f"{label}: " + " | ".join(f"{t:.2f}" for t in times) + f" ms CLI call, median {statistics.median(times):.2f}; islands {last['islands_before']} -> {last['islands_after']} of limit {last['island_limit']}, triangles_merged={last['triangles_merged']}, auto_resolve={last.get('auto_resolve')}")
    if rs:
        print(f"  re-solve island {rs['island']}: angle {rs['angle_before']:.4f} -> {rs['angle_after']:.4f}, area {rs['area_before']:.4f} -> {rs['area_after']:.4f}; total angle {rs['total_angle_before']:.4f} -> {rs['total_angle_after']:.4f}, total area {rs['total_area_before']:.4f} -> {rs['total_area_after']:.4f}; scale={rs['uv_scale']:.4f} rot={rs['uv_rotation_deg']:.2f} deg")
    else:
        print("  re-solve: not accepted (kept the merged layout; solver could not improve it)")
    return last
timed_resolve(f"uv-merge islands {merge_pair[0]}+{merge_pair[1]} auto re-solve", ["uv-merge", p, "--island-a", str(merge_pair[0]), "--island-b", str(merge_pair[1])])
timed_resolve(f"uv-stitch edges {stitch_edges[0]} and {stitch_edges[1]} auto re-solve", ["uv-stitch", p, "--edge-a", stitch_edges[0], "--edge-b", stitch_edges[1]])
open(p, "wb").write(base)
nores = js(["uv-merge", p, "--island-a", str(merge_pair[0]), "--island-b", str(merge_pair[1]), "--no-resolve"])
print(f"uv-merge --no-resolve: resolve={nores.get('resolve')} (old v1.9 layout kept)")
open(p, "wb").write(base)
PY
fi

if run pack; then
  echo "== Strong cross-tile packer (cost on fill, distortion, seam length) against the v1.9 shelf packer on the same mesh (release binary, 3 runs each): head res 48, automatic unwrap"
  python3 - "$G" "$tmp" <<'PY'
import json, statistics, subprocess, sys, time
G, tmp = sys.argv[1], sys.argv[2]
def call(a, ok=True):
    r = subprocess.run([G, *a], capture_output=True, text=True)
    if ok and r.returncode != 0:
        raise RuntimeError(f"gouge {a} failed: {r.stdout}{r.stderr}")
    return r
def js(a):
    return json.loads(call([*a, "--json"]).stdout)
p = f"{tmp}/pack.gouge"
call(["new", p, "--shape", "head", "--res", "48", "--force"])
u = js(["unwrap", p])
isl = js(["uv", p, "--islands"])["islands"]
target = sorted(isl, key=lambda i: i["uv_area"])[-2]["index"]
js(["uv", p, "--tile", str(target), "--udim", "1002"])
base = open(p, "rb").read()
print(f"mesh: islands={u['island_count']} tris={u['triangles']}; layout uses tiles 1001+1002")
def run_pack(label, args, keys):
    times, last = [], None
    for _ in range(3):
        open(p, "wb").write(base)
        t0 = time.perf_counter()
        out = call([*args, "--json"]).stdout
        times.append((time.perf_counter() - t0) * 1000.0)
        last = json.loads(out)
    extra = " ".join(f"{k}={last[k]}" for k in keys if k in last)
    print(f"{label}: " + " | ".join(f"{t:.2f}" for t in times) + f" ms CLI call, median {statistics.median(times):.2f}; {extra}")
    c = last.get("cost")
    if c:
        print(f"  cost: fill={c['fill_ratio']:.4f} distortion={c['distortion']:.4f} seam_len={c['seam_length']:.3f} seam_ratio={c['seam_ratio']:.4f} total={c['total']:.4f} weights(fill={c['weight_fill']},distortion={c['weight_distortion']},seam={c['weight_seam']})")
    return last
run_pack("v1.9 shelf pack (margin 2 px, per-tile)", ["uv", p, "--pack", "--margin-px", "2"], ["islands", "tiles", "fill_ratio", "cross_tile"])
run_pack("v1.9 shelf pack (margin 2 px, cross-tile)", ["uv", p, "--pack", "--margin-px", "2", "--cross-tile"], ["islands", "tiles", "fill_ratio", "cross_tile"])
for tiles in (2, 4, 8):
    run_pack(f"v1.10 strong pack (margin 2 px, tiles={tiles})", ["uv", p, "--pack", "--margin-px", "2", "--strong", "--tiles", str(tiles)], ["islands", "tiles", "fill_ratio", "cross_tile", "packer", "target_tiles"])
open(p, "wb").write(base)
PY
fi

if run mirror; then
  echo "== Mirrored-island bake reuse (release build of gouge-mesh example, 256 px, normal+ao, 2-island mirrored pair, 3 runs each)"
  ./target/release/examples/bench_mirror | tee "$tmp/mirror.json"
fi

if run material; then
  echo "== Per-material bake output naming (release binary, 3 runs each): head res 48, UV-space 128 px, normal+ao"
  python3 - "$G" "$tmp" <<'PY'
import json, statistics, subprocess, sys, time
G, tmp = sys.argv[1], sys.argv[2]
def call(a, ok=True):
    r = subprocess.run([G, *a], capture_output=True, text=True)
    if ok and r.returncode != 0:
        raise RuntimeError(f"gouge {a} failed: {r.stdout}{r.stderr}")
    return r
def js(a):
    return json.loads(call([*a, "--json"]).stdout)
p = f"{tmp}/mat.gouge"
call(["new", p, "--shape", "head", "--res", "48", "--force"])
u = js(["unwrap", p])
isl = js(["uv", p, "--islands"])["islands"]
target = sorted(isl, key=lambda i: i["uv_area"])[-2]["index"]
js(["uv", p, "--tile", str(target), "--udim", "1002"])
def bake(label, args):
    times, last = [], None
    for _ in range(3):
        t0 = time.perf_counter()
        last = js(["bake", p, "--out", f"{tmp}/mat_{label}", "--space", "uv", "--res", "128", "--maps", "normal,ao", *args])
        times.append((time.perf_counter() - t0) * 1000.0)
    files = ", ".join(f"{f['file']} {f['bytes']}B" for f in last["files"])
    print(f"{label}: " + " | ".join(f"{t:.2f}" for t in times) + f" ms CLI call, median {statistics.median(times):.2f}; files: {files}; mirror pairs={last['mirror']['pairs']} reused_texels={last['mirror']['reused_texels']}")
bake("v19-names", [])
bake("material-steel-plate", ["--material", "Steel Plate"])
bake("no-mirror-reuse", ["--no-mirror-reuse"])
PY
fi
