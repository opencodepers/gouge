<p align="center">
  <img src="assets/showcase/stone-head.png" alt="Gouge sculpt: a stylized stone head carved from the built-in head shape with symmetric strokes" width="100%">
</p>

<h1 align="center">Gouge</h1>

<p align="center"><strong>Free, MIT-licensed sculpting engine for tens of millions of polygons.</strong><br>
Rust and wgpu. Native on Linux, macOS and Windows, with a headless CLI and a built-in MCP server.</p>

<p align="center">
  <a href="https://github.com/opencodepers/gouge/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/opencodepers/gouge/ci.yml?branch=main&style=flat-square&label=ci&labelColor=141415&color=F4F4F5" alt="CI status"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-F4F4F5?style=flat-square&labelColor=141415" alt="MIT license"></a>
  <a href="https://github.com/opencodepers/gouge/releases/tag/v0.4.0"><img src="https://img.shields.io/badge/version-v0.4.0-F4F4F5?style=flat-square&labelColor=141415" alt="Version v0.4.0"></a>
  <img src="https://img.shields.io/badge/rust-1.100.1%20tested-F4F4F5?style=flat-square&labelColor=141415" alt="Tested with Rust 1.100.1">
  <img src="https://img.shields.io/badge/platforms-linux%20%7C%20macOS%20%7C%20windows-F4F4F5?style=flat-square&labelColor=141415" alt="Platforms: Linux, macOS, Windows">
</p>

> **v0.4.0 is the topology tools release.** A document can now hold several sculpted parts as **subtools**, each with its own resolution, level stack, visibility and material. The surface carries **polygroups** (face sets over the grid) for painting, masking by region and splitting parts into subtools, and the protection mask can be masked by group, grown, shrunk, inverted and cleared. **Retopology** turns the active level into a curvature- and guide-driven, quad-dominant target mesh with a target quad count. It is **partial, as planned**: there is no explicit edge-loop flow, guides and curvature only steer vertex density, and the measured quad share is **81% on a sphere but 59% to 61% on the detailed stone head**. The `.gouge` format is version 3 and version 1 and 2 files still open. Split by polygroup is slow (84.3 s at res 192) and retopology takes 1.8 to 7.4 s per call on the VM. Adaptive remesh density is still **not** built. The windowed desktop app, hardware GPU performance and macOS/Windows binaries could not be run on the build VM and are marked unverified below.

## What it is

Gouge is a headless-first sculpt studio. The engine stores the surface in a sparse signed distance field made of 8 x 8 x 8 voxel blocks. Only blocks near the surface hold samples, so memory follows the surface area, not the bounding box. Brushes edit the field. A dual-contouring pass turns the field into a triangle mesh. A wgpu renderer shades that mesh on a dark studio floor.

The same engine powers four front ends:

| Crate | Binary | What it does |
| --- | --- | --- |
| `gouge-core` | library | Sparse voxel/SDF volume, multires level stack, subtools, polygroups, masks, brushes, strokes, symmetry, undo/redo, remesh polish, `.gouge` format v3, starter shapes |
| `gouge-mesh` | library | Dual-contouring extraction, normals, QEM decimation (plain and weighted), quad-dominant pairing, curvature/guide retopology, split by polygroup, merged subtool extraction, OBJ/PLY/STL export, OBJ import, voxelization |
| `gouge-render` | library | wgpu viewport renderer: orbit camera, clay/stone/terracotta/graphite materials, studio floor, optional wireframe overlay, PNG output on software Vulkan |
| `gouge-app` | `gouge-editor` | Desktop editor (eframe/egui 0.31 + wgpu 24): viewport, brush inspector, multires, remesh polish, retopology, polygroup/mask, subtool panel, export controls, material preview, file dialogs, headless `--screenshot` |
| `gouge-cli` | `gouge` | Headless commands: `new`, `open`, `info`, `brush`, `remesh`, `subdivide`, `levels`, `set-level`, `delete-higher`, `retopo`, `groups`, `group-*`, `mask-*`, `subtools`, `subtool-*`, `import`, `export`, `render`, `batch`, `mcp` |
| `gouge-mcp` | library | Built-in Model Context Protocol server over stdio (39 tools) |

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

