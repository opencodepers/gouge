# Gouge specification (v0.2.0)

This document describes what v0.2.0 is, how the parts fit, and the formats and invariants the code keeps.

## Goal

A free, MIT-licensed sculpting engine that holds tens of millions of polygons in a normal amount of memory, works headless for automation, and ships a native desktop editor. Rust, wgpu, one Cargo workspace, no network access at runtime.

## Non-goals for v0.2.0

These are planned for later releases (see [ROADMAP.md](ROADMAP.md)) and are not hidden behind dead buttons:

- Multires subdivision levels, ZRemesher-style retopology, subtools, polypaint, insert mesh.
- AI prompt, sketch or image to base sculpt.
- GPU compute brushes. Brushes run on the CPU in v0.2.0, on several threads. Partial re-extraction of changed blocks is not in v0.2.0; extraction covers the whole surface and runs on a worker thread in the editor.

## Workspace layout

```
crates/
  gouge-core/    headless engine: volume, brush, doc, shapes, fileio, voxelize
  gouge-mesh/    extraction and mesh I/O: dual contouring, OBJ, PLY, STL
  gouge-render/  wgpu viewport renderer: camera, materials, scene, PNG
  gouge-app/     gouge-editor: library (theme, icons, app UI, demo, screenshot) plus binary
  gouge-cli/     gouge binary: clap commands, batch runner
  gouge-mcp/     MCP server over stdio: JSON-RPC, 16 tools
docs/            this spec, CLI, MCP, performance, roadmap, brand, decisions, changelog
examples/        stroke specs and batch scripts
assets/          brand SVGs, showcase renders
scripts/         release packaging (package-unix.sh, package-windows.ps1), showcase and fonts
.github/         CI and release workflows
```

Dependency direction: `gouge-cli`, `gouge-app` and `gouge-mcp` depend on `gouge-core`, `gouge-mesh` and `gouge-render`. `gouge-core`, `gouge-mesh` and `gouge-mcp` do not depend on egui or eframe.

## Engine

### Sparse volume (`gouge-core/src/volume.rs`)

- World space: Y up, origin at the centre of the volume. Grid index `g = world * res + offset`. One grid sample per voxel corner.
- Blocks are 8 x 8 x 8 cells. Each active block stores 9 x 9 x 9 `f32` samples (729 floats, 2,916 bytes) so neighbouring blocks share boundary planes exactly.
- Sample sign: negative inside the solid, positive outside, zero on the surface. Samples in the active band are clamped to [-3, 3] voxel units (`BAND = 3.0`). Beyond the band a sample is either solid or empty.
- An active block has at least one sign change or one sample inside the band. Memory therefore follows the surface area.
- Solid interior: each `(bx, by)` block column keeps a sorted list of solid z-ranges (block indices). A column's solid runs cover the interior where no block is stored. This keeps the interior closed without allocating empty blocks.
- Block samples are stored as `Arc<[f32; BLOCK_POINTS]>`, so cloning a block or a volume is a reference count bump. Snapshots and history entries share the same arrays.
- Solid runs are kept sorted and disjoint; adding a z that is already inside a run changes nothing (`solid_add` is idempotent).
- Masks: separate sparse blocks of `u8` values, one per cell (512 bytes per block). 0 is unprotected, 255 is fully protected. Mask blocks exist only where mask was painted.
- Threads: `gouge_core::threads` holds the worker count (available cores capped at 16, the `GOUGE_THREADS` environment variable, or `set(n)`; the CLI adds `--threads N`). `map_chunks` runs independent per-block jobs and returns results in input order, so the result is the same for any thread count.
- All lookups are clamped to the band: outside the active neighbourhood, `sample` returns a positive "far" value or a negative "solid" value, never an interpolation across a missing block.
- `snap_world(p)` and `raycast(origin, dir)` use the field to find the surface. Snapping is a few Newton steps along the gradient; raycasting marches the field and bisects the sign change.

### Brushes (`gouge-core/src/brush.rs`)

A dab is `{kind, center (grid), normal, radius (grid), strength, falloff, delta}`. Each brush writes a new field value from the cached old field, only in cells where the falloff weight is non-zero and the mask is below 1:

