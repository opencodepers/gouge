# CLI reference

`gouge` is the headless command-line front end to the Gouge engine. Every command works without a display. Rendering uses wgpu, so on a machine with no GPU it needs Mesa lavapipe (`mesa-vulkan-drivers` on Debian and Ubuntu).

```
gouge [--threads N] <COMMAND>

Commands:
  new     Create a new document from a built-in starter shape
  open    Open a document and print its summary
  info    Report polygon count, bounds, resolution and memory use
  brush   Apply sculpt brush strokes from a JSON spec or inline points
  remesh  Resample the active level to a new resolution
  subdivide  Add a higher multires level at twice the top level resolution
  levels  Show the multires level stack and the active level
  set-level  Switch the active multires level (0 = base)
  delete-higher  Delete every multires level above the active one
  paint   Paint polypaint colour along points
  paint-fill  Fill the whole surface or one polygroup with a colour
  paint-clear  Remove every polypaint colour block on the active level
  pick-color  Read the polypaint colour at a point on the surface
  mask-cavity  Mask surface cells with concave curvature above a threshold
  layers  List the morph layers of the active subtool
  layer-add  Add a morph layer on the active level and select it for stroke recording
  layer-select  Select the layer that records strokes (omit --layer to select none)
  layer-strength  Set a layer's strength (-1 to 1) and re-evaluate its level
  layer-mute  Mute or unmute a layer
  layer-remove  Remove a layer and take its effect out of the level
  layer-bake  Bake a layer's effect into the base field and remove the layer
  layer-move  Move a sculpt layer to a new position in the layer stack
  select  Lasso select surface cells, copy selection to the mask or copy the mask to the selection
  seam    Paint seam edges along a surface stroke, list or clear them
  unwrap  Unwrap the active level's mesh into UV islands and save the layout in the document
  uv      Show, list, activate or remove saved UV sets of the active subtool
  symmetry  Set mirror symmetry (X, Y, Z) and radial copies around Y
  insert-mesh  Insert a starter shape or OBJ mesh into the active level
  subtool-material  Set the material of a subtool (clay, stone, terracotta, graphite)
  import  Voxelize an OBJ mesh into a new .gouge document
  export  Export the extracted mesh as OBJ (with the saved UVs), PLY or STL
  blockout  Build a coarse base volume from a text prompt or sketch/image
  render  Render the sculpt to a PNG with the wgpu viewport renderer
  turntable  Render a rotating turntable as a PNG sequence and an animated GIF
  bake    Bake normal, ambient occlusion, cavity, curvature, thickness and colour maps from the active level: world projection, UV layout or cage, 8/16-bit PNG or EXR
  batch   Run a JSON batch script of steps in one process
  mcp     Run the built-in MCP server over stdio

Global options:
  --threads <N>  Worker threads for field edits, remesh and extraction (default: all cores, or GOUGE_THREADS)
  -h, --help     Print help
  -V, --version  Print version
```

Exit codes: `0` on success, `1` on a runtime error, `2` on a bad command line. Errors go to stderr as `error: <message>`.

`gouge --version` prints `gouge 1.7.0`. There are 67 commands.

## World space and the `.gouge` format

- World space is Y up. Units are "world units". Starter shapes are about one unit across: a sphere of radius 0.5 is centred on the origin, the head spans about y = -1.0 to 0.5 with the face toward +Z.
- Resolution is given in voxels per world unit. A resolution of 224 gives voxel size 1/224 and about 224 voxels across one unit.
- One world unit is 100 mm (`mm_per_unit: 100`). A voxel at resolution 224 is 100 / 224 = 0.446 mm; a 2 mm voxel target equals 50 voxels per unit.
- Field edits, remesh resampling and mesh extraction run on several threads (`--threads N` or `GOUGE_THREADS=N`). The result never depends on the thread count: the same input gives byte-identical output with 1 or 8 threads.
- Brush radius is in world units. Points passed to a stroke snap onto the nearest surface; points further than the active band from the surface are ignored.
- A `.gouge` file is **format version 10** since v1.7.0 (version 9 in v1.5.0 and v1.6.0, 7 in v1.3.0 and v1.4.0, 6 in v1.1.0 and v1.2.0, 5 in v1.0.0). It stores the subtool list and, per subtool, its level stack: per level its active blocks (9 x 9 x 9 `f32` samples each), sparse mask, polygroup, RGB colour and selection blocks, solid z-ranges per block column, resolution and origin, plus the document name, symmetry (`symmetry_x`, `symmetry_y`, `symmetry_z`, `radial`), dynamic topology setting, active subtool, and for each subtool its name, visibility, material, active level, selected morph layer, morph layers (name, level, strength, muted, delta block list and 729-float delta blocks after the subtool's level payloads), **UV sets** (`uv_sets`: one entry per set with settings, island list and stats; `active_uv_set`; then two little-endian `u16` values per triangle corner per set, scaled 0..65535, after the subtool's layer payloads), **painted seams** (`seams`, world-space endpoint pairs), surface curves, deformers and the selection blocks (729 `u8` values after the colour blocks; 0 = unselected, 255 = full weight). v7 to v9 files with one `uv` read as one set; versions 1 to 9 still open and rewrite as version 10 (old files load with no seams, no selection and one UV set or none). Older Gouge builds reject v10 with the version error. See [SPEC.md](SPEC.md). Undo history is not saved: each command starts with an empty history. One stroke stores only the blocks it changed on its level plus the higher-level blocks changed by propagation and its dab list; one remesh stores the levels before the remesh.
- Files are deterministic: the same shape and resolution produce byte-identical files.

## `gouge new`

```
gouge new [OPTIONS] <PATH>

  --shape <SHAPE>  sphere, cube, head or blob [default: blob]
  --res <RES>      Voxels per world unit [default: 128]
  --name <NAME>    Document name [default: the shape name]
  --force          Overwrite an existing file
  --symmetry-x     Enable X mirror symmetry
  --symmetry-y     Enable Y mirror symmetry
  --symmetry-z     Enable Z mirror symmetry
  --radial <N>     Radial copies around the Y axis, 1 to 32 (1 = off)
```

Builds a starter shape and saves it. Without `--force`, an existing file is an error.

Text output:

```
Created sculpt.gouge
shape: sphere
resolution: 128 voxels/unit
blocks: 1234 active, 5678 solid
volume_memory_bytes: 123456 (0.1 MiB)
file_bytes: 234567
build_ms: 12.3
```

## `gouge open` and `gouge info`

```
gouge open <PATH>
gouge info [OPTIONS] <PATH>
  --json   Print JSON instead of text
```

Both load the document and print its summary. `open` prints text; `info --json` prints a JSON object.

Text output:

```
name: head
resolution: 224 voxels/unit (voxel size 0.004464 units, 0.446 mm)
triangles: 579740
vertices: 289901
bounds: [-0.5000, -1.0000, -0.5000] .. [0.5000, 0.5000, 0.5000]
symmetry: x=false y=false z=false radial=1
levels: 1 (active 0)
blocks: 7250 active, 123456 solid, 0 mask
volume_memory_bytes: 21234567 (20.3 MiB)
history: 0 undo, 0 redo, 0 bytes (budget 1073741824 bytes)
threads: 2   mm_per_unit: 100
extraction_ms: 325.7
load_ms: 35.0
peak_memory_bytes: 123456789
```

JSON keys:

| Key | Meaning |
| --- | --- |
| `name`, `resolution`, `voxel_size` | Document name, voxels per unit, world size of one voxel |
| `voxel_size_mm`, `mm_per_unit` | Voxel size in millimetres and millimetres per world unit (100) |
| `threads` | Worker threads used by this process |
| `triangles`, `vertices` | Counts from the extracted mesh |
| `bounds` | `{"min": [x, y, z], "max": [x, y, z]}` of the mesh, or `null` for an empty surface |
| `format_version`, `symmetry_x`, `symmetry_y`, `symmetry_z`, `radial` | Document state. `radial` is 1 to 32 (1 = off). Undo depth is 0 after loading a file because history is in memory only |
| `undo_depth`, `redo_depth` | Undo and redo entries in memory |
| `active_level`, `level_count` | Active multires level and number of levels |
| `volume.active_blocks`, `volume.solid_blocks`, `volume.mask_blocks`, `volume.memory_bytes` | Sparse volume statistics |
| `history_bytes`, `history_budget_bytes` | Bytes held by undo and redo entries, and the memory budget (1 GiB default) |
| `extraction_ms`, `load_ms` | Timings in milliseconds |
| `peak_memory_bytes` | Process peak RSS from `/proc/self/status` on Linux; `null` elsewhere |

## `gouge brush`

```
gouge brush [OPTIONS] <PATH>

  --brush <BRUSH>        draw, inflate, smooth, flatten, clay, trim, polish, pinch, grab, mask or unmask [default: draw]
  --points <POINTS>      Stroke points as "x,y,z;x,y,z" in world space
  --stroke <STROKE>      JSON stroke spec file
  --radius <RADIUS>      Brush radius in world units [default: 0.1]
  --strength <STRENGTH>  Brush strength, -1 to 1 [default: 0.5]
  --falloff <FALLOFF>    smooth, linear, dome, sharp or curve [default: smooth]
  --falloff-curve <PTS>  Control points for --falloff curve as "x:y,x:y,..." (2 to 16, x from 0 to 1, endpoints at 0 and 1)
  --spacing <SPACING>    Dab spacing as a fraction of the radius [default: 0.25]
  --symmetry-x           Mirror the stroke across X = 0 for this command
  --no-symmetry-x        Disable the X mirror for this command
  --symmetry-y           Mirror the stroke across Y = 0 for this command
  --no-symmetry-y        Disable the Y mirror for this command
  --symmetry-z           Mirror the stroke across Z = 0 for this command
  --no-symmetry-z        Disable the Z mirror for this command
  --radial <N>           Radial copies around the Y axis for this command, 1 to 32 (overrides the document radial only)
  --lazy <R>             Lazy mouse radius in world units, 0 = off [default: 0]
  --json                 Print JSON instead of text
```

Pass either `--points` (one stroke) or `--stroke` (a spec with one or more paths). The symmetry flags override the document setting for this command only; `--radial` on `brush` is not saved back to the document (use `gouge symmetry` for that). `--lazy R` smooths the stroke: the brush anchor stays `R` world units behind the cursor on a smoothed path and catches up to the last point at the end. If `--points` starts with a negative number, pass it as `--points="-0.3,0.0,0.4;..."` so it is not read as an option.

- `draw` adds material: a smooth union of the surface with a ball of radius `radius * (0.30 + 0.35 * strength)`.
- `inflate` pushes the surface outward from the field. Positive strength grows, negative strength carves.
- `smooth` relaxes each sample toward the average of its six axis neighbours. Positive strength relaxes, negative sharpens.
- `flatten` pulls the surface toward the average height under the brush. Negative strength pushes it the other way.
- `clay` builds a flat layer of material toward a plane in front of the surface (since v1.2.0); negative strength cuts a layer.
- `trim` cuts peaks above the tangent plane through the brush centre (since v1.2.0); negative strength fills valleys.
- `polish` trims peaks toward the tangent plane and relaxes toward the neighbours, rounding hard edges (since v1.2.0); negative strength trims inward.
- `pinch` pulls surface points toward the brush centre in the tangent plane.
- `grab` moves the surface. The first point is the grab point and the last point is where it goes.
- `mask` paints protection (0 to 1 per cell). `unmask` erases it. Masked cells are skipped by the other brushes.
- Strength is clamped to -1 to 1. Radius is in world units. Spacing is a fraction of the radius; the minimum step is half a voxel.

One stroke is one undo step in memory. The document is saved back to `<PATH>` after the command. Because history is not stored in the file, each CLI call starts with an empty undo stack; use `gouge batch` or the MCP server to undo across steps.

### Stroke spec JSON

```json
{
  "brush": "draw",
  "radius": 0.1,
  "strength": 0.5,
  "falloff": "smooth",
  "spacing": 0.25,
  "symmetry_x": true,
  "symmetry_y": false,
  "symmetry_z": false,
  "radial": 1,
  "lazy": 0.0,
  "strokes": [
    {"points": [[0.30, 0.10, 0.25], [0.36, 0.10, 0.28]]},
    {"brush": "inflate", "radius": 0.09, "strength": -0.8, "points": [[0.17, 0.05, 0.43]]}
  ]
}
```

- Every top-level field is optional. Defaults are shown above. `symmetry_x`, `symmetry_y` and `symmetry_z` default to the document setting; set `true` or `false` to override them for the spec. `radial` and `lazy` override the document radial and the lazy radius for the spec when present; omit them to use the document radial and lazy off.
- Each entry of `strokes` is one path and one undo step. `brush`, `radius` and `strength` on a path override the top-level value.
- `points` is a non-empty array of `[x, y, z]` world points.

JSON output (`--json`):

```json
{
  "strokes": [
    {"brush": "draw", "dabs": 4, "blocks_changed": 8,
     "triangles_before": null, "triangles_after": null, "ms": 1.2}
  ],
  "triangles": 579740,
  "vertices": 289901,
  "extraction_ms": 325.7,
  "saved_bytes": 27125297,
  "undo_depth": 11,
  "history_bytes": 412672,
  "history_budget_bytes": 1073741824,
  "threads": 2,
  "resolution": 224.0
}
```

`history_bytes` is the undo memory for this process only; it is not saved in the file.

## `gouge subdivide`, `levels`, `set-level`, `delete-higher`

```
gouge subdivide [--json] <PATH>
gouge levels [--json] <PATH>
gouge set-level [--json] --level <N> <PATH>
gouge delete-higher [--json] <PATH>
```

Multires levels hold the same sculpt at 1x, 2x, 4x ... the base resolution (at most 6 levels and 8192 voxels per unit).

- `subdivide` resamples the current top level at twice its resolution, makes the new level active and saves the file. Undoable in-process (batch, MCP).
- `levels` prints the stack: `levels: 3 (active level 2 of 2, max 6)` and one line per level with resolution, voxel size in mm, active blocks, memory and a `<- active` marker. `--json` gives `{active_level, count, max_levels, levels: [{level, res, voxel_size_mm, active_blocks, solid_blocks, memory_bytes, active}]}`.
- `set-level --level N` makes level `N` active and saves. Not an undo step. An out-of-range level is an error.
- `delete-higher` removes every level above the active one and saves. With no higher level it fails with `no higher levels to delete`. Undoable in-process.

