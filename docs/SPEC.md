# Gouge specification (v1.1.0)

This document describes what v1.1.0 is, how the parts fit, and the formats and invariants the code keeps.

## Goal

A free, MIT-licensed sculpting engine that holds tens of millions of polygons in a normal amount of memory, works headless for automation, and ships a native desktop editor. Rust, wgpu, one Cargo workspace, no network access at runtime.

## Non-goals for v1.1.0

These stay out of v1.1.0 (see [ROADMAP.md](ROADMAP.md)) and are not hidden behind dead buttons:

- **Adaptive remesh density.** Requested for v1.0.0 only if it fit without regressions; it does not. The block engine, resampler, dual contouring, multires propagation, split, retopology and the `.gouge` format all assume one resolution per level (8 x 8 x 8 blocks on a uniform grid). A variable voxel size would have to be carried through every one of those paths and changes in all six areas touched by this release, with a real regression risk on the features shipped here. One resolution per level stays.
- **Trained AI models or live-verified hosted providers.** v1.0.0 keeps the v0.6.0 offline curated shape grammar and silhouette inflation; the optional hosted provider is mock-tested only.
- **ZRemesher-style all-quad edge-loop layout.** Retopology is quad-dominant triangle pairing on a decimated dual-contouring mesh. Loop guidance follows a tangent field (guides and curvature) and reports honest loop statistics; it does not build a quad layout from scratch and is not all-quad.
- **True all-quad output.** Quad-dominant output pairs triangles where the pair is nearly planar; the rest stay triangles.
- **GPU compute brushes.** Brushes run on the CPU, on several threads; partial re-extraction of changed blocks is not in v1.0.0.
- **Tablet pressure and pen input.** Lazy mouse is path smoothing only; there is no pressure curve, no pressure-driven radius or strength, and no trailing anchor ring in the viewport.
- **Custom materials or per-subtool material export.** The four built-in materials have fixed colours; per-subtool materials shade renders, not OBJ/PLY export, and vertex colour still wins where it is supplied.
- **Viewport-limited or undoable symmetry.** Symmetry is a document flag applied to the whole stroke (radial is around Y only, capped at 32 copies) and `set_symmetry` is not an undo step.
- **Full colour in STL.** STL has no colour; use PLY or OBJ for vertex colour.

## Workspace layout

