<p align="center">
  <img src="assets/showcase/stone-head.png" alt="Gouge sculpt: a stylized stone head carved from the built-in head shape with symmetric strokes" width="100%">
</p>

<h1 align="center">Gouge</h1>

<p align="center"><strong>Free, MIT-licensed sculpting engine for tens of millions of polygons.</strong><br>
Rust and wgpu. Native on Linux, macOS and Windows, with a headless CLI and a built-in MCP server.</p>

<p align="center">
  <a href="https://github.com/opencodepers/gouge/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/opencodepers/gouge/ci.yml?branch=main&style=flat-square&label=ci&labelColor=141415&color=F4F4F5" alt="CI status"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-F4F4F5?style=flat-square&labelColor=141415" alt="MIT license"></a>
  <a href="https://github.com/opencodepers/gouge/releases/tag/v0.3.0"><img src="https://img.shields.io/badge/version-v0.3.0-F4F4F5?style=flat-square&labelColor=141415" alt="Version v0.3.0"></a>
  <img src="https://img.shields.io/badge/rust-1.100.1%20tested-F4F4F5?style=flat-square&labelColor=141415" alt="Tested with Rust 1.100.1">
  <img src="https://img.shields.io/badge/platforms-linux%20%7C%20macOS%20%7C%20windows-F4F4F5?style=flat-square&labelColor=141415" alt="Platforms: Linux, macOS, Windows">
</p>

> **v0.3.0 is the multires and remesh polish release.** A document now holds a stack of subdivision levels: sculpt coarse, step up to a fine level for detail, step back down without losing it, and step back up with the detail intact. Remesh can snap to a whole voxel grid, project detail onto the old surface and fill small holes. Exports can be decimated with a boundary-aware quadric error metric and written quad-dominant for OBJ and PLY (**partial: 89% of faces became quads on the stone head, 73% after 0.25 decimation**). The `.gouge` format is version 2 and version 1 files still open. Adaptive remesh density is **not** in this release. The engine still builds and renders **13.7 million measured triangles**; the windowed desktop app, hardware GPU performance and macOS/Windows binaries could not be run on the build VM and are marked unverified below.

## What it is

Gouge is a headless-first sculpt studio. The engine stores the surface in a sparse signed distance field made of 8 x 8 x 8 voxel blocks. Only blocks near the surface hold samples, so memory follows the surface area, not the bounding box. Brushes edit the field. A dual-contouring pass turns the field into a triangle mesh. A wgpu renderer shades that mesh on a dark studio floor.

The same engine powers four front ends:

| Crate | Binary | What it does |
| --- | --- | --- |
| `gouge-core` | library | Sparse voxel/SDF volume, multires level stack, brushes, strokes, symmetry, masks, undo/redo, remesh polish, `.gouge` format v2, starter shapes |
| `gouge-mesh` | library | Dual-contouring extraction, normals, QEM decimation, quad-dominant pairing, OBJ/PLY/STL export, OBJ import, voxelization |
| `gouge-render` | library | wgpu viewport renderer: orbit camera, clay/stone/terracotta/graphite materials, studio floor, PNG output on software Vulkan |
| `gouge-app` | `gouge-editor` | Desktop editor (eframe/egui 0.31 + wgpu 24): viewport, brush inspector, multires controls, remesh polish, export decimation, material preview, file dialogs, headless `--screenshot` |
| `gouge-cli` | `gouge` | Headless commands: `new`, `open`, `info`, `brush`, `remesh`, `subdivide`, `levels`, `set-level`, `delete-higher`, `import`, `export`, `render`, `batch`, `mcp` |
| `gouge-mcp` | library | Built-in Model Context Protocol server over stdio (20 tools) |

## Showcase

All images below are real output from this repository. The 3D renders come from `gouge render` on the wgpu renderer using Mesa lavapipe (llvmpipe, CPU). The editor image comes from `gouge-editor --screenshot`, which runs the real editor UI through an offscreen wgpu target. The cloud build VM has no display server, so no image was captured from a live desktop window. `scripts/build-showcase.sh` regenerates every image; the **Showcase** GitHub Actions workflow runs that script on a runner and commits the result to `assets/showcase/` (it also restores the binary font files with `scripts/fetch-fonts.sh`).