Strokes and remesh act on the active level. A stroke on a lower level adds its low-frequency change to every higher level, so detail sculpted higher up survives; stepping down shows the coarser level without that detail, stepping back up shows it again. `subdivide --json` returns `{from_level, new_level, from_res, new_res, active_blocks, memory_bytes, ms, saved_bytes, levels}`.

## `gouge remesh`

```
gouge remesh [OPTIONS] <PATH>
  --res <RES>               New resolution in voxels per world unit (8 to 8192)
  --voxel-size-mm <MM>      Target voxel size in millimetres instead of --res (1 unit = 100 mm)
  --smooth <PASSES>         Light Laplacian smoothing passes after resampling, 0 to 4 [default: 0]
  --snap-grid               Snap the new grid origin to a whole new voxel
  --project                 Project new samples onto the old surface with up to 4 Newton steps
  --fill-holes              Fill small enclosed holes (mark them solid)
  --hole-limit <BLOCKS>     Largest hole in blocks that --fill-holes fills [default: 64]
  --json                    Print JSON instead of text
```

Pass `--res` or `--voxel-size-mm`; they are mutually exclusive on the command line and must agree if both are sent through a batch script or MCP. Resamples the active level to the new grid by trilinear interpolation and saves the document. Since v1.0.0 a remesh **keeps higher multires levels** (the remesh delta is propagated into them), **carries masks, polygroups and colour** to the new grid by the nearest old grid point, and prunes morph layers on the remeshed level (undo restores them). The shape is kept. Detail finer than the new voxel size is lost when you lower the resolution; raising it increases the triangle count.

What the polish options do and cost:

- `--smooth` softens voxel stairs and seams at the cost of the finest detail. Each pass walks every active block with its 6 neighbours; it is the expensive option.
- `--snap-grid` moves the new grid origin to `(origin * res).round() / res`, so grid points fall on whole voxel positions. The shape moves by at most half a new voxel per axis. Cost: none.
- `--project` replaces each in-band new sample with the signed distance to the old zero level set found by up to 4 Newton steps along the old gradient (falling back to the trilinear value when a step leaves the band). Cost: up to 4 gradient evaluations per new grid point in the band (several times slower than a plain remesh). Measured accuracy gain is small (see [PERFORMANCE.md](PERFORMANCE.md)); it makes the resampled field a distance field again near the surface.
- `--fill-holes` flood-fills Empty blocks from the border of the block bounding box; Active and Solid blocks are walls. Enclosed Empty components of at most `--hole-limit` blocks (default 64) become solid. Holes smaller than one block (8 voxels) are not detected; larger cavities stay open. Cost: one pass over the bounding box (no cost when blocks are dense).
- Adaptive density (finer voxels where strokes happened) is not implemented.

Text output:

```
remeshed 224 -> 256 voxels/unit (voxel size 0.391 mm, 1 smoothing passes) in 501.2 ms
options: snap_grid=false project=false fill_holes=false (holes filled 0, blocks 0), higher levels kept 0, masks kept 0, groups kept 0, colors kept 0
blocks: 6988 -> 9256 active, memory 19.4 MiB, undo memory 20316672 bytes
triangles: 757472 (vertices 378738)
extraction_ms: 180.4
```

JSON output: `{"remesh": {"old_res", "new_res", "old_active_blocks", "new_active_blocks", "memory_bytes", "voxel_size_mm", "smooth_passes", "snapped_grid", "projected", "holes_filled", "hole_blocks_filled", "removed_higher_levels" (always 0 since v1.0.0), "higher_levels_kept", "masks_kept", "groups_kept", "colors_kept"}, "ms", "threads", "history_bytes", "triangles", "vertices", "extraction_ms", "saved_bytes"}`. `higher_levels_kept` is the number of higher levels that received the propagated delta; `masks_kept`, `groups_kept` and `colors_kept` are the attribute block counts carried to the new grid.

## `gouge import`

```
gouge import [OPTIONS] <INPUT> <OUTPUT>
  --res <RES>  Voxels per world unit [default: 128]
  --force      Overwrite an existing file
  --json       Print JSON instead of text
```

Reads an OBJ file (triangles and quads, positive or negative indices), rasterizes the surface into a narrow-band signed distance field by parity counting along scanlines, and saves a new `.gouge` document. The result is a closed volume ready for sculpting. Input larger than about two units across needs a lower `--res` to stay in memory.

JSON output: `{"input", "output", "input_triangles", "resolution", "active_blocks", "solid_blocks", "volume_memory_bytes", "file_bytes", "ms"}`.

## `gouge export`

```
gouge export [OPTIONS] <PATH> <OUTPUT>
  --format <FORMAT>  Force a format instead of using the output extension (obj, ply, stl)
  --no-normals       Omit vertex normals from OBJ output
  --decimate <R>     QEM decimation target triangle ratio, 0.01 to 1 (0.5 halves the triangles)
  --quads            Write quad-dominant faces (OBJ and PLY only)
  --no-uvs           Omit the saved UV layout from OBJ output
  --json             Print JSON instead of text
```

Extracts the mesh and writes it:

- **OBJ**: `v` with optional `r g b` vertex colour appended (`v x y z r g b`) when the document has colour, `vn`, and `f` lines with `v//vn` indices, one triangle per face. With `--no-normals`, faces are `f v v v`. With `--quads` paired triangles are written as 4-index faces. When the active subtool has a UV layout that matches the extracted mesh (v1.3.0), OBJ output also carries `vt u v` lines (one per triangle corner, OBJ convention `v = 1 - uv.y`) and faces become `f v/vt/vn` (or `f v/vt` with `--no-normals`). UVs are skipped (and reported in `uv_note`) with `--quads`, with `--decimate`, with `--all`, or when the layout is out of date after the mesh changed; `--no-uvs` turns them off explicitly.
- **PLY**: binary little-endian with `x y z`, `nx ny nz` and `red green blue` vertex properties when the document has colour, and `vertex_indices` faces (3 or 4 indices with `--quads`).
- **STL**: binary, 84-byte header plus 50 bytes per triangle. **STL has no colour** (and no masks/groups): only geometry is written. `--quads` is rejected for STL with an error; `--decimate` works (colours are averaged on collapse).

`--decimate` runs a deterministic quadric error metric (QEM) edge collapse before writing. Boundary and seam vertices are constrained with perpendicular planes of weight 100, interior edges touching a boundary are never collapsed, and boundary edges collapse only along themselves. The target is a triangle ratio: 0.5 aims for half the triangles; the ratio is clamped to 0.01..=1 and 1 means no decimation. Volume and shape drift stay small (measured in [PERFORMANCE.md](PERFORMANCE.md)).

`--quads` pairs two triangles that share an edge into a quad when the four corners form a convex, nearly planar quad (normals within 30 degrees, the shared edge is the shorter diagonal). This is partial quad output: measured on the stone head, 89% of faces became quads without decimation and 73% after `--decimate 0.25`; the remaining faces stay triangles. It is not an all-quad mesh and not a retopology tool.

JSON output: `{"output", "format", "bytes", "triangles", "triangles_before", "vertices", "quads", "uvs", "decimate", "extraction_ms", "write_ms"}` plus `uv_note` when UVs were requested but skipped. `triangles` is the count written (after decimation), `triangles_before` the extracted count, `quads` the number of 4-sided faces written (0 when `--quads` is off or the format is STL), and `uvs` is true when `vt` coordinates were written.

## `gouge render`

```
gouge render [OPTIONS] --out <OUT> <PATH>

  --out <OUT>                  Output PNG path
  --width <WIDTH>              [default: 1024]
  --height <HEIGHT>            [default: 1024]
  --yaw <YAW>                  Camera yaw in radians
  --pitch <PITCH>              Camera pitch in radians
  --distance <DISTANCE>        Camera distance in world units
  --material <MATERIAL>        clay, stone, terracotta or graphite [default: clay]
  --supersample <SUPERSAMPLE>  Supersampling factor, 1 to 3 [default: 2]
  --no-floor                   Hide the studio floor grid
  --view <VIEW>                clay, painted, mask or polygroup [default: clay]
  --json                       Print JSON instead of text
```

Extracts the mesh and renders it with the shared wgpu viewport renderer: dark studio backdrop, soft key and fill light, contact shadow under the model, faint floor grid. Without `--yaw`, `--pitch` or `--distance`, the camera frames the mesh bounds. Negative values must be written as `--yaw=-0.6`.

`--view clay` shades only the material; `painted` shows polypaint over the paint base colour; `mask` blends the protection mask toward blue; `polygroup` paints polygroup ids with an 8-colour palette. Views other than `clay` use the vertex colour path.

All visible subtools are merged and, since v1.1.0, each keeps its own stored material in the render (`subtool_materials: true` in JSON; the `--material` flag sets the fallback for `--retopo` and single-mesh renders).

JSON output: `{"output", "width", "height", "supersample", "material", "view", "vertex_color", "subtool_materials", "triangles", "vertices", "bytes", "adapter", "extraction_ms", "render_ms", "peak_memory_bytes"}`. `adapter` names the Vulkan adapter that ran the render, for example `llvmpipe (LLVM 20.1.2, 256 bits) (Vulkan, Cpu)`.

## `gouge batch`

```
gouge batch <SCRIPT>
  <SCRIPT>  Batch script JSON file, or "-" for stdin
```

Runs steps in order inside one process, so undo history spans steps. Relative paths resolve from the script's folder (or the current folder for stdin). Execution stops at the first failing step and names it: `error: step 4 (remesh): ...`.

```json
{
  "steps": [
    {"cmd": "new", "shape": "head", "res": 224, "path": "out/head.gouge", "name": "Head", "symmetry_x": false, "symmetry_y": false, "symmetry_z": false, "radial": 1},
    {"cmd": "brush", "brush": "draw", "points": [[0.1, 0.2, 0.4], [0.3, 0.1, 0.3]], "radius": 0.1, "strength": 0.8, "falloff": "smooth", "spacing": 0.25, "lazy": 0.0},
    {"cmd": "stroke", "file": "../strokes/stone.json"},
    {"cmd": "stroke", "spec": {"brush": "smooth", "radius": 0.1, "strength": 0.6, "strokes": [{"points": [[0.0, 0.1, 0.45]]}]}},
    {"cmd": "symmetry", "x": true},
    {"cmd": "undo"},
    {"cmd": "redo"},
    {"cmd": "info"},
    {"cmd": "remesh", "res": 256},
    {"cmd": "save"},
    {"cmd": "export", "out": "out/head.obj"},
    {"cmd": "export", "out": "out/head.ply", "format": "ply"},
    {"cmd": "import", "path": "out/head.obj", "res": 64, "out": "out/reimported.gouge"},
    {"cmd": "render", "out": "out/head.png", "width": 1200, "height": 1200, "supersample": 2, "material": "stone", "yaw": 0.42, "pitch": 0.08},
    {"cmd": "open", "path": "out/head.gouge"},
    {"cmd": "note", "text": "done"}
  ]
}
```

| `cmd` | Fields | Behaviour |
| --- | --- | --- |
| `new` | `shape`, `res`, `name`, `path` (optional), `symmetry_x`, `symmetry_y`, `symmetry_z`, `radial` | Creates a document. Saves it when `path` is set; later steps that edit the document save back to that path |
| `open` | `path` | Loads a document and makes it current |
| `brush` | `points` (array of `[x,y,z]`), `brush`, `radius`, `strength`, `falloff`, `spacing`, `symmetry_x`, `symmetry_y`, `symmetry_z`, `radial`, `lazy` | One stroke, one undo step. Symmetry and `radial` override the document for this step only; `lazy` is the lazy mouse radius |
| `stroke` | `file` or `spec` | Applies a stroke spec. Each path is one undo step |
| `remesh` | `res` or `voxel_size_mm`, `smooth` (default 0), `snap_grid`, `project`, `fill_holes`, `hole_limit_blocks` | Resamples the active level, carries masks, polygroups and colour to the new grid and keeps higher levels (propagated delta; since v1.0.0). Undoable in-process (one entry stores the levels before the remesh) |
| `subdivide` | none | Adds a higher level at twice the top resolution and makes it active. Undoable |
| `set_level` | `level` (integer) | Makes that level active. Not an undo step |
| `delete_higher` (alias `delete_higher_levels`) | none | Deletes every level above the active one. Undoable |
| `levels` | none | Prints `levels count=N active=M resolutions=[...]` |
| `history_budget` | `bytes` (integer, at least 65536) | Sets the undo/redo memory budget and trims old entries at once |
| `symmetry` | any subset of `x`, `y`, `z` (boolean), `radial` (1 to 32) | Sets the document symmetry flags (at least one field) |
| `subtool_material` | `index`, `material` (`clay`, `stone`, `terracotta`, `graphite`) | Sets the material of subtool `index`. Undoable |
| `undo`, `redo` | none | Steps the in-process history |
| `save` | `path` (optional) | Saves to `path` or to the current path |
| `import` | `path`, `res`, `out` (optional) | Voxelizes an OBJ into a new current document |
| `export` | `out`, `format` (optional), `decimate` (ratio), `quads` (boolean) | Extracts the mesh and writes OBJ, PLY or STL. The format follows the extension or `$format` |
| `info` | `print` (default true) | Extracts the mesh and prints the summary line |
| `render` | `out`, `width`, `height`, `supersample`, `material`, `yaw`, `pitch`, `distance`, `show_floor`, `view` (`clay`, `painted`, `mask`, `polygroup`) | Renders a PNG |
| `paint` | `points`, `radius`, `color`, `strength` | Paints polypaint colour along the points. Undoable |
| `paint_fill` | `color`, optional `group` | Fills the whole surface or that polygroup with colour. Undoable |
| `paint_clear` | none | Removes every colour block on the active level. Undoable |
| `pick_color` | `point` | Prints the colour hex and painted/unpainted |
| `mask_cavity` / `mask_cavity_inv` | `threshold` (default 1.0), optional `invert` | Masks concave surface cells (or the other cells with `invert` / `_inv`). Undoable |
| `insert_mesh` | `shape` or `file`, `at` or `position`, `size`, `rotation` or `rotation_deg`, `mirror_x`, `remesh_join` (default true) | Inserts a shape or OBJ into the active level; the join remesh is a second undo step |
| `note`, `echo` | `text` | Prints the text |

