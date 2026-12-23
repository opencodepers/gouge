# Performance

This page records what was measured for v1.8.0, v1.7.0, v1.6.0, v1.5.0, v1.4.0, v1.3.0, v1.2.0, v1.1.0, v1.0.0, v0.6.0, v0.5.0, v0.4.0, v0.3.0, v0.2.0 and v0.1.0 on the same machine type, with the same method. All numbers come from real runs of the release binaries. Nothing here is an estimate.

## v1.8.0 on the build VM (measured 2026-12-23)

Environment of this run (reported by the VM, not assumed): Linux 7.0.0-38-generic x86_64, **AMD Ryzen 7 3800X 8-Core Processor, 4 vCPUs visible** (`lscpu CPU(s): 4`), **15,988 MiB RAM (15.6 GiB)** (`free -m total`), no display, Vulkan device **`llvmpipe (LLVM 20.1.2, 256 bits) (Vulkan, Cpu)`** where rendering is involved (software Vulkan; every render number is a CPU / llvmpipe number), `gouge 1.8.0` and `gouge-editor 1.8.0` release binaries (`cargo build --release --locked -p gouge-cli -p gouge-app`). Script: `scripts/bench-v18.sh` (default threads = all cores the VM reports). Every operation ran 3 times; the tables show all three runs and the median. The VM is shared, so repeats differ. The v1.7.0 numbers are in [releases/v1.7.0.md](releases/v1.7.0.md).

### Hand UV editing, packing and UDIM (head res 48, 26,228 triangles, 33 automatic islands, mean distortion 0.0140, coverage 0.508)

Each row is one CLI invocation (load, edit, save, process start) with `--json`:

| Operation | Runs (ms) | Median | Result |
| --- | --- | --- | --- |
| `uv --islands` | not timed separately | | 33 islands, tiles `[1001]` |
| `uv --move 0 --du -0.02 --dv 0.03 --snap 0.05` | 21.67 / 23.22 / 21.43 | 21.67 ms | bbox min 0.45, 0.15 (snapped) |
| `uv --rotate 0 --deg 15 --snap 0.05` | 26.71 / 18.51 / 19.05 | 19.05 ms | snapped |
| `uv --scale 0 --factor 0.9 --snap 0.05` | 27.46 / 18.44 / 17.03 | 18.44 ms | snapped |
| `uv --pack --margin-px 2` | 24.97 / 28.60 / 55.88 | 28.60 ms | 33 islands, fill ratio **0.4522**, rotate-to-fit on |
| `uv --pack --margin-px 2 --no-rotate` | 29.12 / 21.03 / 19.33 | 21.03 ms | fill ratio 0.4522, rotate-to-fit off |
| `uv --pack --margin-px 8` | 34.97 / 23.57 / 23.66 | 23.66 ms | fill ratio **0.4206** (wider margin) |
| `uv --tile 1 --udim 1002` | 15.46 / 15.66 / 15.67 | 15.66 ms | tile 1, tiles `[1001, 1002]` |
| `uv --pack --margin-px 2` across two tiles | 23.31 / 23.76 / 23.25 | 23.31 ms | tiles `[1001, 1002]`, fill ratio 0.4264 (mean of both tiles) |
| `uv --activate-tile 1002` | 7.67 / 6.58 / 6.81 | 6.81 ms | active tile 1 (UDIM 1002) |
| `seam --view front --u 0.5 --v 0.5` | 14.85 / 15.00 / 14.96 | 14.96 ms | edge pick, 1 seam segment (duplicate pick reports `added=0`) |
| `seam --pick --origin 0,0,3 --direction 0,0,-1` | 14.90 / 15.13 / 15.06 | 15.06 ms | edge pick, 2 seam segments |
| `export OBJ` with UDIM UVs | 45.25 / 50.56 / 60.45 | 50.56 ms | 78,684 `vt` corners, u range 0.002 to 1.998 (1002 offsets u by 1.0), 3,751,647 B |
| `bake --space uv --res 256 --maps normal,ao` on the two-tile layout | 546.49 / 613.14 / 584.99 | 584.99 ms | 4 files: `normal_1001.png` 31,544 B, `normal_1002.png` 19,424 B, `ao_1001.png` 13,419 B, `ao_1002.png` 3,530 B; coverage normal/ao 0.481 on UDIM 1001 and 0.372 on UDIM 1002 |

### Cage projection: ray against offset shell (head res 24 low + res 48 high level, UV-space 256 px, normal+ao+curvature)

| Mode / options | Runs (ms) | Median | Bake ms | Coverage | Normal / AO / curvature bytes |
| --- | --- | --- | --- | --- | --- |
| `--cage-mode ray`, envelope 0.05 | 302.48 / 302.94 / 307.66 | 302.94 ms | 295.8 | 0.460 (per map 0.460 / 0.460 / 0.460) | 39,705 / 15,618 / 25,390 |
| `--cage-mode offset --margin 0.02 --cage-rays 5 --cage-cone 20`, envelope 0.05 | 514.69 / 522.08 / 549.82 | 522.08 ms | 538.8 | 0.460 (0.460 / 0.460 / 0.460) | 40,001 / 15,621 / 25,427 |
| `--cage-mode offset --margin -0.02 --cage-rays 5 --cage-cone 20`, envelope 0.05 | 514.62 / 515.58 / 556.33 | 515.58 ms | 545.3 | 0.460 (0.460 / 0.460 / 0.460) | 39,586 / 15,646 / 25,335 |
| `--cage-mode offset --margin 0.04 --cage-rays 5 --cage-cone 20`, envelope 0.12 | 698.25 / 633.31 / 634.03 | 634.03 ms | 622.3 | 0.460 (0.460 / 0.460 / 0.460) | 39,683 / 15,621 / 25,461 |

Offset shell with 5 rays and a 20 degree cone costs about **1.8 to 2.1 times** the single-ray cage on this scene (median 522.08 ms against 302.94 ms at envelope 0.05), for the same coverage (0.460). On this smooth head the positive and negative margins of ±0.02 change the normal map by under 0.5% in byte size and leave coverage unchanged; the shell geometry matters on cavities and undercuts, which this head does not have. The single-ray mode is the default and its output is unchanged from v1.7.0.

### Cone-traced AO with denoise (head res 48, UV-space 256 px, `--maps ao`)

Image statistics are over all 65,536 pixels of the 8-bit grey PNG (uncovered background is 0). "Roughness" is the mean absolute difference to the right neighbour pixel (8-bit levels).

| Bake | Runs (ms) | Median | Bake ms | PNG bytes | Mean | Std | Roughness |
| --- | --- | --- | --- | --- | --- | --- | --- |
| baseline hemisphere AO (no cone) | 270.80 / 234.02 / 233.00 | 234.02 ms | 202.6 | 13,125 | 157.00 | 118.75 | 8.13 |
| `--ao-cone --ao-samples 16 --ao-denoise 0` | 295.17 / 294.30 / 287.64 | 294.30 ms | 259.3 | 11,142 | 157.98 | 119.56 | 8.10 |
| `--ao-cone --ao-samples 16 --ao-denoise 1` | 299.21 / 370.94 / 368.85 | 368.85 ms | 330.1 | 10,969 | 157.99 | 119.54 | 7.97 |
| `--ao-cone --ao-samples 64 --ao-denoise 0` | 1194.34 / 1025.65 / 1024.95 | 1025.65 ms | 989.6 | 11,155 | 158.00 | 119.56 | 8.07 |
| `--ao-cone --ao-samples 64 --ao-denoise 1` | 1040.35 / 1044.88 / 1042.48 | 1042.48 ms | 1002.7 | 10,970 | 158.00 | 119.54 | 7.95 |
| `--ao-cone --ao-samples 256 --ao-denoise 1` | 3896.80 / 3900.10 / 4017.90 | 3900.10 ms | 3983.2 | 10,959 | 158.02 | 119.54 | 7.95 |

Plainly: cone AO costs roughly linear in sample count (bake 259 ms at 16 samples, 990 ms at 64, 3,983 ms at 256 on this 256 px bake), about **1.3 times** the baseline bake at 16 samples and **4.9 times** at 64. On this smooth head the cone changes the AO only subtly (mean 157.0 baseline against 158.0 at 64 samples) and the sample count barely moves roughness (8.10 at 16 against 8.07 at 64, raw); one denoise pass lowers roughness by about **1.5%** (8.10 to 7.97 at 16 samples, 8.07 to 7.95 at 64) and cuts the PNG size by about 1.5 to 2%. These numbers do not show a large visible quality gain on this shape; deep creases and sharper geometry are where a 60 degree cone differs more, and that was not measured separately.

### EXR 32 against PNG and half-float EXR (head res 48, UV-space 256 px, AO + curvature, cone AO 64 samples)

| Format | Runs (ms) | Median | AO file | Curvature file |
| --- | --- | --- | --- | --- |
| `png` (8-bit) | 1125.45 / 1089.13 / 1087.08 | 1089.13 ms | `ao.png` 10,970 B | `curvature.png` 24,154 B |
| `png16` (16-bit) | 1089.11 / 1139.07 / 1141.26 | 1139.07 ms | `ao_16.png` 39,481 B | `curvature_16.png` 70,602 B |
| `exr` (half-float, 3-channel B,G,R) | 1108.57 / 1133.68 / 1104.81 | 1108.57 ms | `ao.exr` 397,625 B | `curvature.exr` 397,625 B |
| `exr32` (32-bit float, single channel) | 1106.47 / 1115.82 / 1087.31 | 1106.47 ms | `ao.exr` 266,517 B | `curvature.exr` 266,517 B |

The EXR writers add essentially no time over the bake itself (the four medians sit within the run variance; AO+curvature cone bake dominates). The 32-bit float EXR is 266,517 B for a 256 x 256 scalar map (65,536 x 4 bytes = 262,144 B plus header), smaller than the half-float file because half-float is written as 3 channels B,G,R and float32 as one Y channel; it is uncompressed and stores AO and curvature unclamped instead of 0 to 1.

### Turntable: spin against orbit, GIF palettes and WebP (sphere res 32 painted, 12 frames at 256 px, 12 fps, llvmpipe)

| Run | Runs (ms) | Median | PNG bytes | GIF bytes | WebP bytes | Render ms |
| --- | --- | --- | --- | --- | --- | --- |
| spin around Y, global GIF palette | 367.94 / 357.64 / 351.45 | 357.64 ms | 666,067 | 123,641 | 1,801,466 | 340.75 |
| spin around Y, per-frame GIF palette | 622.71 / 612.58 / 589.49 | 612.58 ms | 666,067 | 129,382 | 1,801,466 | 579.24 |
| orbit 0 to 360, elevation 20, auto radius, per-frame GIF palette | 666.93 / 656.61 / 660.28 | 660.28 ms | 693,764 | 135,698 | 1,794,742 | 649.91 |
| orbit 0 to 180, elevation 30, radius 2.0, global GIF palette | 351.83 / 362.90 / 315.29 | 351.83 ms | 734,952 | 132,576 | 1,964,994 | 304.67 |

Per-frame GIF palettes cost about **+0.7 times** the global palette on the same frames (median 612.58 ms against 357.64 ms) and add about 4.6% to the GIF (129,382 B against 123,641 B). The animated WebP is **10 to 12 times** the GIF size (1.8 MB against 124 to 136 KB at these frames): the writer is pure Rust, lossless, VP8L literal frames with no LZ77 or prediction, so files are large; GIF stays the small option. Orbit costs about the same per frame as spin (render 649.91 ms for 360 degrees at elevation 20 against 340.75 ms for the default spin on this fast 12-frame run; the orbit here also differs in elevation and radius).

### Showcase run (real files in `examples/renders/v18-*`, llvmpipe)

- UV scene (head res 24 + res 48 high level): unwrap 39 islands, edge pick at front 0.5/0.35, island move/rotate/scale with snap, pack fill ratio 0.4532, island moved to UDIM 1002, repack across two tiles fill ratio 0.4868; 512 px bake normal+ao with cone AO 64: `normal_1001.png` 109,839 B, `normal_1002.png` 36,907 B, `ao_1001.png` 40,796 B, `ao_1002.png` 9,907 B; coverage 0.467 on UDIM 1001 and 0.506 on UDIM 1002.
- Cage at 512 px, envelope 0.08: ray 1,072.1 ms, offset margin +0.02 2,261.8 ms, offset margin -0.02 2,018.8 ms; coverage 0.460 for all three; EXR 32 offset cage: `normal.exr` 3,154,233 B, `ao.exr` 1,057,045 B, `curvature.exr` 1,057,045 B (single-channel float32, 512 x 512 = 1,048,576 B + header).
- Cone AO at 512 px on head res 48: baseline 1,014.6 ms (`ao.png` 35,563 B), cone 64 with denoise 3,884.6 ms (29,256 B), cone 64 raw 4,761.6 ms (29,742 B); EXR 32 `ao.exr` and `curvature.exr` 1,057,045 B each.
- Orbit turntable: 24 frames at 512 px, 0 to 360 at elevation 20, auto radius 3.72, per-frame GIF palette: 2,237.2 ms, 4,399,378 B PNG, GIF 781,792 B, WebP 14,155,366 B. Spin comparison with global palette: 1,154.5 ms, 4,384,104 B PNG, GIF 772,311 B, WebP 14,190,524 B.

## v1.6.0 on the build VM (measured 2026-12-22)

Environment of this run (reported by the VM, not assumed): Linux 7.0.0-38-generic x86_64, **Intel Xeon E-2386G CPU @ 3.50 GHz, 4 vCPUs visible** (`lscpu CPU(s): 4`), **15,988 MiB RAM (15.6 GiB)** (`free -m total`), no display, Vulkan device `llvmpipe (LLVM 20.1.2, 256 bits) (Vulkan, Cpu)` where rendering is involved (software Vulkan; every render number is a CPU / llvmpipe number), `gouge 1.6.0` and `gouge-editor 1.6.0` release binaries (`cargo build --release --locked -p gouge-cli -p gouge-app`). Script: `scripts/bench-v16.sh` (default threads = all cores the VM reports; times are one run on the shared VM and vary between runs). The VM type is shared: v1.5.0 notes reported 4 vCPUs and 7.9 GiB, this session reported 4 vCPUs and 15.6 GiB.

### Clip-curve Plane against Stroke (sphere res 64 with a draw bump, head res 64 with a clay bump and a carved dent)

| Shape / res | Mode | Vertices before -> after | Triangles before -> after | Dabs | Blocks changed | Stroke ms | Extract ms |
| --- | --- | --- | --- | --- | --- | --- | --- |
| sphere / 64 | plane | 19,838 -> 11,652 | 39,672 -> 23,106 | 0 | 296 | 9.84 | 12.95 |
| sphere / 64 | stroke | 19,838 -> 20,234 | 39,672 -> 40,464 | 15 | 73 | 20.23 | 12.28 |
| head / 64 | plane | 23,350 -> 16,014 | 46,692 -> 31,838 | 0 | 290 | 8.99 | 7.88 |
| head / 64 | stroke | 23,350 -> 23,424 | 46,692 -> 46,840 | 21 | 22 | 11.11 | 51.35 |

Both modes change the mesh hash and record one undo step (`undo_depth 1`); the stroke mode row lists its dabs. Clip-curve Stroke with dynamic topology: sphere res 24, radius 0.10, min radius 4 voxels, max res 96 -> one step to **res 48**, 26 dabs, 24 blocks, 39.56 ms stroke, 10,872 vertices / 21,740 triangles, one level (dynamic topology drops higher levels like a remesh, as documented).

### Bake keeps higher multires levels and layers (sphere res 24, three levels 24 / 48 / 96, one layer stroke, two deformers bend x 0.35 + taper y 0.4)

| Run | Result |
| --- | --- |
| Before bake | 3 levels, active level 0, layer 4 blocks, 2,676 vertices / 5,348 triangles |
| Bake | `baked=2`, `levels_baked=3`, `higher_levels_kept=2`, `layers_resampled=1`, 64 active blocks, 3,872,448 bytes, 162.12 ms CLI call |
| After bake | 3 levels at res 24 / 48 / 96 (all kept), active level 0, 1 layer with 4 blocks, 0 deformers, 2,824 vertices / 5,644 triangles |

The CLI is a fresh process so `undo_depth` is 0 there; the core test checks that one undo restores levels, layers and deformers.

### Shell copy against `--no-copy` (sphere res 64, masked cap, painted colour, one polygroup, one layer stroke; shell 0.08, smooth 2)

| Mode | `region_cells` | `masks_copied` | `color_cells` | `groups_copied` | `layers_copied` | Blocks | Vertices / triangles | Mask / colour / group blocks | Layers / layer blocks | Wall ms |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| copy (default) | 7,096 | 7,096 | 7,096 | 6,820 | 1 | 38 | 2,081 / 4,078 | 38 / 38 / 38 | 1 / 6 | 31.26 |
| `--no-copy` | 7,096 | 0 | 0 | 0 | 0 | 38 | 2,081 / 4,078 | 0 / 0 / 0 | 0 / 0 | 36.75 |

Copy changes only the attributes (same mesh count), and the copy fits in the same one undo step as the new subtool.

### Multi-ray thickness check and void cells (cube res 64 thin shell 0.05 with floor 0.07; sphere res 64 shell 0.05 with floor 0.30)