```
crates/
  gouge-core/    headless engine: volume, brush, paint, doc, shapes, fileio, voxelize
  gouge-mesh/    extraction and mesh I/O: dual contouring, OBJ, PLY, STL
  gouge-render/  wgpu viewport renderer: camera, materials, scene, PNG
  gouge-app/     gouge-editor: library (theme, icons, app UI, demo, screenshot) plus binary
  gouge-cli/     gouge binary: clap commands, batch runner
  gouge-mcp/     MCP server over stdio: JSON-RPC, 56 tools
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
- Colour (v0.5.0): separate sparse blocks of RGB bytes, one triple per grid sample (729 x 3 = 2,187 bytes per block), stored in `Volume.color: HashMap<BCoord, Box<[u8; COLOR_BLOCK_BYTES]>>` per level. Unpainted samples are (0,0,0); pure black therefore reads as unpainted. Unpainted vertices use the paint base colour (0.70, 0.65, 0.57). Only blocks with painted cells are stored.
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
- Symmetry (v1.1.0): `Symmetry { x, y, z, radial }` in `brush.rs`. `transform(p, n, d)` yields the dab images: mirror across X = 0, Y = 0 and Z = 0 for each enabled plane (up to 8), then `radial` copies rotated around the Y axis by `k * 360 / radial` degrees for `k = 1..radial` (`radial_count()` is `radial.clamp(1, 32)`; 1 means off). An image is dropped when its world position is within 1e-6 units of an image already listed, so a dab on a mirror plane or on the Y axis is applied once; this matches the old `|x| > 1e-6` X mirror rule. `BrushParams.symmetry_x/y/z/radial` carry the setting (`BrushParams::symmetry()`); `SculptDoc::symmetry()` combines the document flags, `set_symmetry(Symmetry)` sets all four (not an undo step). Sculpt strokes (`stroke_dabs_impl`), polypaint (`paint_color`) and polygroup paint (`paint_group`) all expand their points through `Symmetry::images`. `apply_stroke` uses the params as given; the CLI, MCP server and editor compute them from the document and their own overrides. A `StrokeSpec` can override `symmetry_y`, `symmetry_z`, `radial` and `lazy` for that call only.
- Lazy mouse (v1.1.0): `BrushParams.lazy` is a radius in world units (0 = off). When it is above zero, `lazy_path(points, radius, step, with_tip)` builds the anchor path: the stroke polyline is resampled at fine steps of `max(0.2 * lazy, voxel, 1e-4)`, an anchor starts at the first point and follows the path point that is exactly `lazy` behind the cursor (arc length), emitting a dab every `step = max(spacing * radius, 0.5 * voxel)`; when the cursor is closer than `lazy` to the end (always true at the last sample of a one-shot stroke, i.e. `with_tip`), the anchor catches up to the cursor point and each intermediate catch-up step is emitted. Zero lazy returns the points unchanged, so the plain path, old stroke results and golden hashes are identical. A live `StrokeSession` uses the same function over the whole stroke so far (with the tip only at `finish_stroke`), and the committed result equals one `apply_stroke` call.
- Undo: `Entry::Blocks { level, before, dabs, higher_before }` holds the first-touch snapshot of every block and mask block a stroke changed on its level, the higher-level blocks changed by propagation, and the dab list. Undo restores them and makes the stroke's level active; redo restores the before state, replays the dabs and repeats the propagation, which is exact. `Entry::Remesh { level, before_levels, opts }` holds `levels[level..]` before a remesh (higher levels are removed by a remesh); redo runs the same deterministic remesh. `Entry::Levels { before_levels, before_active, action }` covers subdivide and delete higher levels.
- History budget: 1 GiB by default (64 KiB minimum, `set_history_budget`). The oldest entries are dropped over budget; the newest entry is always kept. `undo_depth()`, `redo_depth()`, `can_undo()`, `can_redo()` and `history_bytes()` report the state. History is kept in memory and is not written to `.gouge` files.
- Live strokes: `StrokeSession` (`begin_stroke`, `step_stroke`, `finish_stroke`) applies only new preview dabs per step and applies the final dabs, including the tip dab, in `finish_stroke`. The committed stroke is byte-identical to one `apply_stroke` call.
- Applying a new edit clears the redo stack.
- Stroke statistics: `{brush, dabs, blocks_changed, triangles_before, triangles_after}`. `blocks_changed` is the larger of changed block count and changed mask block count; a block is counted only when its samples changed (v0.1.0 counted every target block). Mesh triangle counts are filled in by callers that extract a mesh.

### Multires levels (`gouge-core/src/doc.rs`, `gouge-core/src/remesh.rs`)

- `SculptDoc` keeps a level stack `levels: Vec<Volume>`. `levels[0]` is the base field; each higher level doubles the resolution of the one below (16 -> 32 -> 64 ...). At most 6 levels and 8192 voxels per unit (`MAX_LEVELS`, `MAX_LEVEL_RES`).
- `volume` always equals `levels[active_level]`; existing callers that read `doc.volume` see the active level.
- `subdivide()` resamples the current top level at twice its resolution (trilinear, deterministic), pushes it, and makes it active. `set_level(n)` makes level `n` active and is not an undo step. `delete_higher_levels()` drops every level above the active one. `levels_info()` reports count, active level and per-level resolution, block counts and memory.
- Each level is a complete sparse field. High-frequency sculpting done at a high level is stored in that level's blocks; the lower levels are untouched.
- Stepping down switches the active volume to the lower level. Stepping back up shows the high level again with all of its detail.
- Sculpting on a lower level propagates its low-frequency change to every higher level: for each sample of a higher level, the value becomes `clamp(old + clamp(ratio * low_after) - clamp(ratio * low_before))`, where `ratio = high.res / low.res` and the low samples are trilinear samples at the same world position. This keeps the high level's own detail and moves it with the low form. Since v1.0.0 `propagate_delta_changed(low_before, low_after, changed_blocks, high)` visits only blocks of a higher level that sit above a low-level block that actually changed, and caches the low-field patch for each such high block (`patch_trilinear`, bit-identical to `sample_trilinear`) when the grid ratio and origin are the standard ones; otherwise it falls back to the full pass. Propagation is parallel over candidate blocks and deterministic. `finish_stroke` and redo pass the changed block coordinates; remesh propagation passes `None`.
- Undo entries record the level they belong to. Undoing a stroke on a lower level restores the changed blocks on that level and the `higher_before` propagated blocks on every higher level, and switches to the stroke's level. Undoing a remesh restores the levels it changed. `subdivide` and `delete_higher_levels` are undoable. `set_level` is not.
- `remesh_with` and `remesh` act on the active level and since v1.0.0 **keep higher levels**: the remesh delta is propagated from the remeshed level into each higher level with `propagate_delta_changed(..., None)`. Layers on the remeshed level are pruned (the undo entry keeps them).

### Remesh

`SculptDoc::remesh(new_res)` or `remesh_with(RemeshOptions { res, voxel_size_mm, smooth, snap_grid, project, fill_holes, hole_limit_blocks })` (8 to 8192 voxels per unit; one world unit is 100 mm):

1. Keep `levels[active..]` by reference as the undo entry; levels above the active one stay in the stack and receive the propagated delta after resampling.
2. Resolve the new resolution (`res`, or `res_for_voxel_mm(voxel_size_mm)`; both must agree within 0.5 voxels per unit if given together).
3. Grid origin: with `snap_grid`, the origin is moved to `(origin * new_res).round() / new_res` on each axis. Origin times resolution is then a whole number and the shape moves by at most half a new voxel on each axis.
4. For each active block of the old volume, and each new block whose bounds overlap the old block's voxel neighbourhood expanded by one voxel, sample the old field at new grid points that fall within the active band of the old field (trilinear). New blocks that contain surface-band samples become active.
   - With `project`, each sample inside the band is replaced by the signed distance to the old zero level set found with up to 4 Newton steps along the old field gradient (`q -= grad * (f / |grad|^2)`, step clamped to 2 old voxels; fallback to the trilinear value when the step leaves the band). The sign comes from the trilinear value. Cost: up to 4 gradient evaluations (each 8 corner samples with 6 neighbours) per new grid point inside the band, so a projected remesh takes several times longer than a plain one. Measured effect on surface accuracy is small: see [PERFORMANCE.md](PERFORMANCE.md).
5. Rebuild solid columns: a new column is solid where the sampled field is negative and no block is stored.
6. If `smooth` is above zero (0 to 4, clamped), run that many 0.5-weighted Laplacian passes over the active band.
7. With `fill_holes`, flood-fill Empty blocks from the padded border of the block bounding box; Active and Solid blocks are walls. Every enclosed Empty component with at most `hole_limit_blocks` blocks (default 64) is marked fully solid. Holes smaller than one block (8 voxels) are not detected; cavities larger than the limit stay open. Cost: one pass over the block bounding box. Measured hole counts on smooth sculpts are 0; the option is for noisy or sealed geometry.
8. Carry attributes to the new grid (`carry_attributes`): mask, polygroup and colour blocks of the old level are copied to the new grid by the nearest old grid point; the counts are `masks_kept`, `groups_kept`, `colors_kept`. Higher levels keep their own attribute blocks. Layers on the remeshed level are removed (undo restores them) and `layer_bases` are refreshed.
9. Propagate the low-frequency delta into every higher level and return `{old_res, new_res, old_active_blocks, new_active_blocks, memory_bytes, voxel_size_mm, smooth_passes, snapped_grid, projected, holes_filled, hole_blocks_filled, removed_higher_levels (always 0 since v1.0.0), higher_levels_kept, masks_kept, groups_kept, colors_kept}`.

Resampling, projection and smoothing run on the worker threads and give the same result for any thread count.

Adaptive density (a finer voxel size where strokes happened) is **not** implemented in v1.0.0; see the non-goals above for the reason.

Shapes survive remeshing because the field is resampled, not regenerated. Interior samples beyond the old band depth stay clamped; that only affects cavities deeper than the band, not the visible surface.

### Starter shapes (`gouge-core/src/shapes.rs`)

`sphere`, `cube`, `cylinder`, `cone`, `torus`, `head`, `blob` (`SHAPE_NAMES`). Each is an analytic signed distance function sampled only in the active band, so creation time and memory follow surface area. `head` is a stylized skull with jaw, brow, nose, lips, ears and neck. `blob` is a soft union of four ellipsoids. `cylinder`, `cone` and `torus` were added in v0.5.0 for insert mesh.

### Meshing (`gouge-mesh/src/lib.rs`)

Dual contouring on the sparse grid:

- **Vertices**: one per sign-changing cell. Normals are the field gradient at the edge crossings. The vertex minimizes the quadratic error function of the cell's edge crossing points, regularised toward the cell centre and clamped to the cell.
- **Quads**: one per sign-changing grid edge. The four cells around the edge each contribute their vertex. Quads are split into two triangles with outward winding (determined by the sign of the edge's lower sample and the axis). Cells that are not active are skipped, so a quad is emitted only when all four cells own a vertex.
- **Vertex numbering**: per active block, a 512-bit mask (8 x 8 x 8 cells) records which cells own a vertex. Blocks are visited in sorted coordinate order; a prefix sum of popcounts gives deterministic vertex ids across runs and platforms.
- **Output**: `positions: Vec<[f32; 3]>`, `normals: Vec<[f32; 3]>`, `indices: Vec<u32>`. `triangle_count()` is `indices.len() / 3`.

Formats:

- OBJ export: `# Gouge ...` comment, `v` (with `r g b` appended when the mesh has colour: `v x y z r g b`), `vn`, `f a//a b//b c//c` with 1-based indices. OBJ import: `v`, `f` with `v`, `v/vt`, `v//vn`, `v/vt/vn`, triangles and convex polygons (fan triangulation), negative (relative) indices.
- PLY export: ASCII header, binary little-endian body, `float x y z`, `float nx ny nz`, `uchar red green blue` when the mesh has colour, `list uchar int vertex_indices`.
- STL export: binary, 80-byte header, triangle count `u32`, then 50 bytes per triangle. STL has no colour, mask or group data.
- Voxelization (`gouge-core/src/voxelize.rs`): rasterizes triangles into a narrow-band grid, then determines inside/outside with an even-odd scanline test in YZ and fills solid columns. Output is a new `Volume` at the requested resolution.
- Decimation (`decimate.rs`): quadric error metric (Garland-Heckbert style) edge collapse. Each vertex carries a symmetric 4x4 error quadric; boundary vertices get two extra perpendicular constraint planes with weight 100 so open borders and seams stay put; an interior edge that touches a boundary vertex is never collapsed and a boundary edge is collapsed only into itself; non-manifold edges are frozen. Collapse cost is the quadric error of the best of the edge midpoint and both endpoints; ties break by edge id, so the result is deterministic with no randomness. Degenerate input triangles are dropped first and normals are recomputed. `decimate_mesh(mesh, target_ratio)` clamps the ratio to 0.01..=1 and returns `(Mesh, DecimateStats { before_triangles, after_triangles })`. The error stays bounded by the sum of collapsed quadric errors; tests check volume drift and a Hausdorff-style distance bound (see `tests/decimate.rs`).
- Quad-dominant output (`quads.rs`): `quad_faces(mesh, max_angle_deg)` pairs two triangles that share an edge when the four corners form a convex, nearly planar quad (adjacent face normals within the angle limit, the diagonal is the shorter one and the other diagonal lies inside). Leftover triangles stay triangles. OBJ and PLY can then be written with mixed 3- and 4-sided faces (`write_obj_quads`, `write_ply_quads`); STL stays triangles. Measured on the stone head (574,696 triangles): 271,245 quads and 32,206 triangles, so 89% of the 303,451 faces are quads; after 0.25 decimation 60,599 of 83,075 faces (73%) are quads. This is **partial** quad output: not an all-quad mesh and not a retopology tool. Since v1.0.0 `quad_faces_guided(mesh, max_angle_deg, Some(dirs))` produces the same kind of faces ranked by a per-vertex tangent direction field (see the v1.0.0 section), and `obj_string_faces`, `write_obj_faces`, `write_ply_faces` write an explicit face list so retopology exports match the reported loop-guided quads.

