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

## v0.2.0: Speed and feel

The goal is to make the editor feel live at high resolution and close the gaps found in v0.1.0.

- Background mesh extraction on a worker thread, with partial re-extraction of the blocks a stroke touched
- Multi-threaded field edits (split blocks across cores) and faster history (copy-on-write block store shared between undo entries)
- Local undo memory accounting with a visible memory readout
- Symmetry on Y and Z axes, radial symmetry
- Viewport: wireframe overlay, flat/wireframe shading toggle, camera presets, turntable render
- Native file dialogs in the editor (rfd or egui-file-dialog)
- Editor quality of life: stroke smoothing (lazy mouse), brush cursor projected on the surface, quick brush size and strength keys
- Benchmarks in CI on a GitHub runner with recorded numbers in PERFORMANCE.md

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
