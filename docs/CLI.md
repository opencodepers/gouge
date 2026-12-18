# CLI reference

`gouge` is the headless command-line front end to the Gouge engine. Every command works without a display. Rendering uses wgpu, so on a machine with no GPU it needs Mesa lavapipe (`mesa-vulkan-drivers` on Debian and Ubuntu).

```
gouge [--threads N] <COMMAND>

Commands:
  new     Create a new document from a built-in starter shape
  open    Open a document and print its summary
  info    Report polygon count, bounds, resolution and memory use
  brush   Apply sculpt brush strokes from a JSON spec or inline points
  remesh  Resample the volume to a new resolution
  import  Voxelize an OBJ mesh into a new .gouge document
  export  Export the extracted mesh as OBJ, PLY or STL
  render  Render the sculpt to a PNG with the wgpu viewport renderer
  batch   Run a JSON batch script of steps in one process
  mcp     Run the built-in MCP server over stdio

Global options:
  --threads <N>  Worker threads for field edits, remesh and extraction (default: all cores, or GOUGE_THREADS)
  -h, --help     Print help
  -V, --version  Print version
```

Exit codes: `0` on success, `1` on a runtime error, `2` on a bad command line. Errors go to stderr as `error: <message>`.

`gouge --version` prints `gouge 0.2.0`.

## World space and the `.gouge` format

- World space is Y up. Units are "world units". Starter shapes are about one unit across: a sphere of radius 0.5 is centred on the origin, the head spans about y = -1.0 to 0.5 with the face toward +Z.
- Resolution is given in voxels per world unit. A resolution of 224 gives voxel size 1/224 and about 224 voxels across one unit.
- One world unit is 100 mm (`mm_per_unit: 100`). A voxel at resolution 224 is 100 / 224 = 0.446 mm; a 2 mm voxel target equals 50 voxels per unit.
- Field edits, remesh resampling and mesh extraction run on several threads (`--threads N` or `GOUGE_THREADS=N`). The result never depends on the thread count: the same input gives byte-identical output with 1 or 8 threads.
- Brush radius is in world units. Points passed to a stroke snap onto the nearest surface; points further than the active band from the surface are ignored.
- A `.gouge` file stores the volume only: active blocks (9 x 9 x 9 `f32` samples each), sparse mask blocks (`u8`), solid z-ranges per block column, the resolution, the symmetry flag and the document name. Undo history is not saved: each command starts with an empty history. One stroke stores only the blocks it changed plus its dab list; one remesh stores only the volume before the remesh.
- Files are deterministic: the same shape and resolution produce byte-identical files.

## `gouge new`

```
gouge new [OPTIONS] <PATH>

  --shape <SHAPE>  sphere, cube, head or blob [default: blob]
  --res <RES>      Voxels per world unit [default: 128]
  --name <NAME>    Document name [default: the shape name]
  --force          Overwrite an existing file
  --symmetry-x     Enable X mirror symmetry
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
symmetry_x: false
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
| `symmetry_x`, `undo_depth`, `redo_depth` | Document state. Undo depth is 0 after loading a file because history is in memory only |
| `volume.active_blocks`, `volume.solid_blocks`, `volume.mask_blocks`, `volume.memory_bytes` | Sparse volume statistics |
| `history_bytes`, `history_budget_bytes` | Bytes held by undo and redo entries, and the memory budget (1 GiB default) |
| `extraction_ms`, `load_ms` | Timings in milliseconds |
| `peak_memory_bytes` | Process peak RSS from `/proc/self/status` on Linux; `null` elsewhere |

## `gouge brush`

```
gouge brush [OPTIONS] <PATH>

  --brush <BRUSH>        draw, inflate, smooth, flatten, pinch, grab, mask or unmask [default: draw]
  --points <POINTS>      Stroke points as "x,y,z;x,y,z" in world space
  --stroke <STROKE>      JSON stroke spec file
  --radius <RADIUS>      Brush radius in world units [default: 0.1]
  --strength <STRENGTH>  Brush strength, -1 to 1 [default: 0.5]
  --falloff <FALLOFF>    smooth, linear, dome or sharp [default: smooth]
  --spacing <SPACING>    Dab spacing as a fraction of the radius [default: 0.25]
  --symmetry-x           Mirror the stroke across X = 0 for this command
  --no-symmetry-x        Disable the document symmetry for this command
  --json                 Print JSON instead of text