![Stone head, clay material, three-quarter view](assets/showcase/stone-head-clay.png)

*The same sculpt in warm clay from the other side (`examples/batch/stone-head.json`: built-in head base at 224 voxels per unit, 11 symmetric stroke paths from `examples/strokes/stone.json`, remesh to 256, 750,576 triangles, 1200 x 1200, supersample 2).*

![Close-up detail of the stone head](assets/showcase/stone-head-detail.png)

*Close-up detail: the brows, nose, lips and chin carved by `examples/strokes/stone.json` on the built-in head shape (stone material, 1200 x 1200, supersample 2).*

![Before remesh](assets/showcase/remesh-before.png)
![After remesh](assets/showcase/remesh-after.png)

*Before and after remesh at the same camera: head at 64 voxels per unit after the stone strokes (47,800 triangles, faceted), then `gouge remesh --voxel-size-mm 0.4 --smooth 1` -> 250 voxels per unit in 1.46 s (727,296 triangles, smooth).*

![Multires, base level](assets/showcase/multires-low.png)
![Multires, level 2 with detail](assets/showcase/multires-high.png)
![Multires, back at level 2 after a base-level edit](assets/showcase/multires-high-after-low.png)

*Multires at the same camera: the built-in head at 64 voxels per unit after a low inflate stroke on the base level (left, 46,928 triangles); the same document subdivided to 128 and 256 with the stone strokes sculpted at level 2 (centre, 751,390 triangles, detail only stored at the high level); and back at level 2 after the base edit propagated upward (right, detail kept). The base-level stroke with two higher levels took about 9 to 10 s on the 2-vCPU VM; high-level sculpting is fast.*

![Remesh without projection](assets/showcase/remesh-project-plain.png)
![Remesh with projection](assets/showcase/remesh-project-projected.png)

*Remesh polish: the coarse stone head remeshed to 0.4 mm voxels with one smoothing pass, without and with `--project`, same camera (727,296 and 727,272 triangles). The two images look almost identical, which matches the measured accuracy change (9.28e-5 to 9.27e-5 world units on the test sphere); projection costs 12 to 15 times more time with smoothing. See [docs/PERFORMANCE.md](docs/PERFORMANCE.md).*

![The Gouge editor](assets/showcase/editor.png)

*The editor after `gouge-editor --demo stone` (1440 x 900, headless screenshot). Top bar: file actions, undo and redo. Left rail: brushes. Inspector: radius, strength, spacing, falloff, X mirror, Multires (level readout, Subdivide, Up, Down, Delete higher), remesh with unit toggle, seam smoothing, Snap to voxel grid, Project detail and Fill small holes, then Material, Export (Decimate slider, Quad-dominant toggle) and Document below. Status bar: resolution, triangles, volume memory and undo history memory. Viewport: 237,580 triangles at 144 voxels per unit on the built-in `head` shape.*

![13.7 million triangles rendered on llvmpipe](assets/showcase/ten-million.png)

*A sphere at 1200 voxels per unit with one draw stroke: 13,701,380 triangles, rendered at 1024 x 1024 on llvmpipe. See [docs/PERFORMANCE.md](docs/PERFORMANCE.md) for the measured numbers.*

## Features in v0.3.0

### Sculpt engine (`gouge-core`)

- Sparse voxel/SDF volume: 8 x 8 x 8 cell blocks, 9 x 9 x 9 float samples per block, active blocks only near the surface, plus a narrow solid z-range per block column for the interior.
- Brushes: **draw**, **inflate**, **smooth**, **flatten**, **pinch**, **grab**, **mask** and **unmask**.
  - Negative strength carves with **inflate**, **flatten**, **pinch** and **smooth**.
  - Masked cells are skipped by every brush except unmask.
