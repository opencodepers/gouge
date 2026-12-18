<p align="center">
  <img src="assets/showcase/stone-head.png" alt="Gouge sculpt: a stylized stone head carved from the built-in head shape with symmetric strokes" width="100%">
</p>

<h1 align="center">Gouge</h1>

<p align="center"><strong>Free, MIT-licensed sculpting engine for tens of millions of polygons.</strong><br>
Rust and wgpu. Native on Linux, macOS and Windows, with a headless CLI and a built-in MCP server.</p>

<p align="center">
  <a href="https://github.com/opencodepers/gouge/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/opencodepers/gouge/ci.yml?branch=main&style=flat-square&label=ci&labelColor=141415&color=F4F4F5" alt="CI status"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-F4F4F5?style=flat-square&labelColor=141415" alt="MIT license"></a>
  <a href="https://github.com/opencodepers/gouge/releases/tag/v0.2.0"><img src="https://img.shields.io/badge/version-v0.2.0-F4F4F5?style=flat-square&labelColor=141415" alt="Version v0.2.0"></a>
  <img src="https://img.shields.io/badge/rust-1.100.1%20tested-F4F4F5?style=flat-square&labelColor=141415" alt="Tested with Rust 1.100.1">
  <img src="https://img.shields.io/badge/platforms-linux%20%7C%20macOS%20%7C%20windows-F4F4F5?style=flat-square&labelColor=141415" alt="Platforms: Linux, macOS, Windows">
</p>

> **v0.2.0 is the speed and feel release.** Field edits, remesh and mesh extraction now run on all CPU cores and give the same result for any thread count; mesh extraction runs on a background thread in the editor; undo stores only the blocks a stroke changed (18.1 MiB instead of about 470 MB for the test stroke at 1200 voxels per unit); the editor gets native file dialogs and drag-and-drop; remesh accepts millimetres and optional seam smoothing. The engine builds and renders a sculpt with **13,570,716 measured triangles**, and a stroke on it is about 2.5 times faster than in v0.1.0. The windowed desktop app, hardware GPU performance and macOS/Windows binaries could not be run on the build VM and are marked unverified below.

## What it is

Gouge is a headless-first sculpt studio. The engine stores the surface in a sparse signed distance field made of 8 x 8 x 8 voxel blocks. Only blocks near the surface hold samples, so memory follows the surface area, not the bounding box. Brushes edit the field. A dual-contouring pass turns the field into a triangle mesh. A wgpu renderer shades that mesh on a dark studio floor.

The same engine powers four front ends:

| Crate | Binary | What it does |
| --- | --- | --- |
| `gouge-core` | library | Sparse voxel/SDF volume, brushes, strokes, symmetry, masks, undo/redo, remesh, `.gouge` file format, starter shapes |
| `gouge-mesh` | library | Dual-contouring extraction, normals, OBJ/PLY/STL export, OBJ import, voxelization |
| `gouge-render` | library | wgpu viewport renderer: orbit camera, clay/stone/terracotta/graphite materials, studio floor, PNG output on software Vulkan |
| `gouge-app` | `gouge-editor` | Desktop editor (eframe/egui 0.31 + wgpu 24): viewport, brush inspector, remesh, material preview, file dialogs, headless `--screenshot` |
| `gouge-cli` | `gouge` | Headless commands: `new`, `open`, `info`, `brush`, `remesh`, `import`, `export`, `render`, `batch`, `mcp` |
| `gouge-mcp` | library | Built-in Model Context Protocol server over stdio (16 tools) |

## Showcase

All images below are real output from this repository. The 3D renders come from `gouge render` on the wgpu renderer using Mesa lavapipe (llvmpipe, CPU). The editor image comes from `gouge-editor --screenshot`, which runs the real editor UI through an offscreen wgpu target. The cloud build VM has no display server, so no image was captured from a live desktop window. `scripts/build-showcase.sh` regenerates every image; the **Showcase** GitHub Actions workflow runs that script on a runner and commits the result to `assets/showcase/` (it also restores the binary font files with `scripts/fetch-fonts.sh`).