| Shape | Rays | Cone deg | Cells | Thin | Thin % | Min measured | Mean | Void cells | ms |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| cube | 1 | 0 | 40,877 | 35,730 | 87.41 | 0.0466 | 0.0546 | 0 | 251.02 |
| cube | 5 | 30 | 40,877 | 38,906 | 95.18 | 0.0348 | 0.0528 | 0 | 582.93 |
| cube | 9 | 60 | 40,877 | 39,531 | 96.71 | 0.0131 | 0.0511 | 0 | 689.88 |
| sphere | 1 | 0 | 53,453 | 53,453 | 100.00 | 0.0345 | 0.1146 | 0 | 514.49 |
| sphere | 5 | 30 | 53,453 | 53,453 | 100.00 | 0.0275 | 0.0892 | 8,153 | 1,742.42 |
| sphere | 9 | 60 | 53,453 | 53,453 | 100.00 | 0.0221 | 0.0874 | 15,593 | 2,529.00 |

Cone rays find more thin cells on the cube wall (87.41% -> 95.18% -> 96.71%) and lower the measured minimum. The void column is a re-entry counter: on the closed sphere shell, grazing cone rays leave the wall and hit the shell again, so the count is non-zero there while the cube shell is flat enough to read 0. The hollow-document test (`crates/gouge-core/tests/v16.rs`) checks that an inner solid behind an air gap is reported as a void. `--rays 1 --cone-deg 0` reproduces the v1.5.0 single-ray check.

### Tests, showcase and checks (v1.6.0)

- `scripts/build-v16-showcase.sh` produces 4 scenes as 6 renders and 6 editor screenshots at 1440 x 900 (dark and light) = 12 files plus copies in `assets/showcase/`, generated with the release binaries on llvmpipe.
- 230 tests pass, 1 ignored, 0 failed (core 87, mesh 49 + 1 ignored, render 5, CLI 33, MCP 25, editor 31); `cargo fmt --all -- --check` and `cargo clippy --workspace --all-targets --locked -- -D warnings` pass.

## v1.5.0 on the build VM (measured 2026-12-22)

Environment of this run (reported by the VM, not assumed): Linux 7.0.0-38-generic x86_64, **Intel Xeon E-2386G CPU @ 3.50 GHz, 4 vCPUs visible** (`lscpu CPU(s): 4`), **7,936 MiB RAM (7.9 GiB)**, no display, Vulkan device `llvmpipe (LLVM 20.1.2, 256 bits) (Vulkan, Cpu)` (software Vulkan; every render number below is a CPU / llvmpipe number), `gouge 1.5.0` and `gouge-editor 1.5.0` release binaries (`cargo build --release --locked -p gouge-cli -p gouge-app`). Script: `scripts/bench-v15.sh` (default threads = all cores the VM reports; times are one run on the shared VM and vary by a few ms between runs). The VM type is shared: earlier v1.4.0 notes reported 2 vCPUs and 3.9 GiB, this session reported 4 vCPUs and 7.9 GiB.

### Hard-surface brushes (release binary): sphere res 64 with a draw bump, head res 64 with a clay bump and a carved dent

Each row starts from a fresh document with the bump or dent already in place, exports the OBJ before the stroke, applies one stroke of the named brush at the stated radius and strength 1.0, and exports the OBJ after. `mesh_changed` compares the two OBJ files (SHA-256); every listed stroke changes the extracted mesh. `stroke_ms` is the in-process stroke time from the JSON report, `extract_ms` is the mesh extraction the CLI reports for the saved document, `undo_depth` is 1 (one undo step; undo restores the volume in the core and CLI tests).

| Brush | Shape / res | Vertices before | Triangles before | Vertices after | Triangles after | Mesh changed | Dabs | Blocks changed | Stroke ms | Extract ms |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `hpolish` | sphere 64, radius 0.18 | 19,838 | 39,672 | 19,344 | 38,684 | yes | 6 | 64 | 15.57 | 30.10 |
| `planar` | sphere 64, radius 0.18 | 19,838 | 39,672 | 19,416 | 38,828 | yes | 6 | 66 | 11.33 | 17.57 |
| `trim-outer` | sphere 64, radius 0.18 | 19,838 | 39,672 | 19,324 | 38,644 | yes | 6 | 48 | 6.82 | 25.27 |
| `trim-inner` | sphere 64, radius 0.18 | 19,838 | 39,672 | 19,842 | 39,680 | yes | 6 | 46 | 29.86 | 10.54 |
| `flatten-plane` | sphere 64, radius 0.18 | 19,838 | 39,672 | 19,352 | 38,700 | yes | 6 | 64 | 42.18 | 24.43 |
| `clip-curve` | sphere 64, radius 0.18, 4-point curve | 19,838 | 39,672 | 11,652 | 23,106 | yes | 0 | 294 | 5.63 | 18.60 |
| `hpolish` | head 64, radius 0.10 | 23,350 | 46,692 | 23,866 | 47,732 | yes | 9 | 16 | 4.53 | 15.85 |
| `planar` | head 64, radius 0.10 | 23,350 | 46,692 | 23,732 | 47,452 | yes | 9 | 16 | 3.08 | 48.19 |
| `trim-outer` | head 64, radius 0.10 | 23,350 | 46,692 | 23,873 | 47,748 | yes | 9 | 16 | 2.45 | 24.48 |
| `trim-inner` | head 64, radius 0.10 | 23,350 | 46,692 | 23,350 | 46,692 | yes | 5 | 12 | 2.22 | 43.92 |
| `flatten-plane` | head 64, radius 0.10 | 23,350 | 46,692 | 23,836 | 47,668 | yes | 9 | 16 | 2.44 | 20.12 |
| `clip-curve` | head 64, radius 0.10, 4-point curve (350 path dabs) | 23,350 | 46,692 | 13,802 | 27,390 | yes | 0 | 350 | 12.42 | 6.81 |

`clip-curve` removes geometry in one cut along the plane fitted to the stroke: the sphere drops from 39,672 to 23,106 triangles and the head from 46,692 to 27,390. `trim-inner` on the head fills the carved dent (12 blocks change, mesh bytes change) but the vertex and triangle counts happen to stay the same; every other row changes at least one count. Stroke times are in-process; the CLI call around them adds load, extraction and save (roughly 40 to 90 ms per call in this run, dominated by extraction and file I/O).

### Deformers (release binary): head res 64, non-destructive modifiers then bake

| Run | Result |
| --- | --- |
| Base head res 64 | 23,332 vertices, 46,660 triangles, 0 deformers |
| Add bend x +0.40 | count 1, 33.46 ms CLI call (load, edit, save) |
| Add twist y +0.50 | count 2, 9.67 ms |
| Add taper y +0.30 | count 3, 10.47 ms |
| Add squash z -0.20 | count 4, 9.93 ms |
| With 4 live deformers | mesh stays 23,332 vertices / 46,660 triangles; exported OBJ moved by centroid shift 0.0376, max bounds shift 0.1004 world units; field untouched |
| Edit deformer 0 to twist y +0.60 | 12.01 ms CLI call (list change only) |
| Bake 4 deformers | 149.86 ms CLI call, 4 deformers baked, 582 active blocks written; mesh 22,320 vertices / 43,974 triangles; deformers cleared; undo restores the list and field |
| Baked mesh against live deformed mesh | centroid differs by 0.0294 world units (bake resamples the grid, so topology and vertex count change slightly) |

Deformers are list edits: adding or changing one does not resample the field. The cost appears when the mesh is extracted (same extraction as without deformers plus one vertex map) and when the list is baked (one resample of the active level; 582 blocks at res 64 cost 149.86 ms including load, resample, save and mesh extraction for the report).

### Shell extraction and the thickness check (release binary): sphere res 64 (and 48), masked top cap, blurred once

| Run | Region cells | Blocks | Vertices | Triangles | Mesh ms |
| --- | --- | --- | --- | --- | --- |
| res 48, thickness 0.05, smooth 0 | 1,498 | 24 | 1,200 | 2,396 | 2.31 |
| res 48, thickness 0.05, smooth 2 | 1,498 | 24 | 940 | 1,876 | 26.76 |
| res 48, thickness 0.10, smooth 1 | 2,954 | 24 | 1,166 | 2,280 | 14.76 |
| res 48, thickness 0.20, smooth 2 | 2,954 | 24 | 1,122 | 2,192 | 24.43 |
| res 64, thickness 0.05, smooth 0 | 6,556 | 32 | 2,046 | 4,014 | 4.96 |
| res 64, thickness 0.05, smooth 2 | 6,556 | 32 | 2,082 | 4,128 | 17.56 |
| res 64, thickness 0.10, smooth 1 | 6,556 | 32 | 1,970 | 3,862 | 11.57 |
| res 64, thickness 0.20, smooth 2 | 6,556 | 32 | 1,918 | 3,758 | 16.40 |

Each extraction adds one subtool (`subtools=2`), makes it active and is one undo step. `ms` is the in-process extract time from the JSON report plus mesh extraction/save for the report.

Thickness and cavity check on the extracted 0.05 shell and on the un-shelled sphere:

| Run | Cells checked | Thin cells | Thin % | Cavity cells | Thin + cavity | Regions | Min measured | Mean | ms |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| res 48 shell 0.05, min 0.04 | 823 | 240 | 29.16 | 0 | 0 | 13 | 0.0228 | 0.0363 | 2.41 |
| res 48 shell 0.05, min 0.20 | 823 | 819 | 99.51 | 0 | 0 | 1 | 0.0228 | 0.0414 | 4.43 |
| res 48 shell 0.05, min 0.30 | 823 | 823 | 100.00 | 0 | 0 | 1 | 0.0228 | 0.0417 | 4.38 |
| res 64 shell 0.05, min 0.04 | 3,130 | 133 | 4.25 | 911 | 116 | 57 | 0.0345 | 0.0399 | 16.20 |
| res 64 shell 0.05, min 0.20 | 3,130 | 2,961 | 94.60 | 911 | 911 | 6 | 0.0345 | 0.1031 | 52.56 |
| res 64 shell 0.05, min 0.30 | 3,130 | 3,109 | 99.33 | 911 | 911 | 3 | 0.0345 | 0.1053 | 36.36 |
| res 64 shell 0.05, mark at min 0.30 | 3,109 masked cells, 37.82 ms, one undo step | | | | | | | | |
| res 48 sphere (no shell), min 0.04 | 10,946 | 0 | 0 | 0 | 0 | 0 | 0.04 (cap) | 0.04 (cap) | 7.96 |
| res 64 sphere (no shell), min 0.04 | 19,314 | 0 | 0 | 0 | 0 | 0 | 0.04 (cap) | 0.04 (cap) | 32.45 |

The 0.05 shell is 2.4 voxels thick at res 48 and 3.2 voxels at res 64, so smoothing and quantization leave parts below the requested thickness: 29% of its cells read under 0.04 at res 48 and 4.25% at res 64. The un-shelled sphere (1.0 unit of solid) has no thin cells at 0.04. The check costs 2.4 to 52.6 ms for 823 to 3,130 surface cells on this VM.

## v1.4.0 on the build VM (measured 2026-12-22)

Environment of this run (reported by the VM, not assumed): Linux 7.0.0-38-generic x86_64, **Intel Xeon E-2386G, 2 vCPUs visible** (earlier sessions reported an AMD Ryzen 7 3800X; the VM type is shared, the CPU model is whatever `lscpu` reports in that session), **3,910 MiB RAM (3.9 GiB)**, no display, Vulkan device `llvmpipe (LLVM 20.1.2, 256 bits) (Vulkan, Cpu)` (software Vulkan; every render number below is a CPU / llvmpipe number), `gouge 1.4.0` and `gouge-editor 1.4.0` release binaries (`cargo build --release --locked -p gouge-cli -p gouge-app`). Script: `scripts/bench-v14.sh` (2 threads; CLI wall includes load, work and save; times are one run of the script on the shared VM).

### Curve and spline sculpting (release binary, 2 threads)

| Run | Sample points | Length | Dabs | Blocks changed | Stroke ms | CLI call ms |
| --- | --- | --- | --- | --- | --- | --- |
| Sphere res 64, 5-point arc, radius 0.1, strength 0.6, samples/segment 12 | 49 | 0.643 | 27 | 36 | 15.2 | 23.9 |
| Sphere res 64, same arc, samples/segment 48 | 193 | 0.643 | 27 | 36 | 11.9 | 23.4 |
| Head res 96, 5-point brow, clay radius 0.08, strength 0.7, samples 16 | 65 | 0.565 | 30 | 59 | 16.9 | 29.2 |
| Sphere res 64, handles: add curve (no sculpt), edit point 1 + out handle, close, 20 samples, then apply (inflate radius 0.09) | 100 | 1.370 | 67 | 44 | 31.6 | add 7.2, edit 8.7, apply 41.7 |

Samples per segment changes the sampled polyline (49 against 193 points) but not the dabs (27): dabs are spaced by `spacing * radius` along the path, so the sculpted result and cost follow the path length, not the sampling density.

### Dynamic topology (release binary, 2 threads): in-place refinement keeping sculpt layers

| Run | Result |
| --- | --- |
| Sphere res 64 with layer "detail" (8 blocks); `dyn-topo --refine` 64 -> 128 | 386.1 ms CLI call, layer blocks 8 -> 36 |
| Same; `dyn-topo --refine` 128 -> 256 | 1,745.4 ms CLI call, layer blocks 36 -> 160 |
| Sphere res 32 with layer "detail"; draw stroke radius 0.04 strength 0.8 with `--dyn-topo` | 2 steps to res 128, 1 dab, 8 blocks changed, layer blocks 8 -> 44, 483.2 ms stroke (673.2 ms CLI call) |
| Same stroke with dynamic topology off | 0 steps, res 32, 8 blocks changed, 0.4 ms stroke (13.5 ms CLI call) |
| Head res 64 with layer "wrinkle"; clay stroke radius 0.03 strength 0.8 with `--dyn-topo` | 2 steps to res 256, 1 dab, 18 blocks changed, layer kept (18 blocks), 746,142 triangles, 1,353.8 ms stroke (2,960.7 ms CLI call including load, extraction and save) |

The `--refine` CLI command also extracts the mesh to report triangle counts, which adds to its wall time; the stroke rows measure the refine inside a stroke. The res-256 refine is the cost driver (about 1.1 to 1.7 s on 2 vCPUs); the tiny stroke at res 32 pays 0.48 s for two steps to res 128.

### Mask-aware deformation (release binary, 2 threads): Grab on the head res 64, nose, radius 0.12, strength 0.8

| Mask state | Blocks changed | Stroke ms |
| --- | --- | --- |
| Mask all (every cell protected) | 0 | 1.9 |
| Mask cleared | 4 | 1.8 to 2.3 |

### Painted mask export and import (release binary, 2 threads): head res 64, unwrapped, cavity mask (38,984 protected cells, 468 blocks)

| Run | Result |
| --- | --- |
| `mask-export --res 512` | 8,775 B PNG, 79.6 ms export (CLI call 90.2 ms) |
| `mask-export --res 1024` | 18,440 B PNG, 215.2 ms export (CLI call 225.6 ms) |
| `mask-export --res 2048` | 45,685 B PNG, 722.8 ms export (CLI call 733.4 ms) |
| `mask-import --png mask.png` (1024 px, into a cleared copy) | 64,970 cells, 44,513 protected cells in 297 blocks, 238.7 ms import (CLI call 246.5 ms), saved file 2,492,628 B |
| Re-export of the imported document at 1024 px | 18,440 B PNG (surface cells identical to the original export) |
| Export without a UV layout | exit 1: "no UV layout: run `gouge unwrap PATH` first" |
| Export with a stale layout (after a stroke) | exit 1; message starts with `UV layout does not match the mesh (` and gives the layout and mesh vertex and triangle counts |

### Material preview (release binary, 2 threads, llvmpipe): head res 128, 1024 x 1024, 1x supersample, clay

| Run | render_ms (in-process) | CLI call ms | PNG bytes | Pixels differing from plain by more than 2/255 |
| --- | --- | --- | --- | --- |
| Plain (preview off) | 187.4 | 310.9 | 480,760 | — |
| Preview, cavity 0, curvature 0 | 201.6 | 308.2 | 446,569 | not compared with plain: the preview shader is a different lighting model, not a copy of the plain shader |
| Preview, cavity 0.8, curvature 0.8 | 198.5 | 337.5 | 487,244 | 216,292 of 1,048,576 (20.6%), mean abs difference 0.0173 |

Cavity and curvature alone (preview 0/0 against 0.8/0.8) change 68,521 pixels (6.5%, mean abs difference 0.0051) with the softened thresholds, against 172,363 pixels (16.4%) before the one-ring smoothing and soft thresholds, which also removed the speckle seen on low-resolution meshes. In these three runs the render time differences are within llvmpipe noise on the shared VM; the preview path adds one CPU pass over the mesh vertices when the mesh is uploaded (not timed separately).

## v1.3.0 on the build VM (measured 2026-12-21)

Environment of this run (reported by the VM, not assumed): Linux 7.0.0-38-generic x86_64, AMD Ryzen 7 3800X (**2 vCPUs visible**), **3,910 MiB RAM (3.9 GiB)**, no display, Vulkan device `llvmpipe (LLVM 20.1.2, 256 bits) (Vulkan, Cpu)` (software Vulkan; every editor-app number below is a CPU / llvmpipe number), `gouge 1.3.0` and `gouge-editor 1.3.0` release binaries (`cargo build --release --locked -p gouge-cli -p gouge-app`). Script: `scripts/bench-v13.sh` (all times are best of 2 or 3 runs on the shared VM; CLI wall includes load, work and save).