- Brush radius, strength, falloff (smooth, linear, dome, sharp) and dab spacing.
- Stroke buffering: points snap to the surface, dabs are spaced along each path, and one stroke is one undo step.
- X mirror symmetry. Strokes on the X = 0 plane are not doubled.
- Local undo and redo: a stroke entry stores only the first-touch blocks it changed (shared read-only block data) plus its dabs; redo restores them and replays the dabs. A remesh entry stores the volume before the remesh. History budget is 1 GiB by default (adjustable), the oldest entries are dropped over budget and the newest is always kept. History is not saved in `.gouge` files.
- **Multires levels**: a stack of complete sparse levels. `levels[0]` is the base; each `subdivide` doubles the resolution (up to 6 levels and 8192 voxels per unit). Sculpting at a high level stores detail only there; `set-level` switches the active level at any time without an undo step; `delete-higher` drops the levels above the active one. A change on a lower level propagates its low-frequency delta into every higher level, so detail sculpted higher up survives stepping down and back up. Undo/redo records the level; undoing a lower-level stroke restores the propagated blocks on all higher levels, and undoing a remesh restores the levels it removed. `set_level` is not an undo step.
- **Remesh polish**: trilinear resampling to a new resolution (voxels per unit or millimetres, 100 mm per unit) with 0 to 4 smoothing passes, plus `snap_grid` (origin on a whole new voxel), `project` (up to 4 Newton steps onto the old zero level set) and `fill_holes` with a block limit (default 64) for sealed cavities. Remesh acts on the active level, removes higher levels and is undoable. **Adaptive density is not implemented**: one resolution per level is assumed by the block grid and extraction.
- Parallel field edits, remesh resampling, smoothing and dual-contouring extraction on all CPU cores (capped at 16 threads), with deterministic output for any thread count (`--threads N`, `GOUGE_THREADS`).
- `.gouge` files, format version 2: magic, version, JSON header with `active_level` and one entry per level (`res`, `origin`, solid columns, sorted block and mask coordinates), then each level's sample and mask blocks. Version 1 files (v0.1.0, v0.2.0) open as one-level documents. Deterministic byte output.
- Starter shapes: `sphere`, `cube`, `head`, `blob`.

### Mesh (`gouge-mesh`)

- Parallel dual-contouring extraction on the sparse grid: one vertex per sign-changing cell (QEF, regularised and clamped to the cell), one quad per sign-changing grid edge, split into two triangles.
- Normals from the interpolated field gradient. Triangles are wound outward.
- Export: OBJ (with optional vertex normals), binary PLY, binary STL.
- **Decimation**: deterministic quadric error metric edge collapse with boundary and seam constraints (weight-100 planes; boundary edges collapse only along the boundary; non-manifold edges frozen). Target ratio 0.01 to 1; tested for closure, volume drift under 1% and a vertex error bound of 2.5 mean original edge lengths.
- **Quad-dominant output** (OBJ and PLY): pairs triangles that share an edge into a quad when the four corners are convex and nearly planar with the shared edge as the shorter diagonal. **Partial**: measured 89% of faces became quads on the undecimated stone head and 73% after 0.25 decimation; the remaining faces stay triangles. STL stays triangles and rejects `--quads` with an error.
- Import: OBJ (triangles, quads, negative indices) to a voxelized `.gouge` document.
- Measured polygon count from the extracted mesh, reported by `info`, `sculpt_info` and the editor.

### Renderer (`gouge-render`)

- Shared wgpu 24 renderer used by the CLI, the MCP server and the editor.
- Orbit, pan and zoom camera with ray casting for picking.
- Four materials: clay, stone, terracotta, graphite. Soft studio key and fill light, rim light, contact shadow, faint floor grid.
- Supersampled PNG output (1 to 3) with an optional floor.
- Runs on a software Vulkan device (Mesa lavapipe/llvmpipe), so it works in CI and on servers.

### Editor (`gouge-editor`)