| Brush | Effect |
| --- | --- |
| `draw` | Smooth union of the old field with a sphere of radius `radius * (0.30 + 0.35 * clamp(strength, 0, 1))` at the dab centre, smoothing `k = 0.2 * radius`. A cell masked above 0.6 is left unchanged |
| `inflate` | Shifts the field at every sample by `-clamp(strength * radius * 0.12, -1.6, 1.6) * falloff * (1 - mask)`. Positive strength lowers the field and pushes the surface outward; negative strength raises it and carves |
| `smooth` | Blends each sample toward the average of its six axis neighbours, by `clamp(weight * 0.9, 0, 0.9)`. Positive strength relaxes; negative strength pushes away from the average and sharpens |
| `flatten` | Pulls the field toward the brush plane `flatten_offset + (p - centre) . normal`, where `flatten_offset` is the average surface height under the brush. Blend factor `clamp(weight * 0.8, 0, 0.95)`. Negative strength pushes away from the plane |
| `pinch` | Resamples the old field at a point shifted toward the brush centre in the tangent plane, by `clamp(weight * 0.5, 0, 0.75)` of the tangent offset |
| `grab` | Shifts the field by the drag delta, masked by the falloff. Stroke from the grab point to the target |
| `mask` | Raises mask values toward 255: `old + (255 - old) * weight` |
| `unmask` | Lowers mask values toward 0: `old * (1 - weight)` |

Falloff curves (`smooth`, `linear`, `dome`, `sharp`) map normalised distance `t = dist / radius` in [0, 1] to a weight in [0, 1].

Every dab scales its effect by `1 - mask` for cells in the brush radius. `draw` skips cells masked above 0.6. `mask` and `unmask` edit the mask itself.

### Strokes, symmetry and history (`gouge-core/src/doc.rs`)

- A stroke is a polyline of world points. Each point snaps to the surface (`snap_world`), then dabs are placed along each segment every `max(spacing * radius, 0.5 * voxel_size)`, plus the final point if it is more than 20% of the step from the last dab. A single point gives one dab.
- `grab` uses only the first and last points.
- X symmetry: the dab is mirrored across X = 0 when `params.symmetry_x` is true and `|center.x| > 1e-6`. `apply_stroke` uses `params.symmetry_x` as given; the CLI, MCP server and editor compute it from the document flag and their own overrides. A spec can set `symmetry_x` for its paths.
- Undo: `Entry::Blocks { before, dabs }` holds the first-touch snapshot of every block and mask block a stroke changed, captured once per block, plus the dab list. Undo restores those blocks; redo restores them and replays the dabs, which is exact. `Entry::Volume { before, new_res, smooth }` holds the `Arc<Volume>` before a remesh; redo resamples and smooths again.
- History budget: 1 GiB by default (64 KiB minimum, `set_history_budget`). The oldest entries are dropped over budget; the newest entry is always kept. `undo_depth()`, `redo_depth()`, `can_undo()`, `can_redo()` and `history_bytes()` report the state. History is kept in memory and is not written to `.gouge` files.
- Live strokes: `StrokeSession` (`begin_stroke`, `step_stroke`, `finish_stroke`) applies only new preview dabs per step and applies the final dabs, including the tip dab, in `finish_stroke`. The committed stroke is byte-identical to one `apply_stroke` call.
- Applying a new edit clears the redo stack.
- Stroke statistics: `{brush, dabs, blocks_changed, triangles_before, triangles_after}`. `blocks_changed` is the larger of changed block count and changed mask block count; a block is counted only when its samples changed (v0.1.0 counted every target block). Mesh triangle counts are filled in by callers that extract a mesh.

### Remesh

`SculptDoc::remesh(new_res)` or `remesh_with(RemeshOptions { res, voxel_size_mm, smooth })` (8 to 8192 voxels per unit; one world unit is 100 mm):

1. Keep the old volume by reference as the undo entry.
2. Create a new empty volume at the new resolution (`res`, or `res_for_voxel_mm(voxel_size_mm)`; both must agree within 0.5 voxels per unit if given together).
3. For each active block of the old volume, and each new block whose bounds overlap the old block's voxel neighbourhood expanded by one voxel, sample the old field trilinearly at new grid points that fall within the active band of the old field. New blocks that contain surface-band samples become active.
4. Rebuild solid columns: a new column is solid where the sampled field is negative and no block is stored.
5. If `smooth` is above zero (0 to 4, clamped), run that many 0.5-weighted Laplacian passes over the active band.
6. Return `{old_res, new_res, old_active_blocks, new_active_blocks, memory_bytes, voxel_size_mm, smooth_passes}`.

Resampling and smoothing run on the worker threads and give the same result for any thread count.

Shapes survive remeshing because the field is resampled, not regenerated. Interior samples beyond the old band depth stay clamped; that only affects cavities deeper than the band, not the visible surface.