### Renderer (`gouge-render/src/lib.rs`)

- wgpu 24. Adapter selection: request a default adapter with a fallback to any adapter; the adapter description is exposed as `adapter_description()` (`<name> (<backend>, <device type>)`), for example `llvmpipe (LLVM 20.1.2, 256 bits) (Vulkan, Cpu)`.
- `Camera { target, distance, yaw, pitch }`, orbit by yaw and pitch, pan by moving the target in the camera plane, zoom by distance. `fit_bounds(lo, hi, aspect)` frames a mesh. `ray(u, v, aspect)` returns the world ray under a viewport position for picking.
- `Material`: `Clay`, `Stone`, `Terracotta`, `Graphite`. Each is a colour, an ambient floor colour and shading parameters. The WGSL shader computes a soft key light, fill light, rim light, a Blinn-Phong highlight, a hemisphere ambient term and gamma output.
- Scene: backdrop clear colour `#0B0B0C`, a floor plane at the model's lowest point with a contact shadow and a faint grid of lines.
- `render_rgba` renders the scene to an offscreen texture at `width * supersample` by `height * supersample`, copies it back, reads it on the CPU and box-filters it down to the output size. `write_png` encodes RGBA8 with the `png` crate.
- Vertex colour (v0.5.0): `GpuVertex` adds a `color` attribute; the shader uses it as albedo when `SceneMesh.colors` is supplied. `gouge_mesh::view_colors(&mesh, mode)` builds the colours for the four `VIEW_MODES`: `clay` (no colours, material only), `painted` (stored colour or paint base), `mask` (blend toward 0.16, 0.42, 0.95 by vertex mask) and `polygroup` (8-colour palette by vertex group id). `render --view`, MCP `render_viewport.view` and the editor view switch pass the mode.
- Per-subtool materials (v1.1.0): `GpuVertex` adds a flat `mat` attribute (location 3, `f32` slot: clay 0, stone 1, terracotta 2, graphite 3). `Globals` carries the four palette colours (`mats`), their deep colours (`mat_deep`) and `mat_flags.x = 1` when `SceneMesh.materials` supplies one slot per vertex; the fragment shader picks `mats[mi]` / `mat_deep[mi]` by `round(mat)` in that case. Vertex colour, when supplied, still overrides albedo. `render_mesh_png` passes no slots and shades one material as before.
- The same `Renderer` is reused by the CLI, the MCP server and the editor (the editor feeds the RGBA buffer to an egui texture).

## Interfaces

### `.gouge` file format (version 6, little-endian)

```
offset  size  contents
0       6     magic "GOUGE\0"
6       2     format version u16 = 6
8       4     JSON header length u32
12      n     JSON header (UTF-8)
12+n    ...   per subtool: per level, f32 samples for each active block (729 floats, 9^3, x fastest, then y, then z) in sorted block order, then u8 masks (729 bytes; 0 = free, 255 = protected) for each mask block in sorted block order, then u8 groups (729 bytes; 0 = ungrouped, 1..255 = polygroup id) for each group block in sorted block order, then RGB colour bytes (729 x 3 = 2,187 bytes; 0,0,0 = unpainted) for each colour block in sorted block order; after the last level of that subtool, for each layer in header order, f32 delta samples (729 floats) for each block listed in the layer, in sorted block order
```

JSON header (v6):

```json
{
  "format": "gouge",
  "format_version": 6,
  "gouge_version": "1.1.0",
  "name": "head",
  "symmetry_x": false,
  "symmetry_y": false,
  "symmetry_z": false,
  "radial": 1,
  "active_subtool": 0,
  "subtools": [
    {
      "name": "base",
      "visible": true,
      "material": "clay",
      "active_level": 1,
      "active_layer": 0,
      "layers": [
        {
          "name": "brow ridge",
          "level": 1,
          "strength": 1.0,
          "muted": false,
          "deltas": [[bx, by, bz], ...]
        }
      ],
      "levels": [
        {
          "res": 224.0,
          "origin": [0.0, 0.0, 0.0],
          "solid": [{"x": 0, "y": 0, "ranges": [[12, 14], [16, 17]]}],
          "blocks": [[bx, by, bz], ...],
          "masks": [[bx, by, bz], ...],
          "groups": [[bx, by, bz], ...],
          "colors": [[bx, by, bz], ...]
        }
      ]
    }
  ]
}
```