![Retopology wireframe of the stone head](assets/showcase/retopo-head.png)

*Real retopology output: `gouge render head.gouge --retopo 2500 --wireframe` on the stone head at 256 voxels per unit. The rendered mesh is the retopology mesh itself (target 2500 quads; the drawn lines are its triangle edges after quad pairing). It is quad-dominant, not loop-based.*

![A subtool split off by polygroup](assets/showcase/subtool-split.png)
![Two subtools in one document](assets/showcase/subtools.png)

*Subtools: left, the part split off a sphere by polygroup (`gouge subtool-split --group 2`, all other subtools hidden, terracotta): the cut edge is voxelized and blocky, as documented. Right, one document with two subtools at 96 voxels per unit, one moved with `subtool-add --offset`; the merged render shades both with one material, which is a stated limit.*

![The Gouge editor](assets/showcase/editor.png)

*The editor after `gouge-editor --demo stone` (1440 x 900, headless screenshot). Top bar: file actions, undo and redo. Left rail: brushes. Inspector (vertical scroll area): radius, strength, spacing, falloff, X mirror, Multires, Remesh, then the new v0.4.0 Subtools, Polygroup & mask and Retopology sections, then Material, Export and Document. At 900 px the new sections sit below the fold and need scrolling; the Meridian look is unchanged. Status bar: resolution, triangles, volume memory and undo history memory. Viewport: 237,580 triangles at 144 voxels per unit on the built-in `head` shape.*

![13.7 million triangles rendered on llvmpipe](assets/showcase/ten-million.png)

*A sphere at 1200 voxels per unit with one draw stroke: 13,701,380 triangles, rendered at 1024 x 1024 on llvmpipe. See [docs/PERFORMANCE.md](docs/PERFORMANCE.md) for the measured numbers.*

## Features in v0.4.0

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
- **Polygroups and masks** (v0.4.0): face sets over the grid with ids 1..255 (0 = ungrouped), stored per block per level. `paint_group` (sphere paint on band cells), `fill_group` (whole surface of the active level; does not stop at painted borders), `clear_groups`, `groups_info`. Mask operations: `mask_by_group` with invert, `grow_mask`, `shrink_mask` (6-neighbour layers), `invert_mask`, `clear_mask`. All undoable. Masks and polygroups survive level switches and save/load; a new subdivided level starts empty; remesh drops them on the remeshed level and undo restores them.
- **Subtools** (v0.4.0): several volumes per document, each with its own name, level stack, active level, visibility and material. `add_subtool`, `switch_subtool`, `rename_subtool`, `set_subtool_visible`, `set_subtool_material`, `duplicate_subtool`, `remove_subtool`, `merge_subtool` (boolean union on the active level; source resampled when needed; higher levels of the active subtool dropped), `apply_split`. Undoable and saved. Limit: merge and split keep only the active level of the parts involved.
- Starter shapes: `sphere`, `cube`, `head`, `blob`.

### Mesh (`gouge-mesh`)