Every step prints one line `[n] ...` so a batch log reads like a transcript. Batch scripts do not have `--json`.


## Topology commands (v0.4.0)

### `gouge retopo <PATH> --target-quads N [--guides "x,y,z;x,y,z"]... [--curvature 0..1] [--no-loops] [--out FILE.obj|.ply] [--json]`

Builds a curvature- and guide-weighted quad-dominant retopology mesh from the active level. It does not modify the document. `--target-quads` is 50 to 500000 (default 2000). Since v1.0.0 quad pairing is **loop-guided** by default: a tangent direction field seeded by guide tangents near guides and by curvature elsewhere steers which triangles pair, and quad strips follow that field; `--no-loops` uses the plain greedy pairing. Guide polylines still keep vertices near them through the weighted collapse. `--out` writes the faces chosen by this run (loop-guided or plain), so the number of 4-sided `f` lines equals `quads`.

JSON fields: `target_quads`, `quads`, `triangles`, `faces`, `quad_percent`, `quad_percent_baseline` (plain greedy pairing on the same decimated mesh), `vertices`, `source_res`, `retopo_res`, `extracted_triangles`, `mean_surface_distance`, `max_surface_distance` (after retopology, world units), `mean_surface_distance_before`, `max_surface_distance_before` (on the extracted pre-retopology mesh, world units), `boundary_edges`, `guides`, `curvature`, `edge_loops`, `loops`, `mean_loop_length`, `loop_quad_percent`, `ms`, `output`, `load_ms`. Measured on the stone head at 128 v/unit with target 2000: 83.62% quads loop-guided against 87.44% plain, 433 loops, mean loop length 8.25 quads, 99.11% of quads on loops of four or more quads, mean surface distance 0.0015 before and after (pairing does not move vertices).

### Polygroups and masks

- `gouge group-paint <PATH> --points "x,y,z;x,y,z" --radius R --group 1..255 [--json]`: paint the group on band cells within the radius around the points.
- `gouge group-fill <PATH> --seed "x,y,z" --group G [--json]`: fill the whole surface of the active level; the seed must be within one cell of the surface. It does not stop at painted borders.
- `gouge groups <PATH> [--json]`: list groups on the active level (`group`, `cells`, `blocks`).
- `gouge group-clear <PATH> [--json]`.
- `gouge mask-group <PATH> --group G [--invert] [--json]`: mask = group cells (or the inverse).
- `gouge mask-grow <PATH> --steps N [--json]`, `mask-shrink <PATH> --steps N`, `mask-invert <PATH>`, `mask-clear <PATH>`. Since v1.2.0 also `mask-all` and `mask-blur --steps N` (see the v1.2.0 section).
Each mutating command saves the document. Mask JSON: `action`, `protected_cells`, `mask_blocks`. Group JSON: `group`, `cells`, `blocks_changed`.

### Subtools

- `gouge subtools <PATH> [--json]`: list subtools (`index`, `name`, `res`, `active_level`, `level_count`, `visible`, `material`, `active_blocks`, `memory_bytes`, `active`), plus `active` and `count`.
- `gouge subtool-add <PATH> --shape sphere|cube|head|blob|torus|cylinder|cone --res R [--name N] [--material clay|stone|terracotta|graphite] [--offset "x,y,z"] [--json]`: add from a built-in shape and make it active. `--offset` shifts the new subtool's grid origin by the negative of the vector (the same convention as the MCP `add_subtool` offset since v0.3.0, so `--offset "1,0,0"` places the shape's centre at x = -1). `--material` is stored on the subtool and used by merged renders (v1.1.0).
- `gouge subtool-material <PATH> --index N --material clay|stone|terracotta|graphite [--json]` (v1.1.0): set the material of subtool N (undoable in-process). The list shows the material per subtool.
- `gouge subtool-select <PATH> --index N`, `subtool-rename <PATH> --index N --name NEW`, `subtool-visible <PATH> --index N --visible true|false`.
- `gouge subtool-duplicate <PATH>` (copy named `<name> copy`, becomes active), `subtool-remove <PATH> --index N` (the last one cannot be removed).
- `gouge subtool-merge <PATH> --index N [--json]`: merge subtool N into the active subtool (boolean union on the active level, pointwise minimum). The source is resampled when its resolution or origin differs; the active subtool's higher levels are dropped and its layers on the merged level are kept with a refreshed base. JSON adds `source`, `target`, `target_res`, `source_resampled`, `merged_active_blocks`, `memory_bytes`, `removed_subtool`.
- `gouge subtool-split <PATH> --group G [--json]`: split the polygroup off the active subtool into a new subtool `<name> · group <id>` as one undo step. Since v1.0.0 the split works on the voxel grids of every level: both parts keep the full level stack, masks, polygroups and polypaint are copied to both parts on every level, and morph layers are cleared on both parts. The cut follows the voxel-grid polygroup boundary (six-neighbour breadth-first labelling of the solid interior from the surface regions), so the cut wall is a voxel staircase and the removed cap can be wider inside than its surface patch. Fast: 2,079.9 ms at res 192 (346,956 triangles) against 57,993.0 ms in v0.5.0. JSON: `group`, `new_subtool`, `new_triangles`, `remaining_triangles`, `subtools`, `levels`, `masks_kept`, `groups_kept`, `colors_kept`.

### Export, render and batch changes

- `export ... --all`: merge all visible subtools into one mesh instead of exporting only the active subtool. `--decimate` and `--quads` apply to the merged mesh. JSON adds `all_subtools`.
- `render ... --wireframe`: overlay triangle edges as bright lines. `render ... --retopo N`: render a retopology mesh of the active level with target N instead of the voxel mesh. Render uses all visible subtools merged, each with its own stored material since v1.1.0.
- `info` adds `active_subtool`, `subtools` (same shape as `subtools --json`), `groups`, and `volume.group_blocks`.
- Batch steps: `retopo` (`target_quads`, `curvature`, `out`), `group_paint` (`points`, `radius`, `group`), `group_fill` (`seed`, `group`), `group_clear`, `mask_group` (`group`, `invert`), `mask_grow` / `mask_shrink` (`steps`), `mask_invert`, `mask_clear`, `subtool_add` (`shape`, `res`, `name`, `material`, `offset`), `subtool_select` (`index`), `subtool_rename` (`index`, `name`), `subtool_visible` (`index`, `visible`), `subtool_duplicate`, `subtool_remove` (`index`), `subtool_merge` (`index`), `subtool_split` (`group`), and `export` accepts `all`; `render` accepts `wireframe`.

## Paint and colour commands (v0.5.0)

### `gouge paint <PATH> --points "x,y,z;x,y,z" --color COLOR [--radius R] [--strength S] [--json]`

Paints polypaint colour on the surface of the active level. Each point snaps to the surface; cells within `--radius` (default 0.1) blend toward `--color` by falloff and `--strength` (0 to 1, default 1). Masked cells are skipped or weakened (mask >= 128 is skipped). With X symmetry on, each point is mirrored across X = 0. `--color` is `#rrggbb` or `r,g,b` (0..1, or 0..255 when any value is above 1). Negative coordinates work without `=`. JSON fields: `action`, `cells`, `blocks_changed`, `color` (0..1 RGB array), `hex`, `ms`. Undoable.

### `gouge paint-fill <PATH> --color COLOR [--group ID] [--json]`

Fills every surface cell of the active level with the colour, or only cells of polygroup `--group` (1..255). JSON fields: `action`, `cells`, `blocks_changed`, `color` (0..1 RGB array), `hex`, `ms`. Undoable.

### `gouge paint-clear <PATH> [--json]`

Removes every polypaint colour block on the active level. JSON: the clear stats (`action`, `cells`, `blocks_changed`, `color`), `ms`, and `paint` (`color_blocks`, `painted_cells`, `painted`). Undoable.

### `gouge pick-color <PATH> --point "x,y,z" [--json]`

Snaps the point to the surface and reads the blended colour there. JSON: `rgb` (0..1), `hex`, `painted` (false when the cell has no stored colour). Does not change the document.

### `gouge mask-cavity <PATH> [--threshold T] [--invert] [--json]`

Masks surface cells whose concave curvature exceeds `--threshold` in inverse world units (default 1.0; 1.0 is roughly a concave radius of 1 world unit). `--invert` masks every other surface cell. JSON: `action`, `protected_cells`, `mask_blocks`, `threshold`, `ms`. Undoable. Masked cells are protected from sculpt, colour and fill brushes.

## Insert mesh (v0.5.0)

### `gouge insert-mesh <PATH> (--shape SHAPE | --file OBJ) [--at "x,y,z"] [--size S] [--rotation "rx,ry,rz"] [--mirror-x] [--no-remesh] [--json]`

Inserts a starter shape (`sphere`, `cube`, `cylinder`, `cone`, `torus`, `head`, `blob`) or a saved OBJ mesh into the active level at world position `--at` (default 0,0,0). `--size` scales the largest source dimension to that many world units (omit to keep the source size); `--rotation` is XYZ Euler in degrees; `--mirror-x` also inserts a copy mirrored across X = 0. The source is voxelized on the active grid and min-unioned into the level (undo step one). By default the level is then remeshed at the same resolution with detail projection (`--no-remesh` skips it; it is undo step two). Since v1.0.0 that join remesh keeps higher levels and carries masks, polygroups and colour to the new grid (`higher_levels_kept`, `masks_kept`, `groups_kept`, `colors_kept` in its stats object); in v0.5.0 it dropped them. JSON: `source`, `mirrored`, `scale`, `target_res`, `merged_active_blocks`, `remesh` (the join remesh stats object, or `null` with `--no-remesh`), `ms`, `triangles`, `active_blocks`. Undoable.

## Symmetry, lazy mouse and subtool materials (v1.1.0)

```
gouge symmetry <PATH> [--x true|false] [--y true|false] [--z true|false] [--radial N] [--json]
```

- `symmetry` sets the document symmetry flags: at least one of `--x`, `--y`, `--z` and `--radial` is required; `--radial` is 1 to 32 (1 = off). It is not an undo step. JSON: `symmetry_x`, `symmetry_y`, `symmetry_z`, `radial`. The flags are saved in the document (`.gouge` v6) and used by `brush` (sculpt strokes), `paint` (polypaint) and `group-paint` (polygroup paint). Mirror planes combine (up to 8 images) and radial copies rotate around the Y axis; images that land on the same world point within 1e-6 units are applied once.
- `new --symmetry-x --symmetry-y --symmetry-z --radial N` stores the flags at creation; `brush --symmetry-x|--no-symmetry-x`, `--symmetry-y|--no-symmetry-y`, `--symmetry-z|--no-symmetry-z` and `--radial N` override them for that call only.
- `brush --lazy R` (world units, 0 = off): lazy mouse smoothing. The stroke polyline is resampled at fine steps (`max(0.2 * R, voxel)`), the brush anchor follows the point `R` behind the cursor and dabs are spaced normally along that anchor path; at the end the anchor catches up to the final point so the stroke reaches the cursor. R = 0 is the plain path. One stroke is one undo step, as before.
- `render --json` reports `subtool_materials: true` when visible subtools are shaded with their own materials (v1.1.0): each visible subtool contributes its stored material (`clay`, `stone`, `terracotta`, `graphite`); vertex colours from `--view painted|mask|polygroup` still win where supplied. `gouge render` text output is unchanged.
- `info` adds `format_version` (6), `symmetry_y`, `symmetry_z` and `radial` to its JSON and prints `symmetry: x=.. y=.. z=.. radial=..` in text.
- Batch steps: `new` and `brush` accept `symmetry_y`, `symmetry_z`, `radial` (`brush` also `lazy`); `symmetry` accepts any subset of `x`, `y`, `z`, `radial`; `subtool_material` takes `index` and `material`. `render` accepts `view` as before.

## Sculpt layers and morph layers (v1.0.0, extended in v1.3.0)

Sculpt layers are the morph layers of the active subtool: named layers on top of the base mesh, each with an opacity (strength), mute, reorder, bake and remove. They store non-destructive field offsets on one multires level of the active subtool. The evaluated level is the clamped base plus every unmuted layer's strength times its delta. Layers are level-local: a recorded stroke is not propagated to higher levels. Strength, mute, remove and bake re-evaluate from the exact base and are undoable; selecting a layer is not an undo step. Every command loads and saves the document.

```
gouge layers <PATH> [--json]
gouge layer-add <PATH> [--name NAME] [--json]
gouge layer-select <PATH> [--layer N | --none] [--json]
gouge layer-strength <PATH> --layer N --strength S [--json]
gouge layer-mute <PATH> --layer N --muted true|false [--json]
gouge layer-remove <PATH> --layer N [--json]
gouge layer-bake <PATH> --layer N [--json]
```

- `layers`: JSON `{layers: [{index, name, level, strength, muted, blocks, selected, recording, on_active_level}], active_level, active_layer}`.
- `layer-add`: adds an empty layer on the active level and selects it (default name `layer N`). With a layer selected, sculpt and mask strokes on that level (when the layer is unmuted and its strength is not 0) are recorded into the layer delta divided by the strength instead of changing the base. If the layer is empty, muted or at strength 0, strokes edit the base field.
- `layer-select`: `--layer N` selects layer N; omit `--layer` or pass `--none` to select no layer (strokes edit the base again).
- `layer-strength`: sets the strength (-1 to 1; negative inverts the layer, 0 turns it off) and re-evaluates the level.
- `layer-mute`: mutes or unmutes and re-evaluates the level.
- `layer-remove`: removes the layer and takes its current effect out of the level.
- `layer-bake`: adds the layer's current visible effect to the base field and removes the layer.
- `layer-move` (v1.3.0): moves a layer to a new position in the stack. `--from N` is the layer to move, `--to M` is the new 0-based position (both within the current layer count). The selected layer follows its layer when it moves; undoable. Layer effects are summed, so the evaluated level does not change. Prints the layer list like `layers`.
- Errors: unknown layer index (`layer N does not exist (layers 0..M)`), target position out of range (`target position M is outside 0..K`), strength outside -1..1 (`layer strength must be between -1.0 and 1.0`).
- Batch steps: `layers` (no fields), `layer_add` (`name`), `layer_select` (`layer`, optional; omit for none), `layer_strength` (`layer`, `strength`), `layer_mute` (`layer`, `muted`), `layer_remove` (`layer`), `layer_bake` (`layer`), `layer_move` (`from`, `to`, v1.3.0). Each prints the layer count and selected index.
- Prune rules: `delete-higher` drops layers on removed levels; `remesh` drops layers on the remeshed level; `subtool-split` clears layers on both parts; `subtool-merge` keeps layers on the merged level with a refreshed base; undo and redo restore layers with their levels. Files are `.gouge` format version 7 since v1.3.0 (version 6 in v1.1.0 and v1.2.0, version 5 in v1.0.0).