### UV unwrap (`gouge unwrap --json`, default options: seam angle 66, padding 2, atlas 1024, iteration cap 4000, 2 threads)

| Mesh | Triangles | Islands | Fallback islands | Mean angular distortion | Max angular distortion | Texel density px/unit (min..max) | Atlas coverage | Unwrap ms (in-process) | Extract ms | CLI call ms (load + unwrap + save) | Saved bytes |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| sphere res 64 | 38,460 | 20 | 0 | 0.0041 | 0.0104 | 419.5 (410.2..477.5) | 52.7% | 714.8 | 17.8 | 759.7 | 1,894,669 |
| head res 64 | 46,660 | 45 | 0 | 0.0079 | 0.1970 | 364.5 (328.1..446.9) | 48.6% | 666.4 | 18.5 | 716.4 | 2,273,239 |
| head res 128 | 186,660 | 42 | 0 | 0.0036 | 0.1167 | 417.4 (353.3..445.9) | 63.7% | 3,996.5 | 99.7 | 4,202.7 | 8,955,132 |

The head res 64 row above is a fresh `gouge new --shape head --res 64` (46,660 triangles). The measured-pass table below uses the project's test scene of the same shape after two paint strokes and two sculpt layers (46,856 triangles), so its triangle count and island count differ slightly from the fresh row.

### Measured pass: UV unwrap before and after (head res 64 test scene, 46,856 triangles, 1024 atlas, release binary, same VM)

| Metric | Before (v1.3.0 pre-fix) | After (shipped v1.3.0) |
| --- | --- | --- |
| Islands | 23 | 56 |
| Planar fallback islands | 4 (islands of 1,718 to 1,759 triangles) | 0 |
| Mean angular distortion | 0.1188 | 0.0078 |
| Max angular distortion | 654.2205 | 0.1959 |
| Atlas coverage | 52.2% | 52.3% |
| Unwrap ms (in-process, release) | 665 (one earlier run: 728) | 629 |

What changed: a failed LSCM solve on a chart larger than 32 triangles is now cut with a plane and the halves are re-solved instead of keeping a planar projection; the chart-cut recursion limit went from 5 to 12 so large head charts split enough for the solves to succeed; triangles with world area at most 1e-10 or UV area at most 1e-12 are excluded from the distortion numbers because their angle distortion is undefined (the 654 maximum came from sub-pixel slivers in one curved planar-projected fallback chart). The time change (665 to 629 ms) is within run-to-run noise on the shared VM: this pass bought quality, not speed. The cost is a higher island count (more, smaller charts; 33 extra islands on this mesh) and small fragments on sharp details. Details in [DECISIONS.md](DECISIONS.md) D-74 and [BAKING.md](BAKING.md).

### UV-space bake (head res 64, 46,660 triangles, UV layout from the table above with 48.6% coverage, 2 threads, release binary)

| Run | Space | Maps | Format / normal space | Output size | Bake ms (in-process) | CLI call ms | Result bytes |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `all6_png8_1024` | uv | 6 (normal, ao, cavity, curvature, thickness, color) | PNG 8-bit, tangent | 1024 x 1024 each | 8,507.5 | 8,543.3 | normal 138,015; ao 96,602; cavity 218,963; curvature 216,528; thickness 186,125; color 69,844 |
| `all6_png16_1024` | uv | 6 | PNG 16-bit, tangent | 1024 x 1024 each | 8,938.6 | 8,979.6 | normal 195,798; ao 440,941; cavity 889,353; curvature 867,934; thickness 360,357; color 124,769 |
| `all6_exr_1024` | uv | 6 | EXR half float RGB, tangent | 1024 x 1024 each | 8,804.3 | 8,901.7 | 6,308,153 B each (uncompressed) |
| `normal_exr_2048` | uv | 1 (normal) | EXR, tangent, `--map-res normal=2048` | 2048 x 2048 | 1,841.2 | 1,884.2 | 25,198,905 |
| `all6_png8_512` | uv | 6 | PNG 8-bit, tangent | 512 x 512 each | 2,459.8 | 2,525.4 | normal 42,871; ao 35,025; cavity 75,563; curvature 74,876; thickness 64,751; color 26,664 |
| `normal_ao_cav_world` | world | 3 (v1.2.0 bake, front view) | PNG 8-bit, object (world) | 1024 x 1024 each | 4,063.3 | 4,071.7 | normal 316,497; ao 64,639; cavity 111,947 (coverage 27.5%) |

The six-map UV bake costs about twice the three-map world bake at the same resolution and reads 48.6% of the atlas pixels against 27.5% view coverage. Cost scales with covered pixels and map count, not document complexity; in-process times vary by roughly +-10% between runs on the shared VM (an earlier run of the three world maps on the stone head took 6.7 s on this VM; the fresh head here takes 4.06 s). 16-bit PNG and half-float EXR cost about the same bake time as 8-bit PNG; the difference is file size (EXR is 6.3 MB per 1024 map because it is uncompressed half-float RGB).

### Sculpting (head res 64, `examples/strokes/stone.json` through `gouge brush --json`, 2 threads)

| Run | Strokes | Dabs | Blocks changed | CLI call ms (load + strokes + extract + save) | Extraction ms | Saved bytes |
| --- | --- | --- | --- | --- | --- | --- |
| fresh head res 64, stone stroke spec | 11 | 267 | 190 | 90.7 | 20.8 | 1,715,755 |

Brush and stroke cost itself is unchanged from v1.2.0 (see the v1.2.0 brush table below: single dabs at 1.5 to 3.6 ms on sphere res 128); the CLI wall time is dominated by load, save and extraction. UV unwrap does not touch the sculpt field and is only run on demand or when the Unwrap button is pressed.

### Showcase and editor screenshots (v1.3.0)

`scripts/build-v13-showcase.sh` runs `gouge-editor --screenshot` through egui-wgpu on `llvmpipe (LLVM 20.1.2, 256 bits) (Vulkan, Cpu)` at 1440 x 900 in both themes (`--theme dark` and `--theme light`). The screenshots are software-rendered UI captures, not hardware-GPU timings. The time for one screenshot includes a warm-up UI pass, a real unwrap or bake when requested, and an offscreen read-back; it is not reported as an interactive frame rate because the VM has no display and no hardware GPU.

## v1.2.0 on the build VM (measured 2026-12-21)

Environment of this run (reported by the VM, not assumed): Linux 7.0.0-38-generic x86_64, AMD Ryzen 7 3800X (**2 vCPUs visible**), **3,910 MiB RAM (3.9 GiB)**, no display, Vulkan device `llvmpipe (LLVM 20.1.2, 256 bits) (Vulkan, Cpu)`, `gouge 1.2.0` and `gouge-editor 1.2.0` release binaries (`cargo build --release --locked -p gouge-cli -p gouge-app`). Script: `scripts/bench-v12.sh`.

### Brushes and falloff curve (sphere res 128, one dab at (0.25, 0.35, 0.25), radius 0.1, strength 0.6; copy of the base file each time)

| Brush / falloff | Dabs | Blocks changed | Stroke ms (in-process) | Whole CLI call ms (load + stroke + save) |
| --- | --- | --- | --- | --- |
| draw, smooth | 1 | 39 | 1.5 | 82.0 |
| clay, smooth | 1 | 40 | 1.9 | 79.3 |
| trim, smooth | 1 | 4 | 1.5 | 82.5 |
| polish, smooth | 1 | 39 | 3.6 | 241.9 (outlier) |
| inflate, linear | 1 | 46 | 1.7 | 92.0 |
| inflate, curve `0:1,1:0` | 1 | 46 | 1.7 | 69.2 |
| inflate, curve 5-point smooth table | 1 | 46 | 1.8 | 67.5 |
| inflate, curve `0:1,0.2:0,1:0` (narrow) | 1 | 4 | 1.5 | 90.7 |
| inflate, curve 9 points | 1 | 46 | 1.6 | 79.9 |

Block count follows the support of the weight: the narrow curve touches 4 blocks instead of 46. Whole CLI call time is dominated by load and save of the res-128 file (68 to 92 ms usually; one run of the polish row took 242 ms on the shared VM). Polish is the only brush that reads neighbours for every sample, which is why its stroke is about twice the draw stroke.

### Masks (head res 128, mask brush stroke then batch: grow, blur, mask all, invert, clear)

| Operation | Protected cells | Mask blocks | ms (in-process) |
| --- | --- | --- | --- |
| mask brush, 24 dabs, blocks changed | — | 146 blocks changed | 13.9 |
| `mask_grow` 1 step | 200 | 128 | 23.1 |
| `mask_blur` 1 step | 163 (>= 128) | 128 | 154.0 |
| `mask_blur` 4 steps | 22 | 128 | 633.2 |
| `mask_blur` 1 step on the blurred mask | 12 | 128 | 167.3 |
| `mask_all` | 1,195,008 | 2,456 | 36.6 |
| `mask_invert` | 0 | 122 | 37.9 |
| `mask_clear` | 0 | 0 | 0.6 |

`protected_cells` counts cells at mask 128 or above, so it drops as the blur softens the mask; the block count stays because the soft values occupy the same blocks. Blur is a 6-neighbour box filter over every mask block: about 155 ms per pass at res 128. Batch total wall time including open: 1,257.8 ms.

### Multires (sphere 64 -> 128, one batch)

| Step | Result | ms |
| --- | --- | --- |
| `subdivide` 0 -> 1 | 128 v/unit, 1,880 active blocks | 131.8 |
| inflate at level 1, 3 dabs | 65 blocks | 4.2 |
| `set_level` 0 | res 64 | — |
| inflate at level 0, 1 dab | 34 blocks (+ propagation to level 1) | 67.8 |
| `set_level` 1 | res 128 | — |
| clay at level 1, 1 dab | 64 blocks | 8.6 |

The base-level dab costs about 15 times the high-level dab because it propagates its delta upward; the saved 2-level file is 7,012,860 bytes. `delete_lower_levels` itself only moves level data and renumbers; its cost is dominated by the undo snapshot of the removed levels.

### Bake (stone head res 128 with the stone strokes, 188,080 triangles, front view, 31.2% coverage, 2 worker threads unless noted)

| Run | Hits | Bake ms | normal | ao | cavity |
| --- | --- | --- | --- | --- | --- |
| all maps, 256 px | 20,470 | 465.9 | 36,037 B | 7,848 B | 14,015 B |
| all maps, 512 px | 81,812 | 1,766.9 | 112,426 B | 22,702 B | 46,052 B |
| all maps, 1024 px | 327,236 | 6,720.3 | 364,731 B | 69,434 B | 146,472 B |
| all maps, 1024 px, 1 thread | 327,236 | 11,784.8 | 364,731 B | 69,434 B | 146,472 B |
| normal only, 1024 px | 327,236 | 6,399.3 | 364,731 B | — | — |
| ao only, 1024 px | 327,236 | 7,403.2 | — | 69,434 B | — |
| cavity only, 1024 px | 327,236 | 6,103.3 | — | — | 146,472 B |

`bake_ms` includes ray marching and PNG encoding (not file writes); whole CLI call adds 7 to 16 ms load and the PNG writes. Ray marching dominates: AO and cavity together add under 1.5 s at 1024 px. A first version of the marcher without the per-row block cache and the longer step outside the stored band took 17.6 s for the 1024 px three-map bake on the same VM; the cached sampler brought it to 6.7 s (the script measures the shipped code). Output bytes are identical for 1 thread and 2 threads (tested in `tests/v12.rs`). Editor: the 512 bake in `v12-editor-bake.png` took 1,714 ms on the worker thread.

### Checks

- 128 tests pass (core 59, mesh 23, editor 11, CLI 20, MCP 15); `cargo fmt --all -- --check` clean; `cargo clippy --workspace --all-targets --locked -- -D warnings` clean.
- `scripts/build-v12-showcase.sh` wrote 8 PNGs; the 1024 px bake maps and the two 1440 x 900 editor screenshots (`v12-editor-falloff-curve.png`, `v12-editor-bake.png`) were checked by eye.

### Not measured in v1.2.0

- Windowed desktop interaction, live native dialogs, hardware GPU timings and the macOS/Windows binaries (no display and no GPU on the VM).
- Bake times on large sculpts or on more than 2 vCPUs; the bake is CPU bound and scales with covered pixels and map count, not with triangle count.
- Editor frame times while a bake runs in the background.

## v1.1.0 on the build VM (measured 2026-12-20)

Environment of this run (reported by the VM, not assumed): Linux 7.0.0-38-generic x86_64, AMD Ryzen 7 3800X (**2 vCPUs visible**), **3,910 MiB RAM (3.9 GiB)**, no display, Vulkan device `llvmpipe (LLVM 20.1.2, 256 bits) (Vulkan, Cpu)`, `gouge 1.1.0` and `gouge-editor 1.1.0` release binaries (`cargo build --release --locked -p gouge-cli -p gouge-app`). Script: `scripts/bench-v11.sh`. This session reported a smaller VM than the v1.0.0 session (4 vCPU, 7.9 GiB); do not compare single-thread or wall times across those sessions directly.

### Symmetry (sphere res 128, one inflate dab at (0.30, 0.10, 0.25), radius 0.08, strength 0.6; copy of the base file each time)

| Setting | Dabs | Blocks changed | Stroke ms (in-process) | Whole CLI call ms (load + stroke + save) |
| --- | --- | --- | --- | --- |
| plain | 1 | 36 | 0.9 | 61.6 |
| mirror X | 2 | 72 | 1.5 | 49.5 |
| mirror X + Y + Z | 8 | 288 | 6.0 | 55.1 |
| radial 4 | 4 | 144 | 3.0 | 51.1 |
| radial 8 | 8 | 284 | 6.1 | 54.1 |
| radial 8 + X | 16 | 312 | 11.9 | 60.4 |
| radial 16 + X + Y + Z | 64 | 1,136 | 49.6 | 102.6 |

The stroke time grows with the number of images because each image is a full dab. The dab count is exactly 1, 2, 8, 4, 8, 16 and 64 as listed. Block counts are the union of blocks changed by all images of the stroke, so they are not always an exact multiple of the single-dab count (radial 8 changes 284 blocks, not 288). Whole CLI call time is dominated by load and save of the res-128 file, which is why it varies by about 10 ms between rows.

### Lazy mouse (sphere res 128, 49-point saw-tooth arc from x = -0.3 to 0.3 with +-0.04 Z bumps, radius 0.05, strength 0.8)

| Setting | Dabs | Blocks changed | Stroke ms | Whole CLI call ms |
| --- | --- | --- | --- | --- |
| lazy 0 (off) | 278 | 80 | 64.7 | 113.1 |
| lazy 0.05 | 51 | 64 | 12.8 | 61.5 |
| lazy 0.12 | 50 | 64 | 12.1 | 60.2 |

Lazy mouse smooths the anchor path, so the same 49 cursor points produce about 50 dabs instead of 278 and the stroke follows a smooth line (see `examples/renders/v11-lazy-mouse.png`). The lower stroke time follows from the dab count; it is not a separate optimisation, and a straight stroke gets no speedup.

### Per-subtool materials (sphere clay + torus terracotta + cube graphite, res 96, 230,584 triangles, 512 x 512, supersample 2)

| Document | Extraction ms | Render ms | PNG bytes |
| --- | --- | --- | --- |
| mixed materials (clay, terracotta, graphite) | 58.3 | 73.2 | 121,448 |
| all three set to clay | 56.5 | 73.3 | 121,729 |

Rendering a three-material document costs the same as one material on this VM (software Vulkan, CPU rasteriser). The extraction time difference is noise on a shared VM. Both PNGs are from `gouge render --json` on the same document.

### Editor screenshot (1440 x 900, Sculpt tab, new controls)

`gouge-editor --screenshot` with a res-128 head document on the Sculpt tab: **181.4 ms**. The headless input test `v11_editor_symmetry_camera_wire_lazy_and_brush_keys_at_900_px` clicks the symmetry X/Y/Z buttons, the camera presets and the Wire toggle with real pointer events and presses the quick keys; it runs in the debug test build, so it is not a performance number.

### Checks

- `cargo test --workspace --locked`: 118 tests pass (core 53, mesh 23, editor 10, CLI 18, MCP 14).
- `cargo fmt --all -- --check` and `cargo clippy --workspace --all-targets --locked -- -D warnings`: clean.
- `scripts/build-v11-showcase.sh` wrote four PNGs at 1200 x 1200, 1400 x 800, 1400 x 700 and 1440 x 900.

### Not measured in v1.1.0

- **Hardware GPU costs.** No GPU was present; all render numbers are llvmpipe on 2 vCPU.
- **Live windowed editor interaction and tablet/pen input.** No display and no tablet; lazy mouse was measured through CLI strokes and MCP calls only. The editor slider and keys are covered by the headless input test.
- **macOS and Windows binaries.** Built by the release workflow only.
- **Radial above 16 or mixed radial and all three mirrors in the editor.** CLI and core support up to radial 32; the editor drag value stops at 16 so the row fits at 900 px.

## v1.0.0 on the build VM (measured 2026-12-18)