![Stone head, clay material, three-quarter view](assets/showcase/stone-head-clay.png)

*The same sculpt in warm clay from the other side (`examples/batch/stone-head.json`: built-in head base at 224 voxels per unit, 11 symmetric stroke paths from `examples/strokes/stone.json`, remesh to 256, 750,576 triangles, 1200 x 1200, supersample 2).*

![Close-up detail of the stone head](assets/showcase/stone-head-detail.png)

*Close-up detail: the brows, nose, lips and chin carved by `examples/strokes/stone.json` on the built-in head shape (stone material, 1200 x 1200, supersample 2).*

![Before remesh](assets/showcase/remesh-before.png)
![After remesh](assets/showcase/remesh-after.png)

*Before and after remesh at the same camera: head at 64 voxels per unit after the stone strokes (47,800 triangles, faceted), then `gouge remesh --voxel-size-mm 0.4 --smooth 1` -> 250 voxels per unit in 1.46 s (727,296 triangles, smooth).*

![The Gouge editor](assets/showcase/editor.png)

*The editor after `gouge-editor --demo stone` (1440 x 900, headless screenshot). Top bar: file actions, undo and redo. Left rail: brushes. Inspector: radius, strength, spacing, falloff, X mirror, remesh with unit toggle (v/unit or mm) and seam smoothing, material, document stats. Status bar: resolution, triangles, volume memory and undo history memory. Viewport: 237,580 triangles at 144 voxels per unit on the built-in `head` shape.*

![13.7 million triangles rendered on llvmpipe](assets/showcase/ten-million.png)

*A sphere at 1200 voxels per unit with one draw stroke: 13,701,380 triangles, rendered at 1024 x 1024 on llvmpipe. See [docs/PERFORMANCE.md](docs/PERFORMANCE.md) for the measured numbers.*

## Features in v0.2.0

### Sculpt engine (`gouge-core`)

- Sparse voxel/SDF volume: 8 x 8 x 8 cell blocks, 9 x 9 x 9 float samples per block, active blocks only near the surface, plus a narrow solid z-range per block column for the interior.
- Brushes: **draw**, **inflate**, **smooth**, **flatten**, **pinch**, **grab**, **mask** and **unmask**.
  - Negative strength carves with **inflate**, **flatten**, **pinch** and **smooth**.
  - Masked cells are skipped by every brush except unmask.
- Brush radius, strength, falloff (smooth, linear, dome, sharp) and dab spacing.
- Stroke buffering: points snap to the surface, dabs are spaced along each path, and one stroke is one undo step.
- X mirror symmetry. Strokes on the X = 0 plane are not doubled.
- Local undo and redo: a stroke entry stores only the first-touch blocks it changed (shared read-only block data) plus its dabs; redo restores them and replays the dabs. A remesh entry stores the volume before the remesh. History budget is 1 GiB by default (adjustable), the oldest entries are dropped over budget and the newest is always kept. History is not saved in `.gouge` files.
- Dynamic remesh: trilinear resampling of the old field to a new resolution given in voxels per unit or voxel size in millimetres (100 mm per unit), with 0 to 4 optional smoothing passes. The shape is kept and the step is undoable.
- Parallel field edits, remesh resampling, smoothing and dual-contouring extraction on all CPU cores (capped at 16 threads), with deterministic output for any thread count (`--threads N`, `GOUGE_THREADS`).
- `.gouge` files: magic header, version, JSON header with solid columns and sorted block/mask coordinates, then raw sample blocks. Deterministic byte output.
- Starter shapes: `sphere`, `cube`, `head`, `blob`.

### Mesh (`gouge-mesh`)