- Parallel dual-contouring extraction on the sparse grid: one vertex per sign-changing cell (QEF, regularised and clamped to the cell), one quad per sign-changing grid edge, split into two triangles.
- Normals from the interpolated field gradient. Triangles are wound outward.
- Export: OBJ (with optional vertex normals), binary PLY, binary STL.
- **Decimation**: deterministic quadric error metric edge collapse with boundary and seam constraints (weight-100 planes; boundary edges collapse only along the boundary; non-manifold edges frozen). Target ratio 0.01 to 1; tested for closure, volume drift under 1% and a vertex error bound of 2.5 mean original edge lengths.
- **Quad-dominant output** (OBJ and PLY): pairs triangles that share an edge into a quad when the four corners are convex and nearly planar with the shared edge as the shorter diagonal. **Partial**: measured 89% of faces became quads on the undecimated stone head and 73% after 0.25 decimation; the remaining faces stay triangles. STL stays triangles and rejects `--quads` with an error.
- Import: OBJ (triangles, quads, negative indices) to a voxelized `.gouge` document.
- **Retopology** (v0.4.0): `retopo_volume(&Volume, &RetopoOptions)` builds a quad-dominant target mesh from the active level with a target quad count, optional guide polylines and a curvature weight. It resamples the field at a working resolution derived from the target, extracts, collapses with curvature/guide-weighted QEM, then pairs triangles into quads. Reports quads, triangles, faces, quad percent, vertices, mean and max surface distance to the active level, open boundary edges. Deterministic. **Partial:** no explicit edge-loop flow; guides and curvature steer vertex density only.
- **Split by polygroup** (v0.4.0): `split_by_polygroup(doc, group)` voxelizes the group's triangles and the rest into two subtools. **Slow on dense meshes** (84.3 s at res 192, 347k triangles) and the cut edge is blocky.
- **Merged extraction**: `extract_doc_mesh(doc, all_visible)` and `merge_meshes` for merged subtool exports.
- Measured polygon count from the extracted mesh, reported by `info`, `sculpt_info` and the editor.

### Renderer (`gouge-render`)

- Shared wgpu 24 renderer used by the CLI, the MCP server and the editor.
- Orbit, pan and zoom camera with ray casting for picking.
- Four materials: clay, stone, terracotta, graphite. Soft studio key and fill light, rim light, contact shadow, faint floor grid.
- Supersampled PNG output (1 to 3) with an optional floor, optional `--wireframe` edge overlay, and `render --retopo N` to render a retopology mesh.
- One material per frame: merged subtools are shaded with a single material, and there is no polygroup colour overlay.
- Runs on a software Vulkan device (Mesa lavapipe/llvmpipe), so it works in CI and on servers.

### Editor (`gouge-editor`)

- Meridian dark studio UI with Inter and JetBrains Mono, Lucide icons only, no emoji or typed glyphs.
- Viewport rendered offscreen by `gouge-render` and shown as an egui texture: left drag sculpts, right drag orbits, Shift + right drag or middle drag pans, wheel zooms.
- Brush rail with tooltips, plus inspector controls for radius, strength, spacing, falloff, X mirror and brush hint.
- Mesh extraction on a background worker thread: the viewport keeps showing the last mesh with a spinner chip and "Extracting mesh" status while the new mesh is built; strokes send only new dabs per drag step.
- Multires section: active level readout (`N / M · v/unit`), Subdivide, Up, Down and Delete higher.
- Remesh control with a voxels-per-unit or millimetre toggle, resolution slider, seam smoothing slider, Snap to voxel grid, Project detail and Fill small holes checkboxes, and a last-remesh summary.
- Export section: Decimate slider (5% to 100%, off at 100%) and a Quad-dominant toggle for OBJ and PLY; the Export and PLY buttons apply these settings and the status line reports the decimation and quad counts.
- **Retopology section** (v0.4.0): target quad slider (100 to 20,000), curvature slider, Guide tool toggle with Clear guides and a guide count; dragging on the viewport in guide mode records a guide polyline snapped to the surface. Run retopo shows quads, quad %, triangles, faces, vertices, mean and max surface distance, boundary edges and retopo resolution; Export OBJ writes the result next to the document. There is no retopology preview in the viewport.
- **Polygroup & mask section** (v0.4.0): group id (1..255), paint radius, Paint at cursor, Fill surface, Clear groups, Mask group, Mask inverse, Grow, Shrink, Invert mask, Clear mask and mask block count. There is no polygroup colour overlay.
- **Subtool panel** (v0.4.0): list with visibility checkbox, select, Merge into active and Remove per row, Add sphere, Duplicate, Split group and Rename. The viewport shows the active subtool; the new sections are below the fold at 900 px in the existing scroll area.
- Material swatches with a live viewport preview and a floor toggle.
- Undo/redo buttons and shortcuts with the undo history memory readout; file actions (new, open, save `.gouge`, import OBJ, export OBJ/PLY) with native file dialogs; drag-and-drop of `.gouge` and `.obj` files onto the window; document stats and status bar.
- Headless `--screenshot` mode for CI and for the showcase images in this README, and `--smoke-test` for the windowed CI check.