Environment of this run (reported by the VM, not assumed): Linux 7.0.0-38-generic x86_64, AMD Ryzen 7 3800X (**4 vCPUs visible**), **7,936 MiB RAM (7.9 GiB)**, no display, Vulkan device `llvmpipe (LLVM 20.1.2, 256 bits) (Vulkan, Cpu)`, `gouge 1.0.0` release binary (`cargo build --release --locked -p gouge-cli -p gouge-app`), rustc 1.100.1. All numbers below are from real runs in this session. Bench script: `scripts/bench-v10.sh` (sections `vm`, `layers`, `split`, `prop`, `insert`, `retopo`). Core timings are in-process `Instant` values from `gouge batch` or one CLI invocation including process start, load and save; where a number is a whole CLI call it says so. The v0.5.0 and earlier comparisons are the recorded numbers from the earlier sections of this file (same VM type; older sessions had 2 vCPUs for some rows).

### Morph layers (stone head res 256, 750,576 triangles, 9,214 blocks)

Built: `gouge new --shape head --res 224` 1,372.5 ms; `remesh 256` 513.3 ms (7,180 -> 9,214 active blocks); `info` load 51.6 ms, extraction 186.4 to 270.7 ms.

| Operation (one CLI call unless noted) | Result | Time |
| --- | --- | --- |
| `layer-add --name "brow ridge"` | 1 layer, selected, recording | 92.1 ms (mostly load) |
| 4-dab inflate recorded into the layer (`brush ... --json`) | 1,271 blocks changed, 768,918 triangles, extraction 205.1 ms, saved file 32,646,050 B | 117.6 ms sim |
| `layer-strength 0.5` / `0.25` / `1.0` | level re-evaluated from the exact base | 125.2 / 116.6 / 121.5 ms |
| `layer-mute true` / `false` | level re-evaluated from the exact base | 135.4 / 142.8 ms |
| `layer-bake 0` | 0 layers left, base holds the effect | 146.6 ms |
| `layer-add` then `layer-remove 0` | removed layer, effect taken out | 110.1 ms (remove) |

Saved file sizes: stone head without layers 20,473,345 B (v1.0.0 `new` + `brush` + `remesh`); with the recorded layer 32,646,050 B (the layer delta holds the 1,271 changed blocks); after bake 29,117,752 B (no layer payload, the baked base is denser than the plain head because of the stroke). A layer stores only the blocks it touched; layer strength and mute cost is a re-evaluation of the layer's blocks plus load and save of the 256-level file.

### Split by polygroup (sphere res 192, group paint 38,567 cells, batch)

| Case | v0.5.0 | v1.0.0 |
| --- | --- | --- |
| Single-level sphere res 192 (346,956 triangles) | 57,993.0 ms, 6,572 new / 340,384 remaining triangles, single-level parts, masks and groups lost | **2,079.9 ms**, 42,768 new / 376,460 remaining triangles, all attributes kept |
| Three-level sphere 96 / 192 / 384, group + colour + mask painted on level 1 | not supported (single level only) | **2,463.4 ms**, both parts keep 3 levels; new part reports 105 mask blocks, 105 colour blocks, 106 group blocks |

The v1.0.0 single-level split is **27.9x faster** than v0.5.0. Both parts together have 419,228 triangles against 346,956 in the source (+20.8%): the two cut faces are new surface. The three-level case includes building the dense reference grid and classifying 16,384 blocks on the res-384 level; `subdivide` 96 -> 192 took 248.0 ms and 192 -> 384 took 930.0 ms in the same batch. The cut follows the voxel-grid polygroup boundary (six-neighbour breadth-first labelling of the interior from the surface regions), so it is a voxel staircase, and the removed cap can be wider inside than its surface patch; see the showcase images `examples/renders/v10-split-source.png` and `v10-split-part.png`.

### Low-level multires propagation (head 64 -> 128 -> 256, level 0, same stroke as the v0.3.0 / v0.5.0 rows)

`gouge new --shape head --res 64` (104.4 ms), `subdivide` to 128 (108.8 ms, 2,290 blocks), `subdivide` to 256 (399.1 ms, 9,146 blocks), `set-level 0`, then the 4-dab inflate (`--brush inflate --points "0.0,-0.35,0.35;0.1,-0.3,0.38" --radius 0.22 --strength 0.6`), three fresh copies:

| Run | Brush time (in-process) | Result |
| --- | --- | --- |
| 1 | 266.4 ms | 77 base blocks changed, 46,928 triangles, history 2,714,988 B |
| 2 | 276.6 ms | same |
| 3 | 241.4 ms | same |

Before (v0.3.0 session on 2 vCPU): 9,949.9 ms in the brush JSON, 9,086.3 ms in the showcase run. Saved file 35,513,360 B. The pass visits only higher-level blocks above the 77 changed low blocks and caches the low-field patch per high block; `crates/gouge-core/tests/v10.rs` checks the result against the full propagation pass sample by sample.

### Join remesh (insert mesh with remesh join)

| Case | v0.5.0 | v1.0.0 |
| --- | --- | --- |
| Sphere res 192 (346,956 triangles, 4,144 blocks) + cylinder at (0.55,0,0), size 0.4, rotation (0,0,25), join remesh | 4,706.2 ms, 493,248 triangles, 6,203 blocks; masks, polygroups, colour and higher levels dropped | **3,560.3 ms**, 493,248 triangles, 6,203 active blocks |
| Two-level sphere 96 / 192 (level 0 has polygroup 3, colour and mask) + cylinder insert, join remesh at res 96 | not supported (dropped) | **1,365.8 ms**; `higher_levels_kept: 1`, `masks_kept: 45`, `groups_kept: 45`, `colors_kept: 45`; level 0 1,252 -> 1,380 blocks, 114,048 triangles; level 1 still present at res 192 with 347,544 triangles |

The join remesh is faster than v0.5.0 because attributes are carried by the nearest old grid point in the resampler instead of being dropped, and the higher-level pass uses the changed-block propagation.

### Retopology with edge loops (stone head res 128 with the stone strokes, 188,080 triangles)

| Target | Mode | Quads | Triangles | Faces | Quad % | Plain baseline % | Loops | Mean loop length | Quads on loops of 4+ | Before mean / max distance | After mean / max distance | Time |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 2000 | loop-guided (default) | 1,807 | 354 | 2,161 | **83.62** | 87.44 | 433 | 8.25 | 99.11% | 0.0015 / 0.0181 | 0.0015 / 0.0181 | 394.4 to 514.7 ms |
| 2000 | `--no-loops` | 1,851 | 266 | 2,117 | 87.44 | 87.44 | 0 | - | - | 0.0015 / 0.0181 | 0.0015 / 0.0181 | 386.1 to 492.2 ms |
| 5000 | loop-guided (default) | - | - | - | **82.78** | 85.98 | 1,085 | 8.23 | 98.39% | 0.0 / 0.007 | 0.0 / 0.007 | 246.9 to 256.2 ms |
| 5000 | `--no-loops` | - | - | - | 85.98 | 85.98 | 0 | - | - | 0.0 / 0.007 | 0.0 / 0.007 | 211.6 to 242.1 ms |

Both runs use 1,986 vertices, 3,968 extracted triangles, `retopo_res` 18.73 v/unit from `source_res` 128, 0 boundary edges. Distances are in world units (1 unit = 100 mm) from output vertices and face centres to the active level's SDF surface; before is the extracted mesh, after is the decimated mesh. They are equal because pairing triangles into quads does not move vertices. Loop-guided pairing takes the alignment-ranked pairs first and then augments with alternating paths, so it keeps almost all quads the plain pairing makes; on the stone head it ends 3.8 points below the plain pairing (83.62% against 87.44%) while 99% of its quads sit on loops of four or more quads (mean loop length 8.25). The exported OBJ/PLY faces come from the same pairing as the stats (`write_obj_faces`, `write_ply_faces`), so the exported quad count equals `quads`.

### Checks

- 106 tests pass with `cargo test --workspace --locked` (core 48, mesh 21, editor 9, CLI 16, MCP 12); `cargo fmt --all -- --check` clean; `cargo clippy --workspace --all-targets --locked -- -D warnings` clean; `cargo check --workspace --locked` clean.
- Editor Morph layers section at 1440 x 900: measured button rect `[[1156.0, 714.0] - [1235.0, 730.0]]` for Add layer, inside the 900 px viewport without scrolling; headless input test `v10_editor_layers_controls_work_at_900_px` clicks it and the layer row with real pointer events.
- Showcase script `scripts/build-v10-showcase.sh` wrote 7 PNGs (1200 x 1200, supersample 2, or the 1440 x 900 editor screenshot) on llvmpipe.

### Not measured in v1.0.0

- **Adaptive remesh density.** Not implemented, so nothing to measure; reason in [ROADMAP.md](ROADMAP.md).
- **Split at res 384 as the reference level, or levels above 3.** Measured on res 192 single level and a 96/192/384 stack with the group on level 1. A reference level at the top of a deep stack was not benchmarked.
- **Layer operations on a full 3-level head.** Measured on the res-256 single-level stone head; a layer lives on one level, so the per-block cost is the same, but the file size with several layers on a multi-level document was not measured.
- **Retopology with guide polylines under loop guidance.** Measured without guides; the guide tangent seeding and the loop stats are unit tested, not benchmarked on a guide-heavy model.
- **Windowed interaction, hardware GPU timings and the macOS/Windows binaries** remain unverified, as in every earlier release.

## v0.6.0 on the build VM (measured 2026-12-18)

Environment of this run (reported by the VM, not assumed): Linux 7.0.0-38-generic x86_64, AMD Ryzen 7 3800X (**4 vCPUs visible**), **7,936 MiB RAM (7.9 GiB)**, no display, Vulkan device `llvmpipe (LLVM 20.1.2, 256 bits) (Vulkan, Cpu)`, `gouge 0.6.0` release binary (`cargo build --release --locked -p gouge-cli -p gouge-app`), rustc 1.100.1. All numbers below are from real runs in this session. Each blockout was three runs with fresh output paths; median and range are reported.

### Blockout generation (res 96, seed 0, smooth 1; offline, no network)

The CLI JSON reports `blockout_ms` (parse/decode + grammar or inflation + smoothing, before mesh extraction) and `extract_ms` (dual-contouring mesh). `cells` = active blocks x 512.

| Input | blockout_ms median (range) | extract_ms median | triangles | active + solid blocks | cells | bounds size (X, Y, Z world units) |
| --- | --- | --- | --- | --- | --- | --- |
| prompt `mushroom house` | 118.3 (112.0 to 128.1) | 22.8 | 72,704 | 971 + 160 | 497,152 | 0.958 x 1.208 x 0.896 |
| prompt `dragon skull` | 168.0 (149.2 to 206.6) | 23.3 | 62,356 | 754 + 48 | 386,048 | 0.833 x 0.917 x 1.094 |
| prompt `round vase with handles` | 87.9 (85.5 to 127.5) | 26.1 | 63,884 | 840 + 136 | 430,080 | 1.042 x 1.042 x 0.708 |
| prompt `robot torso` | 165.8 (145.7 to 174.7) | 18.5 | 81,792 | 992 + 72 | 507,904 | 1.167 x 1.250 x 0.375 |
| image `examples/blockout/mushroom.png` (64 x 64, depth 0.45) | 28.7 (28.5 to 29.9) | 8.1 | 26,220 | 392 + 28 | 200,704 | 0.667 x 0.594 x 0.438 |

Image blockout is about 3 to 6 times faster than the prompt path because the field evaluation is a bilinear lookup in the decoded mask/depth maps instead of a smooth union of primitives. Prompt recipes with more primitives (robot torso, dragon skull) take longer than the vase. `extract_ms` is 8 to 26 ms at res 96, so the whole command stays under about 0.3 s including process start, file save and JSON output.

### Showcase renders and editor screenshot

Script `scripts/build-blockout-showcase.sh` on this VM, 1200 x 1200, supersample 2, llvmpipe: each `gouge render` took about 209 ms render time (mushroom blockout run: extraction 23.8 ms, render 209.1 ms, 465,721 PNG bytes; peak memory 198.6 MiB). The refined mushroom (4 brush passes and 4 polypaint passes on the blockout) extracted 72,784 triangles and rendered in the same range. Editor screenshot `--width 1440 --height 900` of the Blockout section with the refined model: 592,333 PNG bytes.

### Not measured in v0.6.0

- **Hosted provider latency.** Not measured: no key and no live call. Only a local mock server on 127.0.0.1 in the CLI test.
- **Editor run button timing inside the UI.** The result line reports its own elapsed time (includes synchronous mesh extraction for the triangle count), but no separate benchmark was taken; the CLI `blockout_ms` + `extract_ms` above cover the same work.
- **Higher resolutions.** res 96 (the default) was benchmarked; res 192 and above were not.

## v0.5.0 on the build VM (measured 2026-12-18)

Environment of this run (reported by the VM, not assumed): Linux 7.0.0-38-generic x86_64, AMD Ryzen 7 3800X (**4 vCPUs visible**), **7,936 MiB RAM (7.9 GiB)**, no display, Vulkan device `llvmpipe (LLVM 20.1.2, 256 bits) (Vulkan, Cpu)`, `gouge 0.5.0` release binary, rustc 1.100.1. The VM is shared and its CPU count varied between sessions: earlier releases in this file were measured in sessions where the VM reported **2 vCPUs and 3.9 GiB RAM** (and some v0.4.0 numbers on a 4-vCPU session), so compare ranges and the same-session v0.4.0/v0.5.0 pairs below, not single milliseconds from different sessions. Unless stated, each number is one run; ranges are three runs. Bench script: `scripts/bench-v05.sh`; core timings are in-process `Instant` values from `gouge batch` or one CLI invocation including process start, load and extraction. Saved files were written by the v0.5.0 release binary.

### Polypaint on the stone head (res 256, 750,576 triangles, 9,214 blocks)

Built: `gouge new --shape head --res 224` 1,308.5 ms; `remesh` 224 to 256 465.0 ms; `info` load 52.4 ms and extraction 257.2 ms, 25.7 MiB, saved file 20,473,313 bytes.

| Operation | Result | Time |
| --- | --- | --- |
| `paint` 4 points, radius 0.13, terracotta `#c94a35` | 284,680 cells, 370 colour blocks | 28.3 ms |
| `paint` 2 points, radius 0.10, blue `#2f6fae` | 75,189 cells, 153 colour blocks | 5.7 ms |
| `pick-color` at a painted point | `#a8887f`, painted = true (blended with the base) | included in batch |
| `group-paint` 3 points, radius 0.18, group 2 | 95,672 cells, 263 blocks | included in batch |
| `paint-fill --group 2 --color #7a4a9c` | 95,672 cells, 253 colour blocks | 4.5 ms |
| Painted head saved | 446 colour blocks, 182,971 painted cells, **28,176,613 bytes** (unpainted: 20,473,313 bytes) | load 49.2 ms, extraction 235.2 ms |
| `paint-clear` | removed 446 colour blocks | 2.0 ms |
| `paint-fill` whole surface `#d2b48c` | 4,717,568 cells, 9,214 colour blocks | 47.6 ms |

Colour blocks are sparse: only blocks that hold painted surface cells are stored. The painted head file grew by 7.70 MB because 446 of the 9,214 blocks carry RGB bytes and the header lists them.

### View modes (stone head, 1200 x 1200, supersample 2)

Each line is `gouge render --view MODE` as one CLI run including load and extraction (3 runs). `vertex_color` comes from the JSON report.

| View | Vertex colour | Render time (3 runs) | Extraction (3 runs) |
| --- | --- | --- | --- |
| `clay` | false | 448.9 / 292.2 / 282.2 ms | 268.9 / 290.3 / 236.6 ms |
| `painted` | true | 311.7 / 380.3 / 331.8 ms | 272.7 / 221.3 / 210.1 ms |
| `mask` | true | 290.2 / 402.8 / 334.6 ms | 258.4 / 253.7 / 293.2 ms |
| `polygroup` | true | 303.2 / 363.8 / 439.3 ms | 251.7 / 236.7 / 323.4 ms |

Vertex colour adds no measurable render cost at this size: the four ranges overlap. Every image is rendered by the same shader; the view only changes the per-vertex colours.

### Mask operations (batch, sphere res 256, 7,232 blocks)

One process, in-process timings. The v0.4.0 column is the same VM type and sphere from the v0.4.0 section.

| Operation | Result | v0.5.0 time | v0.4.0 time |
| --- | --- | --- | --- |
| `group_paint` (3 points, radius 0.18, group 2) | 156,853 cells, 376 blocks | 2.3 ms | 2.4 ms |
| `mask_group` group 2 | 156,853 protected cells, 374 blocks | 11.3 ms | 12.8 ms |
| `mask_grow` 1 step | 162,683 cells, 378 blocks | **81.7 ms** | 550.5 ms |
| `mask_grow` 1 step again | 168,531 cells, 389 blocks | **78.9 ms** | 550.5 ms |
| `mask_grow` 1 step again | 174,430 cells, 406 blocks | **117.1 ms** | 550.5 ms |
| `mask_grow` 1 step again | 180,280 cells, 431 blocks | **86.8 ms** | 550.5 ms |
| `mask_shrink` 1 step | 148,425 cells, 406 blocks | 22.7 ms | 120.2 ms |
| `mask_invert` | 3,554,359 cells, 7,203 blocks | 206.2 ms | 238.6 ms |
| `mask_group` group 2 with invert | 3,545,931 cells, 7,000 blocks | 132.1 ms | not measured |
| `mask_clear` | 0 blocks | 15.6 ms | 12.6 ms |
| `group_fill` | 3,702,784 cells, 7,232 blocks | 14.0 ms | 15.2 ms |
| Whole mask batch (all mask and group steps above, plus the sphere cavity check) | | 1,836.5 ms | not measured |