- Meridian dark studio UI with Inter and JetBrains Mono, Lucide icons only, no emoji or typed glyphs.
- Viewport rendered offscreen by `gouge-render` and shown as an egui texture: left drag sculpts, right drag orbits, Shift + right drag or middle drag pans, wheel zooms.
- Brush rail with tooltips, plus inspector controls for radius, strength, spacing, falloff, X mirror and brush hint.
- Mesh extraction on a background worker thread: the viewport keeps showing the last mesh with a spinner chip and "Extracting mesh" status while the new mesh is built; strokes send only new dabs per drag step.
- Multires section: active level readout (`N / M · v/unit`), Subdivide, Up, Down and Delete higher.
- Remesh control with a voxels-per-unit or millimetre toggle, resolution slider, seam smoothing slider, Snap to voxel grid, Project detail and Fill small holes checkboxes, and a last-remesh summary.
- Export section: Decimate slider (5% to 100%, off at 100%) and a Quad-dominant toggle for OBJ and PLY; the Export and PLY buttons apply these settings and the status line reports the decimation and quad counts.
- Material swatches with a live viewport preview and a floor toggle.
- Undo/redo buttons and shortcuts with the undo history memory readout; file actions (new, open, save `.gouge`, import OBJ, export OBJ/PLY) with native file dialogs; drag-and-drop of `.gouge` and `.obj` files onto the window; document stats and status bar.
- Headless `--screenshot` mode for CI and for the showcase images in this README, and `--smoke-test` for the windowed CI check.

### CLI (`gouge`)

- `new`, `open`, `info`, `brush`, `remesh`, `subdivide`, `levels`, `set-level`, `delete-higher`, `import`, `export`, `render`, `batch`, `mcp`, plus `--version` and `--threads N`.
- `remesh` takes `--res`, `--voxel-size-mm`, `--smooth`, `--snap-grid`, `--project`, `--fill-holes` and `--hole-limit`; `export` takes `--decimate <ratio>` and `--quads`; `brush`, `remesh` and export reports include history, decimation and quad counts; batch steps `subdivide`, `set_level` and `delete_higher`; `info` shows `active_level` and `level_count`.
- Every command that reports data has a `--json` flag.
- Batch scripts run a pipeline of steps in one process. See [docs/CLI.md](docs/CLI.md).

### MCP server (`gouge mcp`)

- JSON-RPC 2.0 over stdio, protocol version `2025-03-26` (with fallback to older versions requested by the client).
- 20 tools: `create_document`, `open_document`, `save_document`, `apply_stroke`, `apply_stroke_spec`, `remesh` (with `voxel_size_mm`, `smooth`, `snap_grid`, `project`, `fill_holes`, `hole_limit_blocks`), `subdivide`, `levels`, `set_level`, `delete_higher_levels`, `set_symmetry`, `undo`, `redo`, `sculpt_info` (with `active_level` and `level_count`), `history`, `set_history_budget`, `import_obj`, `export_mesh` (with `decimate` and `quads`), `render_viewport`, `list_brushes`.
- Tool list, schemas and client config in [docs/MCP.md](docs/MCP.md).

## Quick start

### Build from source

You need a stable Rust toolchain (tested with 1.100.1) and the usual Cargo build tools. On Linux you also need the Vulkan loader, Mesa (for the software renderer) and the X11/Wayland client libraries used by `gouge-editor`.

```bash
cargo build --release --locked -p gouge-cli -p gouge-app
./target/release/gouge --version        # gouge 0.3.0
./target/release/gouge-editor --version # gouge-editor 0.3.0
```

### Desktop app

```bash
gouge-editor                      # empty editor: pick New or Open
gouge-editor --demo stone         # head base with the showcase strokes
gouge-editor --open sculpt.gouge
```

The windowed app was compiled and linked on the build VM but could not be opened there (no display server, no window manager). CI runs a windowed smoke test under Xvfb: it starts `gouge-editor --demo stone --smoke-test` and checks that the "Gouge" window maps and the app exits cleanly. Live windowed interaction, native dialogs and drag-and-drop on a real desktop are unverified on the build VM; try them on your desktop.

### CLI

```bash
# Create a head base, carve the showcase strokes, render it
gouge new head.gouge --shape head --res 224
gouge brush head.gouge --stroke examples/strokes/stone.json
gouge render head.gouge --out head.png --width 1200 --height 1200 --material stone --yaw 0.42

# One command for a whole pipeline
gouge batch examples/batch/stone-head.json

# Import an OBJ and export a binary PLY
gouge import model.obj model.gouge --res 128
gouge export model.gouge model.ply

# Multires: subdivide twice, sculpt detail at level 2, edit the base, step back up
gouge new head.gouge --shape head --res 64
gouge subdivide head.gouge
gouge subdivide head.gouge
gouge brush head.gouge --stroke examples/strokes/stone.json
gouge set-level head.gouge --level 0
gouge brush head.gouge --brush inflate --points "0,-0.35,0.35" --radius 0.22 --strength 0.6
gouge levels head.gouge

# Remesh polish and lighter exports
gouge remesh head.gouge --voxel-size-mm 0.4 --smooth 1 --snap-grid
gouge export head.gouge light.obj --decimate 0.25 --quads

# Numbers for any document
gouge info head.gouge --json
```