```

Pass either `--points` (one stroke) or `--stroke` (a spec with one or more paths). `--symmetry-x` and `--no-symmetry-x` override the document flag for this command only.

- `draw` adds material: a smooth union of the surface with a ball of radius `radius * (0.30 + 0.35 * strength)`.
- `inflate` pushes the surface outward from the field. Positive strength grows, negative strength carves.
- `smooth` relaxes each sample toward the average of its six axis neighbours. Positive strength relaxes, negative sharpens.
- `flatten` pulls the surface toward the average height under the brush. Negative strength pushes it the other way.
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
  "strokes": [
    {"points": [[0.30, 0.10, 0.25], [0.36, 0.10, 0.28]]},
    {"brush": "inflate", "radius": 0.09, "strength": -0.8, "points": [[0.17, 0.05, 0.43]]}
  ]
}
```

- Every top-level field is optional. Defaults are shown above. `symmetry_x` defaults to the document setting; set `true` or `false` to override it for the spec.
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

## `gouge remesh`

```
gouge remesh [OPTIONS] <PATH>
  --res <RES>               New resolution in voxels per world unit (8 to 8192)
  --voxel-size-mm <MM>      Target voxel size in millimetres instead of --res (1 unit = 100 mm)
  --smooth <PASSES>         Light Laplacian smoothing passes after resampling, 0 to 4 [default: 0]
  --json                    Print JSON instead of text
```

Pass `--res` or `--voxel-size-mm`; they are mutually exclusive on the command line and must agree if both are sent through a batch script or MCP. Resamples the field to the new grid by trilinear interpolation and saves the document. The shape is kept. Detail finer than the new voxel size is lost when you lower the resolution; raising it increases the triangle count. `--smooth` softens voxel stairs and seams at the cost of the finest detail; on large volumes the resample and the smoothing run in parallel on the block grid.

Text output:

```
remeshed 224 -> 256 voxels/unit (voxel size 0.391 mm, 1 smoothing passes) in 501.2 ms
blocks: 6988 -> 9256 active, memory 19.4 MiB, undo memory 20316672 bytes
triangles: 757472 (vertices 378738)
extraction_ms: 180.4
```

JSON output: `{"remesh": {"old_res", "new_res", "old_active_blocks", "new_active_blocks", "memory_bytes", "voxel_size_mm", "smooth_passes"}, "ms", "threads", "history_bytes", "triangles", "vertices", "extraction_ms", "saved_bytes"}`.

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
  --json             Print JSON instead of text
```

Extracts the mesh and writes it:

- **OBJ**: `v`, `vn`, and `f` lines with `v//vn` indices, one triangle per face. With `--no-normals`, faces are `f v v v`.
- **PLY**: binary little-endian with `x y z` and `nx ny nz` vertex properties and `vertex_indices` faces.
- **STL**: binary, 84-byte header plus 50 bytes per triangle.

JSON output: `{"output", "format", "triangles", "vertices", "bytes", "extraction_ms", "ms"}`.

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
  --json                       Print JSON instead of text
```

Extracts the mesh and renders it with the shared wgpu viewport renderer: dark studio backdrop, soft key and fill light, contact shadow under the model, faint floor grid. Without `--yaw`, `--pitch` or `--distance`, the camera frames the mesh bounds. Negative values must be written as `--yaw=-0.6`.

JSON output: `{"output", "width", "height", "supersample", "material", "triangles", "vertices", "bytes", "adapter", "extraction_ms", "render_ms", "peak_memory_bytes"}`. `adapter` names the Vulkan adapter that ran the render, for example `llvmpipe (LLVM 20.1.2, 256 bits) (Vulkan, Cpu)`.

## `gouge batch`

```
gouge batch <SCRIPT>
  <SCRIPT>  Batch script JSON file, or "-" for stdin
