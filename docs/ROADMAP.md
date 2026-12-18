# Roadmap

Gouge ships in small, honest releases. Each release lists what is done and what was not verified on the build machine.

## v0.1.0: Foundation (done)

- [x] Sparse voxel/SDF volume in 8 x 8 x 8 blocks with solid columns and sparse masks
- [x] Brushes: draw, inflate, smooth, flatten, pinch, grab, mask, unmask. Negative strength carves
- [x] Stroke buffering with surface snapping and dab spacing; radius, strength, falloff
- [x] X mirror symmetry
- [x] Undo and redo with block snapshots and a memory budget
- [x] Dynamic remesh (resample the field to a new resolution, undoable)
- [x] Dual-contouring extraction with QEF vertices and gradient normals; real triangle counts
- [x] OBJ, PLY, STL export; OBJ import and voxelization
- [x] wgpu viewport renderer with four materials, studio floor and headless PNG on lavapipe
- [x] `gouge-editor`: Meridian UI, viewport, brush inspector, remesh, material swatches, file dialogs, headless `--screenshot`
- [x] `gouge` CLI: new, open, info, brush, remesh, import, export, render, batch, mcp
- [x] MCP server over stdio with 14 tools
- [x] 13.57 million triangle document measured on the build VM (13.94 million after a stroke), headless render included
- [x] Showcase sculpt pipeline (`examples/batch/stone-head.json`), real showcase images, social card, brand SVGs
- [x] 37 tests, CI on Ubuntu/macOS/Windows, release workflow for Linux x86_64, macOS arm64 and Windows x86_64

Known limits in v0.1.0 (see [PERFORMANCE.md](PERFORMANCE.md)):

- Live sculpting is single-threaded and re-extracts the whole mesh per stroke update, so fast dragging is limited to a few hundred thousand triangles. High-resolution strokes are batch-speed (13.3 s for a 76,699-block stroke at res 1200).
- Windowed interaction, hardware GPU timings and the macOS/Windows binaries are unverified on the build VM.
- No native file picker in the editor; paths are typed.

## v0.2.0: Speed and feel (done)

The goal is to make the editor feel live at high resolution and close the gaps found in v0.1.0. Results are in [PERFORMANCE.md](PERFORMANCE.md), the [CHANGELOG](CHANGELOG.md) and the decision records D-21 to D-27.

- [x] Background mesh extraction on a worker thread (generation counter, last good mesh stays visible, spinner chip and status text)
- [x] Multi-threaded field edits, remesh resampling, smoothing and dual-contouring extraction, deterministic for any thread count (`--threads N`, `GOUGE_THREADS`, golden hashes vs v0.1.0)
- [x] Faster history: shared read-only block storage (`Arc`), a stroke entry stores only the first-touch blocks it changed plus its dabs, a remesh entry stores only the volume before the remesh
- [x] Local undo memory accounting with a visible readout in the editor status bar and document panel, `history` / `set_history_budget` in MCP, batch step `history_budget`
- [x] Native file dialogs in the editor (`rfd`) for open, save, import OBJ and export OBJ/PLY
- [x] Drag-and-drop of `.gouge` documents and `.obj` meshes onto the editor window, with a drop hint
- [x] Remesh polish: input in voxels per unit or voxels in millimetres, optional seam smoothing (0 to 4 passes), last-remesh stats in the editor, parallel resample
- [x] Editor quality of life: incremental strokes (only new dabs per drag step), brush cursor on the surface, remesh stats, `--smoke-test` for CI, headless egui input tests
- [x] Windowed editor smoke test under Xvfb in CI (`windowed-smoke` job)
- [x] 13.5M-triangle benchmark in PERFORMANCE.md with VMA-style before/after numbers for strokes, undo memory and extraction
- [x] New real showcase renders: close-up detail and before/after remesh
- [x] CLI and MCP parity for the new options, docs updated

Not done in v0.2.0 (moved to later releases):

- Partial re-extraction of only the blocks a stroke touched. Extraction now runs in the background, so the viewport stays responsive, but each extraction still covers the whole surface.
- Symmetry on Y and Z axes, radial symmetry
- Viewport wireframe overlay, flat/wireframe toggle, camera presets, turntable render
- Stroke smoothing (lazy mouse) and quick brush size and strength keys
- Benchmarks in CI on a GitHub runner (numbers are measured on the build VM and recorded by hand)

## v0.3.0: Multires and remesh polish

- **Multires subdivision levels**: store a coarse base field plus per-level displacement detail so artists can move between subdivision levels without losing high-frequency sculpting
- **Dynamesh-like remesh polish**: resolution snapping to a uniform voxel grid, adaptive density where strokes happen, automatic fill of small holes, projection of detail after remesh (re-sample the high-resolution field onto the new grid)
- Decimation pass for exports (quadric error metric) and optional quad-dominant output

## v0.4.0: Topology tools

- **ZRemesher-like retopology**: quad-dominant target mesh driven by curvature and guides, with ZSphere-like blockout planned as a separate experiment
- Polygroups: face sets over the grid for masking by region and for splitting into subtools
- **Subtools**: multiple volumes per document with their own resolution, visibility and material, listed in a subtool panel; merge, split and duplicate

## v0.5.0: Paint and masks

- **Polypaint**: per-vertex colour on the extracted mesh (the mesh struct already has an optional colour slot), colour brushes, fill by polygroup
- **Masks**: visible mask overlay in the viewport, invert, clear, grow and shrink, mask by cavity (curvature)
- **Insert mesh**: drop a saved mesh or starter shape into the current document at the cursor, mirror it, and remesh the join
- Layer-like morph targets for expression or form tweaks

## v0.6.0: AI to base sculpt

- **AI prompt, sketch or image to base sculpt**: generate a coarse volume (blockout) locally or through an optional provider, then voxelize it into a Gouge document for hand sculpting. Offline path first (silhouette inflation and depth estimation), hosted providers optional and key-based
- MCP tools for the generated blockout flow so an agent can prompt, inspect and refine

## v1.0.0: Full parity push

- Feature parity pass against a classic desktop sculpting workflow: multires, retopo, subtools, polypaint, masks, insert mesh, brushes beyond the v0.1.0 eight (clay strips, trim, move elastic, cloth, curve tubes), alphas and stamps
- Documented feature matrix with yes/partial/no per item, like the other opencodepers projects
- Stable `.gouge` format version 2, migration from version 1, and a performance report on named hardware (GPU and CPU)

## Later ideas (not scheduled)

- Hair and fiber brushes, cloth simulation brushes
- Turntable and animation export
- Tablet pressure support (wintab/xinput and udev on Linux)
- Light mode theme reviewed separately