### MCP server

`gouge mcp` speaks JSON-RPC over stdin and stdout. Example client config for Claude Desktop and other MCP clients:

```json
{
  "mcpServers": {
    "gouge": {
      "command": "/absolute/path/to/gouge",
      "args": ["mcp"]
    }
  }
}
```

A session: call `create_document` with `{"shape": "sphere", "res": 96}`, then `apply_stroke` with points, then `sculpt_info`, `export_mesh` or `render_viewport`. Full tool reference: [docs/MCP.md](docs/MCP.md).

## Downloads

Release **v0.3.0** on the [releases page](https://github.com/opencodepers/gouge/releases/tag/v0.3.0) has 9 assets:

| Asset | Contents |
| --- | --- |
| `gouge-v0.3.0-linux-x86_64.tar.gz` + `.sha256` | `gouge` and `gouge-editor` for Linux x86_64, README, LICENSE, examples |
| `gouge-v0.3.0-macos-arm64.tar.gz` + `.sha256` | `gouge` and `gouge-editor` for macOS arm64, README, LICENSE, examples |
| `gouge-v0.3.0-windows-x86_64.zip` + `.sha256` | `gouge.exe` and `gouge-editor.exe` for Windows x86_64, README, LICENSE, examples |
| `gouge-v0.3.0-source.tar.gz` + `.sha256` | Source tree at tag `v0.3.0` |
| `gouge-v0.3.0-SHA256SUMS.txt` | Combined SHA-256 for every archive |

The Linux archive was built and checked on the build VM. The macOS arm64 and Windows x86_64 archives are built by the release workflow on GitHub runners (`.github/workflows/release.yml`); they were not run on the build VM. Verify downloads with `sha256sum -c gouge-v0.3.0-linux-x86_64.tar.gz.sha256` or compare against `gouge-v0.3.0-SHA256SUMS.txt`.

## Verified and unverified

Verified on the build VM (Freebuff cloud VM, 2 vCPU, 3.9 GiB RAM, Linux x86_64, no display, Rust 1.100.1, Mesa lavapipe "llvmpipe (LLVM 20.1.2, 256 bits) (Vulkan, Cpu)"):

- `cargo test --workspace`: 66 tests pass (30 core: 16 engine, 2 golden against v0.1.0 hashes with 1, 2 and 4 threads, 7 v0.2 features, 5 v0.3 features; 13 mesh: 7 mesh, 1 golden, 2 decimation, 3 quads; 5 headless editor input tests; 10 CLI integration; 8 MCP protocol).
- `cargo fmt --all -- --check` and `cargo clippy --workspace --all-targets -- -D warnings` pass.
- Sphere at 1200 voxels per unit: 13,701,380 triangles after the draw stroke, 480.0 MiB volume, load 963 ms and extraction 3,544 ms; the stroke took 3.97 s with an 18.1 MiB undo entry, undo 20.5 ms, redo 3.66 s; saved file 491,628,964 bytes (v0.2.0: 5.26 to 5.72 s stroke, 11.2 ms undo, 5.57 s redo, 491,628,934 bytes). Remesh 600 to 800 in 3.79 s (v0.2.0: 5.83 s).
- Multires: head 64 -> 128 -> 256 in 142 ms and 428 ms, 9,146 active blocks and 25.6 MiB at level 2; a 3-level file (35.2 MB) saved and reloaded in 64 ms; the stone strokes at level 2 changed 2,396 blocks and gave 751,390 triangles in 1.32 s; a base-level stroke with two higher levels took 9.95 s and propagated into both higher levels.
- Remesh polish on the head 64 -> 250 v/unit with one smoothing pass: plain 925 to 968 ms, `--snap-grid` 998 ms, `--project` 11.9 to 14.0 s; all 727,272 to 727,296 triangles. Projection is deterministic; measured surface distance gain is 9.28e-5 to 9.27e-5 world units on the test sphere. Hole filling was tested on a sealed cavity; no holes were found on the showcase sculpts.
- Decimation on the 574,696-triangle stone head: 0.5 -> 287,348 triangles and 20.6 MB OBJ in 2.9 s; 0.25 -> 143,674 triangles and 10.0 MB in 4.9 s; 0.1 -> 57,470 triangles and 3.9 MB in 5.3 s. Quad-dominant OBJ: 271,245 quads of 303,451 faces (89%) undecimated, 73% after 0.25 decimation; STL with `--quads` errors.
- The sculpt showcase batch (`examples/batch/stone-head.json`, 750,576 triangles, 4.97 s) and the quickstart batch (0.96 s) run end to end; editor screenshot 1.55 s.
- Showcase images regenerated from the release binaries: stone head, close-up detail, remesh before/after, multires at two levels (three images), remesh with and without projection, 13.7 million triangle sphere, editor screenshot.
- MCP server over stdio with 20 tools, including a spawned `gouge mcp` subprocess in the CLI test suite.
- Determinism: the same script on two fresh servers gives the same triangle count and byte-identical OBJ export; a committed session stroke equals `apply_stroke` byte for byte; projection, snap, hole filling and decimation each give identical output on repeated runs (tested).

Not verified on the build VM:

- **Windowed desktop interaction and native dialogs.** `gouge-editor` builds, its UI renders through the headless path and the headless input tests drive the real UI code, and CI runs a windowed smoke test under Xvfb (`windowed-smoke` job). No live window was opened on the build VM (no display server), and native dialog opening is not automated on any machine.
- **Drag-and-drop from a real file manager.** The drop handler is covered by a headless egui drop-event test; the desktop drag gesture itself was not tried on the build VM.
- **Hardware GPU performance.** All render timings come from llvmpipe on the CPU. No GPU was present.
- **macOS arm64 and Windows x86_64 binaries.** Built by the release workflow only; the CI test matrix covers macOS and Windows but has not run the binaries on those systems here.
- **Interactive stroke speed at 10M+ triangles.** A full-field stroke at 1200 voxels per unit takes about 4 to 5 s for the field edit on 2 vCPU and the background re-extraction about 4 to 6 s. The viewport stays responsive, but mesh updates lag behind a stroke at that size. Details and limits are in [docs/PERFORMANCE.md](docs/PERFORMANCE.md).
- **Not built in v0.3.0:** adaptive remesh density (one voxel size per level), all-quad or retopology output (quad pairing is partial), and fast low-level multires propagation (a base-level stroke with two higher levels took about 10 s on 2 vCPU).

## Documentation

- [docs/SPEC.md](docs/SPEC.md): architecture, data flow, file format, interfaces.
- [docs/CLI.md](docs/CLI.md): every command, flag, JSON shape, stroke spec and batch step.
- [docs/MCP.md](docs/MCP.md): MCP tools, schemas, errors, client config.
- [docs/PERFORMANCE.md](docs/PERFORMANCE.md): the 10M+ triangle proof, named machine, method, limits.
- [docs/ROADMAP.md](docs/ROADMAP.md): v0.1.0, v0.2.0 and v0.3.0 (done) and planned releases.
- [docs/CHANGELOG.md](docs/CHANGELOG.md) and [docs/DECISIONS.md](docs/DECISIONS.md): release notes and numbered design decisions.
- [docs/BRAND.md](docs/BRAND.md): Meridian tokens, the Gouge mark, voice and asset rules.
- [docs/CONTRIBUTING.md](docs/CONTRIBUTING.md): build, test, style, release steps.
- [examples/README.md](examples/README.md): stroke specs and batch scripts.

## License

MIT. See [LICENSE](LICENSE). Bundled fonts are Inter and JetBrains Mono under the SIL Open Font License (`crates/gouge-app/assets/fonts/`). Icons are from Lucide under the ISC License.