- Parallel dual-contouring extraction on the sparse grid: one vertex per sign-changing cell (QEF, regularised and clamped to the cell), one quad per sign-changing grid edge, split into two triangles.
- Normals from the interpolated field gradient. Triangles are wound outward.
- Export: OBJ (with optional vertex normals), binary PLY, binary STL.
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
- Remesh control with a voxels-per-unit or millimetre toggle, resolution slider, seam smoothing slider and last-remesh summary.
- Material swatches with a live viewport preview and a floor toggle.
- Undo/redo buttons and shortcuts with the undo history memory readout; file actions (new, open, save `.gouge`, import OBJ, export OBJ/PLY) with native file dialogs; drag-and-drop of `.gouge` and `.obj` files onto the window; document stats and status bar.
- Headless `--screenshot` mode for CI and for the showcase images in this README, and `--smoke-test` for the windowed CI check.

### CLI (`gouge`)

- `new`, `open`, `info`, `brush`, `remesh`, `import`, `export`, `render`, `batch`, `mcp`, plus `--version` and `--threads N`.
- `remesh` takes `--res`, `--voxel-size-mm` or `--smooth`; `brush` and `remesh` reports include the history bytes; batch `undo`/`redo` report time and history size; batch step `history_budget`.
- Every command that reports data has a `--json` flag.
- Batch scripts run a pipeline of steps in one process. See [docs/CLI.md](docs/CLI.md).

### MCP server (`gouge mcp`)

- JSON-RPC 2.0 over stdio, protocol version `2025-03-26` (with fallback to older versions requested by the client).
- 16 tools: `create_document`, `open_document`, `save_document`, `apply_stroke`, `apply_stroke_spec`, `remesh` (with `voxel_size_mm` and `smooth`), `set_symmetry`, `undo`, `redo`, `sculpt_info`, `history`, `set_history_budget`, `import_obj`, `export_mesh`, `render_viewport`, `list_brushes`.
- Tool list, schemas and client config in [docs/MCP.md](docs/MCP.md).

## Quick start

### Build from source

You need a stable Rust toolchain (tested with 1.100.1) and the usual Cargo build tools. On Linux you also need the Vulkan loader, Mesa (for the software renderer) and the X11/Wayland client libraries used by `gouge-editor`.