```bash
gouge layer-add head.gouge --name "detail pass"
gouge brush head.gouge --brush clay --points "0.1,0.2,0.45" --radius 0.1 --strength 0.6
gouge layer-strength head.gouge --layer 0 --strength 0.4   # dial the detail pass down
gouge layer-move head.gouge --from 1 --to 0 --json
```

## Blockout (v0.6.0)

### `gouge blockout <PATH> (--prompt TEXT | --image FILE | --provider stability --prompt TEXT) [options]`

Builds a coarse base volume from a text prompt or a sketch/image and writes a `.gouge` v6 document (v5 before v1.1.0). Offline by default: the prompt grammar and the image inflater use no network and need no API key.

```
gouge blockout <PATH>
  --prompt TEXT          Text prompt for the offline shape grammar (or the hosted provider)
  --image FILE           PNG, PGM or BMP silhouette or grey image (local files only, offline)
  --provider stability   Optional hosted provider for a text prompt; needs GOUGE_STABILITY_KEY
  --seed N               Seed for prompt variation and hosted requests (default 0)
  --res V                Voxels per world unit, 8 to 512 (default 96)
  --smooth N             Smoothing passes, 0 to 4 (default 1)
  --mirror-x             Mirror the image blockout across X = 0
  --depth-scale F        Full thickness at depth 1 as a fraction of the largest image side (default 0.45)
  --name NAME            Subtool name (default: preset name, "image blockout" or "hosted blockout")
  --json                 Print JSON instead of text
```

- **New path:** creates a new document with a "base" subtool holding the blockout. Document name is `--name` or the file stem.
- **Existing path:** loads that document and adds the blockout as a new active subtool (one undo step, the same as `add_subtool`). Pass `--name` to set the subtool name.
- **Prompt mode:** keywords pick one of 10 presets: `mushroom house` (mushroom-house), `dragon skull` (dragon-skull), `round vase with handles` (round-vase), `robot torso` (robot-torso), `stone tower` (stone-tower), `wooden boat` (wooden-boat), `old tree` (old-tree), `chair`, `table lamp` (table-lamp), `small creature` (creature). Unknown prompts use a deterministic hash-driven form. Same prompt, seed, res and smooth give the same volume.
- **Image mode:** the largest image dimension maps to 1 world unit; the foreground is the alpha channel or the pixels that differ from the border tone; grey-level contrast inside gives depth. `--depth-scale` sets full thickness, `--smooth` rounds the rim, `--mirror-x` mirrors mask and depth about the image centre. Depth scale must be greater than 0 and at most 4.
- **Provider mode:** `--provider stability --prompt TEXT` sends a multipart request to the Stability AI stable-image core endpoint (`GOUGE_PROVIDER_URL` overrides it) with `GOUGE_STABILITY_KEY` from the environment. The key is never printed, logged or written to the document. Missing key, HTTP errors and network failures exit 1 with a clear message. Provider mode rejects `--image`; image blockout stays offline.

JSON fields: `path`, `method` (`prompt`, `image`, `provider`), `preset`, `prompt`, `seed`, `res`, `smooth`, `mirrored`, `depth_scale`, `image_width`, `image_height`, `bounds_min`, `bounds_max`, `bounds_size`, `active_blocks`, `solid_blocks`, `blocks`, `cells` (active blocks x 512), `memory_bytes`, `triangles`, `added_subtool`, `blockout_ms` (grammar/inflation time), `extract_ms`, `total_ms` (and `ms` = `blockout_ms`).

Example:

```bash
gouge blockout mushroom.gouge --prompt "mushroom house" --seed 7 --res 96 --smooth 1
gouge brush mushroom.gouge --brush draw --points="-0.24,0.28,0.32;0.22,0.29,0.33" --radius 0.085 --strength 0.65
gouge paint mushroom.gouge --color "#c24a32" --radius 0.24 --points="-0.16,0.36,0.28;0.16,0.36,0.28"
gouge blockout mushroom.gouge --image examples/blockout/mushroom.png --res 64 --depth-scale 0.45 --mirror-x
```

### Batch step `blockout`

```json
{"cmd": "blockout", "prompt": "mushroom house", "seed": 0, "res": 96, "smooth": 1, "out": "out/mushroom.gouge"}
{"cmd": "blockout", "prompt": "dragon skull", "res": 64, "name": "skull"}
{"cmd": "blockout", "image": "examples/blockout/tower.pgm", "res": 64, "mirror_x": true, "depth_scale": 0.4}
{"cmd": "blockout", "provider": "stability", "prompt": "wooden boat", "res": 64}
```

Fields: `prompt`, `image` (resolved from the script folder), `provider`, `seed` (default 0), `res` (default 96), `smooth` (default 1), `mirror_x` (default false), `depth_scale` (default 0.45), `name`, `out`. With no document open the step creates one; with a document open it adds a new active subtool. `out` saves and sets the current path. Prints `[i] blockout <method> preset='<preset>' <name> blocks=<n> cells=<n> triangles=<n> added_subtool=<bool> ms=<t>`.

### Errors (v0.6.0 blockout)

- `blockout: pass --prompt <text>, --image <file> or --provider stability --prompt <text>` when neither is given, and `pass exactly one of --prompt or --image` when both are given.
- `blockout: cannot read image '<path>': ...` for a missing or unreadable image; a failed blockout does not create or change a document.
- `blockout: image file has a .png name but no PNG signature` (same for `.pgm` and `.bmp`), `unsupported image format (expected PNG, PGM or BMP)`.
- `image silhouette is empty: no foreground pixels found`, `image has no visible shape: all pixels are one tone`, `blockout: depth scale must be between 0 and 4`.
- `hosted provider: no API key found. Set GOUGE_STABILITY_KEY ...` and `hosted provider: network request failed: ...`.
- `blockout: --res must be between 8 and 512 voxels per unit`, `blockout: --smooth must be 0 to 4 passes`, `blockout: unknown provider '<name>' (supported: stability)`.

## v1.2.0 brushes, subdivision, masks and baking

### `gouge brush` new options

- `--brush` accepts `clay`, `trim` and `polish` in addition to `draw`, `inflate`, `smooth`, `flatten`, `pinch`, `grab`, `mask` and `unmask` (11 brushes). Unknown names list all accepted values.
- `--falloff curve --falloff-curve "x:y,x:y,..."`: custom falloff from 2 to 16 control points, x strictly increasing from 0 to 1 with endpoints at 0 and 1, y in 0..1. `--falloff-curve` without `--falloff curve` is an error, and `--falloff curve` without `--falloff-curve` is an error. Stroke specs use `"falloff": "curve"` and `"falloff_curve": [[x, y], ...]` (or the `"x:y,x:y"` string). See [BRUSHES.md](BRUSHES.md).

```bash
gouge brush head.gouge --brush clay --points "0.1,0.2,0.45;0.2,0.25,0.42" \
  --radius 0.12 --strength 0.7 --falloff curve --falloff-curve "0:1,0.3:0.8,0.6:0.3,1:0" --json
gouge brush head.gouge --brush trim --points "0.1,0.2,0.45" --radius 0.1 --strength 1
```

### `gouge delete-lower <PATH> [--json]`

Drops every multires level below the active one; the active level becomes the new base (level 0) and the stack is renumbered. Layers on removed levels are dropped; layers on kept levels move down. JSON: `levels` (the `levels` info: `count`, `active`, `levels`) and `saved_bytes`.

### `gouge mask-all <PATH> [--json]` and `gouge mask-blur <PATH> [--steps N] [--json]`

- `mask-all`: sets 255 on every surface cell of the active level (undoable).
- `mask-blur`: 1 to 16 passes (default 1) of a 6-neighbour box filter over the mask blocks; the mask becomes soft 0..255 and brushes fade across the edge. `--steps 0` or over 16 is an error.
- Both print/return the mask JSON `action`, `protected_cells`, `mask_blocks` like `mask-grow`.

### `gouge bake <PATH> --out DIR [options]`

Bakes normal, ambient occlusion and cavity maps as PNG files into `DIR` (created when missing). See [BAKING.md](BAKING.md).

| Flag | Default | Meaning |
| --- | --- | --- |
| `--out DIR` | required | Output directory |
| `--res N` | 1024 | Square output size, 16 to 4096 |
| `--view V` | front | `front`, `back`, `right`, `left`, `top`, `bottom` |
| `--maps LIST` | `normal,ao,cavity` | Comma list of `normal`, `ao`, `cavity`, or `all` |
| `--ao-directions N` | 12 | Hemisphere directions, 1 to 64 |
| `--ao-steps N` | 6 | Samples per direction, 1 to 16 |
| `--ao-radius-voxels R` | 16 | AO trace length in voxels of the active level |
| `--cavity-radius-voxels R` | 4 | Laplacian sample radius in voxels |
| `--json` | off | JSON output |

JSON: `resolution`, `view`, `files` (`map`, `file`, `path`, `width`, `height`, `bytes`, `ms`), `hits`, `coverage` (0..1), `bake_ms`, `out`, `load_ms`, `threads`. `--maps` also accepts `all`. Text output lists each file and the timing. Batch step `bake`: `{"cmd": "bake", "out": "maps", "res": 1024, "view": "front", "maps": ["normal", "ao", "cavity"], "ao_directions": 12, "ao_steps": 6, "ao_radius_voxels": 16, "cavity_radius_voxels": 4}` (`maps` accepts a list or a comma string).

### Batch steps added in v1.2.0

`delete_lower`, `mask_blur` (`steps`), `mask_all`, `bake` (`out`, `res`, `view`, `maps`, `ao_directions`, `ao_steps`, `ao_radius_voxels`, `cavity_radius_voxels`); the `brush` step accepts `falloff: "curve"` with `falloff_curve: [[x, y], ...]` and the new brush names.

### `gouge-editor` screenshot flags

`--curve` (with `--screenshot` and `--tab sculpt`) selects the Curve falloff and opens the curve editor; `--bake DIR` (with `--screenshot` and `--tab export`) runs a real 512 px bake of the front view into `DIR`, waits for it and renders the Export tab with the finished **Bake maps** panel.

## v1.3.0 UV unwrapping, UV baking and sculpt layers

### `gouge unwrap <PATH> [options]` and `gouge uv <PATH> [--json]`

Automatic UV unwrap of the active level's extracted mesh. Edges whose two faces differ by more than `--angle` degrees become seams; the mesh is cut into charts (closed or non-disk charts are split by a plane through their centroid), every chart is flattened with a least-squares conformal map (LSCM) solved by preconditioned conjugate gradients, and the islands are rotated to their minimum-area rectangle and shelf-packed into the unit square with `--padding` pixels of spacing. The layout is saved in the `.gouge` document (format version 7, undoable) and survives save/open. `gouge uv` prints it or says `no UV layout`.

| Flag | Default | Meaning |
| --- | --- | --- |
| `--angle DEG` | 66 | Seam angle threshold, 15 to 170 degrees |
| `--atlas N` | 1024 | Atlas size in pixels used for the texel-density readout, 64 to 8192 |
| `--padding PX` | 2 | Island padding in atlas pixels, 0 to 32 |
| `--iterations N` | 4000 | Conjugate-gradient iteration cap, 50 to 20000 |
| `--clear` | off | Remove the stored UV layout instead of unwrapping |
| `--json` | off | JSON output |

Measured numbers reported for every unwrap (real values from the layout, not estimates):

- `islands` / `island_count`: the flattened charts; each entry has `index`, `triangles`, `world_area` (world units squared), `uv_area` (`[0,1]^2` units), `bbox` `[u0, v0, u1, v1]`, `angle_distortion` and `texel_density`, plus `fallback` (true when a chart used the planar projection fallback instead of the LSCM solve).
- `angle_distortion` (area-weighted mean) and `max_angle_distortion`: `(s1 / s2) - 1` from the singular values of the UV map; 0 is conformal. `fallback_islands` counts planar fallbacks.
- `texel_density` (area-weighted mean), `texel_density_min`, `texel_density_max`: `atlas * sqrt(uv_area / world_area)` pixels per world unit at `--atlas`.
- `coverage`: fraction of the atlas covered by islands.

JSON adds `has_uv`, `path`, `saved`, `saved_bytes`, `extract_ms` and `ms`. A chart over 32 triangles whose solve fails or whose mean distortion exceeds 1.5 is cut in two and the halves are re-solved (up to 12 levels deep); only charts of 32 triangles or fewer that still fail fall back to planar projection, and they are flagged as fallback islands. A layout is tied to the mesh it was built for: after a stroke, subdivide, remesh or other change to the triangle count, export warns that it is out of date and UV baking refuses it until `gouge unwrap` runs again (the saved layout itself stays in the file).

```bash
gouge unwrap head.gouge --angle 66 --atlas 1024 --json
gouge uv head.gouge
gouge export head.gouge head.obj        # writes vt and f v/vt/vn from the layout
```

### UV-space baking in `gouge bake`

`gouge bake` keeps the v1.2 world-space projection bake as the default (`--space world`) and adds UV-space baking (`--space uv`). UV baking rasterizes the saved UV layout of the active level's mesh, then shades every covered texel from the signed distance field at the interpolated surface point. It needs a current UV layout: without one it fails with `no UV layout: run gouge unwrap first`; with an out-of-date layout it asks for `gouge unwrap` again.

| Flag | Default | Meaning |
| --- | --- | --- |
| `--space world\|uv` | world | World projection (normal, ao, cavity only) or into the UV layout |
| `--format png\|png16\|exr` | png | UV only: 8-bit PNG, 16-bit PNG or uncompressed half-float RGB OpenEXR |
| `--normal-space tangent\|object` | tangent | UV only: per-triangle UV tangent frame or world-space normals |
| `--maps LIST` | see text | World: `normal,ao,cavity,all`. UV: `normal,ao,cavity,curvature,thickness,color,all` |
| `--map-res normal=2048,ao=1024` | none | UV only: per-map resolution override (16 to 4096 each; omitted maps use `--res`) |
| `--padding PX` | 4 | UV only: edge bleed around islands in pixels, 0 to 32 |
| `--thickness-steps N` | 64 | UV only: inward march steps of the thickness map, 1 to 256 |
| `--thickness-max VOX` | 48 | UV only: march length in voxels; thickness is written as distance / this value |

