<p align="center">
  <img src="assets/showcase/stone-head.png" alt="Gouge sculpt: a stylized stone head carved from the built-in head shape with symmetric strokes" width="100%">
</p>

<h1 align="center">Gouge</h1>

<p align="center"><strong>Free, MIT-licensed sculpting engine for tens of millions of polygons.</strong><br>
Rust and wgpu. Native on Linux, macOS and Windows, with a headless CLI and a built-in MCP server.</p>

<p align="center">
  <a href="https://github.com/opencodepers/gouge/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/opencodepers/gouge/ci.yml?branch=main&style=flat-square&label=ci&labelColor=141415&color=F4F4F5" alt="CI status"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-F4F4F5?style=flat-square&labelColor=141415" alt="MIT license"></a>
  <a href="https://github.com/opencodepers/gouge/releases/tag/v0.1.0"><img src="https://img.shields.io/badge/version-v0.1.0-F4F4F5?style=flat-square&labelColor=141415" alt="Version v0.1.0"></a>
  <img src="https://img.shields.io/badge/rust-1.100.1%20tested-F4F4F5?style=flat-square&labelColor=141415" alt="Tested with Rust 1.100.1">
  <img src="https://img.shields.io/badge/platforms-linux%20%7C%20macOS%20%7C%20windows-F4F4F5?style=flat-square&labelColor=141415" alt="Platforms: Linux, macOS, Windows">
</p>

> **v0.1.0 is the first release.** It ships the foundation: a sparse voxel/SDF sculpt engine, eight brushes, dual-contouring surface extraction, a wgpu viewport renderer, a Meridian desktop editor, a headless CLI, and an MCP server over stdio. The engine builds and renders a sculpt with **13,570,716 measured triangles** on the test VM. The windowed desktop app, hardware GPU performance, and macOS/Windows binaries could not be run on the build VM and are marked unverified below.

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
| `gouge-mcp` | library | Built-in Model Context Protocol server over stdio (14 tools) |

## Showcase

All images below are real output from this repository. The 3D renders come from `gouge render` on the wgpu renderer using Mesa lavapipe (llvmpipe, CPU). The editor image comes from `gouge-editor --screenshot`, which runs the real editor UI through an offscreen wgpu target. The cloud build VM has no display server, so no image was captured from a live desktop window. `scripts/build-showcase.sh` regenerates every image; the **Showcase** GitHub Actions workflow runs that script on a runner and commits the result to `assets/showcase/` (it also restores the binary font files with `scripts/fetch-fonts.sh`).

![Stone head, clay material, three-quarter view](assets/showcase/stone-head-clay.png)

*The same sculpt in warm clay from the other side (`examples/batch/stone-head.json`: built-in head base at 224 voxels per unit, 11 symmetric stroke paths from `examples/strokes/stone.json`, remesh to 256, 757,472 triangles, 1200 x 1200, supersample 2).*

![The Gouge editor](assets/showcase/editor.png)

*The editor after `gouge-editor --demo stone` (1440 x 900, headless screenshot). Top bar: file actions, undo and redo. Left rail: brushes. Inspector: radius, strength, spacing, falloff, X mirror, remesh, material, document stats. Viewport: 237,580 triangles at 144 voxels per unit on the built-in `head` shape.*

![13.9 million triangles rendered on llvmpipe](assets/showcase/ten-million.png)

*A sphere at 1200 voxels per unit with one draw stroke: 13,939,780 triangles, rendered at 1024 x 1024 on llvmpipe in 2.07 s. See [docs/PERFORMANCE.md](docs/PERFORMANCE.md) for the measured numbers.*

## Features in v0.1.0

### Sculpt engine (`gouge-core`)