`grow_mask` now builds a local map of the blocks it touches instead of cloning and scanning the whole block map each step, so one step is 4.7 to 7.0 times faster than v0.4.0. Shrink benefits from the same local-map idea but was not the focus.

Cavity mask (`mask-cavity --threshold 1.0`, batch, three runs as CLI invocations):

| Input | Protected cells | Mask blocks | Time (3 runs) |
| --- | --- | --- | --- |
| Sphere, res 256 (142,708 triangles) | 351,630 | 5,003 | not timed separately (inside the batch run) |
| Stone head, res 256 (750,576 triangles) | 644,166 | 6,614 | 382.2 / 365.1 / 436.7 ms |

The cavity value is `-(sum of 6 neighbours - 6 f) * res * 0.5` in inverse world units at surface cells; higher thresholds protect only sharper concave creases. With `--invert` every other surface cell is masked.

### Insert mesh (sphere res 192 base: 346,956 triangles, 4,144 blocks)

Each line is one CLI invocation in the batch or directly (in-process timing where stated).

| Insert | Options | Result | Time |
| --- | --- | --- | --- |
| Cylinder starter | at (0.55,0,0), size 0.4, rotation (0,0,25), remesh join | 493,248 triangles, 6,203 blocks, join remesh res 192 (scale 0.369) | 4,706.2 ms |
| Cylinder starter | same, `--no-remesh` | 385,732 triangles, 5,768 blocks | 469.6 ms |
| Cone starter | at (0.6,0.2,0), size 0.35, `--mirror-x`, `--no-remesh` | 520,140 triangles, mirrored copy included | 450.8 ms |
| Saved OBJ cube (`cube.obj`) | at (0,0.55,0), size 0.35, remesh join | 695,216 triangles, 8,094 blocks | 7,453.8 ms |

The insert itself (voxelize the source on the active grid and min-union the fields) is fast at these sizes (0.45 to 0.47 s without remesh). The join remesh is the cost, and it drops masks, polygroups, colour and higher levels on the active level; the insert and the join remesh are separate undo steps.

### Subtools and split (sphere res 192 + cube res 128, batch)

| Operation | Result | v0.5.0 time | v0.4.0 time |
| --- | --- | --- | --- |
| `subtool_add` cube res 128 | 16.7 ms | 16.7 ms | 17.1 ms |
| `subtool_select` | 0.2 to 0.3 ms | 0.2 to 0.3 ms | 0.2 to 0.4 ms |
| `group_paint` on the sphere (3 points, group 3) | 38,567 cells | 0.5 ms | included in 2.4 ms paint |
| `subtool_split --group 3` | 6,572 new triangles, 340,384 remaining | **57,993.0 ms** | 84,299.5 ms |
| `subtool_merge` | resampled = true, 5,547 blocks | 461.7 ms | 515.7 ms |
| `subtool_duplicate` | 0.6 ms | 0.6 ms | 0.7 ms |
| Whole split batch | | 58,603.1 ms | not measured |

Split is still the slowest operation in the product: 58.0 s at res 192 (347k triangles) against 84.3 s in v0.4.0, a 1.45x improvement from parallel triangle voxelization (per-triangle block scatter) and scanning one band instead of two. The cut edge is still voxelized and blocky. Do not treat it as interactive.

### Remesh, quickstart and editor

| Item | v0.5.0 | v0.4.0 (same VM type) |
| --- | --- | --- |
| Sphere 600 to 800 v/unit remesh | 3,410.9 ms, 40,350 -> 71,095 blocks, 198.7 MiB | 4,102.1 ms (v0.3.0 in a 2-vCPU session: 3,791 ms) |
| Sphere 600 to 800 build, stroke and extraction around it | build 859.9 ms, 7-dab stroke 182.7 ms (1,049 blocks), extraction 828.6 ms | 2,462.3 ms extraction in a 2-vCPU session |
| Quickstart batch `new blob 128` + `info` | wall 63.4 ms, build 69.0 ms, file 5,332,799 bytes, load 7.0 ms, extraction 53.3 ms, 148,324 triangles | 131.6 ms |
| Editor screenshot 1440 x 900, painted view on the Paint tab (rounded head, 750,576 triangles in view) | 607.5 ms, 631,486-byte PNG | 1.26 s (`--demo stone`, 237,580 triangles in view) |

The remesh 600 to 800 change is within run variance on a shared VM; the code did not change. The editor screenshot time changes because the document and view differ (a painted res-256 head against the demo head at 144), so the two are not a like-for-like speedup.

### Not improved in v0.5.0

- **Low-level multires propagation.** Not touched; a base-level stroke with two higher levels took about 10 s on 2 vCPU in the v0.3.0 session and was not re-measured this session.
- **Split by polygroup and insert join remesh.** Both are faster than before or new, but both are still batch-speed operations (58.0 s and 4.7 to 7.5 s) at res 192; the split cut edge is blocky and the join remesh drops attributes on the active level.
- **Retopology, adaptive remesh density, high-resolution strokes on 10M+ triangles.** Unchanged from v0.4.0 and still bounded as stated in that section.

## v0.4.0 on the build VM (measured 2026-12-18)

Environment of this run (reported by the VM, not assumed): Linux 7.0.0-38-generic x86_64, AMD Ryzen 7 3800X (4 vCPUs visible), 7.9 GiB RAM, no display, Vulkan device `llvmpipe (LLVM 20.1.2, 256 bits) (Vulkan, Cpu)`, `gouge 0.4.0` release binary, rustc 1.100.1. The VM is shared, so repeats differ; ranges below are three runs unless stated. Earlier releases in this file were measured in sessions where the VM reported 2 vCPU and 3.9 GiB RAM; compare ranges and orders of magnitude, not single milliseconds.

### Retopology (`gouge retopo`)

Each run is one CLI invocation on a saved document (includes load and process start). `--out` writes the quad-dominant OBJ/PLY. Output is deterministic: every repeat gave the same counts and positions.

| Input | Target quads | Quads | Triangles | Quad % | Vertices | Mean surface distance | Max surface distance | Boundary edges | Retopo res | Extracted tris | Time (3 runs) |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Sphere, res 256 (142,708 tris) | 1000 | 894 | 212 | 80.8% | 1002 | 2.3e-5 | 4.6e-5 | 0 | 15 v/unit | 2124 | 6,615 / 7,389 / 5,920 ms |
| Sphere, res 256 | 4000 | 3580 | 840 | 81.0% | 4002 | 5e-6 | 2.3e-5 | 0 | 30 v/unit | 8604 | 1,804 / 1,946 / 2,507 ms |
| Stone head, res 256 (750,576 tris) | 2000 | 1487 | 1026 | 59.2% | 2004 | 2.5e-5 | 4.6e-5 | 0 | 19 v/unit | 6268 | 3,660 / 4,033 / 4,460 ms |
| Stone head, res 256 | 4000 | 3030 | 1940 | 61.0% | 4004 | 2.2e-5 | 4.6e-5 | 0 | 27 v/unit | 12,780 | 2,763 / 2,622 / 2,416 ms |
| Stone head, res 256, 2 guide strokes | 2000 | 1486 | 1028 | 59.1% | 2004 | 2.5e-5 | 4.6e-5 | 0 | 19 v/unit | 6268 | 3,993 ms (1 run) |

Surface distance is measured from retopo vertices to the active level's zero level set in world units (1 unit = 100 mm). Quad share is clearly lower on the detailed stone head than on a sphere. Retopology is a batch tool at these sizes on CPU, not interactive. The stone head itself: built at 224 v/unit in 1,541 ms; stone strokes; remesh to 256 in 826 ms; `info` load 51.0 ms and extraction 175.6 ms, 750,576 triangles, 375,290 vertices, 9,214 active blocks, 25.7 MiB, saved file 20,473,301 bytes.

### Polygroups and mask operations (batch, sphere res 256, 7,232 blocks)

One process, in-process `Instant` timings:

| Operation | Result | Time |
| --- | --- | --- |
| `group_paint` (3 points, radius 0.18, group 2) | 156,853 cells, 376 blocks | 2.4 ms |
| `mask_group` group 2 | 156,853 protected cells, 374 mask blocks | 12.8 ms |
| `mask_grow` 1 step | 162,683 cells, 378 blocks | 550.5 ms |
| `mask_grow` 4 steps | 186,169 cells, 455 blocks | 2,738.7 ms |
| `mask_shrink` 1 step | 153,446 cells, 423 blocks | 120.2 ms |
| `mask_invert` | 3,549,338 cells, 7,201 blocks | 238.6 ms |
| `mask_group` group 2, invert | 3,545,931 cells, 7,000 blocks | 123.7 ms |
| `mask_clear` | 0 cells, 0 blocks | 12.6 ms |
| `group_fill` (seed on surface, group 1) | 3,702,784 cells, 7,232 blocks | 15.2 ms |
| `mask_group` group 1 | 3,702,784 cells, 7,232 blocks | 122.3 ms |
| `mask_invert` (after full mask) | 0 cells | 133.3 ms |
| `mask_clear` | 0 cells | 9.2 ms |

Grow and shrink walk the whole active band cell set per step, so they cost roughly 0.12 to 0.7 s per step at res 256. `group_clear` changed 7,232 blocks in one batch step.

### Subtools (batch: sphere res 192, 4,144 blocks + cube res 128)

| Operation | Result | Time |
| --- | --- | --- |
| `subtool_add` cube res 128 (`block`) | active 1, 17.1 ms | 17.1 ms |
| `subtool_select` 0 and 1 | res 192 and 128 | 0.2 to 0.4 ms |
| `group_paint` on sphere | 38,567 cells, 106 blocks | 1.2 ms |
| `subtool_split` group 3 | 6,572 new triangles, 340,384 remaining, 3 subtools | 84,299.5 ms |
| `subtool_merge` `block` into base | source resampled (128 to 192), 5,555 blocks, 2 subtools | 515.7 ms |
| `subtool_duplicate` / `rename` / `visible` / `remove` | 3, then 2 subtools | 0.7 ms (duplicate) |

Split took 84.3 s because it voxelizes two triangle soups (347k triangles at res 192) on CPU. Merging a differently resolved subtool took 0.52 s. Saving the 256 v/unit stone head with an added 64 v/unit sphere subtool gave a 28,458,433-byte file; loading and `info` took 36.7 ms load and 24.8 ms extraction. `subtool-select` is effectively free (0.2 to 0.4 ms).

### Other measured v0.4.0 numbers

- Quickstart batch (`new` blob 128 + `info`): 131.6 ms total; 148,324 triangles, 74,164 vertices, 1,821 blocks, 5.1 MiB; saved file 5,332,796 bytes; `info` load 51 ms and extraction 109 to 176 ms in separate CLI runs.
- Remesh 600 to 800 v/unit on a sphere with one draw stroke (batch): sphere build, stroke 345.4 ms (1,049 blocks), remesh 4,102.1 ms (71,095 active blocks), batch total 5,316.8 ms.
- Render with `--wireframe` on the 2500-quad retopology of the stone head (5,000 faces, 1200 x 1200, supersample 2): `render_ms` 682.5 ms, shared with the 750,576-triangle head render. Render of the 148,324-triangle blob at 64 x 64, supersample 1: 240.6 ms. Adapter: `llvmpipe (LLVM 20.1.2, 256 bits) (Vulkan, Cpu)`.
- Editor headless screenshot (`gouge-editor --screenshot`, 1440 x 900, `--demo stone`): 1.26 s wall.

### v0.3.0 against v0.4.0

Same VM type and llvmpipe; v0.3.0 numbers are the recorded ones from the previous section.

| Scenario | v0.3.0 | v0.4.0 |
| --- | --- | --- |
| Remesh 600 to 800 v/unit (sphere, one stroke) | 3.79 s | 4.10 s (+8%) |
| Editor screenshot 1440 x 900 (`--demo stone`) | 1.55 s | 1.26 s |
| Quickstart batch (new blob 128 + info) | 0.96 s | 0.13 s |
| Saved res 256 stone head | not recorded separately | 20,473,301 bytes |
| Saved res 1200 sphere after stroke | 491,628,964 bytes | v3 adds mask and group bytes per block; not re-run at res 1200 in this session |

The remesh difference is within the VM's run-to-run variation and the extra mask/group handling of format v3. Files grow slightly because version 3 always writes mask and group bytes for each block. Format v3, polygroups and subtools add no cost to a single-subtool brush stroke or to `info` extraction beyond the stored bytes.

### v0.4.0 limits

- **Retopology is quad-dominant, not loop-based.** 59% to 61% of faces were quads on the detailed stone head and 81% on a sphere; the rest are triangles. Guides and curvature steer density only.
- **Retopology is slow on CPU at these resolutions.** 1.8 to 7.4 s per call on the VM; see the table.
- **Split by polygroup is slow.** 84.3 s at res 192 on 347k triangles; cut edges are voxelized and blocky.
- **Grow and shrink are per-step whole-band passes.** 0.12 to 0.7 s per step at res 256.
- **Old limits stay open:** adaptive remesh density is not built; low-level multires propagation is slow; windowed interaction, native dialogs on a live desktop, hardware GPU timings and the macOS/Windows binaries are unverified on the VM.

## Machine

| Item | Value |
| --- | --- |
| Host | Freebuff cloud VM |
| CPU | 2 vCPU (x86_64), shared, in v0.1.0 to v0.3.0 and v1.1.0 sessions; **4 vCPU of an AMD Ryzen 7 3800X** in the v0.4.0, v0.5.0 and v1.0.0 sessions |
| Memory | 3.9 GiB RAM in v0.1.0 to v0.3.0 and v1.1.0 sessions; **7,936 MiB (7.9 GiB)** in the v0.4.0, v0.5.0 and v1.0.0 sessions |
| Disk | 7.8 GiB workspace volume |
| OS | Linux 7.0.0-38-generic x86_64 |
| Display | None (headless; no X11 or Wayland server) |
| GPU | None; Vulkan runs on Mesa lavapipe |
| Vulkan device | `llvmpipe (LLVM 20.1.2, 256 bits) (Vulkan, Cpu)` |
| Toolchain | rustc 1.100.1, cargo 1.100.1 |
| Build | `cargo build --release --locked -p gouge-cli -p gouge-app`, release profile: opt-level 3, thin LTO, `codegen-units = 16`, debug info off |

Mesa lavapipe was installed from Ubuntu noble packages unpacked under the home folder (no apt in the VM) and selected through `VK_ICD_FILENAMES`. All timings are single-run wall-clock or in-process `Instant` measurements on an otherwise idle VM. The VM is shared, so repeat runs differ by up to about 25% (see the ranges below). Treat the numbers as orders of magnitude, not benchmarks.

The v0.1.0 and v0.2.0 numbers come from the earlier releases built in separate worktrees on the same VM in earlier sessions. The v0.3.0 numbers were measured in a new session on the same VM type (same OS, 2 vCPU, 3.9 GiB RAM, same llvmpipe); the shared VM varies, so compare ranges, not single milliseconds. The VM resource report changed between sessions: earlier sessions reported 2 vCPU and 3.9 GiB RAM, while the v0.4.0 and v0.5.0 sessions reported 4 vCPU (AMD Ryzen 7 3800X) and 7.9 GiB RAM with the same OS and llvmpipe device. Thread counts that use "all cores" therefore differ between those groups, and comparisons across them are ranges only.

## Method