- UV default `--maps` is `normal,ao,cavity,curvature,thickness` (add `color` for the polypaint colour map through the UV layout, or `all`). World default stays `normal,ao,cavity`; `--maps curvature|thickness|color`, `--format png16|exr`, `--normal-space object` and `--map-res` are rejected with a clear error in world space.
- File names: 8-bit PNG `{map}.png` (RGB for normal and colour, grey for scalars), 16-bit PNG `{map}_16.png`, EXR `{map}.exr` (RGB half float; scalar maps repeat the value in R, G, B). Existing world-space files keep their names `normal.png`, `ao.png`, `cavity.png`.
- Maps: `normal` (tangent or object space, `n * 0.5 + 0.5`), `ao` (hemisphere rays, same sampling as world AO), `cavity` (Laplacian at `--cavity-radius-voxels`, 0.5 flat), `curvature` (signed mean-curvature approximation `kappa = lap / (2 |grad|)`, `0.5 + 0.5 * clamp(kappa * r * 2, -1, 1)`, brighter = convex), `thickness` (inward march along `-n` to the far surface divided by `--thickness-max`, brighter = thicker), `color` (barycentric interpolation of the polypaint vertex colours; unpainted surface uses the clay base colour, no lighting).
- Determinism: rows run in parallel and the same input gives byte-identical files for one thread and for many.
- JSON (UV): `space: "uv"`, `resolution`, `normal_space`, `format`, `islands`, `files` (`map`, `file`, `path`, `width`, `height`, `bytes`, `format`, `ms`), `coverage` (pixels inside islands of the largest map, 0..1), `bake_ms`, `out`, `load_ms`, `threads`. JSON (world): `space: "world"`, `resolution`, `view`, `format: "png8"`, `normal_space: "object"`, `files` (with `format`), `hits`, `coverage`, `bake_ms`, `out`, `load_ms`, `threads`.

```bash
# UV bake: 16-bit PNG, per-map resolution, 5 maps
gouge bake head.gouge --out maps --space uv --res 1024 --format png16 \
  --maps normal,ao,cavity,curvature,thickness --map-res normal=2048
# Tangent-space and object-space normal maps as EXR, plus the colour map
gouge bake head.gouge --out maps_t --space uv --format exr --normal-space tangent --maps normal,color
gouge bake head.gouge --out maps_o --space uv --format exr --normal-space object --maps normal
# Existing world-space bake, unchanged
gouge bake head.gouge --out world_maps --res 1024 --view front --maps normal,ao,cavity
```

### Batch steps added in v1.3.0

- `unwrap`: `angle`, `atlas`, `padding`, `iterations`, `clear` (bool). Prints `[i] unwrap islands=... triangles=... angle_distortion=... texel_density=... coverage=... ms=...` or `[i] unwrap cleared`.
- `layer_move`: `from`, `to`.
- `bake` step extended: `space` (`"world"` default or `"uv"`), `format`, `normal_space`, `maps` (curvature/thickness/color/all; list or comma string), `map_res` (object `{"normal": 2048}` or `"normal=2048"` string), `padding`, `thickness_steps`, `thickness_max`. UV baking needs an earlier `unwrap` step; its summary line is `[i] bake N map(s) WxH space=uv format=... normal_space=... islands=... coverage=... ms=... out=... files=...`.
- The `export` step accepts `uvs: false` and prints `with uvs` / `no uvs`; OBJ exports carry the saved UVs when the layout matches the mesh.

### `gouge-editor` screenshot flags (v1.3.0)

`--theme dark|light` selects the Primer light or dark palette. `--unwrap` runs a real unwrap on the loaded document before the screenshot (UV tab screenshots). `--tab uv` opens the new UV tab. The existing `--tab paint`, `subtools`, `export`, `sculpt`, `--view`, `--curve` and `--bake DIR` flags work as before. See [BRAND.md](BRAND.md) for the Primer tokens.

## v1.4.0 curves, dynamic topology, mask maps and material preview

### `gouge curve <PATH> [options]` and `gouge curve --list <PATH> [--json]`

Adds, lists, edits, applies and removes surface spline curves of the active subtool. A curve is a cubic Hermite spline through 2 to 64 world-space control points, closed or open; each point has automatic Catmull-Rom tangents until a handle is set.

| Option | Meaning |
| --- | --- |
| `--points "x,y,z;x,y,z"` | Control points of a new curve (2 to 64) |
| `--closed [true\|false]` | Join the last point to the first |
| `--brush BRUSH` | Brush used when sculpting along the curve: draw, inflate, smooth, flatten, clay, trim, polish, pinch or grab (default draw) |
| `--radius F` | Brush radius in world units (default 0.1) |
| `--strength F` | Brush strength, -1 to 1 (default 0.5) |
| `--falloff F` | smooth, linear, dome, sharp or curve (default smooth) |
| `--spacing F` | Dab spacing as a fraction of the radius (default 0.25) |
| `--samples N` | Samples per segment between two control points, 1 to 64 (default 12) |
| `--name NAME` | Curve name |
| `--apply [INDEX]` | Sculpt along a curve: with `--points` and no value, applies the curve just added; with a number, applies the stored curve at that index |
| `--list` | List the curves: index, name, points, closed, brush, length, sample count |
| `--edit INDEX` | Edit the curve at this index (combine with the flags below) |
| `--point I`, `--pos "x,y,z"`, `--in "dx,dy,dz"`, `--out "dx,dy,dz"` | Move a control point or set its in/out handle relative to the point position (`0,0,0` restores the automatic tangent) |
| `--add-point "INDEX:x,y,z"` | Insert a control point before INDEX (append when INDEX is past the end) |
| `--remove-point I` | Remove a control point (at least two remain) |
| `--remove INDEX` | Remove the curve at this index |

JSON: adding returns `curve` (`index`, `name`, `points`, point coordinates, `closed`, `brush`, `radius`, `strength`, `falloff`, `spacing`, `samples`, `sample_points`, `length`), `saved_bytes`, `undo_depth`, `path` and, with `--apply`, `stroke`. `--edit` returns `curve`, `saved_bytes`, `undo_depth`, `path`. `--apply` returns `curve`, `stroke`, `saved_bytes`, `undo_depth`, `path`. `--list` returns `curves`, `count`, `path`. `--remove` returns `removed`, `curves`, `count`, `saved_bytes`, `path`. Curves are stored per subtool in `.gouge` format version 8.

Example: `gouge curve head.gouge --points "-0.26,0.16,0.24;-0.12,0.20,0.26;0.02,0.21,0.27" --brush clay --radius 0.07 --strength 0.7 --samples 16 --name "brow arc" --apply`

### `gouge dyn-topo <PATH> [options]`

Shows or changes dynamic topology. When enabled, a stroke whose brush radius covers fewer than `min_radius_voxels` voxels refines the active level in place before the first dab: each step doubles the resolution, up to `max_steps` steps and `max_res`. Sculpt layers of the active level are resampled and kept; higher multires levels are removed like a remesh (one undo step restores everything). Masks, polygroups and colour are carried through refinement.

| Option | Meaning |
| --- | --- |
| `--enable` / `--disable` | Turn dynamic topology on or off (saved in the document) |
| `--min-radius-voxels F` | Voxels required across the brush radius (1.5 to 32, default 4) |
| `--max-res F` | Highest resolution a stroke may refine to, in voxels per world unit (16 to 8192, default 1024) |
| `--max-steps N` | Largest number of refinement steps per stroke, 1 to 4 (default 2) |
| `--refine` | Refine the active level in place once right now (keeps its layers) |

JSON: `enabled`, `min_radius_voxels`, `max_res`, `max_steps`, `res`, `level`, `level_count`, `refined_res`, `path`, plus `saved_bytes` when changed. Stroke statistics (`brush --json`, `curve --apply --json`, `sculpt_info`) add `dyn_topo_steps` and `dyn_topo_res` per stroke.

### `gouge brush ... --dyn-topo [--dyn-min-radius-voxels F] [--dyn-max-res F]`

Enables dynamic topology on the document before the stroke. The active level refines on the fly and keeps its sculpt layers.

### `gouge mask-export <PATH> --out DIR [--res N] [--json]`

Writes `DIR/mask.png`: the protection mask through the UV layout, 8-bit grey, `res` square pixels (16 to 4096, default 1024), 255 = masked, antialiased texel edges and uncovered pixels filled. Needs a current UV layout (`gouge unwrap PATH` first); without one or with a stale layout it fails with a message. JSON: `file`, `resolution`, `bytes`, `masked_cells`, `mask_blocks`, `ms`, `path`.

### `gouge mask-import <PATH> --png FILE [--json]`

Imports an 8-bit grey or RGB PNG (RGB uses the red channel; 255 = fully masked, 0 = free) through the saved UV layout into the mask of the active level as one undo step. Each texel sets the grid cell nearest to its surface point; the strongest value wins; masked cells grow through the grid band around the surface, so the imported shell has the thickness of a mask painted on the document directly. Zero texels set their cells to 0. Refused without a current UV layout. JSON: `png`, `cells`, `protected_cells`, `mask_blocks`, `ms`, `undo_depth`, `saved_bytes`, `path`.

### `gouge render ... --preview [--cavity F] [--curvature F]`

Material preview: shades the mesh with mesh-derived cavity (creases darker) and curvature (ridges brighter) so the material reacts to sculpt detail. `--cavity` and `--curvature` are strengths from 0 to 1 (defaults 0.7 and 0.6). Without `--preview` the render is unchanged. JSON adds `preview`, `cavity`, `curvature`.

### Batch steps added in v1.4.0

- `curve`: `points`, `closed`, `brush`, `radius`, `strength`, `falloff`, `spacing`, `samples`, `name`, `apply` (bool or index), `list`, `edit` (index), `point`, `pos`, `in`, `out`, `add_point`, `remove_point`, `remove`.
- `dyn_topo`: `enable`, `disable`, `min_radius_voxels`, `max_res`, `max_steps`, `refine`.
- `mask_export`: `out`, `res`.
- `mask_import`: `png`.
- `brush` step accepts `dyn_topo`, `dyn_min_radius_voxels` and `dyn_max_res`.
- `render` step accepts `preview`, `cavity`, `curvature`.

### `gouge-editor` screenshot flags (v1.4.0)

`--curve "x,y,z;x,y,z"` draws a surface spline through those world points (bare `--curve` still opens the falloff curve editor; a point list may start with a minus sign); `--curve-closed` closes it. `--dyn-topo` and `--dyn-min-radius F` enable dynamic topology. `--preview`, `--cavity F` and `--curvature F` turn the material preview on. `--export-mask DIR` writes `mask.png` through the UV layout before the screenshot; `--import-mask PNG` imports a painted mask first. The new editor cards (Curves, Dynamic topology on the Sculpt tab; Mask map on the Paint tab; Material preview in Sculpt Material) sit below the fold at 900 px, so taller windows (`--height 1200`) show them in screenshots.

## `gouge mcp`

Runs the Model Context Protocol server on stdin and stdout. See [MCP.md](MCP.md).

## `gouge-editor` (desktop app binary)

```
gouge-editor [--open FILE.gouge] [--demo stone] [--view MODE] [--tab NAME] [--smoke-test]
gouge-editor --screenshot OUT.png [--width 1440] [--height 900] [--open FILE.gouge] [--demo stone] [--view MODE] [--tab NAME]
gouge-editor --screenshot card.png --social-card --width 1280 --height 640
gouge-editor --version
```

- `--open FILE` opens a `.gouge` document at start.
- `--view MODE` sets the viewport view: `clay`, `painted`, `mask` or `polygroup` (default `clay`).
- `--tab NAME` sets the initial inspector tab: `sculpt`, `paint`, `topology`, `subtools` or `export` (default `sculpt`).
- `--demo stone` loads the built-in demo: `head` at 144 voxels per unit plus the strokes in `examples/strokes/stone.json`, stone material, showcase camera.
- `--screenshot PNG` renders the real editor UI offscreen (egui-wgpu) and exits. It needs a Vulkan device (llvmpipe works). The first two UI passes warm up layout and textures; the third is captured. Useful sizes: 1440 x 900 for the editor, 1280 x 640 for the social card.
- `--social-card` draws the Gouge brand card (mark, wordmark, tagline, version chip) in the current Primer theme instead of the editor.
- `--smoke-test` opens the windowed editor, keeps it open for 8 seconds and closes it. CI runs it under Xvfb (`windowed-smoke` job) and checks that the window was mapped.
- Without `--screenshot`, the app opens a native window with the wgpu backend. Open, Save, Import and Export use the native file dialogs (`rfd`; on Linux through the XDG desktop portal). Drop a `.gouge` document or an `.obj` mesh onto the window to open it.
- Mesh extraction runs on a worker thread while the viewport keeps drawing. A spinner chip in the viewport and "Extracting mesh" in the status bar show when it is busy. Left-drag strokes only compute the dabs that are new. Until the new mesh arrives you see the mesh from before the stroke.
- The **Subtools** tab starts with a **Blockout** section (v0.6.0: prompt, optional image path, seed, resolution, smooth passes, Mirror X, Hosted (Stability), Run blockout, preset hint, result line with bounds/blocks/cells/triangles) above the subtool list, and ends with the **Morph layers** section (v1.0.0): one row per layer (select button, mute checkbox, strength drag value, **B** bake, **x** remove), **Add layer** and **Base** buttons, and a hint line; the Add layer button sits at y = 714..730 at 1440 x 900, inside the viewport without scrolling. Run blockout starts a new document when none is open, or adds a new active subtool to the open document as one undo step. On the **Sculpt** tab, a **Symmetry** row (X, Y, Z toggle buttons and a Radial drag value 1 to 16) and a **Lazy mouse** slider (0 to 0.20) sit between Falloff and Multires, replacing the old Mirror X checkbox. Along the viewport bottom-left are camera preset buttons (**Front**, **3/4**, **Side**, **Back**, **Top**) and a **Wire** toggle for the wireframe overlay; the control hints sit one row above them. With no text field focused, `[` and `]` scale the brush radius by 0.9 and 1.1, and `,` and `.` change strength by -0.05 and +0.05. Choosing a material swatch also stores that material on the active subtool. The inspector has a **Multires** section (active level readout `level / highest · v/unit`, Subdivide, Up, Down, Delete higher), a **Remesh** section (voxels per unit or millimetres, 0 to 3 smoothing passes, Snap to voxel grid, Project detail, Fill small holes, last-remesh summary) and an **Export** section (Decimate slider 5% to 100%, off at 100%, and a Quad-dominant toggle for OBJ and PLY). The PLY and Export buttons use these export settings. The document panel shows the level, voxel size in mm, undo memory and the last extraction time. Invalid level steps (Up at the top, Down at the base, Delete higher with no higher level) report in the status bar.

