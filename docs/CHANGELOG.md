# Changelog

All notable changes to Gouge are recorded here. The format follows Keep a Changelog and the project uses semantic versioning.

## [0.2.0] - 2026-12-18

Speed and feel. Faster and lighter sculpting at high resolution, a more native desktop editor, remesh in millimetres with seam smoothing, and matching CLI and MCP options. The `.gouge` format stays version 1 and older files open.

### Added

- **Parallel field edits and extraction**: `gouge-core::threads` (automatic core count capped at 16, `GOUGE_THREADS`, global `--threads N`), ordered `map_chunks` over independent block and cell jobs. Brushes, remesh resampling, seam smoothing and dual-contouring extraction run on all cores. Results are deterministic for any thread count; the v0.1.0 golden hashes for the field and mesh still match with 1, 2 and 4 threads, and 1-thread and 2-thread saves are byte-identical.
- **Local undo**: block data is shared read-only (`Arc`). A stroke entry stores only the first-touch blocks it changed plus its dabs; redo restores those blocks and replays the dabs. A remesh entry stores the volume before the remesh. `history_bytes()` reports the memory used; the budget is 1 GiB by default (set with `set_history_budget`, batch `history_budget`, MCP `set_history_budget`), the oldest entries are dropped over budget and the newest is always kept. `gouge batch` and MCP report `history` bytes. Undo of the test stroke at res 1200 takes 11.2 ms and uses 18.1 MiB instead of about 470 MB.
- **Remesh options**: voxel size in millimetres (`MM_PER_UNIT = 100`, `--voxel-size-mm`, MCP `voxel_size_mm`) as an alternative to voxels per unit, optional seam smoothing (`--smooth 0..=4`, MCP `smooth`, editor slider), conflict check when both units are given, and remesh stats with `voxel_size_mm` and `smooth_passes`.
- **Editor**: background mesh extraction on a worker thread with a generation counter and `wait_for_mesh()`; incremental strokes through `StrokeSession` (only new dabs per drag step); native open, save and export dialogs through `rfd` 0.15 (XDG desktop portal on Linux); drag-and-drop of `.gouge` documents and `.obj` meshes with a drop overlay; spinner chip and "Extracting mesh" status; remesh unit toggle (v/unit or mm), smoothing slider and last-remesh summary; undo memory readout; `--smoke-test` for windowed CI; `gouge-app` is now a library plus binary.
- **CLI and MCP parity**: `--threads N`, `remesh --voxel-size-mm` and `--smooth`, batch steps `history_budget`, `undo`/`redo` timings and history size in output, MCP tools `history` and `set_history_budget` and new `remesh` arguments. MCP now has 16 tools.
- **Tests**: `crates/gouge-core/tests/v02.rs` (7 tests: local undo, session equals `apply_stroke`, budget trimming, remesh options and errors, v0.1.0 file load, solid-column regression), golden tests that compare against v0.1.0 hashes with 1, 2 and 4 threads, headless egui input tests in `crates/gouge-app/tests/input.rs`, new CLI and MCP tests. 53 tests in total.
- **CI**: `windowed-smoke` job on Ubuntu 24.04 with Xvfb and lavapipe: starts `gouge-editor --demo stone --smoke-test`, checks with `xdotool` that the "Gouge" window was mapped and waits for a clean exit.
- **Showcase and docs**: `assets/showcase/stone-head-detail.png`, `remesh-before.png` and `remesh-after.png` rendered from the release binaries; rewritten [PERFORMANCE.md](PERFORMANCE.md) with v0.1.0 against v0.2.0 numbers; D-21 to D-27 in [DECISIONS.md](DECISIONS.md).

### Changed

- **Faster**: at 1200 voxels per unit on the build VM (2 vCPU, llvmpipe), `info` extraction 9.4 s to 5.0 to 6.2 s, a draw stroke 13.7 s to 5.3 s, the same stroke's saved file 497 MB to 492 MB, remesh 600 to 800 9.5 s to 5.8 s, the stone-head showcase batch 8.0 s to 5.3 s.
- **`blocks_changed`** now counts blocks whose samples changed, not every block a dab reached (25,269 instead of 76,699 for the test stroke). The field values are the same.
- **Undo history** is not saved in `.gouge` files; format version is still 1.

### Fixed

- `solid_add` cut solid z-ranges short when a solid block was added again, which corrupted interior solid columns at high resolution and broke undo/redo replay. It is now idempotent. Because v0.1.0 hit this path on large strokes, some high-resolution results differ from v0.1.0 where v0.1.0 had interior holes: the res 1200 sphere after the test stroke is 13,701,380 triangles in v0.2.0 (v0.1.0: 13,939,780, including spurious interior surface), and the stone head after its strokes is 574,696 triangles (v0.1.0: 579,740). Small-scene golden hashes still match v0.1.0.
- The editor no longer blocks the UI thread while the mesh is extracted, and no longer clones the whole document for every drag event.
- Remesh of the 13.6 million triangle sphere from res 1200 to 1000 ran out of memory in v0.1.0 at the VM's 3.9 GiB RAM limit and completes in 21.0 s in v0.2.0.

### Measured in this release