```

Runs steps in order inside one process, so undo history spans steps. Relative paths resolve from the script's folder (or the current folder for stdin). Execution stops at the first failing step and names it: `error: step 4 (remesh): ...`.

```json
{
  "steps": [
    {"cmd": "new", "shape": "head", "res": 224, "path": "out/head.gouge", "name": "Head", "symmetry_x": false},
    {"cmd": "brush", "brush": "draw", "points": [[0.1, 0.2, 0.4], [0.3, 0.1, 0.3]], "radius": 0.1, "strength": 0.8, "falloff": "smooth", "spacing": 0.25},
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
| `new` | `shape`, `res`, `name`, `path` (optional), `symmetry_x` | Creates a document. Saves it when `path` is set; later steps that edit the document save back to that path |
| `open` | `path` | Loads a document and makes it current |
| `brush` | `points` (array of `[x,y,z]`), `brush`, `radius`, `strength`, `falloff`, `spacing`, `symmetry_x` | One stroke, one undo step |
| `stroke` | `file` or `spec` | Applies a stroke spec. Each path is one undo step |
| `remesh` | `res` or `voxel_size_mm`, `smooth` (default 0) | Resamples the volume. Undoable in-process (one entry stores the volume before the remesh) |
| `history_budget` | `bytes` (integer, at least 65536) | Sets the undo/redo memory budget and trims old entries at once |
| `symmetry` | `x` (boolean) | Sets the document X symmetry flag |
| `undo`, `redo` | none | Steps the in-process history |
| `save` | `path` (optional) | Saves to `path` or to the current path |
| `import` | `path`, `res`, `out` (optional) | Voxelizes an OBJ into a new current document |
| `export` | `out`, `format` (optional) | Extracts the mesh and writes OBJ, PLY or STL. The format follows the extension or `$format` |
| `info` | `print` (default true) | Extracts the mesh and prints the summary line |
| `render` | `out`, `width`, `height`, `supersample`, `material`, `yaw`, `pitch`, `distance`, `show_floor` | Renders a PNG |
| `note`, `echo` | `text` | Prints the text |

Every step prints one line `[n] ...` so a batch log reads like a transcript. Batch scripts do not have `--json`.

## `gouge mcp`

Runs the Model Context Protocol server on stdin and stdout. See [MCP.md](MCP.md).

## `gouge-editor` (desktop app binary)

```
gouge-editor [--open FILE.gouge] [--demo stone] [--smoke-test]
gouge-editor --screenshot OUT.png [--width 1440] [--height 900] [--open FILE.gouge] [--demo stone]
gouge-editor --screenshot card.png --social-card --width 1280 --height 640
gouge-editor --version
```

- `--open FILE` opens a `.gouge` document at start.
- `--demo stone` loads the built-in demo: `head` at 144 voxels per unit plus the strokes in `examples/strokes/stone.json`, stone material, showcase camera.
- `--screenshot PNG` renders the real editor UI offscreen (egui-wgpu) and exits. It needs a Vulkan device (llvmpipe works). The first two UI passes warm up layout and textures; the third is captured. Useful sizes: 1440 x 900 for the editor, 1280 x 640 for the social card.
- `--social-card` draws the Meridian brand card (mark, wordmark, tagline, version chip) instead of the editor.
- `--smoke-test` opens the windowed editor, keeps it open for 8 seconds and closes it. CI runs it under Xvfb (`windowed-smoke` job) and checks that the window was mapped.
- Without `--screenshot`, the app opens a native window with the wgpu backend. Open, Save, Import and Export use the native file dialogs (`rfd`; on Linux through the XDG desktop portal). Drop a `.gouge` document or an `.obj` mesh onto the window to open it.
- Mesh extraction runs on a worker thread while the viewport keeps drawing. A spinner chip in the viewport and "Extracting mesh" in the status bar show when it is busy. Left-drag strokes only compute the dabs that are new. Until the new mesh arrives you see the mesh from before the stroke.
- The remesh panel takes voxels per unit or voxels in millimetres, 0 to 3 smoothing passes, and shows the stats of the last remesh. The document panel shows the voxel size in mm, undo memory and the last extraction time.