- Sparse voxel/SDF volume: 8 x 8 x 8 cell blocks, 9 x 9 x 9 float samples per block, active blocks only near the surface, plus a narrow solid z-range per block column for the interior.
- Brushes: **draw**, **inflate**, **smooth**, **flatten**, **pinch**, **grab**, **mask** and **unmask**.
  - Negative strength carves with **inflate**, **flatten**, **pinch** and **smooth**.
  - Masked cells are skipped by every brush except unmask.
- Brush radius, strength, falloff (smooth, linear, dome, sharp) and dab spacing.
- Stroke buffering: points snap to the surface, dabs are spaced along each path, and one stroke is one undo step.
- X mirror symmetry. Strokes on the X = 0 plane are not doubled.
- Undo and redo with block-level snapshots. History keeps up to 64 steps or 1 GiB of snapshots, whichever comes first.
- Dynamic remesh: trilinear resampling of the old field to a new resolution. The shape is kept and the step is undoable.
- `.gouge` files: magic header, version, JSON header with solid columns and sorted block/mask coordinates, then raw sample blocks. Deterministic byte output.
- Starter shapes: `sphere`, `cube`, `head`, `blob`.

### Mesh (`gouge-mesh`)

- Dual-contouring extraction on the sparse grid: one vertex per sign-changing cell (QEF, regularised and clamped to the cell), one quad per sign-changing grid edge, split into two triangles.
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
- Remesh control with a resolution slider.
- Material swatches with a live viewport preview and a floor toggle.
- Undo/redo buttons and shortcuts, file menu (new, open, save `.gouge`, import OBJ, export OBJ/PLY), document stats, status bar.
- Headless `--screenshot` mode for CI and for the showcase images in this README.

### CLI (`gouge`)

- `new`, `open`, `info`, `brush`, `remesh`, `import`, `export`, `render`, `batch`, `mcp`, plus `--version`.
- Every command that reports data has a `--json` flag.
- Batch scripts run a pipeline of steps in one process. See [docs/CLI.md](docs/CLI.md).

### MCP server (`gouge mcp`)

- JSON-RPC 2.0 over stdio, protocol version `2025-03-26` (with fallback to older versions requested by the client).
- 14 tools: `create_document`, `open_document`, `save_document`, `apply_stroke`, `apply_stroke_spec`, `remesh`, `set_symmetry`, `undo`, `redo`, `sculpt_info`, `import_obj`, `export_mesh`, `render_viewport`, `list_brushes`.
- Tool list, schemas and client config in [docs/MCP.md](docs/MCP.md).

## Quick start

### Build from source

You need a stable Rust toolchain (tested with 1.100.1) and the usual Cargo build tools. On Linux you also need the Vulkan loader, Mesa (for the software renderer) and the X11/Wayland client libraries used by `gouge-editor`.

```bash
cargo build --release --locked -p gouge-cli -p gouge-app
./target/release/gouge --version        # gouge 0.1.0
./target/release/gouge-editor --version # gouge-editor 0.1.0
```

### Desktop app

```bash
gouge-editor                      # empty editor: pick New or Open
gouge-editor --demo stone         # head base with the showcase strokes
gouge-editor --open sculpt.gouge
```

The windowed app was compiled and linked on the build VM but could not be opened there (no display server, no window manager). Treat live windowed interaction as unverified until you run it on your desktop.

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