```bash
cargo build --release --locked -p gouge-cli -p gouge-app
./target/release/gouge --version        # gouge 0.2.0
./target/release/gouge-editor --version # gouge-editor 0.2.0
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

Release **v0.2.0** on the [releases page](https://github.com/opencodepers/gouge/releases/tag/v0.2.0) has 9 assets:

| Asset | Contents |
| --- | --- |
| `gouge-v0.2.0-linux-x86_64.tar.gz` + `.sha256` | `gouge` and `gouge-editor` for Linux x86_64, README, LICENSE, examples |
| `gouge-v0.2.0-macos-arm64.tar.gz` + `.sha256` | `gouge` and `gouge-editor` for macOS arm64, README, LICENSE, examples |
| `gouge-v0.2.0-windows-x86_64.zip` + `.sha256` | `gouge.exe` and `gouge-editor.exe` for Windows x86_64, README, LICENSE, examples |
| `gouge-v0.2.0-source.tar.gz` + `.sha256` | Source tree at tag `v0.2.0` |
| `gouge-v0.2.0-SHA256SUMS.txt` | Combined SHA-256 for every archive |

The Linux archive was built and checked on the build VM. The macOS arm64 and Windows x86_64 archives are built by the release workflow on GitHub runners (`.github/workflows/release.yml`); they were not run on the build VM. Verify downloads with `sha256sum -c gouge-v0.2.0-linux-x86_64.tar.gz.sha256` or compare against `gouge-v0.2.0-SHA256SUMS.txt`.

## Verified and unverified

Verified on the build VM (Freebuff cloud VM, 2 vCPU, 3.9 GiB RAM, Linux x86_64, no display, Rust 1.100.1, Mesa lavapipe "llvmpipe (LLVM 20.1.2, 256 bits) (Vulkan, Cpu)"):

- `cargo test --workspace`: 53 tests pass (25 core: 16 engine, 2 golden against v0.1.0 hashes with 1, 2 and 4 threads, 7 v0.2 features; 8 mesh: 7 mesh, 1 golden; 4 headless editor input tests; 9 CLI integration; 7 MCP protocol).
- `cargo fmt --all -- --check` and `cargo clippy --workspace --all-targets -- -D warnings` pass.
- A 13,570,716-triangle sphere at 1200 voxels per unit: 458.5 MiB volume memory, extraction 5.04 to 6.19 s on 2 threads (9.42 s in v0.1.0; 10.07 to 11.34 s with `--threads 1`), 5.8 to 7.1 s wall for `info`. A draw stroke on it took 5.3 s (v0.1.0: 13.7 s), used an 18.1 MiB undo entry, undid in 11.2 ms and redid in 5.6 s; saved file 491,628,934 bytes. 1-thread and 2-thread saves are byte-identical.
- Remesh 600 to 800 in 5.83 s (v0.1.0: 9.49 s); remesh 1200 to 1000 in 21.0 s, where v0.1.0 ran out of memory at the VM's 3.9 GiB limit.
- The sculpt showcase pipeline (`examples/batch/stone-head.json`, 750,576 triangles, 5.3 s) and the quickstart batch (0.83 s) run end to end: create, strokes, remesh, save, OBJ/PLY export, PNG render.
- Showcase images regenerated from the release binaries: stone head, close-up detail, remesh before/after, 13.7 million triangle sphere, editor screenshot.
- MCP server over stdio with 16 tools, including a spawned `gouge mcp` subprocess in the CLI test suite.
- Determinism: the same script on two fresh servers gives the same triangle count and byte-identical OBJ export; a committed session stroke equals `apply_stroke` byte for byte (tested).

Not verified on the build VM:

- **Windowed desktop interaction and native dialogs.** `gouge-editor` builds, its UI renders through the headless path and the headless input tests drive the real UI code, and CI runs a windowed smoke test under Xvfb (`windowed-smoke` job). No live window was opened on the build VM (no display server), and native dialog opening is not automated on any machine.
- **Drag-and-drop from a real file manager.** The drop handler is covered by a headless egui drop-event test; the desktop drag gesture itself was not tried on the build VM.
- **Hardware GPU performance.** All render timings come from llvmpipe on the CPU. No GPU was present.
- **macOS arm64 and Windows x86_64 binaries.** Built by the release workflow only; the CI test matrix covers macOS and Windows but has not run the binaries on those systems here.
- **Interactive stroke speed at 10M+ triangles.** A full-field stroke at 1200 voxels per unit takes about 5.3 s for the field edit on 2 vCPU and the background re-extraction about 5.6 s. The viewport stays responsive, but mesh updates lag behind a stroke at that size. Details and limits are in [docs/PERFORMANCE.md](docs/PERFORMANCE.md).

## Documentation

- [docs/SPEC.md](docs/SPEC.md): architecture, data flow, file format, interfaces.
- [docs/CLI.md](docs/CLI.md): every command, flag, JSON shape, stroke spec and batch step.
- [docs/MCP.md](docs/MCP.md): MCP tools, schemas, errors, client config.
- [docs/PERFORMANCE.md](docs/PERFORMANCE.md): the 10M+ triangle proof, named machine, method, limits.
- [docs/ROADMAP.md](docs/ROADMAP.md): v0.1.0 and v0.2.0 (done) and planned releases.
- [docs/CHANGELOG.md](docs/CHANGELOG.md) and [docs/DECISIONS.md](docs/DECISIONS.md): release notes and numbered design decisions.
- [docs/BRAND.md](docs/BRAND.md): Meridian tokens, the Gouge mark, voice and asset rules.
- [docs/CONTRIBUTING.md](docs/CONTRIBUTING.md): build, test, style, release steps.
- [examples/README.md](examples/README.md): stroke specs and batch scripts.

## License

MIT. See [LICENSE](LICENSE). Bundled fonts are Inter and JetBrains Mono under the SIL Open Font License (`crates/gouge-app/assets/fonts/`). Icons are from Lucide under the ISC License.