### CLI (`gouge`)

- `new`, `open`, `info`, `brush`, `remesh`, `subdivide`, `levels`, `set-level`, `delete-higher`, `retopo`, `groups`, `group-paint`, `group-fill`, `group-clear`, `mask-group`, `mask-grow`, `mask-shrink`, `mask-invert`, `mask-clear`, `subtools`, `subtool-add`, `subtool-select`, `subtool-rename`, `subtool-visible`, `subtool-duplicate`, `subtool-remove`, `subtool-merge`, `subtool-split`, `import`, `export`, `render`, `batch`, `mcp`, plus `--version` and `--threads N`.
- `remesh` takes `--res`, `--voxel-size-mm`, `--smooth`, `--snap-grid`, `--project`, `--fill-holes` and `--hole-limit`; `export` takes `--decimate <ratio>`, `--quads` and `--all` (merge visible subtools); `render` takes `--wireframe` and `--retopo N`; `subtool-add` takes `--offset`; `brush`, `remesh` and export reports include history, decimation and quad counts; batch steps `subdivide`, `set_level` and `delete_higher`; `info` shows `active_level` and `level_count`.
- Every command that reports data has a `--json` flag.
- Batch scripts run a pipeline of steps in one process. See [docs/CLI.md](docs/CLI.md).

### MCP server (`gouge mcp`)

- JSON-RPC 2.0 over stdio, protocol version `2025-03-26` (with fallback to older versions requested by the client).
- 39 tools: `create_document`, `open_document`, `save_document`, `apply_stroke`, `apply_stroke_spec`, `remesh`, `subdivide`, `levels`, `set_level`, `delete_higher_levels`, `set_symmetry`, `undo`, `redo`, `sculpt_info` (now with `subtools`, `active_subtool`, `groups`), `history`, `set_history_budget`, `import_obj`, `export_mesh` (now with `all`), `render_viewport`, `list_brushes`, and the v0.4.0 tools `retopo`, `paint_polygroup`, `fill_polygroup`, `polygroups`, `clear_polygroups`, `mask_by_polygroup`, `grow_mask`, `shrink_mask`, `invert_mask`, `clear_mask`, `list_subtools`, `add_subtool`, `select_subtool`, `rename_subtool`, `set_subtool_visible`, `duplicate_subtool`, `remove_subtool`, `merge_subtool`, `split_subtool`. Server version `0.4.0`.
- Tool list, schemas and client config in [docs/MCP.md](docs/MCP.md).

## Quick start

### Build from source

You need a stable Rust toolchain (tested with 1.100.1) and the usual Cargo build tools. On Linux you also need the Vulkan loader, Mesa (for the software renderer) and the X11/Wayland client libraries used by `gouge-editor`.