Release **v0.1.0** on the [releases page](https://github.com/opencodepers/gouge/releases/tag/v0.1.0) has 9 assets:

| Asset | Contents |
| --- | --- |
| `gouge-v0.1.0-linux-x86_64.tar.gz` + `.sha256` | `gouge` and `gouge-editor` for Linux x86_64, README, LICENSE, examples |
| `gouge-v0.1.0-macos-arm64.tar.gz` + `.sha256` | `gouge` and `gouge-editor` for macOS arm64, README, LICENSE, examples |
| `gouge-v0.1.0-windows-x86_64.zip` + `.sha256` | `gouge.exe` and `gouge-editor.exe` for Windows x86_64, README, LICENSE, examples |
| `gouge-v0.1.0-source.tar.gz` + `.sha256` | Source tree at tag `v0.1.0` |
| `gouge-v0.1.0-SHA256SUMS.txt` | Combined SHA-256 for every archive |

The Linux archive was built and checked on the build VM. The macOS arm64 and Windows x86_64 archives are built by the release workflow on GitHub runners (`.github/workflows/release.yml`); they were not run on the build VM. Verify downloads with `sha256sum -c gouge-v0.1.0-linux-x86_64.tar.gz.sha256` or compare against `gouge-v0.1.0-SHA256SUMS.txt`.

## Verified and unverified

Verified on the build VM (Freebuff cloud VM, 2 vCPU, 3.9 GiB RAM, Linux x86_64, no display, Rust 1.100.1, Mesa lavapipe "llvmpipe (LLVM 20.1.2, 256 bits) (Vulkan, Cpu)"):

- `cargo test --workspace`: 37 tests pass (16 core engine, 7 mesh, 6 MCP protocol, 8 CLI integration).
- `cargo fmt --all -- --check` and `cargo clippy --workspace --all-targets -- -D warnings` pass.
- A 13,570,716-triangle sphere at 1200 voxels per unit: 458.5 MiB volume memory, 907.7 MiB peak RSS for `info`, 9.27 s extraction, 3.29 s build, 469 MB `.gouge` file. A stroke on it raised the count to 13,939,780 triangles.
- Headless render of those 13.9 million triangles at 1024 x 1024 on llvmpipe: 2.07 s render time, 1,657.8 MiB peak RSS.
- The sculpt showcase pipeline (`examples/batch/stone-head.json`, 757,472 triangles) and the quickstart batch run end to end: create, strokes, remesh, save, OBJ/PLY export, PNG render.
- MCP server over stdio, including a spawned `gouge mcp` subprocess in the CLI test suite.
- Determinism: the same script on two fresh servers gives the same triangle count and byte-identical OBJ export.

Not verified on the build VM:

- **Windowed desktop interaction.** `gouge-editor` builds, and its UI renders through the headless `--screenshot` path, but no live window was opened (no display server).
- **Hardware GPU performance.** All render timings come from llvmpipe on the CPU. No GPU was present.
- **macOS arm64 and Windows x86_64 binaries.** Built by the release workflow only; the CI test matrix covers macOS and Windows but has not run yet for this tag.
- **Interactive stroke speed at 10M+ triangles.** A full-field stroke at 1200 voxels per unit took 13.3 s for the field edit plus history snapshots on one thread. That is fine for batch work and slow for live brush strokes. Details and limits are in [docs/PERFORMANCE.md](docs/PERFORMANCE.md).

## Documentation

- [docs/SPEC.md](docs/SPEC.md): what v0.1.0 is, architecture, data flow, file format, interfaces.
- [docs/CLI.md](docs/CLI.md): every command, flag, JSON shape, stroke spec and batch step.
- [docs/MCP.md](docs/MCP.md): MCP tools, schemas, errors, client config.
- [docs/PERFORMANCE.md](docs/PERFORMANCE.md): the 10M+ triangle proof, named machine, method, limits.
- [docs/ROADMAP.md](docs/ROADMAP.md): v0.1.0 (done) and planned releases.
- [docs/CHANGELOG.md](docs/CHANGELOG.md) and [docs/DECISIONS.md](docs/DECISIONS.md): release notes and numbered design decisions.
- [docs/BRAND.md](docs/BRAND.md): Meridian tokens, the Gouge mark, voice and asset rules.
- [docs/CONTRIBUTING.md](docs/CONTRIBUTING.md): build, test, style, release steps.
- [examples/README.md](examples/README.md): stroke specs and batch scripts.

## License

MIT. See [LICENSE](LICENSE). Bundled fonts are Inter and JetBrains Mono under the SIL Open Font License (`crates/gouge-app/assets/fonts/`). Icons are from Lucide under the ISC License.
