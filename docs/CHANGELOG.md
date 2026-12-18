# Changelog

All notable changes to Gouge are recorded here. The format follows Keep a Changelog and the project uses semantic versioning.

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