- `symmetry_x`, `symmetry_y`, `symmetry_z` and `radial` are the document symmetry (v1.1.0; `radial` is 1..=32 and out-of-range values from a file are clamped, missing fields default to false/false/false/1).
- Each subtool has its own level stack: `levels[0]` is the base field and each higher level doubles the resolution; `active_level` is the active level of that subtool on save. `active_subtool` is the active subtool index. `active_layer` is the selected morph layer index or null; `layers` lists the subtool's morph layers in display order (added in version 5; empty list or absent in older files).
- Each layer stores the name, the level it belongs to, its strength (-1..=1), whether it is muted, and the sorted block coordinates of its delta blocks; the 729-float delta blocks follow that subtool's level payloads. A layer delta is in field (voxel) units of its level: evaluated level = `clamp(base + sum(effective_strength * delta))`. The stored level field is the evaluated field; the base is reconstructed on load (evaluated minus the layer sum for blocks with layers) and kept in memory.
- Per level, `blocks`, `masks`, `groups` and `colors` list active, mask, group and colour blocks in sorted coordinate order; that level's sample, mask, group and colour payloads follow in that order. `colors` was added in version 4; unpainted levels have an empty list. `solid` carries the solid z-ranges per block column; a run `[a, b)` means block z-indices a to b-1 are solid.
- The reader accepts version 1 (flat header with `res`, `origin`, `solid`, `blocks`, `masks` and one payload), version 2 (one level stack with `active_level`), version 3 (subtools, masks and groups), version 4 (colour blocks), version 5 (morph layers) and version 6 (Y/Z symmetry and radial); all open and rewrite as version 6. Versions 1 to 5 headers parse with default symmetry (off, radial 1) and versions 3 and 4 with default (empty) layer fields. The writer always writes version 6. Unknown versions fail with a message naming the supported versions (1 to 6); trailing bytes and truncation are errors. A file with symmetry off has the same layout and size as under version 5 apart from the version number and `gouge_version`.

### CLI

`gouge` with the global option `--threads N` and the commands `new`, `open`, `info`, `brush`, `remesh`, `subdivide`, `levels`, `set-level`, `delete-higher`, `retopo`, `layers`, `layer-add`, `layer-select`, `layer-strength`, `layer-mute`, `layer-remove`, `layer-bake`, `symmetry`, `groups`, `group-paint`, `group-fill`, `group-clear`, `mask-group`, `mask-grow`, `mask-shrink`, `mask-invert`, `mask-clear`, `mask-cavity`, `paint`, `paint-fill`, `paint-clear`, `pick-color`, `insert-mesh`, `subtools`, `subtool-add`, `subtool-select`, `subtool-rename`, `subtool-visible`, `subtool-duplicate`, `subtool-remove`, `subtool-merge`, `subtool-split`, `subtool-material`, `import`, `export`, `render`, `batch`, `mcp`. `new` and `brush` take `--symmetry-x`, `--symmetry-y`, `--symmetry-z`, `--radial N`; `brush` takes `--lazy R`; `symmetry` takes any subset of `--x`, `--y`, `--z` (true|false) and `--radial N`; `subtool-material` takes `--index`, `--material`. Remesh takes `--snap-grid`, `--project`, `--fill-holes`, `--hole-limit`; export takes `--decimate`, `--quads` and `--all`; render takes `--wireframe`, `--retopo N` and `--view`; paint takes `--points`, `--color`, `--radius`, `--strength`; `paint-fill` takes `--color`, `--group`; `mask-cavity` takes `--threshold`, `--invert`; `insert-mesh` takes `--shape` or `--file`, `--at`, `--size`, `--rotation`, `--mirror-x`, `--no-remesh`; `retopo` takes `--target-quads`, `--guides`, `--curvature`, `--no-loops`, `--out`, `--json`; the layer commands take `--name` (add), `--layer` (select/strength/mute/remove/bake), `--none` (select), `--strength`, `--muted`. See [CLI.md](CLI.md).

### MCP

`gouge mcp`, JSON-RPC 2.0 over stdio, 56 tools: the 48 v0.6.0 tools plus `layers`, `add_layer`, `select_layer`, `set_layer_strength`, `set_layer_muted`, `remove_layer`, `bake_layer` and `set_subtool_material`; `set_symmetry` takes any subset of `x`, `y`, `z`, `radial`; `create_document` takes `symmetry_y`, `symmetry_z`, `radial`; `apply_stroke` takes `symmetry_y`, `symmetry_z`, `radial`, `lazy`; `retopo` takes `loops` (default true) and reports loop and before/after distance stats; `split_subtool` reports levels and attribute counters; `sculpt_info` reports `format_version`, `symmetry_y`, `symmetry_z`, `radial`, `layer_count` and `layers`; `render_viewport` takes `view` and reports `view`, `vertex_color` and `subtool_materials`; `export_mesh` reports `color`. See [MCP.md](MCP.md).

### Editor