## v1.5.0 hard-surface brushes, deformers, shell extraction and the thickness check

### `gouge deform PATH [--list] [--kind KIND --axis AXIS --strength S] [--set INDEX] [--remove INDEX] [--clear] [--bake] [--json]`

Lists, adds, edits, removes or bakes non-destructive deformers on the active subtool. `KIND` is `bend`, `twist`, `taper` or `squash`; `AXIS` is `x`, `y` or `z`; strength is -1 to 1 (0 is the identity). `--set INDEX` changes the deformer with `--strength`, `--axis` and/or `--kind`; `--remove INDEX` removes one; `--clear` removes all; `--bake` resamples the active level at inverse-mapped grid points, clears the list and drops higher multires levels (undo restores both). Every add/set/remove/clear/bake is one undo step. JSON: `action` (`list`, `add`, `set`, `remove`, `clear` or `bake`), `deformers` (list action) or `baked` (bake action), `undo_depth`, `saved_bytes`, `history_bytes`, `ms`; bake adds `active_blocks` and `memory_bytes`. `gouge info` and `gouge subtools` report the deformers, and `info`, `export` and `render` apply them to the extracted mesh.

### `gouge extract-shell PATH [--thickness 0.08] [--smooth 2] [--source mask|paint|any] [--json]`

Builds a new shell subtool from the selected region of the active level: cells whose protection mask is above zero (`mask`), cells with polypaint (`paint`) or either (`any`). The outer surface stays and a back surface sits `thickness` world units (1 unit = 100 mm) below it, with `smooth` Laplacian passes (0 to 4) at the region wall. The new subtool becomes active; undo removes it. An empty region is an error. JSON: `source`, `thickness`, `thickness_mm`, `smooth`, `region_cells`, `active_blocks`, `memory_bytes`, `bounds`, `subtool`, `triangles`, `vertices`, `undo_depth`, `ms`, `saved_bytes`.

### `gouge thickness-check PATH [--min-thickness 0.04] [--cavity-threshold 1.0] [--max-regions 16] [--mark] [--json]`

Samples surface cells of the active level, marches inward along the gradient normal up to the minimum thickness and reports cells that are thinner, which of those are concave (cavity curvature above the threshold), the smallest and mean measured thickness and connected thin regions (largest first). With `--mark` the thin surface cells are written into the protection mask as one undo step. JSON: `res`, `min_thickness`, `cavity_threshold`, `cells_checked`, `thin_cells`, `thin_percent`, `cavity_cells`, `thin_cavity_cells`, `min_measured`, `mean_thickness`, `region_count`, `thin_regions` (each `cells`, `center`, `min_thickness`, `cavity_cells`), `masked_cells`, `undo_depth`, `ms`, `saved`.

### Batch steps added in v1.5.0

```json
{"cmd": "deform", "action": "add|set|remove|clear|bake|list", "index": 0, "kind": "bend", "axis": "x", "strength": 0.4}
{"cmd": "extract_shell", "thickness": 0.08, "smooth": 2, "source": "mask"}
{"cmd": "thickness_check", "min_thickness": 0.3, "cavity_threshold": 1.0, "max_regions": 8, "mark": true}
```

The `brush` step and `gouge brush --brush` accept `hpolish`, `planar`, `trim-outer`, `trim-inner`, `clip-curve` and `flatten-plane`. Curves, deformers and shell extraction switch the active subtool or keep it as documented above; `extract_shell` makes the new shell subtool active.

### `gouge-editor` screenshot flags (v1.5.0)

`--tab deform`, `--tab shell`, `--deform "kind:axis:strength"` (repeatable), `--shell "thickness,smooth,source"`, `--thickness-check`, `--thin-min F`, `--mark-thin`. Screenshot apply order: open/demo, view, tab, preview, dynamic topology, surface curve, deformers, shell, thickness check, falloff curve.

## v1.6.0 clip-curve dabs, bake keeping levels, shell copies and multi-ray thickness

### Changed commands and options

- `gouge brush PATH --brush clip-curve --clip-mode plane|stroke ...`: `plane` is the v1.5.0 whole-solid cut (`dabs: 0`, skips dynamic topology). `stroke` (new default stays `plane`) dabs along the snapped path with one fitted plane, cuts each dab's half-space inside its radius with falloff and `(1 - mask)`, applies symmetry, records dabs for redo, runs `--dyn-topo` and reports `dabs > 0`. JSON keeps the same stroke fields. Batch `brush` and MCP `apply_stroke` accept `clip_mode` (`plane` or `stroke`); `apply_stroke_spec` accepts `clip_mode`. An unknown mode is an error. A path with fewer than two non-collinear points is an error in a one-shot stroke; the editor preview waits until the path has three non-collinear points.
- `gouge deform PATH --bake`: now resamples the active level **and every higher multires level** on its own grid through the inverse deform, resamples layers on affected levels and keeps all levels. JSON and text add `levels_baked`, `higher_levels_kept` and `layers_resampled`; `baked` still counts the deformers. Undo restores levels, layers and deformers.
- `gouge extract-shell PATH [--no-copy]`: by default the new shell subtool copies the protection mask, polypaint, polygroups and active-level sculpt layers from the source onto the shell band cells, in the same undo step. `--no-copy` keeps the v1.5.0 behaviour. JSON adds `copy`, `masks_copied`, `color_cells`, `groups_copied`, `layers_copied`; text adds `Copied ...` when on. Batch `extract_shell.copy` and MCP `extract_shell.copy` (default true).
- `gouge thickness-check PATH [--rays N] [--cone-deg F]`: `N` is 1 to 9 (default 5) and `F` is 0 to 60 degrees (default 30). The check traces the gradient normal plus `N - 1` rays on the cone and reports the minimum thickness over them; a ray that re-enters solid after leaving the wall sets a void cell. JSON and text add `rays`, `cone_deg` and `void_cells`; `--rays 1 --cone-deg 0` is the v1.5.0 single-ray check. Batch `thickness_check.rays` / `cone_deg` and MCP `thickness_check.rays` / `cone_deg` use the same names and validation.

The shell **Copy attributes** toggle, **Rays** and **Cone** drag values and the Sculpt **Cut** row live in the editor; nothing below the fold at 1440 x 900. New screenshot flags: `--brush NAME`, `--clip-mode plane|stroke`, `--no-shell-copy`, `--rays N`, `--cone-deg F`; apply order: open/demo, view, tab, preview, curve, deformers, shell, thickness check, brush, clip mode, shell copy, rays and cone, falloff.

No new CLI commands (64) and no new MCP tools (79); server version `1.6.0`. `.gouge` stays format version 9.

## v1.7.0 cage baking, lasso selection, seams and UV sets, turntable and multi-scale maps

67 commands: adds `select`, `seam` and `turntable`; `unwrap`, `uv`, `bake`, `render` and `batch` gain options. `.gouge` moves to **format version 10**. Details and limits in [BAKING.md](BAKING.md) and [BRUSHES.md](BRUSHES.md).

### `gouge select <PATH> [options]`

Lasso select surface cells of the active level, or copy between the selection and the protection mask. The closed loop is projected onto the plane fitted to its points (Newell normal) and every surface-band cell inside the polygon is selected; points snap nothing, pass world coordinates.

| Flag | Default | Meaning |
| --- | --- | --- |
| `--points "x,y,z;…"` | none | Closed lasso loop, at least three non-collinear points |
| `--mode replace\|add\|subtract` | replace | How the lasso combines with the current selection |
| `--feather F` | 0 | Soft edge ramp in world units from the polygon edge inward (0 = hard edge) |
| `--all` | off | Select every surface-band cell instead of a lasso |
| `--clear` | off | Clear the selection |
| `--to-mask` | off | Copy the selection into the protection mask (block for block, cell for cell) |
| `--from-mask` | off | Copy the protection mask into the selection |
| `--json` | off | JSON output |

Exactly one of `--points`, `--all`, `--clear`, `--to-mask` or `--from-mask` is required. The operation is one undo step and the document is saved. JSON: `path`, `action` (`lasso`, `all`, `clear`, `to_mask`, `from_mask`), `result` (lasso: `mode`, `inside_cells`, `cells`, `blocks_changed`, `selected_cells`, `selection_blocks`; mask ops: `action`, `protected_cells`, `mask_blocks`), `selection` (`selected_cells`, `full_cells`, `band_cells`, `selection_blocks`), `undo_depth`, `saved`, `saved_bytes`. Batch step `select`: `points`, `mode`, `feather`, `all`, `clear`, `to_mask`, `from_mask`.

```bash
gouge select head.gouge --points "0.2,0,0.36;0.14,0.14,0.36;0,0.2,0.36;-0.14,0.14,0.36;-0.2,0,0.36;-0.14,-0.14,0.36;0,-0.2,0.36;0.14,-0.14,0.36" --feather 0.06 --json
gouge select head.gouge --to-mask --json
gouge select head.gouge --from-mask --json
gouge select head.gouge --all --json
gouge select head.gouge --clear --json
```

### `gouge seam <PATH> [options]`

Paint manual seam edges along a snapped surface stroke, list them or clear them. Each mesh edge of the active level whose two endpoints both lie within `radius` of the snapped polyline becomes a seam segment (duplicates and zero-length segments are skipped). Seams are saved on the active subtool and cut islands on the next unwrap.

| Flag | Default | Meaning |
| --- | --- | --- |
| `--points "x,y,z;…"` | none | Stroke polyline; points snap to the surface |
| `--radius R` | 0.05 | Pick radius in world units |
| `--clear` | off | Remove every painted seam of the active subtool |
| `--list` | off | List the painted seams without changing the file |
| `--json` | off | JSON output |

Paint JSON: `path`, `action: "paint"`, `segments` (after), `added`, `total_length`, `undo_depth`, `saved`, `saved_bytes`. `--clear` JSON: `action: "clear"`, `segments: 0`, `removed`, `total_length`, `undo_depth`, `saved`, `saved_bytes`. `--list` JSON: `action: "list"`, `segments`, `total_length`, `seams` (the segment list). Batch step `seam`: `points`, `radius`, `clear`, `list`.

### `gouge unwrap` and `gouge uv` with seams and UV sets

`gouge unwrap PATH [--angle DEG] [--padding PX] [--atlas N] [--iterations N] [--set N | --add-set] [--no-seams] [--clear] [--json]` unwraps the active level's mesh and saves the layout. **Painted seams of the subtool are used as cut edges by default**; `--no-seams` ignores them and uses only the automatic dihedral-angle seams. Without `--set` or `--add-set` the layout replaces the active set (creating set 0 when there are none); `--set N` writes set `N` (creating it when it is the next free slot) and makes it active; `--add-set` appends a new set and makes it active; `--set` and `--add-set` together are an error; `--clear` removes every UV set. JSON keeps the v1.3 fields and adds `uv_set`, `uv_set_count` and `painted_seams` (segments used as cuts).

`gouge uv PATH [--set N] [--list] [--activate N] [--remove N] [--json]` shows the active set's layout (or set `N` with `--set`), or lists all sets with `--list` (JSON `uv_sets`: `{active, count, sets: [{index, active, islands, vertices, triangles, coverage, angle_distortion, texel_density}]}`), or makes set `N` active (`--activate`, JSON `action: "activate"`, `previous`, `active`, `uv_sets`) or removes it (`--remove`, JSON `action: "remove"`, `removed`, `uv_set_count`, `uv_sets`). `--activate` and `--remove` save the document. Export and baking use the active set by default.

Batch steps: `unwrap` accepts `use_seams` (default true), `set` and `add_set` in addition to the v1.3 fields; `uv_sets` with `action: "list" | "activate" | "remove"` and `index`.

### `gouge bake` with cage, multi-scale and selective maps

`gouge bake PATH --out DIR --space world|uv|cage [options]`. The field-resample UV bake stays `--space uv`; `--space cage` is the new high-to-low cage bake. Full flag table, map names, JSON and limits: [BAKING.md](BAKING.md). New flags since v1.6.0:

| Flag | Default | Meaning |
| --- | --- | --- |
| `--space cage` | — | High-to-low cage bake from a higher multires level or a high OBJ mesh |
| `--envelope F` | 0.05 | Cage envelope in world units, 0 to 2 |
| `--high-level N` | top level | Multires level used as the high source |
| `--high-mesh PATH` | none | Separate high OBJ mesh; supports the normal map only |
| `--uv-set N` | active set | UV set for UV and cage bakes |
| `--select` | off | Selective bake (UV and cage): AO, cavity and curvature only change inside the lasso selection |
| `--ao-wide`, `--curvature-wide` | off | UV: add `ao_wide` / `curvature_wide` to the map list |
| `--ao-wide-radius R` | 64 | UV: AO trace length of `ao_wide` in voxels |
| `--curvature-wide-radius R` | 16 | UV: Laplacian radius of `curvature_wide` in voxels |

- UV `--maps` accepts `normal`, `ao`, `cavity`, `curvature`, `thickness`, `color`, `ao_wide`, `curvature_wide`, `all` (all eight); the default list stays `normal,ao,cavity,curvature,thickness`. `--map-res` accepts all eight UV map names or the three cage map names (`normal`, `ao`, `curvature`).
- Cage `--maps` default is `normal,ao,curvature`; `all` means those three. `--space cage` with a single-level document and no `--high-mesh` fails with a message that asks to subdivide or pass `--high-mesh`. A high mesh with AO or curvature is refused ("normal map only"). `--normal-space` is rejected for cage; cavity, thickness, colour and the wide maps are rejected outside UV.
- UV JSON adds `select_only`, `ao_wide`, `curvature_wide`, `uv_set`; cage JSON: `space: "cage"`, `resolution`, `envelope`, `high` (`level N (res R)` or `mesh`), `high_level`, `uv_set`, `normal_space`, `format`, `islands`, `select_only`, `files`, `coverage`, `bake_ms`, `out`, `load_ms`, `threads`.
- Batch step `bake` accepts the same fields: `space` (`world`, `uv`, `cage`), `envelope`, `high_level`, `high_mesh`, `select`, `uv_set`, `ao_wide`, `curvature_wide`, `ao_wide_radius`, `curvature_wide_radius`, `map_res`, `maps` (UV: the eight names or `all`; cage: `normal`, `ao`, `curvature`, `all`) and the world fields.

