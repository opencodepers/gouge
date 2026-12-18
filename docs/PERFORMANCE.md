# Performance

This page records what was measured for v0.2.0 and v0.1.0 on the same machine, with the same method. All numbers come from real runs of the release binaries. Nothing here is an estimate.

## Machine

| Item | Value |
| --- | --- |
| Host | Freebuff cloud VM |
| CPU | 2 vCPU (x86_64), shared |
| Memory | 3.9 GiB RAM |
| Disk | 7.8 GiB workspace volume |
| OS | Linux 7.0.0-38-generic x86_64 |
| Display | None (headless; no X11 or Wayland server) |
| GPU | None; Vulkan runs on Mesa lavapipe |
| Vulkan device | `llvmpipe (LLVM 20.1.2, 256 bits) (Vulkan, Cpu)` |
| Toolchain | rustc 1.100.1, cargo 1.100.1 |
| Build | `cargo build --release --locked -p gouge-cli -p gouge-app`, release profile: opt-level 3, thin LTO, `codegen-units = 16`, debug info off |

Mesa lavapipe was installed from Ubuntu noble packages unpacked under the home folder (no apt in the VM) and selected through `VK_ICD_FILENAMES`. All timings are single-run wall-clock or in-process `Instant` measurements on an otherwise idle VM. The VM is shared, so repeat runs differ by up to about 25% (see the ranges below). Treat the numbers as orders of magnitude, not benchmarks.

The v0.1.0 numbers come from the v0.1.0 source built in a separate worktree on the same VM in the same session, run back to back with the v0.2.0 binary.

## Method

- **Wall time**: bash `time` around one CLI invocation.
- **Peak memory**: `peak_memory_bytes` from `--json`, read from `/proc/self/status` `VmHWM` (the kernel's high-water mark of resident memory for that process). This is Linux-only; on other systems the field is absent.
- **Volume memory**: sum of active block samples and mask blocks, reported as `volume.memory_bytes`. It does not include the extracted mesh or history.
- **Timings inside JSON**: `build_ms` (shape to volume), `load_ms` (read `.gouge`), `extraction_ms` (dual contouring), `render_ms` (GPU submit plus readback and PNG encode), stroke `ms` (dabs and history capture plus redo bookkeeping; it does not include mesh extraction or file I/O), remesh `ms` (resampling and smoothing).
- **Triangle count**: number of triangles in the extracted mesh (`triangles`), counted from the index buffer.
- **Threads**: v0.2.0 uses one worker per available core (2 here) unless `--threads N` or `GOUGE_THREADS` says otherwise. v0.1.0 is single-threaded.

## What changed between v0.1.0 and v0.2.0

v0.2.0 changes speed and memory, not the file format (`version 1`) and not the brush math. Three measured differences in output are expected and explained here:

1. **`blocks_changed` is smaller.** v0.1.0 wrote back every block inside a dab's reach and counted all of them. v0.2.0 skips a block whose samples did not change, so the same stroke reports only the blocks it really changed (25,269 instead of 76,699 for the test stroke below). The field values are the same.
2. **A solid-column bug in v0.1.0 is fixed (D-27).** In v0.1.0 `solid_add` cut an existing solid z-range short when it was given a z that was already inside it. At high resolution a dab reaches interior blocks that are already solid; v0.1.0 rewrote those blocks and corrupted their solid ranges, which left holes in the interior and extra surface triangles. v0.2.0 skips unchanged solid blocks and makes `solid_add` idempotent. Because of this, results that touch solid interior blocks at high resolution differ from v0.1.0:
   - sphere res 1200 after the test stroke: **13,701,380** triangles in v0.2.0 (v0.1.0: 13,939,780), saved file 491,628,934 bytes (v0.1.0: 496,931,845 bytes);
   - stone head res 224 after `stone.json`: **574,696** triangles in v0.2.0 (v0.1.0: 579,740), remesh 256: **750,576** triangles (v0.1.0: 757,472).
   The v0.1.0 golden hashes for the small reference scenes do not hit this path and still match in v0.2.0 (`crates/gouge-core/tests/golden.rs`, `crates/gouge-mesh/tests/golden.rs`).
3. **New documents differ in one header byte string.** The header records the writer version (`0.1.0` or `0.2.0`), so the `.gouge` bytes of a fresh document differ between the two binaries only there. The same document converted to bytes by v0.2.0 with 1, 2 or 4 threads is byte-identical.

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