```bash
cargo build --release --locked -p gouge-cli -p gouge-app
./target/release/gouge --version        # gouge 0.4.0
./target/release/gouge-editor --version # gouge-editor 0.4.0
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

# Retopology: quad-dominant target mesh with surface distance and quad percentage
gouge retopo head.gouge --target-quads 2000 --out head-retopo.obj

# Polygroups, masks and subtools
gouge group-paint head.gouge --points "0.05,0.05,0.47;0.12,0.22,0.40" --radius 0.15 --group 2
gouge mask-group head.gouge --group 2
gouge mask-grow head.gouge --steps 2
gouge subtool-split head.gouge --group 2
gouge subtool-add head.gouge --shape sphere --res 64 --name orb --material stone --offset "0.8,0.2,0"
gouge export head.gouge scene.obj --all
gouge render head.gouge --out head-wire.png --wireframe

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

Release **v0.4.0** on the [releases page](https://github.com/opencodepers/gouge/releases/tag/v0.4.0) has 9 assets:

| Asset | Contents |
| --- | --- |
| `gouge-v0.4.0-linux-x86_64.tar.gz` + `.sha256` | `gouge` and `gouge-editor` for Linux x86_64, README, LICENSE, examples |
| `gouge-v0.4.0-macos-arm64.tar.gz` + `.sha256` | `gouge` and `gouge-editor` for macOS arm64, README, LICENSE, examples |
| `gouge-v0.4.0-windows-x86_64.zip` + `.sha256` | `gouge.exe` and `gouge-editor.exe` for Windows x86_64, README, LICENSE, examples |
| `gouge-v0.4.0-source.tar.gz` + `.sha256` | Source tree at tag `v0.4.0` |
| `gouge-v0.4.0-SHA256SUMS.txt` | Combined SHA-256 for every archive |

The Linux archive was built and checked on the build VM. The macOS arm64 and Windows x86_64 archives are built by the release workflow on GitHub runners (`.github/workflows/release.yml`); they were not run on the build VM. Verify downloads with `sha256sum -c gouge-v0.4.0-linux-x86_64.tar.gz.sha256` or compare against `gouge-v0.4.0-SHA256SUMS.txt`.

## Verified and unverified

Verified on the build VM (Freebuff cloud VM, Linux 7.0.0-38-generic x86_64, no display, Rust 1.100.1; this session the VM reported 4 vCPUs of an AMD Ryzen 7 3800X and 7.9 GiB RAM, earlier sessions 2 vCPU and 3.9 GiB; Vulkan device `llvmpipe (LLVM 20.1.2, 256 bits) (Vulkan, Cpu)`):

- `cargo test --workspace`: 75 tests pass (32 core: 16 engine, 2 golden against v0.1.0 hashes, 7 v0.2 features, 5 v0.3 features, 2 v0.4 polygroups/subtools; 17 mesh: 7 mesh, 1 golden, 2 decimation, 3 quads, 4 retopology/split; 6 headless editor input tests; 11 CLI integration; 9 MCP protocol).
- `cargo fmt --all -- --check` and `cargo clippy --workspace --all-targets -- -D warnings` pass.
- **Retopology** (llvmpipe VM, release binary): sphere res 256 target 1000 -> 894 quads + 212 triangles (80.8% quads), 1002 vertices, mean surface distance 2.3e-5, max 4.6e-5, 0 boundary edges, 5.9 to 7.4 s; sphere target 4000 -> 3580 quads + 840 triangles (81.0%), 1.8 to 2.5 s; stone head res 256 target 2000 -> 1487 quads + 1026 triangles (59.2%), mean 2.5e-5, max 4.6e-5, 0 boundary edges, 3.7 to 4.5 s; target 4000 -> 3030 quads + 1940 triangles (61.0%), 2.4 to 2.8 s; two guide strokes accepted and deterministic.
- **Polygroups and masks** (sphere res 256, 7,232 blocks, batch): paint 156,853 cells in 2.4 ms; mask by group 12.8 ms; grow 1 step 550.5 ms, 4 steps 2,738.7 ms; shrink 1 step 120.2 ms; invert 238.6 ms; clear 12.6 ms; fill 3,702,784 cells in 15.2 ms.
- **Subtools** (batch): add cube res 128 to sphere res 192 in 17.1 ms; select 0.2 to 0.4 ms; split by polygroup 6,572 triangles in **84.3 s** at 347k triangles; merge differently resolved subtool in 515.7 ms; duplicate 0.7 ms; save/load of a 2-subtool head (28,458,433 bytes) in 36.7 ms load + 24.8 ms info extraction.
- **Format v3**: single-subtool and multi-subtool round trips, polygroup and mask persistence, old version 1 layout opens and rewrites as v3, version 4 rejected, history not saved; tested.
- **Other**: quickstart batch (new blob 128 + info) 131.6 ms; remesh 600 to 800 v/unit 4,102 ms (v0.3.0: 3,791 ms); editor screenshot 1.26 s (v0.3.0: 1.55 s); headless render with `--wireframe` 682.5 ms for the 750k-triangle head at 1200 x 1200.
- **Showcase**: `retopo-head.png`, `subtool-split.png`, `subtools.png` and a retaken `editor.png` were generated from release binaries and checked by eye. No polygroup colour view was made because the renderer does not shade polygroups.
- Determinism: retopology gives identical counts and positions across runs and in tests; merged export order is subtool index order.

Not verified on the build VM:

- **Windowed desktop interaction and native dialogs.** `gouge-editor` builds, its UI renders through the headless path, the headless input tests drive the real UI code (including drawing a guide by pointer drag), and CI runs a windowed smoke test under Xvfb (`windowed-smoke` job). No live window was opened on the build VM (no display server), and native dialog opening is not automated on any machine.
- **Drag-and-drop from a real file manager.** Covered by a headless egui drop-event test; the desktop gesture itself was not tried on the build VM.
- **Hardware GPU performance.** All render timings come from llvmpipe on the CPU. No GPU was present.
- **macOS arm64 and Windows x86_64 binaries.** Built by the release workflow only; the CI test matrix covers macOS and Windows but has not run the binaries on those systems here.
- **Editor look below the fold at 900 px.** The new Subtools, Polygroup & mask and Retopology sections are in the existing scroll area below Brush, Multires and Remesh; they were not clicked in a live window, only through headless input tests and public control methods.
- **Not built or only partial in v0.4.0:** explicit edge-loop flow in retopology (quad-dominant, 59% to 61% on the stone head, 81% on a sphere; guides and curvature only steer density); fast split by polygroup (84.3 s at res 192; blocky cut edge); per-subtool material in merged renders and polygroup colour overlay; ZSphere-like blockout (separate experiment).
- **Still open from earlier releases:** adaptive remesh density (one voxel size per level), fast low-level multires propagation (a base-level stroke with two higher levels took about 10 s on 2 vCPU), and interactive speed at 10M+ triangles (background extraction, stroke about 4 to 5 s on 2 vCPU). Details and limits are in [docs/PERFORMANCE.md](docs/PERFORMANCE.md).

## Documentation

- [docs/SPEC.md](docs/SPEC.md): architecture, data flow, file format, interfaces.
- [docs/CLI.md](docs/CLI.md): every command, flag, JSON shape, stroke spec and batch step.
- [docs/MCP.md](docs/MCP.md): MCP tools, schemas, errors, client config.
- [docs/PERFORMANCE.md](docs/PERFORMANCE.md): the 10M+ triangle proof, named machine, method, limits.
- [docs/ROADMAP.md](docs/ROADMAP.md): v0.1.0 to v0.4.0 (done) and planned releases (v0.5.0 Paint and masks is next).
- [docs/CHANGELOG.md](docs/CHANGELOG.md) and [docs/DECISIONS.md](docs/DECISIONS.md): release notes and numbered design decisions.
- [docs/BRAND.md](docs/BRAND.md): Meridian tokens, the Gouge mark, voice and asset rules.
- [docs/CONTRIBUTING.md](docs/CONTRIBUTING.md): build, test, style, release steps.
- [examples/README.md](examples/README.md): stroke specs and batch scripts.

## License

MIT. See [LICENSE](LICENSE). Bundled fonts are Inter and JetBrains Mono under the SIL Open Font License (`crates/gouge-app/assets/fonts/`). Icons are from Lucide under the ISC License.
