# Performance

This page records what was measured for v0.1.0, on which machine, and with which method. All numbers come from real runs of the release binaries. Nothing here is an estimate.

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

Mesa lavapipe was installed from Ubuntu noble packages unpacked under the home folder (no apt in the VM) and selected through `VK_ICD_FILENAMES`. All timings are single-run wall-clock or in-process `Instant` measurements on an otherwise idle VM. Treat them as orders of magnitude, not benchmarks.

## Method

- **Wall time**: bash `time` around one CLI invocation.
- **Peak memory**: `peak_memory_bytes` from `--json`, read from `/proc/self/status` `VmHWM` (the kernel's high-water mark of resident memory for that process). This is Linux-only; on other systems the field is absent.
- **Volume memory**: sum of active block samples and mask blocks, reported as `volume.memory_bytes`. It does not include the extracted mesh or history.
- **Timings inside JSON**: `build_ms` (shape to volume), `load_ms` (read `.gouge`), `extraction_ms` (dual contouring), `render_ms` (GPU submit plus readback and PNG encode), stroke `ms` (dabs, field edits and history snapshots; it does not include mesh extraction or file I/O).
- **Triangle count**: number of triangles in the extracted mesh (`triangles`), counted from the index buffer.

## The 10M+ triangle proof

### Build the document

```bash
gouge new /tmp/gt/big.gouge --shape sphere --res 1200 --name "Ten million sphere" --force
```

Output:

```
Created /tmp/gt/big.gouge
shape: sphere
resolution: 1200 voxels/unit
blocks: 159968 active, 1688192 solid
volume_memory_bytes: 480796672 (458.5 MiB)
file_bytes: 469039324
build_ms: 3287.7
```

Wall time: 3.9 s. File size: 469,039,324 bytes (447.3 MiB).

### Measure it

```bash
gouge info /tmp/gt/big.gouge --json
```

| Metric | Measured |
| --- | --- |
| Triangles | **13,570,716** |
| Vertices | 6,785,360 |
| Resolution | 1200 voxels per unit (voxel size 0.000833) |
| Active blocks / solid blocks | 159,968 / 1,688,192 |
| Volume memory | 480,796,672 bytes (458.5 MiB) |
| Load time | 814.9 ms |
| Extraction time (dual contouring, normals) | 9,268.2 ms |
| Peak RSS (`VmHWM`) | 951,828,480 bytes (907.7 MiB) |
| Wall time for `info` | 10.2 s |

The document holds 13.57 million triangles in under 1 GiB of peak memory. The volume itself is 458.5 MiB because the surface band at 1200 voxels per unit has 159,968 active blocks. The extracted mesh (positions, normals, indices) accounts for most of the remaining memory.

### Sculpt on top of it

```bash
gouge brush /tmp/gt/big.gouge --brush draw \
  --points "0.10,0.30,0.38;0.22,0.24,0.36;0.30,0.10,0.33" \
  --radius 0.12 --strength 0.8 --json
```

| Metric | Measured |
| --- | --- |
| Dabs | 11 |
| Blocks changed | 76,699 |
| Stroke time (field edits + undo snapshots) | 13,314.3 ms |
| Triangles after the stroke | 13,939,780 |
| Extraction time | 9,298.4 ms |
| Saved file size | 496,931,845 bytes (473.9 MiB) |
| Wall time for the command (load, stroke, save, extract) | 24.1 s |

### Render it

```bash
gouge render /tmp/gt/big.gouge --out big.png --width 1024 --height 1024 \
  --supersample 1 --yaw 0.5 --pitch 0.16 --material clay --json
```

| Metric | Measured |
| --- | --- |
| Triangles | 13,939,780 |
| Adapter | `llvmpipe (LLVM 20.1.2, 256 bits) (Vulkan, Cpu)` |
| Extraction time | 8,928.8 ms |
| Render time (supersample 1, 1024 x 1024) | 2,069.8 ms |
| Peak RSS | 1,738,285,056 bytes (1,657.8 MiB) |
| Wall time for the command | 11.8 s |
| PNG size | 391,966 bytes |

The rendered image is `assets/showcase/ten-million.png`: the 13.94 million triangle sphere with the draw stroke on it, shaded in clay on the studio floor.

## Showcase pipeline

`gouge batch examples/batch/stone-head.json` on the same VM:

| Step | Measured |
| --- | --- |
| New `head` at 224 voxels per unit | 6,988 active blocks, 19.5 MiB volume memory |
| 11 stroke paths from `examples/strokes/stone.json` | 2,868 blocks changed, 1,854.2 ms |
| `info` after strokes | 579,740 triangles, 289,901 vertices, 325.7 ms extraction |
| Remesh 224 to 256 | 9,256 active blocks, 1,398.5 ms |
| Save | 27,125,297 bytes (25.9 MiB) |
| Export OBJ (757,472 triangles) | 56,637,909 bytes (54.0 MiB), 891.5 ms |
| Export PLY | 18,937,305 bytes (18.1 MiB), 494.2 ms |
| Render 1200 x 1200, supersample 2, stone | 896.8 ms including extraction (282 ms render) |
| Render 1200 x 1200, supersample 2, clay | 843.8 ms including extraction |
| Whole batch | 8.2 s |

`gouge batch examples/batch/quickstart.json` (sphere 96, three strokes, remesh 128, OBJ, PLY, PNG 640 x 640): 1.1 s total, 158,036 triangles after remesh.

The editor demo screenshot (`gouge-editor --screenshot assets/showcase/editor.png --demo stone --width 1440 --height 900`) takes about 1.5 s with the release binary: it builds a 144-voxel head, applies the 11 stroke paths, extracts 237,580 triangles and renders the full UI offscreen on llvmpipe.

## Scaling

Measured points on the same VM (release build unless noted):

| Shape and resolution | Triangles | Volume memory | Extraction | Peak RSS |
| --- | --- | --- | --- | --- |
| Sphere, res 400 (debug build) | 1,507,308 | 51.4 MB | 12.2 s | 106 MiB |
| Sphere, res 1200 (release) | 13,570,716 | 458.5 MiB | 9.27 s | 907.7 MiB |
| Sphere, res 1200 after one stroke (release) | 13,939,780 | 458.5 MiB + snapshots | 8.93 s | 1,657.8 MiB with render |

Triangle count grows with the square of the resolution for a closed surface. Volume memory also grows with the square of the resolution, because the active band is a shell. Time for extraction and field edits grows the same way.

## Limits

- **Live sculpt speed at high resolution is not interactive yet.** One stroke at res 1200 took 13.3 s for the field edit and undo snapshots, and re-extracting a 13+ million triangle mesh takes about 9 s. The editor re-extracts the mesh after every stroke update, so the comfortable live range on this CPU is a few hundred thousand triangles (the 144-voxel head is 237,580 triangles). A background extraction thread, partial mesh updates and multi-threaded field edits are planned for a later release.
- **No GPU numbers.** Hardware GPU render and extraction timings were not measured. The wgpu renderer compiles and runs, but only on llvmpipe here.
- **Undo history snapshots are full block copies.** They are fast to write and simple to restore, but a stroke that touches many blocks uses memory in proportion to the blocks changed (see the 473.9 MiB save after a 76,699-block stroke). The history budget is capped at 64 steps or 1 GiB.
- **Single-threaded field edits.** Brushes, remesh resampling and dual contouring run on one thread in v0.1.0.
- **Disk use.** A 1200-voxel document is 447 MiB on disk and a stroke-save is about 474 MiB. Batch workflows that save after every stroke need room for that.
- **Peak RSS includes the mesh and the GPU staging buffers.** Rendering the 13.9 million triangle mesh peaked at 1.66 GiB even though the volume is 458.5 MiB.
- **Timings vary.** The VM is shared and 2 vCPU; rerun the commands above to get numbers for your own machine.