### Starter shapes (`gouge-core/src/shapes.rs`)

`sphere`, `cube`, `head`, `blob`. Each is an analytic signed distance function sampled only in the active band, so creation time and memory follow surface area. `head` is a stylized skull with jaw, brow, nose, lips, ears and neck. `blob` is a soft union of four ellipsoids.

### Meshing (`gouge-mesh/src/lib.rs`)

Dual contouring on the sparse grid:

- **Vertices**: one per sign-changing cell. Normals are the field gradient at the edge crossings. The vertex minimizes the quadratic error function of the cell's edge crossing points, regularised toward the cell centre and clamped to the cell.
- **Quads**: one per sign-changing grid edge. The four cells around the edge each contribute their vertex. Quads are split into two triangles with outward winding (determined by the sign of the edge's lower sample and the axis). Cells that are not active are skipped, so a quad is emitted only when all four cells own a vertex.
- **Vertex numbering**: per active block, a 512-bit mask (8 x 8 x 8 cells) records which cells own a vertex. Blocks are visited in sorted coordinate order; a prefix sum of popcounts gives deterministic vertex ids across runs and platforms.
- **Output**: `positions: Vec<[f32; 3]>`, `normals: Vec<[f32; 3]>`, `indices: Vec<u32>`. `triangle_count()` is `indices.len() / 3`.

Formats:

- OBJ export: `# Gouge ...` comment, `v`, `vn`, `f a//a b//b c//c` with 1-based indices. OBJ import: `v`, `f` with `v`, `v/vt`, `v//vn`, `v/vt/vn`, triangles and convex polygons (fan triangulation), negative (relative) indices.
- PLY export: ASCII header, binary little-endian body, `float x y z`, `float nx ny nz`, `list uchar int vertex_indices`.
- STL export: binary, 80-byte header, triangle count `u32`, then 50 bytes per triangle.
- Voxelization (`gouge-core/src/voxelize.rs`): rasterizes triangles into a narrow-band grid, then determines inside/outside with an even-odd scanline test in YZ and fills solid columns. Output is a new `Volume` at the requested resolution.

### Renderer (`gouge-render/src/lib.rs`)

- wgpu 24. Adapter selection: request a default adapter with a fallback to any adapter; the adapter description is exposed as `adapter_description()` (`<name> (<backend>, <device type>)`), for example `llvmpipe (LLVM 20.1.2, 256 bits) (Vulkan, Cpu)`.
- `Camera { target, distance, yaw, pitch }`, orbit by yaw and pitch, pan by moving the target in the camera plane, zoom by distance. `fit_bounds(lo, hi, aspect)` frames a mesh. `ray(u, v, aspect)` returns the world ray under a viewport position for picking.
- `Material`: `Clay`, `Stone`, `Terracotta`, `Graphite`. Each is a colour, an ambient floor colour and shading parameters. The WGSL shader computes a soft key light, fill light, rim light, a Blinn-Phong highlight, a hemisphere ambient term and gamma output.
- Scene: backdrop clear colour `#0B0B0C`, a floor plane at the model's lowest point with a contact shadow and a faint grid of lines.
- `render_rgba` renders the scene to an offscreen texture at `width * supersample` by `height * supersample`, copies it back, reads it on the CPU and box-filters it down to the output size. `write_png` encodes RGBA8 with the `png` crate.
- The same `Renderer` is reused by the CLI, the MCP server and the editor (the editor feeds the RGBA buffer to an egui texture).

## Interfaces

### `.gouge` file format (version 1, little-endian)

```
offset  size  contents
0       6     magic "GOUGE\0"
6       2     format version u16 = 1
8       4     JSON header length u32
12      n     JSON header (UTF-8)
12+n    ...   f32 samples: one block per active block, 729 floats each (9^3, x fastest, then y, then z), in sorted block coordinate order
...     ...   u8 masks: 512 bytes per mask block, in sorted block coordinate order
```

JSON header:

```json
{
  "format_version": 1,
  "gouge_version": "0.2.0",
  "name": "head",
  "res": 224.0,
  "symmetry_x": false,
  "columns": [{"x": 0, "y": 0, "runs": [[12, 14], [16, 17]]}],
  "blocks": [[bx, by, bz], ...],
  "masks": [[bx, by, bz], ...]
}
```

- `blocks` lists every active block in sorted coordinate order. `masks` lists every mask block likewise. Sample and mask payloads follow in that order.
- `columns` carries the solid z-ranges per block column. A run `[a, b)` means block z-indices a to b-1 are solid.
- Reading checks the magic, the format version and the payload length. Unknown versions fail with `unsupported .gouge format version N (this build reads 1)`.

### CLI

`gouge` with the global option `--threads N` and the commands `new`, `open`, `info`, `brush`, `remesh`, `import`, `export`, `render`, `batch`, `mcp`. See [CLI.md](CLI.md).

### MCP

`gouge mcp`, JSON-RPC 2.0 over stdio, 16 tools (including `history` and `set_history_budget`; `remesh` takes `voxel_size_mm` and `smooth`). See [MCP.md](MCP.md).

### Editor

`gouge-editor` with optional `--open`, `--demo stone`, `--screenshot`, `--social-card`, `--width`, `--height`, `--smoke-test`, `--version`. See [CLI.md](CLI.md#gouge-editor-desktop-app-binary).

- Layout: top bar (mark, wordmark, document name, New, Open, Save, Import, Export OBJ, Export PLY, Undo, Redo), left brush rail, viewport with an overlay pill, busy chip and control hints, right inspector (brush controls, remesh with unit toggle and seam smoothing, material, last-remesh summary, document stats), status bar with resolution, triangles, volume memory and undo history memory.
- Viewport interaction: left drag sculpts; right drag orbits; Shift + right drag or middle drag pans; wheel zooms. Each live drag opens a `StrokeSession` at press, sends only new dabs per step, and commits one undo step on release.
- Mesh extraction runs on a worker thread with a generation counter; the previous mesh stays visible and the busy chip shows while a new mesh is built. `wait_for_mesh()` blocks for screenshots and exports.
- Dropping `.gouge` or `.obj` files on the window opens or imports them, with a drop overlay while files hover.
- Shortcuts: Ctrl/Cmd+Z undo, Ctrl/Cmd+Shift+Z or Ctrl/Cmd+Y redo, Ctrl/Cmd+S save (save-as when no path), Ctrl/Cmd+O open, Ctrl/Cmd+N new, Escape closes dialogs.
- Dialogs: New (shape and resolution) is an in-app dialog. Open, Save As, Import OBJ (path and resolution), Export OBJ and Export PLY use native dialogs through `rfd` 0.15 (XDG desktop portal on Linux).
- `--screenshot`: runs the same UI through egui-wgpu on an offscreen texture, applying texture updates from two warm-up passes, then reads the RGBA texels back and writes a PNG.

## Determinism

- Blocks, masks and columns are kept in sorted order and visited in that order in extraction, remesh and file writing.
- No hash-map iteration order reaches the output. Parallel jobs write into slots indexed by sorted block order, so the output is the same for any thread count (golden tests compare v0.1.0 hashes with 1, 2 and 4 threads).
- Tests check byte-identical OBJ export from two independent MCP servers running the same script, byte-identical `.gouge` files from the same inputs, and identical triangle counts.

## Testing

| Suite | Tests | Covers |
| --- | --- | --- |
| `crates/gouge-core/tests/engine.rs` | 16 | Starter shapes, sparse band storage, snap and raycast, each brush, masks, symmetry, grab, stroke spec, multi-step undo/redo, remesh shape keeping and detail, `.gouge` round trip, determinism |
| `crates/gouge-core/tests/golden.rs` | 2 | Field hashes against v0.1.0 with 1, 2 and 4 threads (head strokes, sphere remesh) |
| `crates/gouge-core/tests/v02.rs` | 7 | Local undo and redo replay, session stroke equals `apply_stroke`, budget trimming, remesh options and errors, v0.1.0 file load, solid-column regression, idempotent solid columns |
| `crates/gouge-mesh/tests/mesh.rs` + `golden.rs` | 8 | Cube faces, extraction determinism and scaling, OBJ round trip and parser, PLY/STL layout, triangle counts, mesh hash against v0.1.0 |
| `crates/gouge-app/tests/input.rs` | 4 | Headless egui input: strokes, background extraction, local undo, Ctrl+Z/Ctrl+Y, dropped `.gouge`/`.obj` files |
| `crates/gouge-mcp/tests/protocol.rs` | 7 | Handshake, tool list, full session, stroke spec and import paths, error paths, determinism, v0.2 options (history, remesh mm/smooth) |
| `crates/gouge-cli/tests/cli.rs` | 9 | Version and help, new/open/info, brush/symmetry/remesh, export formats and import, PNG render, batch pipeline, error cases, `gouge mcp` stdio subprocess, v0.2 options and thread determinism |

Total: 53 tests. `cargo test --workspace` runs them all.