### `gouge turntable <PATH> --out DIR [options]`

Renders a rotating turntable of the active mesh into `DIR`: a PNG sequence `turntable_000.png`, `turntable_001.png`, ... (frame index padded to at least three digits) and an animated looping `turntable.gif`. The mesh rotates around its bounds centre by `360 / frames` degrees per frame; the camera is fixed and frames the mesh. Deterministic and headless.

| Flag | Default | Meaning |
| --- | --- | --- |
| `--out DIR` | required | Output directory for the PNG sequence and `turntable.gif` (created when missing) |
| `--frames N` | 24 | Number of frames around the full turn, 1 to 720 |
| `--axis x\|y\|z` | y | Rotation axis through the mesh centre |
| `--res N` | 512 | Square frame size in pixels, 64 to 2048 |
| `--width W`, `--height H` | square | Frame size in pixels, 64 to 2048 each, overriding `--res` |
| `--fps N` | 25 | Animation speed in frames per second, 1 to 60; the GIF delay is `round(100 / fps)` centiseconds (at least 1) |
| `--start DEG` | 0 | Rotation angle of frame 0 in degrees |
| `--material NAME` | clay | `clay`, `stone`, `terracotta`, `graphite` |
| `--view MODE` | clay | `clay`, `painted`, `mask`, `polygroup`, `select` |
| `--supersample N` | 1 | Supersampling factor, 1 to 3 |
| `--no-floor` | off | Hide the studio floor grid |
| `--json` | off | JSON output |

JSON: `out`, `frames`, `axis`, `width`, `height`, `fps`, `delay_cs`, `start_deg`, `view`, `triangles`, `gif` (path), `gif_bytes`, `png_count`, `png_bytes`, `ms`, `adapter`. The GIF uses one global 256-colour median-cut palette, LZW and a NETSCAPE2.0 loop block. `--axis` values other than `x`, `y` or `z` are rejected with "unknown axis"; frames outside 1 to 720 and sizes outside 64 to 2048 are errors. Batch step `turntable`: `out` (relative to the script folder), `frames`, `axis`, `res`, `width`, `height`, `fps`, `start`, `material`, `view`, `supersample`, `floor`.

### `gouge render` overlays and select view

`gouge render PATH --out FILE [--seams] [--cage F] [--view select] ...`:

- `--seams` draws the painted seam segments of the active subtool as blue overlay lines (RGB 0.24, 0.52, 0.95).
- `--cage F` draws the cage wireframe of the active mesh at envelope `F` world units (0 to 2) as orange lines (RGB 1.0, 0.55, 0.15).
- `--view select` shades the lasso selection (`clay`, `painted`, `mask` and `polygroup` stay as before).

JSON adds `seams` (bool), `cage` (envelope or null) and `overlay_lines` (number of overlay line segments). Batch step `render` accepts `view: "select"`, `seams` and `cage`. The same overlays and views are available through MCP `render_viewport` (`seams`, `cage`, `view: "select"`).

### Batch steps added in v1.7.0

`select`, `seam`, `uv_sets`, `turntable`, plus the extended `unwrap`, `bake` and `render` steps above. Example:

```json
{"steps": [
  {"cmd": "new", "shape": "sphere", "res": 24, "path": "b.gouge"},
  {"cmd": "subdivide"},
  {"cmd": "set_level", "level": 0},
  {"cmd": "seam", "points": "0.5,0,0;0,-0.35,0.35;-0.5,0,0", "radius": 0.1},
  {"cmd": "select", "points": "0.45,0,0.8;0,0.45,0.8;-0.45,0,0.8;0,-0.45,0.8", "feather": 0.05},
  {"cmd": "unwrap", "add_set": true},
  {"cmd": "uv_sets", "action": "activate", "index": 0},
  {"cmd": "bake", "space": "cage", "out": "cage", "res": 256, "envelope": 0.06},
  {"cmd": "bake", "space": "uv", "out": "uv", "res": 256, "maps": ["ao", "curvature", "ao_wide", "curvature_wide"], "select": true},
  {"cmd": "turntable", "out": "turn", "frames": 12, "axis": "y", "res": 256, "fps": 12},
  {"cmd": "render", "out": "overlay.png", "view": "select", "seams": true, "cage": 0.06}
]}
```

### `gouge-editor` screenshot flags (v1.7.0)

`--bake-space cage`, `--cage-envelope F`, `--cage-preview`, `--bake-select`, `--bake-wide`, `--lasso "x,y,z;…"`, `--lasso-feather F`, `--seams "x,y,z;…"`, `--uv-new-set`, `--turntable`; `--bake-maps` accepts `ao_wide` and `curvature_wide`; `--view` accepts `select`. Apply order: open/demo, view, tab, preview, curve, deformers, shell, thickness check, brush, clip mode, shell copy, rays and cone, seams, lasso, unwrap, new UV set, bake, turntable, falloff. v1.7.0 default MCP server version `1.7.0` and 88 tools (v1.8.0 raises this to `1.8.0` and 94 tools).

## v1.8.0 hand UV editing and UDIM, offset-shell cage projection, cone AO and 32-bit float EXR, orbit turntable and WebP

67 commands (no new subcommand); `uv`, `seam`, `unwrap`, `bake`, `turntable` and `batch` gain options. `.gouge` moves to **format version 11**. Details and limits in [BAKING.md](BAKING.md); measured numbers in [PERFORMANCE.md](PERFORMANCE.md).

### `gouge uv` hand editing, packing and UDIM tiles

`gouge uv PATH [options]`. The v1.3/v1.7 viewing, listing and set actions are unchanged (`--set`, `--list`, `--activate N`, `--remove N`); `--list` and plain view also report `tiles` (UDIM labels in use), `active_tile`, `active_udim` and `is_udim`. The new actions edit the **active** UV set and are one undo step each; pass exactly one action per call.

| Flag | Default | Meaning |
| --- | --- | --- |
| `--islands` | off | List the islands of the active (or `--set`) set: index, triangles, tile/UDIM, bbox, UV/world area, distortion, texel density |
| `--move ISLAND --du F --dv F` | 0, 0 | Move island `ISLAND` by (du, dv) UV units inside its tile |
| `--rotate ISLAND --deg F` | 0 | Rotate island `ISLAND` counter-clockwise by `F` degrees around its bbox centre |
| `--scale ISLAND --factor F` | 1 | Scale island `ISLAND` by `F` (0.01 to 1000) around its bbox centre |
| `--snap F` | 0 | UV snap grid step for `--move`, `--rotate` and `--scale` (0 = off): the island is translated so its bbox minimum is a multiple of `F` |
| `--pack` | off | Repack every island of every used tile with one uniform scale per tile |
| `--margin-px F` | 2 | Packing margin in atlas pixels, 0 to 32 (use with `--pack`) |
| `--no-rotate` | off | Pack without rotating islands to their minimum-area rectangle or 90 degree turns |
| `--tile ISLAND --udim N` | — | Assign island `ISLAND` to UDIM tile `N` (1001 to 1100) |
| `--activate-tile N` | — | Make UDIM tile `N` (1001 to 1100) the active tile of the active UV set |

Island UVs stay tile-local inside `[0,1]^2`; edits clamp them to the tile. JSON for edits: `action` (`move`, `rotate`, `scale`), `island`, `bbox_before`, `bbox_after`, `snapped`, `snap`, `tiles`, `active_tile`, `coverage`, `undo_depth`, `saved`, `saved_bytes`. Pack JSON: `action: "pack"`, `islands`, `tiles`, `fill_ratio` (mean covered fraction of the used tiles, 0..1), `margin_px`, `rotate_to_fit`, `coverage`. Tile JSON: `action: "tile"`, `island`, `tile` (0-based), `udim`, `tiles`, `coverage`. Activate-tile JSON: `action: "activate_tile"`, `previous`, `active_tile`, `active_udim`, `tiles`. `--islands` JSON: `islands` array with `index`, `triangles`, `tile`, `udim`, `bbox`, `uv_area`, `world_area`, `angle_distortion`, `texel_density`.

```bash
gouge uv head.gouge --islands --json
gouge uv head.gouge --move 0 --du -0.02 --dv 0.03 --snap 0.05 --json
gouge uv head.gouge --rotate 0 --deg 15 --snap 0.05 --json
gouge uv head.gouge --scale 0 --factor 0.9 --snap 0.05 --json
gouge uv head.gouge --pack --margin-px 2 --json
gouge uv head.gouge --pack --margin-px 2 --no-rotate --json
gouge uv head.gouge --tile 0 --udim 1002 --json
gouge uv head.gouge --activate-tile 1002 --json
```

### `gouge seam` per-edge picking

`gouge seam PATH [--pick --origin "x,y,z" --direction "dx,dy,dz" | --view VIEW --u U --v V | --points "x,y,z;…" [--radius R] | --clear | --list] [--json]`. Exactly one operation. `--pick` casts a ray against the active level's mesh and picks the triangle edge nearest the hit point in the triangle plane; `--view` picks the edge nearest to view coordinates `u`, `v` (0..1) in an orthographic view (`front`, `back`, `left`, `right`, `top`, `bottom`; `u` 0 = left, `v` 0 = top). The picked edge is added to the subtool's seam list (undoable) and cut by the next unwrap. JSON: `action: "pick"`, `pick` (`triangle`, `edge`, `edge_slot`, `points`, `midpoint`, `length`), `added`, `segments`, `total_length`, `undo_depth`, `saved`, `saved_bytes`; an error when no edge is hit.

```bash
gouge seam head.gouge --pick --origin 0,0,3 --direction 0,0,-1 --json
gouge seam head.gouge --view front --u 0.5 --v 0.35 --json
```

### `gouge unwrap` rotate-to-fit

`gouge unwrap PATH [...] [--no-rotate] [--json]`: `--no-rotate` sets `UvOptions.rotate_to_fit = false`, keeping islands in their solved orientation instead of rotating them to their minimum-area rectangle or 90 degree turns while packing (default: rotate). JSON adds `rotate_to_fit`.

### `gouge export` with UDIM UVs

OBJ export writes `vt` in global UDIM coordinates (`uv.udim_uv`: island UV plus the tile cell origin; tile 0 adds 0, so single-tile output is unchanged). JSON adds `uv_udim` (bool) and `uv_tiles` (UDIM labels in use); the text output notes the tiles when there is more than one. Batch `export` does the same.

### `gouge bake` with offset-shell cage, cone AO and 32-bit float EXR

Full tables in [BAKING.md](BAKING.md). New flags since v1.7.0:

| Flag | Default | Meaning |
| --- | --- | --- |
| `--cage-mode ray\|offset` | ray | Cage projection: `ray` is the v1.7.0 single inward ray (unchanged); `offset` is the offset-shell projection |
| `--margin F` | 0 | Per-vertex bake margin in world units, -0.5 to 0.5 (offset mode): outer shell at `(envelope + margin).max(0)`, inner bound at `margin - envelope` |
| `--cage-rays N` | 5 | Rays per texel inside the cone of the offset shell, 1 to 9 |
| `--cage-cone F` | 20 | Cone half-angle in degrees around the low normal, 0 to 60 (offset mode) |
| `--ao-cone` | off | Trace cone AO from `--ao-samples` rays instead of the 12-direction hemisphere estimate (AO map only) |
| `--ao-samples N` | 64 | Cone AO rays per texel, 1 to 256 |
| `--ao-cone-deg F` | 60 | Cone AO half-angle in degrees, 0 to 90 |
| `--ao-denoise N` | 1 | 3 x 3 denoise passes over cone AO, 0 to 4; ignored unless `--ao-cone` is on |
| `--format exr32` | — | 32-bit float uncompressed OpenEXR (UV and cage), accepted by `--format` beside `png`, `png16` and `exr`; AO and curvature stay unclamped |

- UV and cage JSON add `map_coverage`: one entry per map per tile `{map, tile, covered, pixels, coverage}` (`tile` 0-based, 0 = UDIM 1001), plus the option values (`cage_mode`, `margin`, `cage_rays`, `cage_cone` for cage; `ao_cone`, `ao_samples`, `ao_cone_deg`, `ao_denoise` for both). Text output prints a `map coverage:` block with one line per entry; the file list keeps the per-file rounded coverage.
- With UDIM tiles, UV and cage bakes write one file per used tile: `{map}_{udim}.png`, `{map}_{udim}_16.png` or `{map}_{udim}.exr` (for example `normal_1001.png`, `normal_1002.png`). Single-tile layouts keep the old names.
- Batch step `bake` accepts `cage_mode`, `margin`, `cage_rays`, `cage_cone`, `ao_cone`, `ao_samples`, `ao_cone_deg`, `ao_denoise` and `format: "exr32"` and prints the `map_coverage` lines.

### `gouge turntable` orbit path, per-frame GIF palettes and WebP

The v1.7.0 flags stay. New flags:

| Flag | Default | Meaning |
| --- | --- | --- |
| `--path spin\|orbit` | spin | `spin` rotates the mesh around `--axis` with a fixed camera (unchanged); `orbit` moves the camera around the static mesh |
| `--end F` | start + 360 | Orbit end azimuth in degrees (azimuth runs from `--start` to `--end` inclusive over the frames) |
| `--elevation F` | 15 | Orbit camera elevation in degrees, -89 to 89 |
| `--radius F` | fitted | Orbit camera distance from the mesh centre in world units (default: the fitted camera distance at `--start`) |
| `--gif-palette global\|frame` | global | `global` shares one 256-colour palette across frames; `frame` builds one palette per frame |

Every turntable export now also writes **`turntable.webp`** next to the PNG sequence and `turntable.gif` (`encode_webp_anim`, lossless VP8L literal frames, 25 fps = 40 ms). JSON adds `path`, `end_deg`, `elevation_deg`, `radius` (orbit values), `gif_palette`, `delay_ms`, `webp` (path) and `webp_bytes`. `--axis` still selects the spin axis. Batch step `turntable` accepts `path`, `end_deg` (or `end`), `elevation_deg` (or `elevation`), `radius` and `gif_palette`.