- **Wall time**: bash `time` around one CLI invocation.
- **Peak memory**: `peak_memory_bytes` from `--json`, read from `/proc/self/status` `VmHWM` (the kernel's high-water mark of resident memory for that process). This is Linux-only; on other systems the field is absent.
- **Volume memory**: sum of active block samples and mask blocks, reported as `volume.memory_bytes`. It does not include the extracted mesh or history.
- **Timings inside JSON**: `build_ms` (shape to volume), `load_ms` (read `.gouge`), `extraction_ms` (dual contouring), `render_ms` (GPU submit plus readback and PNG encode), stroke `ms` (dabs and history capture plus redo bookkeeping; it does not include mesh extraction or file I/O), remesh `ms` (resampling and smoothing).
- **Triangle count**: number of triangles in the extracted mesh (`triangles`), counted from the index buffer.
- **Threads**: v0.2.0 and later use one worker per available core (2 in the early sessions, 4 in the v0.4.0 and v0.5.0 sessions) unless `--threads N` or `GOUGE_THREADS` says otherwise. v0.1.0 is single-threaded.

## What changed between v0.1.0 and v0.2.0

v0.2.0 changes speed and memory, not the file format (`version 1`) and not the brush math. Three measured differences in output are expected and explained here:

1. **`blocks_changed` is smaller.** v0.1.0 wrote back every block inside a dab's reach and counted all of them. v0.2.0 skips a block whose samples did not change, so the same stroke reports only the blocks it really changed (25,269 instead of 76,699 for the test stroke below). The field values are the same.
2. **A solid-column bug in v0.1.0 is fixed (D-27).** In v0.1.0 `solid_add` cut an existing solid z-range short when it was given a z that was already inside it. At high resolution a dab reaches interior blocks that are already solid; v0.1.0 rewrote those blocks and corrupted their solid ranges, which left holes in the interior and extra surface triangles. v0.2.0 skips unchanged solid blocks and makes `solid_add` idempotent. Because of this, results that touch solid interior blocks at high resolution differ from v0.1.0:
   - sphere res 1200 after the test stroke: **13,701,380** triangles in v0.2.0 (v0.1.0: 13,939,780), saved file 491,628,934 bytes (v0.1.0: 496,931,845 bytes);
   - stone head res 224 after `stone.json`: **574,696** triangles in v0.2.0 (v0.1.0: 579,740), remesh 256: **750,576** triangles (v0.1.0: 757,472).
   The v0.1.0 golden hashes for the small reference scenes do not hit this path and still match in v0.2.0 (`crates/gouge-core/tests/golden.rs`, `crates/gouge-mesh/tests/golden.rs`).
3. **New documents differ in one header byte string.** The header records the writer version (`0.1.0` or `0.2.0`), so the `.gouge` bytes of a fresh document differ between the two binaries only there. The same document converted to bytes by v0.2.0 with 1, 2 or 4 threads is byte-identical.

## v0.2.0 against v0.3.0

Same machine, same commands, release binaries. v0.3.0 adds multires, remesh polish options, decimation and quad output; the single-level field math and golden hashes did not change.

| Scenario | v0.2.0 | v0.3.0 |
| --- | --- | --- |
| Sphere res 1200, `info` after the test stroke: load / extraction | 634.5–749.8 ms / 5,593.0 ms (fresh document: 5,036.1–6,188.8 ms) | 963.3 ms / 3,544.2 ms (13,701,380 triangles, 480.0 MiB) |
| Sphere res 1200, draw stroke | 5,257.4–5,719.7 ms, 25,269 blocks changed, undo entry 18,948,696 B | 3,973.1 ms, 25,269 blocks changed, undo entry 18,948,696 B |
| Undo / redo of that stroke | 11.2 ms / 5,570.2 ms | 20.5 ms / 3,657.4 ms |
| Batch (new, stroke, info, undo, info, redo, info, save) wall time | 30.0 s | 29.5 s |
| Saved file after the stroke | 491,628,934 B | 491,628,964 B (+30 bytes: version 2 header) |
| Remesh sphere 600 to 800 | 5,830.7 ms, extraction 2,462.3 ms | 3,790.5 ms, extraction 1,770.7 ms, 6,031,260 triangles |
| `gouge batch examples/batch/stone-head.json` | 5.3 s, 750,576 triangles | 4,965.8 ms, 750,576 triangles |
| `gouge batch examples/batch/quickstart.json` | 0.83 s | 0.961 s |
| Editor `--demo stone --screenshot` 1440 x 900 | about 1.4 s | 1,554 ms |
| Showcase remesh 64 to 250 v/unit, one smoothing pass, 727,296 triangles | 1,462.0 ms | 968.2 ms (plain), 11,897.1 ms (`--project`) |

The single-level paths perform at the same level as v0.2.0; the run-to-run spread on the shared VM is larger than any difference. The extra 30 bytes in the saved file are the version 2 header fields.

## Multires

Head shape, `gouge new --shape head --res 64`, then `gouge subdivide` twice:

| Level | Resolution | Active blocks | Memory | Subdivide time | Saved file |
| --- | --- | --- | --- | --- | --- |
| 0 (base) | 64 v/unit | 582 | 1.6 MiB | — | — |
| 1 | 128 v/unit | 2,290 | 6.4 MiB | 142.4 ms | 8,410,032 B |
| 2 | 256 v/unit | 9,146 | 25.6 MiB | 427.9 ms | 35,211,718 B |

- Loading the 3-level file: 63.9 ms; extraction of level 2 (745,452 triangles): 221.2 ms.
- Stone strokes at level 2 (`examples/strokes/stone.json`, 240 dabs, 11 paths): 2,396 blocks changed, 751,390 triangles, history entry 5.4 MiB, 1,322 ms wall including load and save; saved file 36,391,001 B.
- Control, same strokes at level 0 as a single-level document: 190 blocks changed, 47,800 triangles, 119 ms wall.
- Low-level stroke with two higher levels: `set-level 0`, then a 4-dab inflate on the base. 77 base blocks changed; propagation touched the higher levels (level 1: 2,290 to 2,309 blocks; level 2: 9,146 to 9,660 blocks); 9,949.9 ms in the brush JSON (9,086.3 ms in the showcase run), history 2.7 MiB, saved file 36,827,072 B, reload 74.1 ms. The base is 64 v/unit, so the propagated band is large.
- Memory is the sum of the levels: 1.6 + 6.4 + 25.6 = 33.6 MiB for the 3-level head. Each level shares unchanged block arrays with its parent, which is why the file (35.2 MB) and memory follow the top level more closely than three separate sculpts would.

## Remesh polish

Head 64 v/unit with the stone strokes, `gouge remesh --voxel-size-mm 0.4 --smooth 1` (250 v/unit):

| Options | Remesh time | New active blocks | Triangles | Saved file |
| --- | --- | --- | --- | --- |
| plain | 924.9–968.2 ms | 8,928 | 727,296 | 26,160,881 B |
| `--snap-grid` | 997.6 ms | 8,928 | 727,296 | 26,160,881 B |
| `--project` | 11,897.1–13,979.3 ms | 8,600 | 727,272 | 25,201,090 B |
| `--snap-grid --project` | 13,125.6 ms | 8,600 | 727,272 | none measured |

Head 224 v/unit with the stone strokes, `gouge remesh --voxel-size-mm 0.4` with no smoothing: plain 699.4 ms (8,904 blocks, 715,596 triangles); `--project` 3,849.4 ms (8,894 blocks, 715,580 triangles), 5.5 times slower.

- **Snap grid** costs nothing. The origin moves to a whole new voxel and the shape moves by at most half a new voxel per axis. Starter shapes already have origin 0 and res 250 is a whole number of blocks, so the showcase numbers are unchanged; it matters for imported meshes with offset origins. A unit test checks the snapped origin and the half-voxel bound.
- **Project** costs up to 4 Newton steps, each with a gradient evaluation over 8 corner samples, for every new grid point in the band. On the smoothed 64-to-250 remesh it is 12 to 15 times slower; without smoothing it is 5.5 times slower. Accuracy gain is small: on a lumpy sphere remeshed 96 to 40, the distance from new zero-crossings to the old surface was 9.28e-5 world units plain and 9.27e-5 projected (test `projection_is_deterministic_and_accurate`). The test also checks that the two results differ in bytes and that repeated runs are identical. The two showcase renders (`remesh-project-plain.png`, `remesh-project-projected.png`) look almost identical for the same reason.
- **Fill holes** flood-fills Empty blocks from the padded border of the block bounding box and marks enclosed components of at most 64 blocks (`--hole-limit`) solid. `holes_filled` was 0 on the stone head and all showcase remeshes; the smooth field has no sealed block cavities. Unit tests fill a sealed cavity with a small limit and leave one that exceeds the limit open; holes smaller than one block (8 voxels) are not detected. Cost is one pass over the bounding box.
- **Adaptive density is not implemented.** One resolution per level is assumed by the block grid, the resampler and dual contouring. See D-30.

## Decimation and quad-dominant export

Stone head at 224 v/unit after `examples/strokes/stone.json` (574,696 triangles, 287,350 vertices), release binary, 2 threads. Write time is after extraction (extraction itself stayed at 168 to 284 ms):

| Export | Triangles written | Faces as quads | File size | Write time |
| --- | --- | --- | --- | --- |
| OBJ plain | 574,696 | — | 42,649,408 B | 262.8 ms |
| PLY plain | 574,696 | — | 14,367,713 B | 14.9 ms |
| OBJ `--decimate 0.5` | 287,348 | — | 20,639,844 B | 2,866.4 ms |
| OBJ `--decimate 0.25` | 143,674 | — | 9,994,190 B | 4,898.2 ms |
| OBJ `--decimate 0.1` | 57,470 | — | 3,916,198 B | 5,274.6 ms |
| STL `--decimate 0.25` | 143,674 | — | 7,183,784 B | 4,262.4 ms |
| OBJ `--quads` | 574,696 | 271,245 of 303,451 faces (89%) | 34,388,442 B | 1,094.9 ms |
| PLY `--quads` | 574,696 | 271,245 of 303,451 faces (89%) | 11,926,508 B | 844.8 ms |
| OBJ `--decimate 0.25 --quads` | 143,674 | 60,599 of 83,075 faces (73%) | 8,334,611 B | 4,472.1 ms |

- The decimated OBJ at 0.25 has 143,674 triangles, 25% of the original, and 10.0 MB against 42.6 MB (77% smaller). The cost is time: QEM edge collapse took 4.9 s on this 574k-triangle mesh on 2 vCPU, against 0.26 s to write the plain OBJ.
- Quad-dominant output writes 4-index faces for paired triangles and 3-index faces for the rest; it does not change the triangle count, only the face count and file size. It is partial output: 89% of faces were quads on the undecimated mesh, 73% after `--decimate 0.25`. STL with `--quads` fails with a clear error.
- Error bound (test `decimate_closed_sphere_keeps_shape_and_is_deterministic`): a res 32 sphere decimated to 25% stays closed (every edge shared by two faces), keeps its signed volume within 1%, and every new vertex lies within 2.5 mean original edge lengths of an original vertex (about 2.4 voxels at res 32). The result is deterministic and identical across two runs. On an open mesh (a sphere with its cap removed, decimated to 50%), the boundary edge count does not grow and every boundary vertex stays within one original boundary edge length of the original boundary.

## The 10M+ triangle proof

### Build the document

```bash
gouge new /tmp/gt/big.gouge --shape sphere --res 1200 --name "Ten million sphere" --force
```

Output: `file_bytes 469,039,324`, `blocks 159,968 active, 1,688,192 solid`, `volume_memory_bytes 480,796,672 (458.5 MiB)`. `build_ms`: 3,528.1 on the first (cold) run in v0.2.0 and 1,109.5 on a warm second run; v0.1.0 measured 3,287.7 ms. The file size and content are the same as v0.1.0.

### Measure it

| Metric | v0.1.0 (1 thread) | v0.2.0 (2 threads) | v0.2.0 (`--threads 1`) |
| --- | --- | --- | --- |
| Triangles | 13,570,716 | 13,570,716 | 13,570,716 |
| Vertices | 6,785,360 | 6,785,360 | 6,785,360 |
| Load time | 718.8 ms | 634.5–749.8 ms | 686.7 ms |
| Extraction time (dual contouring, normals) | 9,417.9 ms (9,268.2 in the v0.1.0 report) | **5,036.1–6,188.8 ms** | 10,071.4–11,336.0 ms |
| Peak RSS (`VmHWM`) | 951,840,768 B (907.7 MiB) | 1,012,912,128–1,089,335,296 B (965.9–1,038.9 MiB) | 1,054–1,084 MB |
| Wall time for `info` | 10.2 s | **5.8–7.1 s** | 12.2 s |

Extraction is about **1.7 to 1.9 times faster** with 2 threads than with 1 thread, and v0.2.0 with one thread matches v0.1.0, which confirms the work itself did not change. Peak memory rises by about 60 to 130 MiB because each worker thread holds its own mesh chunk before the chunks are joined in order.

### Sculpt on top of it

```bash
gouge brush /tmp/gt/big.gouge --brush draw \
  --points "0.10,0.30,0.38;0.22,0.24,0.36;0.30,0.10,0.33" \
  --radius 0.12 --strength 0.8 --json
```

| Metric | v0.1.0 | v0.2.0 (2 threads) | v0.2.0 (`--threads 1`) |
| --- | --- | --- | --- |
| Dabs | 11 | 11 | 11 |
| Blocks changed | 76,699 (target blocks written) | **25,269** (blocks whose samples changed) | 25,269 |
| Stroke time (field edits + undo capture) | 13,713.6 ms (13,314.3 in the v0.1.0 report) | **5,257.4–5,719.7 ms** | 9,553.4 ms |
| Undo entry size | full before and after block snapshots, about 470 MB | **18,948,696 B (18.1 MiB)** | 18,948,696 B |
| Triangles after the stroke | 13,939,780 (includes the solid-column bug) | 13,701,380 | 13,701,380 |
| Extraction time | 9,811.3 ms | 5,593.0 ms | not measured |
| Saved file size | 496,931,845 B | 491,628,934 B | same, byte-identical to 2 threads |
| Wall time for the command | 25.2 s | 12.4 s | not measured |

The stroke is about **2.4 to 2.6 times faster** on 2 threads and the undo entry is **26 times smaller** than the v0.1.0 snapshot pair. A 1-thread v0.2.0 run saves a file byte-identical to the 2-thread run.

### Undo and redo it

Batch script: new sphere 1200, the same draw stroke, `info`, `undo`, `info`, `redo`, `info` in one process (`gouge batch`):

| Step | v0.2.0 (2 threads) |
| --- | --- |
| Stroke | 5,719.7 ms, history 18,948,696 bytes |
| `info` after stroke | 13,701,380 triangles, 167,685 active blocks, 480.0 MiB volume |
| **Undo** | **11.2 ms** (restore 6,498 changed blocks from shared snapshots) |
| `info` after undo | 13,570,716 triangles, 159,968 active blocks, 458.5 MiB volume (the original document) |
| **Redo** | **5,570.2 ms** (restore the before blocks and replay the 11 dabs) |
| `info` after redo | 13,701,380 triangles, 167,685 active blocks, 480.0 MiB volume (identical to after the stroke) |
| Whole batch | 30.0 s (includes three mesh extractions) |

Undo is effectively free at 11.2 ms. Redo replays the dabs, so it costs about one stroke, which is the trade for halving the stored data and keeping redo exact. In v0.1.0 undo restored the copied after blocks but had to keep both sides of the stroke in memory.

### Render it

The v0.2.0 showcase render (`gouge batch` step in `scripts/build-showcase.sh`) rendered the 13,701,380-triangle sphere at 1024 x 1024 on `llvmpipe (LLVM 20.1.2, 256 bits) (Vulkan, Cpu)` and wrote `assets/showcase/ten-million.png` (391,966 bytes). The v0.1.0 render timing of 2.07 s for the same mesh at 1024 x 1024 still applies: the renderer did not change.

## Remesh

### Sphere 600 to 800 voxels per unit (40,184 to 70,912 active blocks, 3,392,124 to 6,031,260 triangles)

| Run | Remesh time | Extraction after | History entry |
| --- | --- | --- | --- |
| v0.1.0 | 9,489.8 ms | 3,990.6 ms | full volume clone |
| v0.2.0, 2 threads, no smoothing | **5,830.7 ms** | **2,462.3 ms** | 118,988,640 B (113.5 MiB) |
| v0.2.0, 2 threads, `--voxel-size-mm 0.125 --smooth 2` | 16,875.1 ms | 2,505.1 ms | 118,988,640 B |

Resampling is **1.6 times faster** on 2 threads. Two smoothing passes over a 70,912-block band add about 11 s on this CPU, so smoothing is the expensive part; use it for a final clean-up, not in a loop. The remesh history entry is one `Arc<Volume>` of the volume before the remesh (the user's own memory), not a copy.

### Sphere 1200 to 1000 voxels per unit (167,685 to 336,556 active blocks, volume memory 981,397,296 B)

| Run | Result |
| --- | --- |
| v0.1.0 | Killed by the kernel (out of memory) after 36.5 s at the VM's 3.9 GiB RAM limit |
| v0.2.0, 2 threads, no smoothing | **20,996.7 ms**, 336,556 new active blocks, 9,514,272 triangles |

This is the fast path on a large volume: v0.2.0 completes a remesh that ran out of memory in v0.1.0 on the same VM (shared blocks mean the old volume is kept by reference and the resample no longer holds two full copies of every array).

## Showcase pipeline

`gouge batch examples/batch/stone-head.json` on the same VM:

| Step | v0.1.0 | v0.2.0 (2 threads) |
| --- | --- | --- |
| New `head` at 224 voxels per unit | 6,988 active blocks, 19.5 MiB | 6,988 active blocks, 19.5 MiB |
| 11 stroke paths from `examples/strokes/stone.json` | 2,868 blocks written, 1,854.2 ms | 1,420 blocks changed, 655.7 ms |
| `info` after strokes | 579,740 triangles | 574,696 triangles, 287,350 vertices |
| Remesh 224 to 256 (`smooth 0`) | 9,256 active blocks, 1,589.3 ms (1,398.5 ms in the v0.1.0 report) | 9,214 active blocks, 742.0–953.8 ms, history 24,593,752 B |
| Save | 27,125,297 bytes | 27,002,427 bytes (25.8 MiB) |
| Final mesh | 757,472 triangles | 750,576 triangles |
| Whole batch | 8.0 s | **5.3 s** |

`gouge batch examples/batch/quickstart.json` (sphere 96, three strokes, remesh 128, OBJ, PLY, PNG 640 x 640): **0.83 s** total (v0.1.0: 1.1 s), 158,036 triangles after remesh, render 211.5 ms on llvmpipe.

Showcase remesh close-up (in `scripts/build-showcase.sh`): head at 64 voxels per unit with the stone strokes, 47,800 triangles; `gouge remesh --voxel-size-mm 0.4 --smooth 1` -> 250 voxels per unit in 1,462.0 ms; 727,296 triangles. Images: `assets/showcase/remesh-before.png` and `assets/showcase/remesh-after.png` at the same camera.

The editor demo screenshot (`gouge-editor --screenshot assets/showcase/editor.png --demo stone --width 1440 --height 900`) takes about 1.4 s with the release binary: it builds a 144-voxel head, applies the 11 stroke paths, extracts 237,580 triangles and renders the full UI offscreen on llvmpipe.

## Scaling

Measured points on the same VM (release build unless noted):

| Shape and resolution | Triangles | Volume memory | Extraction | Peak RSS |
| --- | --- | --- | --- | --- |
| Sphere, res 400 (debug build, v0.1.0) | 1,507,308 | 51.4 MB | 12.2 s | 106 MiB |
| Sphere, res 600, v0.1.0 | 3,392,124 | 113.5 MiB | 2.28 s | 242 MB |
| Sphere, res 600, v0.2.0 (2 threads) | 3,392,124 | 113.5 MiB | 1.30 s | 254 MB |
| Sphere, res 1200, v0.1.0 | 13,570,716 | 458.5 MiB | 9.42 s | 907.7 MiB |
| Sphere, res 1200, v0.2.0 (2 threads) | 13,570,716 | 458.5 MiB | 5.04–6.19 s | 1,038.9 MiB |

Triangle count grows with the square of the resolution for a closed surface. Volume memory also grows with the square of the resolution, because the active band is a shell. Time for extraction and field edits grows the same way.

## Limits

- **Live sculpt speed at 10M+ triangles is better but not instant.** On 2 vCPU a 25,269-block stroke at res 1200 takes about 5.3 s and extraction of the 13.7 million triangle mesh about 5.6 s in the background, so the editor stays responsive but the mesh updates several seconds after a stroke. The comfortable live range on this CPU is a few hundred thousand triangles (the 144-voxel head is 237,580 triangles). More cores should help: extraction and field edits scale roughly with the thread count up to the number of blocks, but only 2 vCPU were measured.
- **Redo replays dabs.** Redo of a large stroke costs about one stroke (5.6 s at res 1200), while undo costs milliseconds. Memory for the entry is 18.1 MiB instead of about 470 MB.
- **No GPU numbers.** Hardware GPU render and extraction timings were not measured. The wgpu renderer compiles and runs, but only on llvmpipe here.
- **Smoothing is costly.** Each smoothing pass walks every active block with its 6 neighbours; 2 passes on 70,912 blocks added 11 s at res 800 on this CPU.
- **Old v0.1.0 documents still open.** The format is still version 1. A document saved by v0.1.0 opens in v0.2.0 (tested). It carries whatever solid-column damage v0.1.0 wrote; remeshing it rebuilds the solid columns.
- **Disk use.** A 1200-voxel document is 447 MiB on disk and a stroke-save is about 469 MiB. Batch workflows that save after every stroke need room for that.
- **Peak RSS includes the mesh and the GPU staging buffers.** Rendering the 13.7 million triangle mesh peaked at 1.66 GiB in v0.1.0 even though the volume is 458.5 MiB.
- **Timings vary.** The VM is shared and 2 vCPU; rerun the commands above to get numbers for your own machine.
- **Multires memory is the sum of levels and base-level strokes are slow.** A 3-level head (64, 128, 256 v/unit) uses 33.6 MiB of volume memory. A low-level stroke propagates to every higher level: a 4-dab stroke on the base took 9.1 to 10.1 s on 2 vCPU. Stroke at the top level instead when the change is fine, and at the base level only when the low form really changes; a faster propagation pass is future work.
- **Remesh `--project` is expensive and its measured gain is small.** 5.5 times a plain remesh without smoothing and 12 to 15 times with one smoothing pass, for a 9.28e-5 to 9.27e-5 world-unit surface distance change on the test sphere. Use it when a distance-like field near the surface matters more than time.
- **Adaptive density is not in v0.3.0 or v0.4.0.** There is one voxel size per level. The roadmap keeps it for a later release.
- **Quad-dominant output is partial.** 73% to 89% of faces became quads in the measurements; the remaining faces are triangles. STL stays all triangles.
- **Decimation takes seconds on a half-million-triangle mesh.** 4.9 s for `--decimate 0.25` on 574,696 triangles on 2 vCPU, while plain OBJ writing takes 0.26 s. Decimate for delivery, not in an interactive loop.
- **A remesh removes higher multires levels.** The undo entry keeps them, so undo restores the stack in-process; the saved file after a remesh has one level.
- **Old documents open.** Version 1 files load as one-level documents, version 2 files load their level stack, and both save as version 3. Version 3 files need v0.4.0 or later.

## v1.7.0: cage bake, smoothed tangents, lasso selection, seams and UV sets, turntable, multi-scale maps

Measured 2026-12-23 with release binaries on the build VM: **Linux 7.0.0-38-generic x86_64, AMD Ryzen 7 3800X 8-Core Processor, 4 vCPUs visible, 15,988 MiB RAM (15.6 GiB), llvmpipe LLVM 20.1.2** where rendering is involved (CPU/software numbers, not a hardware GPU). Script: `scripts/bench-v17.sh`. Every measured operation ran **3 times**; the table lists the median CLI call time (the three runs are in the script output; the whole call includes process start, document load and save where the command saves). Default threads = 4.

### Lasso and soft selection

Head, res 48: 13,116 vertices, 26,228 triangles, 338 active blocks. Closed world loop on the front, 8 points.

| Operation | Median CLI call | Runs | Result |
| --- | --- | --- | --- |
| Lasso replace, feather 0 | 10.35 ms | 10.35 / 15.66 / 7.41 | action `lasso` |
| Lasso replace, feather 0.05 | 10.76 ms | 10.76 / 14.06 / 7.75 | selected 14,142 cells, full 7,751, partial 6,391 |
| Lasso add | 7.41 ms | 7.41 / 7.36 / 11.90 | selected grows |
| Lasso subtract | 9.27 ms | 7.56 / 10.20 / 9.27 | selected shrinks |
| Select all | 7.38 ms | 6.76 / 7.38 / 9.21 | 173,056 cells in the surface band, 338 blocks |
| Selection to mask | 9.78 ms | 9.18 / 9.78 / 11.80 | protected 173,056 cells after select all |
| Mask to selection | 8.63 ms | 8.63 / 10.19 / 7.57 | 173,056 cells copied back |

`band` counts every cell of the 8 x 8 x 8 surface cube in active blocks (338 x 512 = 173,056), the same set `mask_all` protects; the lasso itself selects only cells inside its fitted plane loop.

### Painted seams and UV sets

Head, res 48, unwrapped at the same resolution. Painted seam ring: 24 world points around the equator, snapped, radius 0.02.

| Operation | Median CLI call | Runs | Result |
| --- | --- | --- | --- |
| `seam --points ring --radius 0.02` | 28.95 ms | 28.95 / 27.39 / 45.00 | 778 edges, 15.108 units of seam |
| `unwrap --no-seams` | 479.63 ms | 486.77 / 461.92 / 479.63 | 33 islands, mean distortion 0.0140, density 371.0 px/unit |
| `unwrap` with the painted ring | 601.35 ms | 594.65 / 601.35 / 615.31 | 448 islands, mean distortion 0.0116, density 329.9 px/unit, 778 painted seams used |
| `unwrap --add-set` | 628.35 ms | 628.35 / 662.50 / 584.63 | new set kept, active index advances |
| `uv --list` | 8.69 ms | 8.69 / 9.69 / 7.22 | lists sets with active flag |

A 0.02-unit pen radius still covers a band of mesh edges: the 778 painted edges cut the dense res-48 mesh into 448 small charts. Distortion is slightly lower than the automatic unwrap, the atlas density is lower and the island count is much higher. Raise or lower `--radius` to trade a thin seam line against the number of cut charts.

### Cage high-to-low bake

Head, res 24 low level: 3,264 vertices, 6,524 triangles, 2 levels (high level res 48). Two draw strokes were applied on the high level before stepping back to level 0. Unwrapped at the low level (114 islands with the painted ring). 256 x 256 px, PNG 8-bit.

| Operation | Median CLI call | Runs | Result |
| --- | --- | --- | --- |
| Cage bake normal, ao, curvature, envelope 0.05 | 274.21 ms | 264.11 / 274.21 / 288.53 | coverage 0.460, high `level 1 (res 48)`; normal 39,705 B, ao 15,618 B, curvature 25,390 B |
| Cage bake, envelope 0.12 | 256.83 ms | 249.54 / 256.83 / 263.14 | coverage 0.460 |
| Cage bake normal only from a high OBJ mesh | 54.44 ms | 54.44 / 53.79 / 62.58 | coverage 0.460, high `mesh`; normal 27,905 B |

Coverage 0.460 matches the share of the 256 x 256 atlas covered by the low mesh's UV islands. In the showcase run (head res 24 / 48, 512 px, envelope 0.08) the cage bake took 1,292.4 ms of bake time for three maps at 55.7% coverage, against 2,296.0 ms for the five-map field resample.

### Multi-scale and selective UV bake

Head, res 48, 256 x 256 px, soft lasso on the front (feather 0.08). The layout is read once per call.

| Bake | Median CLI call | Runs | Result |
| --- | --- | --- | --- |
| normal, ao, curvature | 387.01 ms | 413.55 / 387.01 / 324.38 | normal 34,528 B, ao 13,125 B, curvature 24,154 B |
| ao_wide, curvature_wide | 375.68 ms | 353.55 / 375.68 / 433.63 | ao_wide 13,267 B, curvature_wide 18,244 B |
| normal, ao, curvature, ao_wide, curvature_wide | 723.58 ms | 670.92 / 770.08 / 723.58 | five files |
| all 8 maps | 869.09 ms | 931.72 / 822.81 / 869.09 | eight files (adds cavity, thickness, color) |
| Selective: normal, ao, curvature, ao_wide, curvature_wide (`--select`) | 685.83 ms | 706.82 / 685.83 / 659.90 | normal 34,528 B, ao 4,073 B, curvature 6,920 B, ao_wide 4,188 B, curvature_wide 6,476 B |

Pixel statistics over the 256 x 256 PNGs (0 = uncovered; covered pixels 40,765 to 41,969):

| Map | Min | Max | Mean covered | Note |
| --- | --- | --- | --- | --- |
| Base `ao` | 99 | 255 | 245.2 | 16-voxel horizon |
| Wide `ao_wide` | 108 | 255 | 245.5 | 64-voxel horizon, slightly more occlusion |
| Base `curvature` | 1 | 255 | 190.6 | 4-voxel radius |
| Wide `curvature_wide` | 126 | 255 | 222.5 | 16-voxel radius; saturates toward 255 on tight convex features |
| Selective `ao` | 163 | 255 | 254.3 | outside the soft selection AO is blended toward 255 |
| Selective `curvature` | 1 | 255 | 130.4 | outside the soft selection curvature is blended toward 128 |

The selective bake takes about as long as the full five-map bake: it still walks every covered texel; it saves time mainly in output size (smaller, flatter PNGs) and it keeps the unselected region neutral. Wide curvature saturates where the curvature radius is larger than the feature.

### Turntable export

Sphere, res 32, painted, 12 frames around Y at 256 x 256 px, 12 fps, llvmpipe.

| Run | Median CLI call | Runs | Result |
| --- | --- | --- | --- |
| Turntable PNG sequence + GIF | 292.85 ms | 324.97 / 292.85 / 280.34 | render 272.43 ms; 12 PNG = 666,067 B; GIF = 123,641 B |

Showcase run (head res 32 painted, 24 frames around Y at 512 x 512, 12 fps): 898.9 ms render inside the editor/tool, 24 PNG = 4,384,104 B, GIF = 772,311 B.

### v1.7.0 limits relevant to these numbers

- **Cage bake is one ray per texel along the low normal.** Coverage 0.460 is the UV coverage of the low mesh; a ray that misses the high level leaves the texel uncovered (only padding bleeds it). Strongly bent or concave low geometry and a high level with deep undercuts can miss; raise `envelope` (up to 2 units) or unwrap with more space. A separate high OBJ mesh gives the normal map only; AO and curvature need a higher multires level.
- **Painted seams are whole mesh edges near the snapped path.** A 0.02-unit radius on a res-48 mesh gave 778 edges and 448 charts; seam radius and mesh density control how fine the cuts are. No per-edge pick, no hand UV editing, no UDIM.
- **Lasso selection is plane-projected and per-cell.** Soft weights are 0..255 per grid cell; the editor Select view is per-vertex at the nearest grid cell, so its edge looks softer than the cell boundary.
- **Multi-scale maps are wider-radius local estimates.** `ao_wide` and `curvature_wide` reuse the same horizon and Laplacian estimators with larger radii (64 and 16 voxels by default); they are not multi-bounce AO or a second curvature scale (no fine plus wide pair beyond the two maps).
- **Turntable is a fixed-camera spin with a 256-colour GIF.** One global palette for all frames, delay in whole centiseconds (12 fps gives 8 cs), no video container.
- **Not verified on this VM:** live windowed interaction (headless egui pointer frames and screenshots only), native file dialogs on a real desktop, hardware GPU timings and the macOS/Windows binaries. The Xvfb windowed smoke test runs in CI. All render numbers above are llvmpipe CPU/software numbers.

## v1.10.0 numbers (2026-12-23)

VM reported: Linux 7.0.0-38-generic x86_64, AMD Ryzen 7 3800X 8-Core Processor, 4 vCPUs visible, 15,988 MiB RAM, llvmpipe LLVM 20.1.2 (`llvmpipe (LLVM 20.1.2, 256 bits) (Vulkan, Cpu)`), 21 GB free disk. Release binaries, 3 runs per operation, medians below. Script: `scripts/bench-v110.sh all`; mirror reuse: `cargo run --release -p gouge-mesh --example bench_mirror`. All render numbers are software (llvmpipe) numbers.

### Animated WebP: GIF, lossless WebP and lossy VP8 WebP at Small / Web / Quality in one run

Sphere res 32 painted, 12 frames 256 px, global GIF palette, `turntable --webp-report --json` (one CLI call encodes GIF, the lossless WebP and all three lossy presets).

| Run | Median CLI call | GIF | Lossless WebP | Lossy Small q50 | Lossy Web q75 | Lossy Quality q90 |
| --- | --- | --- | --- | --- | --- | --- |
| Spin y, 12 frames 256 px | 577.55 ms | 123,641 B | 323,690 B (2.62x GIF) | 19,976 B (0.16x GIF, 0.06x lossless) | 39,538 B (0.32x GIF, 0.12x lossless) | 67,316 B (0.54x GIF, 0.21x lossless) |
| Orbit 0 -> 360, elev 20, 12 frames 256 px | 520.26 ms | 125,588 B | 344,560 B (2.74x GIF) | 19,234 B (0.15x GIF) | 38,236 B (0.30x GIF) | 64,716 B (0.52x GIF) |

`--webp-lossy --webp-preset web` writes `turntable.webp` (lossless, 323,690 B) and `turntable_lossy.webp` (39,538 B, q75) next to the GIF. Lossy WebP is smaller than GIF at every preset; lossless WebP is still 2.6x to 2.7x GIF and remains the default. Lossy is a from-scratch intra-only VP8 encoder (no B_PRED, no loop filter, no inter-frame prediction, default libvpx coefficient probabilities), so it is larger than libvpx would be at the same quality; it was validated by Pillow decode and MAE against the rendered frames (v1.9.0 test measurements at 64 x 48: MAE q50 8.41, q75 4.47, q90 2.76, q95 2.09 in 0..255 units), not by a PSNR/SSIM sweep.

### UV distortion report and automatic re-solve after merge and stitch

Head res 24, automatic unwrap: 39 islands (limit 448), 6,524 triangles, coverage 0.460. `uv-resolve` before edits: total angle 0.0304, total area 0.5422 (worst island angle 0.0490).

| Operation | Median CLI call | Runs | Islands / triangles | Re-solve result |
| --- | --- | --- | --- | --- |
| `uv-merge` islands 3+6 (auto re-solve) | 14.01 ms | 14.01 / 13.90 / 16.82 | 39 -> 38 of limit 448, 29 triangles merged, mesh edge yes | island 3 angle 0.0177 -> 0.0174, area 0.0318 -> 0.0299; totals angle 0.0304 -> 0.0304, area 0.5421 -> 0.5421; scale 0.5202, rotation -20.75 deg |
| `uv-stitch` edges 0:0 and 29:0 (auto re-solve) | 16.23 ms | 16.23 / 15.60 / 16.40 | 39 -> 38 of limit 448, 68 triangles merged | island 28 angle 0.0194 -> 0.0620, area 0.1880 -> 0.0932 (combined 0.2074 -> 0.1552, accepted); totals angle 0.0304 -> 0.0308, area 0.5418 -> 0.5549; scale 0.1524, rotation 132.61 deg |
| `uv-merge` with `--no-resolve` | — | — | identical to v1.9.0 | `resolve: null`, UVs equal the v1.9.0 merge layout |

The acceptance rule is the island's combined angle + area distortion (`angle_after + area_after <= angle_before + area_before + 1e-4`): on the stitch the angle rose while the area fell more, so the solver was kept. Closed or non-disk merged charts skip the solve, and many merges on the auto-unwrapped head keep the merged layout and report no re-solve.

### Strong cross-tile packer against the v1.9.0 shelf packer

Head res 48 (33 islands, 26,228 triangles), layout on tiles 1001 + 1002, margin 2 px, same mesh and starting layout for every run.

| Packer | Median CLI call | Runs | Fill ratio | Distortion | Seam length / ratio | Total cost | Tiles |
| --- | --- | --- | --- | --- | --- | --- | --- |
| v1.9.0 shelf, per-tile | 36.81 ms | 39.48 / 36.81 / 32.68 | 0.4921 | — | — | — | 1001, 1002 |
| v1.9.0 shelf, cross-tile | 33.48 ms | 33.48 / 31.61 / 37.28 | 0.4535 | — | — | — | 1001, 1002 |
| v1.10.0 strong, tiles = 2 | 103.82 ms | 102.97 / 103.82 / 112.46 | 0.6283 | 0.1591 | 0.138 / 0.0064 | 0.4528 | 1001, 1002 |
| v1.10.0 strong, tiles = 4 | 104.57 ms | 117.12 / 104.57 / 102.16 | 0.6275 | 0.1591 | 0.460 / 0.0151 | 0.4558 | 1001, 1002, 1011, 1012 |
| v1.10.0 strong, tiles = 8 | 111.15 ms | 109.55 / 137.43 / 111.15 | 0.6308 | 0.1591 | 0.644 / 0.0149 | 0.4525 | 1001-1004, 1011-1014 |

Weights: fill 1.0, distortion 0.5, seam 0.25; distortion = `0.5 * (total angle mean + total area mean)`; seam length = boundary length on the outer tile border or crossing internal tile borders. Strong packing lifts fill from 0.4921 to 0.6283 on the same mesh (+27.7% against shelf per-tile; +38.5% against shelf cross-tile) at about 2.8x to 3.3x the CLI time. The seam term is small at these margins; fill and distortion decide the layout, and strong packing spends 4 or 8 tiles (with slightly different fill) when asked for them.

### Mirrored-island bake reuse

`cargo run --release -p gouge-mesh --example bench_mirror`: two-island mirrored pair (one quad mirrored across X and in U, non-overlapping UVs), 256 x 256 px, normal + AO maps, 3 runs each, medians.

| Mode | Median bake | Runs | Reused texels | Normal MAE (0..1) | AO MAE (0..1) |
| --- | --- | --- | --- | --- | --- |
| Direct (mirror reuse off) | 97.49 ms | — | 0 | — | — |
| Reuse (default) | 56.33 ms | — | 11,704 (1 pair, islands [1], 2 triangles) | 0.00274 (0.70 / 255 per channel) | 0.00557 (1.42 / 255) |

Saved 41.16 ms (42.22%) on this pair; quality loss is bilinear resampling error measured on island interior texels. In the showcase head scene at 512 px, `detect_mirror_pairs` found one real mirrored pair (island 37). Auto-unwrapped demo shapes (sphere, head, cube) usually have no exact UV-mirror pairs, so the editor row reads `0 pair` unless the UV layout actually mirrors.

### Per-material bake output naming

Head res 48, UV-space 128 px, normal + AO, two tiles.

| Run | Median CLI call | Runs | Files (bytes) |
| --- | --- | --- | --- |
| Default (v1.9.0 names) | 138.80 ms | 139.73 / 136.91 / 138.80 | `normal_1001.png` 9,248 B, `normal_1002.png` 2,677 B, `ao_1001.png` 4,002 B, `ao_1002.png` 1,565 B |
| `--material "Steel Plate"` | 152.17 ms | 138.64 / 152.17 / 176.46 | `normal_steel_plate_1001.png` 9,248 B, `normal_steel_plate_1002.png` 2,677 B, `ao_steel_plate_1001.png` 4,002 B, `ao_steel_plate_1002.png` 1,565 B |
| `--no-mirror-reuse` | 147.65 ms | 136.28 / 147.65 / 156.30 | default names, same bytes; mirror pairs 0, reused texels 0 |

The maps are byte-identical; only names change, and the time differences are within noise.

### v1.10.0 limits relevant to these numbers

- Lossy WebP is an intra-only VP8 keyframe encoder built from scratch: no B_PRED, no loop filter, no inter-frame prediction, default coefficient probabilities, no alpha. It is smaller than GIF at every preset on these runs (0.16x to 0.54x) but larger than libvpx at the same quality; it was validated by Pillow decode and MAE, not a PSNR/SSIM sweep against libvpx. Lossless remains the default.
- Re-solve only handles disk charts with LSCM (closed charts skip), uses an orientation-preserving similarity fit and accepts on the island's combined angle + area distortion, so an individual island's angle can rise as measured on the stitch.
- Strong packing is about 3x slower than shelf packing and the seam weight is small at 2 px margins; the v1.9.0 shelf packer stays the default.
- Mirror reuse is pair-based, same-tile and UV-bake only; quality loss is the bilinear resampling MAE above.
- Material slug keeps lowercase ASCII letters, digits and `-`; other character runs become `_`; single-tile names use `_1001`.
- **Not verified on this VM:** live windowed interaction (headless egui pointer frames and screenshots only), native file dialogs on a real desktop, hardware GPU timings, and the macOS/Windows binaries on real machines.

## v1.9.0 numbers (2026-12-23)

VM reported: Linux 7.0.0-38-generic x86_64, AMD Ryzen 7 3800X 8-Core Processor, 4 vCPUs visible, 15,988 MiB RAM, llvmpipe LLVM 20.1.2 (`llvmpipe (LLVM 20.1.2, 256 bits) (Vulkan, Cpu)`). Release binaries. Script: `scripts/bench-v19.sh`; every operation ran 3 times, medians below. All render numbers are software (llvmpipe) numbers.

### Chart merging, stitching, cross-tile packing and per-tile resolution

Head res 48 (26,228 triangles), automatic unwrap: 33 islands (limit 448), coverage 0.508.

| Operation | Median CLI call | Runs | Result |
| --- | --- | --- | --- |
| `uv-merge` islands 0+3 (shared mesh seam edge) | 21.39 ms | 20.44 / 21.58 / 21.39 | islands 33 -> 32 (limit 448), 6,952 triangles merged, mesh edge yes, scale 1.0599, rotation -45.41 deg |
| `uv-stitch` picked edges 0:0 and 30:0 | 19.71 ms | 18.43 / 20.03 / 19.71 | islands 33 -> 32 (limit 448), 573 triangles merged |
| `uv --tile` island to UDIM 1002 | 19.23 ms | 19.02 / 20.87 / 19.23 | tiles [1001, 1002] |
| `uv --pack` per tile, margin 2 px | 29.55 ms | 27.92 / 29.55 / 30.89 | fill ratio 0.4921, cross_tile false |
| `uv --pack --cross-tile`, margin 2 px | 38.01 ms | 42.94 / 34.76 / 38.01 | fill ratio 0.4536, cross_tile true, 2 of 33 islands span tiles |
| `bake` normal,ao, `--tile-res 1001=192 --tile-res 1002=128` | 297.57 ms | 319.26 / 278.44 / 297.57 | bake 264.67 ms; normal_1001 192x192 20,149 B, normal_1002 128x128 7,764 B, ao 8,306 B / 2,920 B; coverage 0.548 (1001) / 0.359 (1002) |

Cross-tile packing had a lower fill ratio than per-tile packing on two tiles (0.4536 against 0.4921) because it packs all 33 islands into one shelf rectangle; its gain is that islands are allowed to span the border (2 did on this layout).

### Painted margins and editable cage mesh

Head res 24 (3,264 vertices) with a res-48 high level and two draw strokes; unwrapped at level 0. Brush point (0.0, 0.30, 0.28), 256 x 256 px, envelope 0.05 (offset/mesh) or 0.05, ray mode envelope 0.05.

| Operation | Median CLI call | Runs | Result |
| --- | --- | --- | --- |
| `margin` paint, radius 0.2, value +0.1 | 18.00 ms | 22.74 / 16.90 / 18.00 | 62 vertices painted of 3,264; values +0.001..+0.014 (quadratic falloff), mean +0.006 |
| `margin` erase, radius 0.15 | 16.91 ms | 16.91 / 16.85 / 17.33 | 10 erased, 52 painted remain |
| `cage --push`, radius 0.2, delta +0.02 | 17.52 ms | 16.11 / 17.52 / 18.06 | 88 vertices moved |
| `cage --smooth`, 2 iterations, factor 0.5 | 20.52 ms | 23.45 / 20.52 / 15.66 | Laplacian smooth over low adjacency |
| `cage --inflate` / `--deflate`, 0.01 | 20.22 / 19.44 ms | 19.03 / 20.22 / 21.51 and 19.08 / 19.44 / 20.47 | cage mesh stored |
| `cage --reset` | 17.93 ms | 26.98 / 16.86 / 17.93 | back to automatic offset shell |
| Cage bake, `--cage-mode ray` | 600.92 ms | 613.75 / 600.92 / 521.75 | bake 489.7 ms; coverage 0.460; normal 39,761 B, ao 15,624 B, curvature 25,396 B |
| Cage bake, offset shell, fallback margin 0.0 | 894.09 ms | 918.08 / 894.09 / 544.39 | bake 530.7 ms (one 544 ms CLI outlier); coverage 0.460; normal 39,755 B, ao 15,641 B, curvature 25,296 B |
| Cage bake, offset shell, 62 painted margins (+0.1), fallback 0.0 | 798.76 ms | 626.90 / 798.76 / 854.40 | bake 826.4 ms; coverage 0.460; normal 39,756 B, ao 15,639 B, curvature 25,294 B; margin source painted |
| Cage bake, cage mesh (push, smooth, inflate, deflate applied) | 987.47 ms | 987.47 / 953.92 / 1017.94 | bake 995.4 ms; coverage 0.460; normal 47,339 B, ao 15,678 B, curvature 25,324 B; source edited |

The cage mesh changed the normal map by 19.1% in size against ray (39,761 to 47,339 B) and the AO/curvature maps by under 0.8%; coverage was the same 0.460 in every mode. The painted-margin bake changed file sizes by under 0.05% against the fallback 0.0 offset shell on this smooth head: the margin moves the shell by less than the 0.05 envelope and the nearest-hit rule picks the same high points; its effect on deep cavities was not measured separately. Cage mesh mode was slower than the ray mode (bake 995.4 ms against 489.7 ms) and close to the offset shell's first run (bake 669.3 ms in that run); the edited cage sits near the low surface but the cone rays and nearest-hit search dominate.

### Cone AO presets and bilateral denoise

Head res 48, unwrapped, UV-space 256 x 256 px, ao only, cone 60 degrees, denoise 1 pass. Pixel statistics over the PNG (`roughness` is the mean absolute difference to the right neighbour).

| Run | Median CLI call | Runs | Samples / filter | Mean | Roughness | File |
| --- | --- | --- | --- | --- | --- | --- |
| default preset, Blur | 702.85 ms | 603.05 / 729.50 / 702.85 | 32 / blur | 158.00 | 8.00 | 11,010 B |
| default preset, Bilateral | 695.03 ms | 694.07 / 695.03 / 777.81 | 32 / bilateral | 158.01 | 7.97 | 10,918 B |
| quality preset, Bilateral | 1208.65 ms | 1208.65 / 1255.04 / 1179.26 | 64 / bilateral | 158.01 | 7.96 | 10,883 B |
| high preset, Bilateral | 2680.04 ms | 2554.10 / 2903.83 / 2680.04 | 128 / bilateral | 158.03 | 7.96 | 10,886 B |

Stated plainly: the measured quality change is small. Bilateral lowers neighbour roughness from 8.00 to 7.97 against blur at 32 samples (0.4%); raising samples from 32 to 64 with bilateral moves the mean by 0.00 and roughness from 7.97 to 7.96 (0.1%) while the bake takes 1.74 times as long; 128 is 3.86 times the 32-sample cost for another 0.00 mean change. That is why 32 is the default and 64/128 are named presets. The earlier v1.8.0 measurement on the same head with the same mean statistic was AO mean 157.00 (16 samples) to 158.00 (64 samples), also a small change.

### Compressed and tiled 32-bit float EXR

Head res 48, unwrapped, UV-space 512 x 512 px, maps ao and curvature, `--format exr32`.

| Mode | Median CLI call | Runs | ao.exr + curvature.exr | Total | Size against none |
| --- | --- | --- | --- | --- | --- |
| None (scanlines) | 1223.78 ms | 1275.40 / 1223.78 / 1201.31 | 1,057,045 + 1,057,045 B | 2,114,090 B | 100% |
| ZIP (16-line blocks) | 1289.00 ms | 1328.54 / 1276.53 / 1289.00 | 333,873 + 493,419 B | 827,292 B | -60.9% |
| ZIPS (1-line blocks) | 1785.76 ms | 1785.76 / 1712.98 / 1796.85 | 390,437 + 550,913 B | 941,350 B | -55.5% |
| ZIP, 64 px tiles | 1298.82 ms | 1547.04 / 1298.82 / 1259.95 | 339,573 + 499,471 B | 839,044 B | -60.3% |
| ZIP, 128 px tiles | 1503.45 ms | 1426.26 / 1768.93 / 1503.45 | 334,966 + 492,598 B | 827,564 B | -60.9% |

Bake time inside each call: 1165.0 ms none, 1243.7 ms ZIP, 1762.1 ms ZIPS, 1209.1 ms ZIP tile 64, 1437.4 ms ZIP tile 128. ZIP adds about 79 ms of encode time over uncompressed; ZIPS (one zlib stream per scanline) adds about 597 ms; tiling itself costs little. Files were decoded bit-exact with the official OpenEXR 3.5.5 Python module (no blending or lossy step).

### Animated WebP against GIF

Sphere res 32, painted, llvmpipe, 12 fps, `--view painted`.

| Run | Median CLI call | Runs | GIF | WebP | WebP / GIF | Render + encode |
| --- | --- | --- | --- | --- | --- | --- |
| Spin y, 12 frames 256 px, global GIF palette | 878.52 ms | 961.82 / 820.79 / 878.52 | 123,641 B | 323,690 B | **2.62x** | 852.1 ms |
| Spin y, 12 frames 256 px, per-frame GIF palette | 1410.30 ms | 1410.30 / 1226.96 / 1513.98 | 129,382 B | 323,690 B | **2.50x** | 1485.8 ms |
| Orbit 0->360, elev 20, 12 frames 256 px, global GIF palette | 891.94 ms | 891.94 / 904.96 / 710.97 | 125,588 B | 344,560 B | **2.74x** | 691.7 ms |
| Spin y, 24 frames 512 px, global GIF palette | 2376.21 ms | 2420.26 / 2376.21 / 2023.21 | 562,558 B | 1,626,012 B | **2.89x** | 2009.5 ms |

The v1.8.0 ratio on the first run was 14.6x (WebP 1,801,466 B against GIF 123,641 B); the new encoder reaches **2.50x to 2.89x GIF at equal frames**, under the 3x target. PNG totals for reference: 666,067 B (12 frames 256 px) and 3,599,738 B (24 frames 512 px). CLI times include rendering, PNG/GIF/WebP encoding and file writes; the 12-frame 256 px render alone was 272 ms in v1.8.0, so LZ77/cache/transform encoding and searching is the larger part of the time now.

### v1.9.0 showcase run

Real files in `examples/renders/v19-*`: 23 files. Chart scene (head res 24 + res 48 high level, 39 islands, limit 448): merge 39 -> 38 (3,451 triangles, scale 0.9173, rotation 82.76 deg), stitch 39 -> 38 (32 triangles, scale 0.5765, rotation -102.68 deg), tile 1002 and cross-tile pack fill 0.4012 with 3 spanning islands, per-tile bake normal+ao at 512/256 px: `normal_1001.png` 107,059 B, `normal_1002.png` 22,504 B, `ao_1001.png` 38,987 B, `ao_1002.png` 8,218 B, coverage 0.528 (1001) / 0.275 (1002). Margin and cage scene at 512 px, envelope 0.08: 62 painted margins, cage push/smooth/inflate/deflate, ray 930.0 ms, offset shell 1,806.8 ms, cage mesh 2,020.5 ms, all coverage 0.460; EXR 32 cage maps uncompressed against ZIP with 64 px tiles: normal 3,154,233 -> 1,541,258 B (-51.1%), ao 1,057,045 -> 367,094 B (-65.3%), curvature 1,057,045 -> 450,337 B (-57.4%). AO at 512 px: blur 32, bilateral 32, 64 and 128 PNGs; WebP 12-frame 256 px turntable against GIF. Editor screenshots: `v19-{uv,bake,cage}-{dark,light}.png` (1440 x 900, both Primer themes).

### v1.9.0 limits relevant to these numbers

- **All render numbers are software (llvmpipe) numbers** on the named VM; no hardware GPU was available. The 12-frame turntable times include rendering.
- **Chart merge/stitch is not a distortion optimiser.** Merged charts keep the fitted transform; coverage and sizes above are from the benchmark head; other meshes can leave the 10 x 10 UV grid and be refused.
- **The painted margin and cage mesh effects are scene dependent.** On the smooth benchmark head the painted margin changed map sizes by under 0.05% and the cage mesh changed the normal map by 19.1%; deep cavities and undercuts were not measured separately.
- **AO quality change is small** (see the table and the statement above), and bilateral denoise only runs with cone AO.
- **EXR compression/tile files were decoded bit-exact with OpenEXR 3.5.5** but not opened in Blender or Nuke on this VM; timings include the shared bake, so the encode difference is the difference between the bake_ms values.
- **WebP is still lossless** and 2.50x to 2.89x the GIF size; GIF remains the smaller file.
- **Not verified:** live windowed interaction, hardware GPU timings, native file dialogs, macOS and Windows binaries on real machines.