`gouge-editor` with optional `--open`, `--demo stone`, `--view MODE`, `--tab NAME`, `--screenshot`, `--social-card`, `--width`, `--height`, `--smoke-test`, `--version`. See [CLI.md](CLI.md#gouge-editor-desktop-app-binary).

- Layout: top bar (mark, wordmark, document name, New, Open, Save, Import, Export OBJ, Export PLY, Undo, Redo), left brush rail, viewport with an overlay pill, busy chip and control hints, right inspector with a tab row (**Sculpt**, **Paint**, **Topology**, **Subtools**, **Export**) so each tab fits at 1440 x 900 without scrolling below the fold, status bar with resolution, triangles, volume memory and undo history memory. Sculpt holds brush controls, the Symmetry row (X, Y, Z buttons, Radial drag value 1 to 16) and Lazy mouse slider (0 to 0.20), Multires, Remesh and material; Paint holds the view switch, colour palette/hex/Pick, colour brush toggle, Fill/Fill group/Clear paint, painted cell readout, Insert mesh and Mask cavity; Topology holds Polygroups, mask ops, Retopology and Split group; Subtools holds the Blockout section (v0.6.0: prompt, optional image path, seed, resolution, smooth passes, Mirror X, Hosted (Stability), Run blockout, preset hint, result line) above the subtool list and actions, and the **Morph layers** section (v1.0.0) below them: one row per layer (select, mute, strength, bake, remove), Add layer and Base, fitting at 900 px (Add layer at y = 714..730); Export holds decimation, quad-dominant toggle and export buttons.
- Viewport interaction: left drag sculpts (or paints colour when the colour brush is on); right drag orbits; Shift + right drag or middle drag pans; wheel zooms. Each live drag opens a `StrokeSession` at press, sends only new dabs per step, and commits one undo step on release. With the Retopology Guide tool on, a left drag records a guide polyline snapped to the surface instead. The viewport shows the active subtool; merged visible subtools are used for export `--all` and renders. Viewport bottom-left buttons set camera presets (Front yaw 0 / pitch 0, 3/4 yaw 0.62 / pitch 0.20, Side yaw pi/2 / pitch 0, Back yaw pi / pitch 0, Top yaw 0 / pitch 1.40) and toggle the Wire overlay; the hint line sits one row above them.
- Mesh extraction runs on a worker thread with a generation counter; the previous mesh stays visible and the busy chip shows while a new mesh is built. `wait_for_mesh()` blocks for screenshots and exports.
- Dropping `.gouge` or `.obj` files on the window opens or imports them, with a drop overlay while files hover.
- Shortcuts: Ctrl/Cmd+Z undo, Ctrl/Cmd+Shift+Z or Ctrl/Cmd+Y redo, Ctrl/Cmd+S save (save-as when no path), Ctrl/Cmd+O open, Ctrl/Cmd+N new, Escape closes dialogs. Since v1.1.0, when no text field has focus: `[` / `]` scale brush radius by 0.9 / 1.1; `,` / `.` change strength by -0.05 / +0.05 (clamped to -1..1).
- Dialogs: New (shape and resolution) is an in-app dialog. Open, Save As, Import OBJ (path and resolution), Export OBJ and Export PLY use native dialogs through `rfd` 0.15 (XDG desktop portal on Linux).
- `--screenshot`: runs the same UI through egui-wgpu on an offscreen texture, applying texture updates from two warm-up passes, then reads the RGBA texels back and writes a PNG.

## v0.4.0 topology tools

- **Polygroups.** `Volume.group` holds one `u8` per voxel in sparse blocks (same layout as masks), on every level. Id 0 is ungrouped, 1..255 are groups. `SculptDoc::paint_group(points, radius, group)` writes the group on band cells inside the radius around each point; `fill_group(seed, group)` requires a seed within one cell of the surface and sets every surface cell of the active level to that group (it does not stop at painted borders); `clear_groups` and `groups_info` (id, cells, blocks) complete the API. All are undoable.
- **Mask ops.** `mask_by_group(group, invert)` sets 255 on cells whose group matches (all other cells 0) or the inverse; `grow_mask(steps)` and `shrink_mask(steps)` dilate and erode by 6-neighbour layers; `invert_mask` flips 0 and 255; `clear_mask` removes mask blocks. All undoable and saved per level.
- **Subtools.** `SculptDoc` keeps `subtools: Vec<SubTool>` with `name`, `levels`, `active_level`, `visible`, `material`. The active subtool's stack stays in `levels`/`active_level`. Operations: `add_subtool(name, volume, material)`, `switch_subtool(index)`, `rename_subtool`, `set_subtool_visible`, `set_subtool_material`, `duplicate_subtool` (name `<name> copy`), `remove_subtool` (the last one cannot be removed), `merge_subtool(source)` (pointwise-minimum union on the active level, source resampled if its resolution or origin differs, source removed, higher levels of the active subtool dropped), `apply_split`. Each is one undo entry; level entries record the subtool index.
- **Split by polygroup.** In v0.4.0, `gouge_mesh::split_by_polygroup(doc, group)` labelled extracted triangles by the group at their centroid cell and voxelized the triangle soups into two single-level parts named `<name> · group <id>` and the source, losing masks, polygroups and higher levels. Since v1.0.0 it splits on the voxel grids of every level and keeps levels, masks, polygroups and colour; see the v1.0.0 section.
- **Retopology.** `gouge_mesh::retopo_volume(&Volume, &RetopoOptions)` where `RetopoOptions { target_quads, guides, curvature }`. Working resolution `vol.res * sqrt(target_quads / (40 * blocks))` clamped to 8..vol.res; field resampled there with `resample_volume_opts`, extracted, collapsed with curvature- and guide-weighted QEM to roughly `2 * target_quads` triangles (`decimate_mesh_weighted`: collapse cost divided by mean endpoint weight; guide distance adds weight; curvature raises weight), then paired into quads. `RetopoStats` reports quads, triangles, faces, quad_percent, vertices, source_res, retopo_res, extracted_triangles, mean_surface_distance, max_surface_distance (vertex-to-active-level surface), boundary_edges, guides, curvature. Deterministic. Since v1.0.0 it adds `loops` (edge-loop guidance, default on), loop statistics and before/after distances; see the v1.0.0 section.
- **Format v3.** Header `{format, format_version: 3, gouge_version, name, symmetry_x, active_subtool, subtools: [{name, visible, material, active_level, levels: [{res, origin, solid, blocks, masks, groups}]}]}`; payload per subtool per level: blocks (f32), masks (u8), groups (u8). Readers accept versions 1, 2 and 3; versions above 3 are rejected with a message naming the supported versions; trailing bytes or truncation are errors. Deterministic byte output.
- **Export and render.** `export` / `export_mesh` default to the active subtool; `--all` / `"all": true` merge all visible subtools in index order. Decimation and quad pairing apply to whichever mesh is exported. `render` and the editor viewport use the merged visible subtools with one material; `--wireframe` overlays edges and `render --retopo N` renders a retopology mesh.
- **Rules across operations.** Masks and polygroups: kept on level switch, save/load and undo/redo; new subdivided levels start empty. Since v1.0.0 remesh carries them to the new grid and split copies them to both parts on every level (the target's own blocks survive a merge); in v0.4.0 remesh dropped them and split kept only the active level. Subtools: saved and loaded; hidden subtools are left out of merged exports and renders.

## v0.5.0 paint, masks and insert mesh

- **Polypaint** (`gouge-core/src/paint.rs`). `paint_color(points, radius, color, strength)` snaps each point to the surface, places dabs along the path (spacing like sculpt strokes) and blends band cells within the radius toward the colour by falloff and strength; cells with mask >= 128 are skipped and symmetry mirrors points across X = 0. `fill_color(color)` fills every surface cell of the active level; `fill_group_color(group, color)` fills cells of one polygroup; `clear_color()` removes every colour block; `color_info()` returns `{color_blocks, painted_cells, painted}`; `pick_color(point)` snaps and returns the blended colour and whether the cell has stored colour. All mutating calls return `ColorStats {action, cells, blocks_changed, color}` and are one undo entry each (history snapshots include colour blocks).
- **Cavity mask.** `mask_by_cavity(threshold, invert)` computes `cavity = -(sum6 - 6 f) * res * 0.5` at band cells and masks surface cells with `cavity > threshold` (inverse world units, default 1.0); `invert` masks every other surface cell. One undo entry. `grow_mask` uses a local block map (79 to 117 ms per step on the res-256 sphere).
- **Insert mesh.** `insert_volume` builds the SDF of a starter shape or voxelized OBJ on the active grid and min-unions it into the active level with position, scale to the largest dimension, XYZ Euler degrees and optional mirrored copy evaluated at the mirrored world point (one undo entry). With `remesh_join` it then calls `remesh_with(res, project: true)` at the same resolution (second undo entry). In v0.5.0 that join remesh dropped masks, polygroups, colour and higher levels; since v1.0.0 it carries them (see the v1.0.0 section). `insert_shape(name, at, size, rotation_deg, mirror_x, remesh_join)` builds the shape at `res.max(32.0)`. `InsertStats {source, mirrored, scale, target_res, merged_active_blocks, remesh}`.
- **Mesh attributes and export.** Extraction fills `Mesh.colors` only when the level has colour blocks, `Mesh.masks` only when it has mask blocks, and `Mesh.groups` only when it has group blocks. OBJ `v` lines append `r g b` and PLY adds `red green blue` when colours exist; STL writes geometry only. Decimation averages colours on collapse and keeps the maximum mask. Retopology samples the source colour at its output vertices. `view_colors` and `VIEW_MODES` are described under Renderer.
- **Format v4.** Per-level header adds `colors: [[bx, by, bz], ...]`; payload per subtool per level is blocks (f32), masks (u8), groups (u8) and colour blocks (u8 RGB, 2,187 bytes each). Readers accept versions 1, 2, 3 and 4 and rewrite as 4; versions above 4 are rejected with a message naming the supported versions; trailing bytes or truncation are errors. Unpainted documents have no colour blocks and are the same size as v3.
- **Rules across operations.** Colour, masks and polygroups: kept on level switch, save/load and undo/redo; new subdivided levels start empty. In v0.5.0 remesh dropped them on the remeshed level and split kept only the active level and lost masks and polygroups; since v1.0.0 remesh and split keep them all (v1.0.0 section).

## v0.6.0 blockout and optional hosted provider

- **Prompt grammar** (`gouge-core/src/blockout.rs`). `PROMPT_PRESETS` holds 10 `(name, prompt)` pairs: `mushroom-house`, `dragon-skull`, `round-vase`, `robot-torso`, `stone-tower`, `wooden-boat`, `old-tree`, `chair`, `table-lamp`, `creature`. `prompt_blockout(prompt, seed, res, smooth)` normalises the prompt (lowercase, collapsed spaces), picks a recipe by keyword (`has()` word matching: mushroom/toadstool/fungus, dragon/skull, vase/pot/urn/amphora/jug, robot/mech/android/torso/golem, tower/castle/fort/keep/turret, boat/ship/yacht/canoe/sailboat, tree/oak/pine, chair/stool/throne, lamp/lantern, creature/animal/cat/dog/bear/fox/mouse/rabbit/bunny), or builds a fallback recipe from the FNV-1a hash of the prompt. Each recipe is a list of added and subtracted primitives (ellipsoid, rounded box, capsule, torus with axis X/Y/Z) combined with smooth union (`smin`, k = 0.04 to 0.10 world units) and smooth subtraction (`smax` with k x 0.45), then a seed-driven non-uniform scale of 1 +/- 5% / 3% and an optional yaw and anisotropic scale for fallback prompts. The field is sampled on the same sparse block layout as starter shapes: blocks whose centre is more than `1.6 * 4 * sqrt(3) + BAND` voxels away are empty or solid; active blocks store 729 samples clamped to +/- BAND; `smooth_volume` runs 0 to 4 times. `tight_solid_bounds` scans negative grid samples in active blocks for geometry bounds (block-aligned bounds would be up to one block larger).
- **Image blockout** (`image_blockout`). `decode_blockout_image(bytes, source)` detects PNG (signature), BMP (`BM`) or PGM (`P2`/`P5`) from bytes, and rejects name/bytes mismatches. PNG uses `png` 0.17 with `normalize_to_color8` and supports grey, grey+alpha, RGB and RGBA. PGM reads ASCII or binary samples up to 16-bit; BMP reads uncompressed BI_RGB 8-bit palette, 24-bit and 32-bit, top-down or bottom-up. If any alpha is below 0.99, alpha > 0.5 is the silhouette and luminance inside (if it varies by more than 0.12) gives depth 0..1 (otherwise uniform 1). Otherwise the border-average luminance is the background, `c = |lum - bg| / maxdiff`, `c > 0.2` is the silhouette and depth is `c`; a flat image (maxdiff < 0.06) or an empty silhouette is an error. A two-pass 8-neighbour chamfer transform gives the signed distance in pixels (`-(din - 0.5)` inside, `dout - 0.5` outside); the largest image dimension maps to 1 world unit (`s = 1 / max(w, h)`), image X/Y are centred. Mirror X takes `max` of each pixel and its left-right partner in both mask and depth. Half-thickness is `0.5 * depth_scale * depth^0.7 * sqrt(clamp(distance_inside_rim / rim, 0, 1))` with rim = 0.14 world units; the 3D field is `max(sdf2d, |z| - half_thickness)`, sampled on the sparse blocks and smoothed 0 to 4 times. `depth_scale` must be in (0, 4]. Default 0.45.
- **Hosted provider** (`gouge-core/src/provider.rs`). Off by default. `hosted_image(prompt, seed)` requires `GOUGE_STABILITY_KEY` (trimmed, non-empty; never logged or stored) and POSTs multipart form fields `prompt`, `output_format=png`, `aspect_ratio=1:1`, `seed` (seed mod 2^32-1) to `GOUGE_PROVIDER_URL` or `https://api.stability.ai/v2beta/stable-image/generate/core` with `Authorization: Bearer <key>` and `Accept: image/png` via `ureq` 2 (rustls). Responses are limited to 32 MiB and must be an image the blockout decoder accepts. Errors distinguish a missing key, HTTP status codes and transport failures; no error includes the key. `provider_blockout` runs the image blockout path on the returned PNG with `method = "provider"`, `preset = "stability"`. `PROVIDER_KEY_ENV = "GOUGE_STABILITY_KEY"`, `PROVIDER_URL_ENV = "GOUGE_PROVIDER_URL"`, `PROVIDERS = ["stability"]`. A live Stability call is **not verified**; tests use a local mock HTTP server.
- **Documents.** `SculptDoc::new(name, volume)` wraps a blockout in a new document (one "base" subtool); `add_subtool(name, volume, material)` adds it to an open document as one undo step and makes it active. Since v1.0.0 `.gouge` is format version 5 (v4 in v0.6.0); since v1.1.0 it is format version 6.

## v1.0.0 morph layers, fast split, remesh keeping, propagation and loop retopology

- **Morph layers** (`gouge-core/src/doc.rs`). Each `SubTool` has `layers: Vec<Layer { name, level, strength (-1..=1), muted, deltas: BTreeMap<BCoord, [f32; 729]> }>`, `active_layer: Option<usize>` and `layer_bases: BTreeMap<usize, Volume>` (the exact base field of each level that has layers). Evaluated level samples are `clamp(base + sum(effective * delta))`, `effective = 0` when muted else `strength`. Strength, mute, remove and bake re-evaluate from the exact base, so repeated strength changes do not accumulate clamp loss. Selecting a layer records strokes on the active level into it: the stroke delta is divided by the layer strength and added to the layer, not the base; an empty, muted or zero-strength layer falls back to base recording. Layers are level-local: recorded strokes are not propagated to higher levels. Non-layer edits call `refresh_layer_base_after_edit`, which reconstructs the base as evaluated minus the layer sum (approximate where clamping occurred). `delete_higher_levels` prunes layers on removed levels; remesh prunes layers on the remeshed level; split clears layers on both parts; merge keeps layers of the merged level with a refreshed base; every undo/redo of a level or remesh entry rebuilds the bases (`refresh_all_layer_bases`) so layers return exactly. API: `add_layer`, `select_layer`, `set_layer_strength`, `set_layer_muted`, `remove_layer`, `bake_layer`, `layers_info`, `active_layers`. Strength, mute, remove and bake are undoable; select is not.
- **Split by polygroup** (`gouge-mesh/src/topology.rs`). `split_by_polygroup(doc, group)` works on the voxel grids of every level. Reference level = the active level if it has the group, else the nearest level that does. On the reference level, surface-band samples (`f > -BAND`) take the polygroup of their canonical grid point and deep samples (`f <= -BAND`) are labelled by a six-neighbour breadth-first walk started from every surface sample, so each interior grid point takes the group of the nearest surface region; `+BAND` marks the other side. Selected samples keep their exact field value. Masks, polygroups and colour blocks are copied to both parts on every level. Other levels take the selected region from the reference selected part sampled trilinearly through a dense float grid cache (`DenseField`) and keep their own field values and attributes. Shared block ghost samples (index 8 on any axis) are filled from the canonical field so neighbouring blocks agree. `SplitResult` reports `new_triangles`, `remaining_triangles`, `levels`, `masks_kept`, `groups_kept`, `colors_kept`. One undo step. The cut follows the voxel-grid polygroup boundary (voxel staircase, not a smooth seam).
- **Join remesh keeping.** See Remesh above: `carry_attributes` (nearest old grid point for mask/group/colour), higher levels kept with delta propagation, new stats `higher_levels_kept`, `masks_kept`, `groups_kept`, `colors_kept`; `removed_higher_levels` is always 0.
- **Fast low-level propagation.** See Multires levels above: `propagate_delta_changed` visits only blocks above changed low blocks and caches the low-field patch (`patch_trilinear`); tested equal to the full pass sample by sample.
- **Loop-guided retopology** (`gouge-mesh/src/retopo.rs`, `quads.rs`). `RetopoOptions { target_quads, guides, curvature, loops }` (manual `Default`: `target_quads: 0`, `curvature: 0.0`, `loops: true`). `direction_field` seeds tangent directions from guide tangents (projected to the tangent plane within two mean edges of a guide) or from the neighbour with the largest normal change (curvature), then runs 6 sign-aligned smoothing passes re-projected to the tangent plane. `quad_faces_guided` collects the same valid pairs as `quad_faces` (shared edge with exactly two triangles, normals within the angle limit, convex merged quad), scores each by `2 * max(|u.d|, |v.d|) + 0.5 * n1.n2` with `d` the summed field direction at the four corners, matches greedily in score order, then augments with one-step alternating paths from unmatched triangles. `trace_quad_loops` follows opposite edges through quads with a disjoint-set structure; loops shorter than two quads are ignored; components come in pairs (two directions per geometric loop), so `loops = components / 2`, `mean_loop_length` is states per component, and `loop_quad_percent` is the share of quads on components with at least four quads. `RetopoStats` adds `quad_percent_baseline`, `mean_surface_distance_before`, `max_surface_distance_before`, `edge_loops`, `loops`, `mean_loop_length`, `loop_quad_percent`; `mean_surface_distance` and `max_surface_distance` are measured in world units after retopology (before on the extracted mesh). `RetopoResult` adds `faces: Vec<Vec<u32>>` (guided or plain faces) used by `write_obj_faces` / `write_ply_faces` for `retopo --out`, MCP output and the editor Export retopo, so exported quad counts equal the reported `quads`. CLI `--no-loops`; MCP `loops`; batch `loops`.
- **Rules across operations (v1.0.0).** Masks, polygroups and colour survive remesh (carried to the new grid on the remeshed level; higher levels keep their own blocks and are kept) and split (copied to both parts on every level). Merge is unchanged from v0.4.0: pointwise union on the active level, the target's own higher levels dropped (its layers on the merged level are kept with a refreshed base) and attributes of the target kept; source attributes are not merged. Layers live on their level and are pruned with their level, cleared by split, kept by merge, and restored by undo/redo.
- **Adaptive remesh density: not built.** Reason in the non-goals section.

## v1.1.0 symmetry, lazy mouse, per-subtool materials and editor polish

- **Full symmetry.** `Symmetry { x, y, z, radial }` in `gouge-core/src/brush.rs` (`radial_count()`, `is_off()`, `transform(p, n, d)`, `images(p)`), stored on `SculptDoc` as `symmetry_y`, `symmetry_z`, `radial` next to `symmetry_x` and handled by `symmetry()`, `set_symmetry(Symmetry)` and `radial_count()`. `extract_doc_mesh_materials(doc)` in `gouge-mesh/src/topology.rs` is described under Renderer. Details of the transform and dedupe rule are under Strokes, symmetry and history; polypaint and polygroup paint use `Symmetry::images`.
- **Lazy mouse.** `BrushParams.lazy` and `lazy_path` in `gouge-core/src/doc.rs`, described under Strokes. CLI `--lazy`, `StrokeSpec.lazy`, MCP `apply_stroke.lazy`, editor **Lazy mouse** slider.
- **Per-subtool materials.** `extract_doc_mesh_materials(doc) -> (Mesh, Vec<u8>)` merges visible subtools and returns one material slot per vertex from the subtool's `material` (`material_index`: clay 0, stone 1, terracotta 2, graphite 3, unknown 0). CLI `render --json` and MCP `render_viewport` add `subtool_materials: true`. CLI `subtool-material`, MCP `set_subtool_material`, batch `subtool_material`, editor material swatch (`set_material` also calls `doc.set_subtool_material(active, name)`).
- **Editor polish.** Symmetry row (X/Y/Z toggle buttons, Radial 1..=16) and Lazy mouse slider (0..=0.20) replace the Mirror X checkbox in Sculpt; camera preset buttons and Wire toggle at the viewport bottom-left; quick keys `[`, `]`, `,`, `.`; `App::camera_angles()`, `is_wireframe()`, `symmetry()`, `brush_settings()` for tests. Headless input test `v11_editor_symmetry_camera_wire_lazy_and_brush_keys_at_900_px` clicks the symmetry buttons, presets and Wire and presses the quick keys at 1440 x 900.
- **Format v6.** Header fields `symmetry_y`, `symmetry_z`, `radial` (serde defaults false/false/1; radial clamped to 1..=32 on load), written for version 6, read for version >= 6. v1 to v5 open and rewrite as v6.
- **Rules.** Symmetry is a document flag and is not an undo step. `brush` symmetry flags override the document for that call only. Lazy 0 is the plain path. Subtool materials are independent per subtool and already undoable through `set_subtool_material`.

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
| `crates/gouge-core/tests/v03.rs` | 5 | Multires level round trip through save/load, detail kept across down/up, low-level edits propagate upward, delete higher and remesh truncation with undo/redo, level limits, snap grid, hole filling with limits, deterministic projection, projection accuracy |
| `crates/gouge-core/tests/v04.rs` | 2 | Polygroup paint/fill, mask by group/grow/shrink/invert/clear, format v3 save/load, survival across level switches, dropped by remesh and restored by undo; subtool add/rename/visible/material/duplicate/switch/merge/remove with undo and persistence |
| `crates/gouge-core/tests/v05.rs` | 2 | Polypaint stroke with X symmetry, pick, mask protection, polygroup fill colour, whole-surface fill, undo/redo, clear, format v4 save/load round trip, remesh drops colour and undo restores it; cavity mask counts and invert, insert mesh (shape, OBJ, remesh, no-remesh, mirror, rotation) and new starter shapes |
| `crates/gouge-core/tests/v06.rs` | 8 | Prompt determinism for a seed and seed variation; four named prompts give different bounds, volume fractions, block counts and silhouettes (IoU under 0.62); all 10 presets and fallback prompts differ; PNG/PGM/BMP decode and inflation (coverage, bounds, thickness); X mirror symmetry and asymmetry of the plain image; smoothing changes the field, keeps the silhouette and lowers the near-surface gradient; document round trip with one-step subtool undo/redo; error cases (empty prompt, missing file, bad format, short PGM, bad BMP, empty silhouette, zero depth scale) |
| `crates/gouge-mesh/tests/mesh.rs` + `golden.rs` | 8 | Cube faces, extraction determinism and scaling, OBJ round trip and parser, PLY/STL layout, triangle counts, mesh hash against v0.1.0 |
| `crates/gouge-mesh/tests/decimate.rs` + `quads.rs` | 5 | QEM decimation ratio, boundary and seam preservation, error bound, volume drift; quad-dominant pairing on a plane and on a sphere, mixed faces in OBJ and PLY |
| `crates/gouge-mesh/tests/topology.rs` | 4 | Retopology determinism, closure, quad share, surface distance, guides and option limits; weighted decimation; split by polygroup with undo and merged extraction; mesh merge |
| `crates/gouge-core/tests/v10.rs` | 6 | Morph layers: add, select, strength, mute, bake, remove, undo/redo, level locality and prune rules; remesh keeps higher levels and attributes and prunes layers; fast propagation equals full propagation; format v5 round trip and v4 file still opening |
| `crates/gouge-mesh/tests/v05.rs` | 2 | Mesh colour/mask/group extraction attributes (only when blocks exist), view colours for all modes and unknown mode error, decimation attribute carry, retopology colour, OBJ/PLY vertex colour output, split colour transfer |
| `crates/gouge-mesh/tests/v10.rs` | 2 | Split keeps the full level stack, masks, colour and groups without inflating triangle counts; retopology reports edge loops, plain baseline quads and before/after surface distance and is deterministic |
| `crates/gouge-core/tests/v11.rs` | 5 | Mirror Y/Z and dedupe, radial orbit and axis dedupe, symmetry on polygroups and polypaint, format v6 round trip with clamping and v5 compatibility, lazy mouse smoothing, jitter deviation, endpoint catch-up, determinism and session equivalence |
| `crates/gouge-mesh/tests/v11.rs` | 2 | `material_index`, `extract_doc_mesh_materials` slots for visible subtools, hidden subtool excluded |
| `crates/gouge-app/tests/input.rs` | 10 | Headless egui input: strokes, background extraction, local undo, Ctrl+Z/Ctrl+Y, dropped `.gouge`/`.obj` files, multires and remesh/export controls; guide drag, retopo stats and export, polygroup/mask controls, subtool split/rename/select/merge/duplicate/remove/undo at 900 px; v0.5.0 Paint tab, tabs at 900 px, view switch, colour-brush drag painting, Fill, mask cavity, insert shape; v0.6.0 Blockout section: real pointer click on the Subtools tab, typing the prompt, clicking Run blockout, determinism, subtool add plus one-step Ctrl+Z undo, image blockout, error line and all five tabs at 900 px; v1.0.0 Morph layers section at 900 px: pointer clicks on Add layer and the layer row, mute, bake and remove; v1.1.0 Symmetry X/Y/Z buttons, camera presets, Wire toggle and quick radius/strength keys at 900 px |
| `crates/gouge-mcp/tests/protocol.rs` | 14 | Handshake, tool list, full session, stroke spec and import paths, error paths, determinism, v0.2 options, v0.3 multires/polish/export options, v0.4 retopo, polygroups, masks, subtools, merged export and undo; v0.5 paint, fill, fill by group, pick, clear, cavity mask, insert mesh, render view, colour export and format v4 round trip; v0.6 list_blockout_presets, prompt and image blockout parity with core, refine with remesh/apply_stroke/paint_color, one-step subtool undo and blockout errors; v1.0.0 seven layer tools with undo, split counters and kept levels/attributes, remesh kept stats, retopo loops and info layer fields; v1.1.0 set_symmetry subsets, format v6, lazy and radial stroke arguments, set_subtool_material and merged render view |
| `crates/gouge-cli/tests/cli.rs` | 18 | Version and help, new/open/info, brush/symmetry/remesh, export formats and import, PNG render, batch pipeline, error cases, `gouge mcp` stdio subprocess, v0.2 options and thread determinism, v0.3 multires, remesh polish and export options, v0.4 retopo, polygroups, masks, subtools, split, merged export and decimation; v0.5 paint, fill, clear, pick, mask cavity, insert mesh, render views, colour export, batch steps and format v4 round trip; v0.6 blockout prompt/image/batch/errors, provider missing key and closed port, provider mock HTTP server with key non-leak; v1.0.0 layer commands and batch steps with error cases, split counters keeping levels and attributes, remesh kept-attribute counters, retopo loops and `--no-loops`; v1.1.0 `symmetry`, `--symmetry-y/z`, `--radial`, `--lazy`, format v6, `subtool-material` and merged material render |

Total: 118 tests (core 53, mesh 23, app 10, MCP 14, CLI 18). `cargo test --workspace` runs them all. `cargo run -p gouge-core --example make_blockout_fixtures` regenerates the checked-in blockout fixtures under `examples/blockout/`.