### Batch steps added or changed in v1.8.0

**New step `uv`** (the v1.7.0 `uv_sets` step is unchanged):

```json
{"cmd": "uv", "action": "show"}
{"cmd": "uv", "action": "islands"}
{"cmd": "uv", "action": "edit", "island": 0, "edit": "move", "du": -0.02, "dv": 0.03, "snap": 0.05}
{"cmd": "uv", "action": "edit", "island": 0, "edit": "rotate", "deg": 15, "snap": 0.05}
{"cmd": "uv", "action": "edit", "island": 0, "edit": "scale", "factor": 0.9, "snap": 0.05}
{"cmd": "uv", "action": "pack", "margin_px": 2, "rotate_to_fit": true}
{"cmd": "uv", "action": "tile", "island": 0, "udim": 1002}
{"cmd": "uv", "action": "activate_tile", "udim": 1002}
```

Other batch changes: `unwrap` accepts `rotate_to_fit` (default true) or `no_rotate: true`; `seam` accepts `pick: {"origin": [x, y, z], "direction": [dx, dy, dz]}` or `view`, `u`, `v`; `export` writes UDIM UVs; `bake` accepts the new cage, cone AO, denoise and `format: "exr32"` fields; `turntable` accepts the orbit and palette fields. Example:

```json
{"steps": [
  {"cmd": "new", "shape": "head", "res": 24, "path": "b.gouge"},
  {"cmd": "unwrap"},
  {"cmd": "uv", "action": "pack", "margin_px": 2},
  {"cmd": "uv", "action": "move", "island": 0, "du": -0.02, "dv": 0.03, "snap": 0.05},
  {"cmd": "uv", "action": "tile", "island": 0, "udim": 1002},
  {"cmd": "seam", "view": "front", "u": 0.5, "v": 0.35},
  {"cmd": "bake", "space": "uv", "out": "uv", "res": 256, "maps": ["normal", "ao"], "format": "exr32", "ao_cone": true, "ao_samples": 64, "ao_denoise": 1},
  {"cmd": "turntable", "out": "turn", "frames": 12, "res": 256, "path": "orbit", "end_deg": 360, "elevation_deg": 20, "gif_palette": "frame"}
]}
```

### `gouge-editor` screenshot flags (v1.8.0)

`--cage-mode ray|offset`, `--bake-margin F`, `--cage-rays N`, `--cage-cone F`, `--ao-cone`, `--ao-samples N`, `--ao-cone-deg F`, `--ao-denoise N`, `--uv-island N`, `--uv-snap F`, `--uv-pack-margin F`, `--uv-no-pack-rotate`, `--uv-tile N`, `--uv-pick-edge`, `--turntable-orbit`, `--turntable-end F`, `--turntable-elevation F`, `--turntable-radius F`, `--gif-per-frame`; `--bake-format` accepts `exr32`. Default MCP server version `1.8.0` and 94 tools.

## v1.9.0 commands and options

71 commands: the v1.8.0 67 plus `uv-merge`, `uv-stitch`, `margin` and `cage`.

### `gouge uv-merge <path> --island-a N --island-b N [--json]`

Merges two UV islands that share a 3D mesh seam edge into one chart. The second island's UVs are fitted onto the first with an orientation-preserving similarity (rotation, uniform scale, translation), the island list is compacted and the layout is saved as one undo step. JSON: `action`, `island`, `islands_before`, `islands_after`, `island_limit` (448), `island_limit_exceeded`, `triangles_merged`, `mesh_edge`, `uv_scale`, `uv_rotation_deg`, `undo_depth`, `saved`. Errors: no shared mesh edge, island out of range, same island, transform outside the 10 x 10 UV grid.

### `gouge uv-stitch <path> --edge-a TRI:SLOT --edge-b TRI:SLOT [--json]`

Stitches two picked edges (triangle index : edge slot 0 = v0-v1, 1 = v1-v2, 2 = v2-v0) across two different islands. When the edges are the same 3D mesh edge the shared vertices are matched; otherwise endpoints are matched in the given order. Same JSON fields as `uv-merge`.

### `gouge margin <path> [--points "x,y,z;x,y,z"] [--radius R] [--value V] [--erase] [--clear] [--fallback F] [--json]`

Paint (`--value`, -0.5..=0.5), erase (`--erase`) or clear (`--clear`) the per-vertex bake margins of the active subtool's active mesh, or report them when no point/clear flag is given. `--fallback` is the margin unpainted vertices use. Brush weights fall off quadratically `(1 - d / radius)^2`; erase sets vertices inside the brush back to unpainted. Saved in format v12; undoable. JSON: `action`, `touched`, `painted`, `unpainted`, `vertices`, `min`, `max`, `mean`, `fallback`, `undo_depth`, `saved`.

### `gouge cage <path> (--push --smooth --inflate --deflate --reset --info) [--points ...] [--radius R] [--delta D] [--iterations N] [--factor F] [--envelope E] [--fallback-margin F] [--json]`

Edits the editable cage mesh of the active subtool: `--push` moves vertices near `--points` along the low normal by `--delta` (falloff `(1 - d / radius)^2`), `--smooth` runs `--iterations` Laplacian passes with `--factor`, `--inflate`/`--deflate` move along the low normals by `--delta`, `--reset` returns to the automatic offset shell, `--info` reports the state. When no cage is stored the first edit initialises from the automatic shell using `--envelope` and `--fallback-margin` (with the painted margins). Saved in format v12; undoable. JSON: `action`, `enabled`, `vertices`, `mesh_vertices`, `moved`, `undo_depth`, `saved`.

### New flags on existing commands

- `uv --pack [--cross-tile]`: pack across the whole used tile-grid rectangle (islands may span tile borders, never the outer border or another island); JSON adds `cross_tile`.
- `bake` (UV and cage): `--ao-preset default|quality|high` (32/64/128 samples; `--ao-samples` default is now 32 and overrides the preset), `--ao-denoise-mode blur|bilateral` (default bilateral), `--exr-compression none|zip|zips`, `--exr-tiles N` (16..=4096), `--tile-res UDIM=RES` (repeatable, e.g. `1002=2048`), `--cage-mode mesh`; cage bakes pass the active subtool's painted margins and stored cage mesh automatically (`margin_source`, `painted_margins`, `cage_mesh_source` in JSON). Results report per-map, per-tile `map_coverage`, `tile_res`, `exr_compression`, `exr_tiles`, `ao_samples`, `ao_denoise_mode`.
- `uv --islands`, `uv` info and `unwrap` report `island_limit: 448`, `island_limit_exceeded`, and per island `tiles` and `spans_tiles`.

### Batch steps added or changed in v1.9.0

New steps `margin` and `cage` (fields mirror the CLI flags), and the `uv` step gains `merge` (`island_a`, `island_b`), `stitch` (`edge_a`, `edge_b` as `"TRI:SLOT"` or `[tri, slot]`) and `pack.cross_tile`. `bake` steps accept `ao_preset`, `ao_denoise_mode`, `exr_compression`, `exr_tiles` and `tile_res` (object `{"1002": 2048}`, array of `[udim, res]` or string `"1002=2048"`).

```json
{"steps": [
  {"cmd": "new", "shape": "head", "res": 24, "path": "b.gouge"},
  {"cmd": "subdivide"},
  {"cmd": "set-level", "level": 1},
  {"cmd": "set-level", "level": 0},
  {"cmd": "unwrap"},
  {"cmd": "uv", "action": "merge", "island_a": 0, "island_b": 1},
  {"cmd": "uv", "action": "pack", "cross_tile": true, "margin_px": 4},
  {"cmd": "bake", "space": "cage", "out": "cage", "res": 256, "format": "exr32", "exr_compression": "zip", "exr_tiles": 64, "ao_cone": true, "ao_preset": "default", "ao_denoise_mode": "bilateral"},
  {"cmd": "margin", "points": "0,0.30,0.28", "radius": 0.2, "value": 0.1, "fallback": 0.0},
  {"cmd": "cage", "action": "push", "points": "0,0.30,0.28", "radius": 0.2, "delta": 0.02}
]}
```

### `gouge-editor` screenshot flags (v1.9.0)

`--uv-island-b N`, `--uv-cross-tile`, `--uv-stitch-pick`, `--margin-brush paint|erase`, `--margin-value F`, `--margin-radius F`, `--margin-points PTS`, `--cage-mesh-push`, `--cage-mesh-op init,smooth,inflate,deflate,push,reset`, `--ao-denoise-mode blur|bilateral`, `--exr-compression none|zip|zips`, `--exr-tiles N`, `--tile-res U:R` (repeatable); `--cage-mode` accepts `mesh`; `--ao-samples` default 32. MCP server version `1.9.0` with 104 tools.

## v1.10.0 commands and options

72 commands: the v1.9.0 71 plus `uv-resolve`.

### `gouge uv-resolve <path> [--set N] [--json]`

Reports the per-island and total angle and area distortion of the active (or `--set`) UV set. JSON: `action` (`"uv-resolve"`), `distortion { islands: [{island, triangles, angle_mean, angle_max, area_mean, area_max}], total_angle_mean, total_angle_max, total_area_mean, total_area_max, uv_area, world_area }`, `island_limit` (448), `island_limit_exceeded`, `islands` (count), `path`, `uv_set`.

### `gouge turntable` WebP options

- `--webp-lossy`: also write an animated lossy (VP8) WebP next to the lossless `turntable.webp` as `turntable_lossy.webp`.
- `--webp-quality <Q>`: lossy quality 50 to 95 (with `--webp-lossy` or `--webp-report`; default 75).
- `--webp-preset <small|web|quality>`: quality preset 50 / 75 / 90.
- `--webp-report`: encode GIF, lossless WebP and lossy WebP at the Small, Web and Quality presets in one run (`turntable_lossy_{small,web,quality}.webp`) and report the bytes.

Lossless WebP stays the default for existing flags. JSON adds `webp_lossy` (`{bytes, file, preset, quality, vs_gif, vs_lossless}` or null) and, with `--webp-report`, `webp_report { gif_bytes, lossless_webp_bytes, presets: [{preset, quality, bytes, file, vs_gif, vs_lossless}] }`. The text output prints the same table (GIF, lossless, and lossy bytes with ratios at every preset).

### Automatic re-solve on `uv-merge` and `uv-stitch`

Both commands run `merge_islands_resolved` / `stitch_edges_resolved` with the re-solve on by default. JSON adds `auto_resolve` (bool) and `resolve`: null, or an object `{island, triangles, angle_before, angle_after, area_before, area_after, total_angle_before, total_angle_after, total_area_before, total_area_after, uv_scale, uv_rotation_deg, solved}`. A solve is kept only when the island's combined angle + area distortion does not get worse; closed or non-disk charts skip it. `--no-resolve` skips the re-solve and keeps the exact v1.9.0 merged/stitched UVs.

### `gouge uv --pack --strong [--tiles N]`

- `--strong`: use `strong_pack_uv` (cost on fill, distortion and seam length; MaxRects over five island orderings, binary-searched uniform scale, best of the tile layouts) instead of the v1.9.0 shelf packer.
- `--tiles <0|2|4|8>`: target UDIM tiles for `--strong` (2 = 2 x 1 layout, 4 = 2 x 2, 8 = 4 x 2; 0 = the tiles the layout already uses). `--tiles` without `--strong` is an error.

JSON: `packer` (`"strong"` or `"shelf"`), `strong` (bool), `tiles`, `target_tiles` (for strong), `fill_ratio`, and `cost`: null for the shelf packer or `{fill_ratio, distortion, seam_length, seam_ratio, total, weight_fill, weight_distortion, weight_seam}` with `total = weight_fill * (1 - fill_ratio) + weight_distortion * distortion + weight_seam * seam_ratio` (distortion = 0.5 * (total angle mean + total area mean); seam length = island boundary length on the outer tile border or crossing internal tile borders). The text output prints the cost breakdown and weights.

### `gouge bake --material <NAME>` and `--no-mirror-reuse`

- `--material <NAME>` (UV and cage space): per-material output names `{map}_{material}_{udim}.{ext}`, for example `normal_steel_plate_1001.png`; a single-tile layout uses `_1001`, PNG16 is `..._16.png`, EXR is `..._1001.exr`. Names are slugged with `material_slug` (lowercase ASCII letters, digits and `-`; other character runs become `_`; fallback `material`).
- `--no-mirror-reuse` (UV space): shade every mirrored island pair directly instead of baking one side once and reusing it. Reuse is on by default.

JSON adds `material` (string or null), `mirror_reuse` (bool) and, for UV bakes, `mirror { enabled, pairs, reused_islands, reused_triangles, reused_texels, pair_info }`; the `files` entries carry the new names. Both text and JSON report the mirror stats and the material slug.

### Batch steps added or changed in v1.10.0

- `turntable`: `webp_lossy`, `webp_quality`, `webp_preset`, `webp_report`.
- `uv` action `merge` / `stitch`: `auto_resolve`, `resolve`, `no_resolve`.
- `uv` action `pack` (with `strong: true`): `strong`, `tiles`, `weights` (`{fill, distortion, seam}`).
- `bake` (UV): `material` / `material_name`, `mirror_reuse` / `no_mirror_reuse`; `bake` (cage): `material` / `material_name`.

```json
{"steps": [
  {"cmd": "new", "shape": "head", "res": 24, "path": "b.gouge"},
  {"cmd": "unwrap"},
  {"cmd": "uv", "action": "merge", "island_a": 3, "island_b": 6},
  {"cmd": "uv", "action": "pack", "strong": true, "tiles": 4, "margin_px": 2},
  {"cmd": "bake", "space": "uv", "out": "maps", "res": 256, "maps": "normal,ao", "material": "Steel Plate"},
  {"cmd": "turntable", "out": "turn", "frames": 12, "res": 256, "webp_report": true}
]}
```

### `gouge-editor` screenshot flags (v1.10.0)

`--turntable-lossy`, `--webp-quality Q`, `--uv-merge-a A`, `--uv-merge-b B` (merge with automatic re-solve), `--uv-no-auto-resolve`, `--uv-strong-pack`, `--uv-pack-tiles 1|2|4|8`, `--uv-pack-run`, `--bake-material NAME`, `--bake-no-mirror-reuse`; MCP server version `1.10.0` with 104 tools.