- Sphere at 1200 voxels per unit: 13,570,716 triangles, 458.5 MiB volume, extraction 5.04 to 6.19 s on 2 threads (9.42 s in v0.1.0), 10.07 to 11.34 s with `--threads 1`. After the draw stroke: 13,701,380 triangles in 5.3 s, undo entry 18.1 MiB, undo 11.2 ms, redo 5.6 s, saved file 491,628,934 bytes.
- Remesh 600 to 800: 5.83 s (v0.1.0: 9.49 s); two smoothing passes add about 11 s. Remesh 1200 to 1000: 21.0 s.
- 53 tests pass; format and clippy are clean.

### Known limitations

- Windowed interaction, native file dialogs on a live desktop, hardware GPU performance and the macOS/Windows binaries are not verified on the build VM. The windowed smoke test runs in CI under Xvfb; native dialog opening is not automated.
- Redo of a large stroke replays the dabs and costs about one stroke.
- Partial re-extraction of changed blocks is not in this release; extraction covers the whole surface and runs in the background.
- Undo history is in memory only and is not saved in `.gouge` files.

## [0.1.0] - 2026-12-18

The first release. Foundation plus a working sculpt engine, editor, CLI and MCP server.

### Added

- **Workspace**: Cargo workspace with `gouge-core`, `gouge-mesh`, `gouge-render`, `gouge-app`, `gouge-cli`, `gouge-mcp`, version 0.1.0, MIT license.
- **Sparse volume**: 8 x 8 x 8 cell blocks, 9 x 9 x 9 float samples, band clamped to 3 voxel units, solid z-ranges per block column, separate sparse `u8` mask blocks.
- **Brushes**: draw, inflate, smooth, flatten, pinch, grab, mask, unmask. Radius, strength (-1 to 1), falloff (smooth, linear, dome, sharp), spacing. Negative strength carves with inflate, flatten, pinch and smooth.
- **Strokes**: surface snapping, dab spacing along polylines, one undo step per stroke. JSON stroke specs with per-path overrides.
- **Symmetry**: X mirror, skipped on the mirror plane.
- **Undo and redo**: block and mask snapshots per stroke, full-volume snapshot per remesh, 64 steps or 1 GiB of snapshots.
- **Remesh**: trilinear resampling to a new resolution (8 to 8192 voxels per unit), shape kept, undoable.
- **Starter shapes**: sphere, cube, head, blob.
- **Mesh**: dual-contouring extraction on the sparse grid with regularised QEF vertices clamped to the cell, quad per sign-changing edge, gradient normals, deterministic vertex numbering. OBJ, PLY and STL export. OBJ import with voxelization. Real triangle and vertex counts.
- **Renderer**: wgpu 24 viewport renderer with orbit/pan/zoom camera, ray picking, clay/stone/terracotta/graphite materials, studio backdrop, floor grid, contact shadow, supersampled PNG output. Runs headless on Mesa lavapipe.
- **Editor (`gouge-editor`)**: Meridian dark studio UI (Inter, JetBrains Mono, Lucide icons), offscreen viewport as an egui texture, sculpt and camera controls, brush rail, inspector with radius, strength, spacing, falloff and X mirror, remesh control, material swatches with live preview, floor toggle, document stats, status bar, undo/redo, dialogs for new/open/save/import/export, keyboard shortcuts, headless `--screenshot` and `--social-card` modes, `--demo stone`.
- **CLI (`gouge`)**: `new`, `open`, `info`, `brush`, `remesh`, `import`, `export`, `render`, `batch`, `mcp`, `--version`, `--json` on reporting commands.
- **MCP server (`gouge mcp`)**: JSON-RPC 2.0 over stdio, protocol `2025-03-26`, 14 tools: create_document, open_document, save_document, apply_stroke, apply_stroke_spec, remesh, set_symmetry, undo, redo, sculpt_info, import_obj, export_mesh, render_viewport, list_brushes.
- **`.gouge` file format** version 1 with a JSON header and sorted raw block payloads.
- **Brand**: Gouge mark, wordmark and social card SVGs, Meridian brand guide, real showcase renders from the engine.
- **Docs**: README, SPEC, CLI, MCP, PERFORMANCE, ROADMAP, BRAND, CONTRIBUTING, DECISIONS, CHANGELOG, examples README.
- **Examples**: `stone.json` stroke spec, `quickstart.json` and `stone-head.json` batch scripts.
- **CI**: format, clippy, tests on Ubuntu, macOS and Windows, plus a headless sculpt, export, render, editor screenshot and MCP smoke job on Ubuntu with lavapipe.
- **Release workflow**: Linux x86_64, macOS arm64 and Windows x86_64 archives with both binaries, source archive, per-file `.sha256`, combined `SHA256SUMS.txt`.

### Measured in this release

- 13,570,716-triangle sphere at 1200 voxels per unit: 458.5 MiB volume memory, 907.7 MiB peak RSS, 9.27 s extraction. 13,939,780 triangles after a draw stroke. Render on llvmpipe at 1024 x 1024: 2.07 s.
- 37 tests pass; format and clippy are clean.

### Known limitations

- Windowed interaction, hardware GPU performance and the macOS/Windows binaries were not verified on the build VM.
- Live sculpting is single-threaded and re-extracts the full mesh per update.
- Undo history is in memory only and is not saved in `.gouge` files.
