#!/usr/bin/env bash
# v1.10.0 showcase: lossy VP8 WebP next to lossless (GIF / lossless / lossy bytes at Small,
# Web and Quality presets in one run), UV distortion report with automatic re-solve after
# merge/stitch, the strong cost-based multi-tile packer, mirrored-island bake reuse and
# per-material bake output naming, with the real release binaries (editor screenshots in both
# Primer themes, 1440 x 900, llvmpipe).
# Run from the repository root after `cargo build --release --locked -p gouge-cli -p gouge-app`
# and `cargo build --release --locked -p gouge-mesh --example bench_mirror`.
# Usage: bash scripts/build-v110-showcase.sh [out_dir]
set -euo pipefail
if [ -f "$HOME/mesa/env.sh" ]; then source "$HOME/mesa/env.sh"; fi
G=./target/release/gouge
E=./target/release/gouge-editor
tmp=/tmp/gouge-v110-showcase
out="${1:-examples/renders}"
mkdir -p "$tmp" "$out"
rm -rf "$tmp"/*

echo "== chart scene: head res 24 + res 48 high level; unwrap, distortion report, merge and stitch with automatic re-solve, strong packer, material-named bake"
python3 - "$G" "$tmp" <<'PY'
import json, subprocess, sys
G, tmp = sys.argv[1], sys.argv[2]
def call(*a, ok=True):
    r = subprocess.run([G, *a], capture_output=True, text=True)
    if ok and r.returncode != 0:
        raise RuntimeError(f"gouge {a} failed: {r.stdout}{r.stderr}")
    return r
def run(*a):
    return call(*a).stdout
def js(*a):
    return json.loads(run(*a, "--json"))
p = f"{tmp}/charts.gouge"
run("new", p, "--shape", "head", "--res", "24", "--name", "v110 charts", "--force")
run("paint-fill", p, "--color", "#9aa7b8")
run("subdivide", p)
run("set-level", p, "--level", "1")
run("brush", p, "--brush", "draw", "--points=0.0,0.30,0.28;0.05,0.30,0.28", "--radius", "0.16", "--strength", "0.85")
run("brush", p, "--brush", "draw", "--points=0.05,0.20,0.36;0.10,0.20,0.35", "--radius", "0.12", "--strength", "0.8")
run("set-level", p, "--level", "0")
u = js("unwrap", p)
n = u["island_count"]; ntri = u["triangles"]
print(f"unwrap: islands={n} limit={u['island_limit']} mean_distortion={u['angle_distortion']:.4f} coverage={u['coverage']:.3f}")
rep = js("uv-resolve", p)["distortion"]
print(f"uv-resolve before edits: islands={len(rep['islands'])} total angle={rep['total_angle_mean']:.4f} total area={rep['total_area_mean']:.4f} (worst island angle={max(i['angle_mean'] for i in rep['islands']):.4f})")
base = open(p, "rb").read()
merge_pair = merge_any = stitch_pair = stitch_any = None
for a in range(0, 8):
    for b in range(a + 1, n):
        open(p, "wb").write(base)
        r = call("uv-merge", p, "--island-a", str(a), "--island-b", str(b), "--json", ok=False)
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
        r = call("uv-stitch", p, "--edge-a", ea, "--edge-b", f"{t}:0", "--json", ok=False)
        if r.returncode != 0:
            continue
        d = json.loads(r.stdout)
        if stitch_any is None:
            stitch_any = (ea, f"{t}:0")
        if d.get("resolve"):
            stitch_pair = (ea, f"{t}:0")
            break
    if stitch_pair is not None:
        break
merge_pair = merge_pair or merge_any
stitch_pair = stitch_pair or stitch_any
open(f"{tmp}/pair.txt", "w").write(f"{merge_pair[0]} {merge_pair[1]}\n")
if merge_pair is None or stitch_pair is None:
    raise RuntimeError(f"no pair found: merge={merge_pair} stitch={stitch_pair}")
open(p, "wb").write(base)
m = js("uv-merge", p, "--island-a", str(merge_pair[0]), "--island-b", str(merge_pair[1]))
rs = m.get("resolve")
print(f"merge islands {merge_pair[0]}+{merge_pair[1]}: {m['islands_before']} -> {m['islands_after']} of limit {m['island_limit']}, triangles_merged={m['triangles_merged']} mesh_edge={m['mesh_edge']}")
if rs:
    print(f"  re-solve island {rs['island']}: angle {rs['angle_before']:.4f} -> {rs['angle_after']:.4f}, area {rs['area_before']:.4f} -> {rs['area_after']:.4f}; total angle {rs['total_angle_before']:.4f} -> {rs['total_angle_after']:.4f}, total area {rs['total_area_before']:.4f} -> {rs['total_area_after']:.4f}")
open(p, "wb").write(base)
s = js("uv-stitch", p, "--edge-a", stitch_pair[0], "--edge-b", stitch_pair[1])
rs = s.get("resolve")
print(f"stitch edges {stitch_pair[0]} and {stitch_pair[1]}: {s['islands_before']} -> {s['islands_after']} of limit {s['island_limit']}, triangles_merged={s['triangles_merged']}")
if rs:
    print(f"  re-solve island {rs['island']}: angle {rs['angle_before']:.4f} -> {rs['angle_after']:.4f}, area {rs['area_before']:.4f} -> {rs['area_after']:.4f}; total angle {rs['total_angle_before']:.4f} -> {rs['total_angle_after']:.4f}, total area {rs['total_area_before']:.4f} -> {rs['total_area_after']:.4f}")
open(p, "wb").write(base)
isl = js("uv", p, "--islands")["islands"]
target = sorted(isl, key=lambda i: i["uv_area"])[-2]["index"]
js("uv", p, "--tile", str(target), "--udim", "1002")
base2 = open(p, "rb").read()
shelf = js("uv", p, "--pack", "--margin-px", "4", "--cross-tile")
print(f"v1.9 shelf cross-tile pack: tiles={shelf['tiles']} fill_ratio={shelf['fill_ratio']:.4f}")
open(p, "wb").write(base2)
strong = js("uv", p, "--pack", "--margin-px", "4", "--strong", "--tiles", "4")
c = strong["cost"]
print(f"v1.10 strong pack (tiles=4): tiles={strong['tiles']} fill_ratio={strong['fill_ratio']:.4f} cost fill={c['fill_ratio']:.4f} distortion={c['distortion']:.4f} seam_len={c['seam_length']:.3f} seam_ratio={c['seam_ratio']:.4f} total={c['total']:.4f}")
open(p, "wb").write(base2)
b = js("bake", p, "--out", f"{tmp}/charts", "--space", "uv", "--res", "512", "--maps", "normal,ao", "--material", "Skin Tone")
print("material bake files: " + ", ".join(f"{f['file']} ({f['width']}x{f['height']}, {f['bytes']}B)" for f in b["files"]))
print(f"mirror reuse: enabled={b['mirror_reuse']} pairs={b['mirror']['pairs']} reused_islands={b['mirror']['reused_islands']} reused_texels={b['mirror']['reused_texels']}")
# Keep the strong-packed layout in the saved doc for the editor screenshot.
open(p, "wb").write(base2)
js("uv", p, "--pack", "--margin-px", "4", "--strong", "--tiles", "4")
# Leave a merge with automatic re-solve in the saved doc? Screenshot uses its own flags.
open(p, "wb").write(base2)
PY
cp "$tmp/charts/normal_skin_tone_1001.png" "$out/v110-bake-normal_skin_tone_1001.png" 2>/dev/null || true
cp "$tmp/charts/ao_skin_tone_1001.png" "$out/v110-bake-ao_skin_tone_1001.png" 2>/dev/null || true
for f in "$tmp"/charts/*; do
  [ -f "$f" ] || continue
  case "$(basename "$f")" in
    normal_skin_tone_1002.png|ao_skin_tone_1002.png) cp "$f" "$out/v110-bake-$(basename "$f")" ;;
  esac
done

echo "== animated WebP: GIF, lossless WebP and lossy VP8 WebP at Small / Web / Quality presets in one run (sphere res 32 painted, 12 frames 256 px)"
python3 - "$G" "$tmp" <<'PY'
import json, subprocess, sys
G, tmp = sys.argv[1], sys.argv[2]
def run(*a):
    return subprocess.run([G, *a], check=True, capture_output=True, text=True).stdout
p = f"{tmp}/turn.gouge"
run("new", p, "--shape", "sphere", "--res", "32", "--name", "v110 turn", "--force")
run("paint-fill", p, "--color", "#9aa7b8")
t = json.loads(run("turntable", p, "--out", f"{tmp}/turn", "--frames", "12", "--res", "256", "--fps", "12",
                   "--axis", "y", "--gif-palette", "global", "--view", "painted", "--webp-report", "--json"))
r = t["webp_report"]
print(f"turntable: gif={r['gif_bytes']}B lossless_webp={r['lossless_webp_bytes']}B ({r['lossless_webp_bytes']/r['gif_bytes']:.2f}x GIF) render_ms={t['ms']:.1f}")
for pr in r["presets"]:
    print(f"  lossy {pr['preset']} q{pr['quality']}: {pr['bytes']}B ({pr['vs_gif']:.2f}x GIF, {pr['vs_lossless']:.2f}x lossless) -> {pr['file']}")
PY
cp "$tmp/turn/turntable.gif" "$out/v110-turntable.gif"
cp "$tmp/turn/turntable.webp" "$out/v110-turntable-lossless.webp"
cp "$tmp/turn/turntable_lossy_small.webp" "$out/v110-turntable-lossy-small-q50.webp"
cp "$tmp/turn/turntable_lossy_web.webp" "$out/v110-turntable-lossy-web-q75.webp"
cp "$tmp/turn/turntable_lossy_quality.webp" "$out/v110-turntable-lossy-quality-q90.webp"

echo "== editor screenshots, dark and light Primer themes, 1440 x 900 (every new control above the fold)"
shoot() {
  name="$1"; shift
  "$E" --screenshot "$out/$name" --width 1440 --height 900 "$@" >/dev/null
  echo "  $name"
}
read -r PAIR_A PAIR_B < "$tmp/pair.txt"
for theme in dark light; do
  shoot "v110-uv-$theme.png" --open "$tmp/charts.gouge" --tab uv --view painted --theme "$theme" \
    --unwrap --uv-strong-pack --uv-pack-tiles 4 --uv-merge-a "$PAIR_A" --uv-merge-b "$PAIR_B" --uv-pack-run
  shoot "v110-webp-$theme.png" --open "$tmp/turn.gouge" --tab export --view painted --theme "$theme" \
    --turntable --turntable-lossy --webp-quality 75 --bake "$tmp/shot-turn-$theme"
  shoot "v110-bake-$theme.png" --open "$tmp/charts.gouge" --tab export --view painted --theme "$theme" \
    --unwrap --bake "$tmp/shot-bake-$theme" --bake-space uv --bake-format png --bake-res 128 \
    --bake-maps normal,ao --bake-material "Skin Tone"
done

if [ -d assets/showcase ]; then
  for f in "$out"/v110-*; do
    case "$f" in
      *.png|*.gif|*.webp) cp "$f" assets/showcase/ ;;
    esac
  done
fi
echo "done: $(ls "$out"/v110-* | wc -l) v1.10.0 files in $out"
