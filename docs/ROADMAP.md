# Roadmap

Gouge ships in small, honest releases.

The detailed [sculpting and mesh workflow parity ledger](PARITY.md) records brush, geometry, topology, desktop/CLI/MCP and export coverage with evidence requirements. Each release lists what is done and what was not verified on the build machine.


The root [design.md](../design.md) preserves Gouge's existing Primer-based visual standard. Root [AGENTS.md](../AGENTS.md) defines the engineering, geometry, testing, data-safety, performance, accessibility and visual-QA contract for future work. No unverified implementation is marked complete.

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

## v0.3.0: Multires and remesh polish (done)

Results are in [PERFORMANCE.md](PERFORMANCE.md), the [CHANGELOG](CHANGELOG.md) and decision records D-28 to D-32.

- [x] **Multires subdivision levels**: a stack of complete sparse levels (base plus up to 5 higher levels, each at twice the resolution), `subdivide`, `delete_higher_levels`, `set_level` and a `levels` query in core, CLI, MCP and editor; low-level edits propagate to higher levels so detail survives stepping down and back up
- [x] `.gouge` format version 2 with per-level blocks and origins, active level stored; version 1 files still open
- [x] Undo and redo on the active level, including propagation and removed higher levels
- [x] **Remesh polish**: `--snap-grid` (whole-voxel origin), `--project` (Newton projection of new samples onto the old surface), `--fill-holes` with `--hole-limit` (enclosed block cavities), deterministic and tested; costs documented
- [x] Decimation pass for OBJ, PLY and STL exports (deterministic QEM edge collapse, boundary and seam aware, error bound tested)
- [x] Optional quad-dominant output for OBJ and PLY (partial: measured 89% quads undecimated and 73% after 0.25 decimation; STL rejected)
- [x] Editor: Multires controls with active level shown, remesh snap/project/fill checkboxes, export decimation slider and quad-dominant toggle
- [x] Tests: level save/load round trip, detail across down/up, deterministic projection, decimation error bound, CLI/MCP parity, headless editor input test; 66 tests total
- [x] Benchmarks in [PERFORMANCE.md](PERFORMANCE.md) on the named VM and llvmpipe: v0.2.0 against v0.3.0
- [x] New real showcase renders: multires at two levels, remesh with and without projection; editor screenshot retaken

Not done in v0.3.0 (moved to later releases):

- **Adaptive remesh density** where strokes happened. Not built: the block grid, resampler and dual contouring assume one resolution per level. A deterministic multi-resolution grid needs a new extraction path.
- **All-quad output or curvature-driven retopology.** Quad-dominant pairing is partial (73% to 89% of faces become quads); retopology stays in v0.4.0.
- **Fast low-level propagation.** A low-level stroke with two higher levels took about 10 s on the 2-vCPU VM; high-level sculpting is unaffected.
- **Windowed interaction, native dialogs on a live desktop, hardware GPU timings and macOS/Windows binaries** are still unverified on the build VM (the windowed smoke test runs in CI).

## v0.4.0: Topology tools (done)

Results are in [PERFORMANCE.md](PERFORMANCE.md), the [CHANGELOG](CHANGELOG.md) and decision records D-33 to D-39.

- [x] **Retopology**: `retopo_volume` builds a curvature- and guide-weighted, quad-dominant target mesh from the active level with a target quad count; reports quad count and percentage, mean and max surface distance, open boundary edges; deterministic; no explicit edge-loop flow (partial, stated plainly: 81% quads on a sphere, 59% to 61% on the detailed stone head)
- [x] **Polygroups**: face sets over the grid (ids 1..255 per block per level): paint, fill, list, clear; mask by polygroup with invert, grow, shrink, clear, invert mask; saved in `.gouge`; survive level switches and save/load; remesh drops groups and masks on the remeshed level (undo restores)
- [x] **Subtools**: several volumes per document, each with its own resolution, level stack, visibility and material; select, rename, show/hide, add, duplicate, split by polygroup, merge into active, remove; undo/redo, save/load, CLI, MCP and export (active subtool by default, `--all` merges visible subtools); decimation and `--quads` work on merged exports
- [x] `.gouge` format version 3; version 1 and 2 files still open
- [x] Editor: Retopology section (target quads, curvature, guide tool with viewport drag, run, result stats, Export OBJ), Polygroup & mask section, Subtool panel; Meridian look unchanged; headless input test for guide drag and the new controls
- [x] CLI and MCP parity for every new operation, with tests; 75 tests total
- [x] Benchmarks in [PERFORMANCE.md](PERFORMANCE.md) on the named VM and llvmpipe: retopology on sphere and stone head, subtool add/switch/split/merge, polygroup and mask ops, v0.3.0 against v0.4.0
- [x] New real showcase renders: retopology wireframe of the stone head, split-by-polygroup part, two-subtool document, retaken editor screenshot
- [x] No polygroup colour view: the renderer has no polygroup shading, so none was rendered

Not done in v0.4.0 (moved to later releases):

- **Explicit edge-loop flow in retopology.** Guides and curvature only steer vertex density; the output is quad-dominant (59% to 61% quads on the stone head, 81% on a sphere).
- **Fast split by polygroup.** It voxelizes two triangle soups and took 84.3 s at res 192 (347k triangles) on the VM.
- **Per-subtool material in a merged render and polygroup colour overlay.** Subtool materials are stored and saved; views and renders use one material.
- **ZSphere-like blockout.** Still a separate experiment, not in this release.
- **Adaptive remesh density, fast low-level propagation, windowed interaction and native dialogs on a live desktop, hardware GPU timings and macOS/Windows binaries on the VM.** Still open from earlier releases.

## v0.5.0: Paint and masks (done)

Results are in [PERFORMANCE.md](PERFORMANCE.md), the [CHANGELOG](CHANGELOG.md) and decision records D-40 to D-46.

- [x] **Polypaint**: per-cell colour stored in sparse RGB blocks per level (`Volume.color`), colour brush, fill whole surface, fill by polygroup, clear, picker; saved in `.gouge` format version 4 (v1, v2 and v3 still open); exported as vertex colour in OBJ (`v x y z r g b`) and PLY; STL has no colour and says so; remesh drops colour on the remeshed level (undo restores), split/merge transfer colour, retopology samples source colour, decimation averages colour on collapse
- [x] **Viewport colour**: the renderer shades vertex colour; switch clay / painted / mask / polygroup views in CLI, MCP and editor; the mask is drawn as a blue overlay; polygroup view is real (8-colour palette)
- [x] **Masks**: visible mask overlay, inverted, cleared, grown and shrunk; mask by cavity curvature (`mask-cavity` / `mask_by_cavity`); mask by polygroup; mask brush stays in the editor; masked cells are protected from sculpt, colour and fill brushes; masks stay per level
- [x] **Insert mesh**: starter shape (sphere, cube, cylinder, cone, torus, head, blob) or saved OBJ; position, size, XYZ rotation, X mirror, remesh join; CLI, MCP and editor; one undo step for the insert and one for the join remesh
- [x] `.gouge` format version 4; version 1, 2 and 3 files still open
- [x] Editor: inspector tabs (Sculpt, Paint, Topology, Subtools, Export) fix the 900 px below-fold layout; view switch; colour palette, hex field, Pick, colour brush drag, Fill, Fill group, Clear paint, Painted cells readout; Mask cavity and mask controls; Insert mesh panel; Meridian look unchanged; headless input test `v05_editor_paint_mask_insert_and_tabs_at_900_px` (7 app tests)
- [x] CLI and MCP parity for every new operation: `paint`, `paint-fill`, `paint-clear`, `pick-color`, `mask-cavity`, `insert-mesh`, `render --view`, batch steps; MCP 46 tools (adds `paint_color`, `fill_color`, `fill_group_color`, `clear_color`, `pick_color`, `mask_by_cavity`, `insert_mesh`, `view` on `render_viewport`); tests in core, mesh, CLI, MCP and app; 82 tests total
- [x] Perf: `grow_mask` rewritten with a local block map (79 to 117 ms per step against 550.5 ms on the res-256 sphere); split voxelizer split across threads and one band instead of two (58.0 s against 84.3 s at res 192, still slow and blocky); low-level multires propagation **not** fixed and still slow
- [x] Benchmarks in [PERFORMANCE.md](PERFORMANCE.md) on the named VM (4 vCPU AMD Ryzen 7 3800X, 7.9 GiB RAM, Linux 7.0.0-38-generic, llvmpipe LLVM 20.1.2 Vulkan Cpu; notes that earlier numbers came from 2-vCPU sessions)
- [x] New real showcase renders: `polypaint-head.png`, `mask-overlay.png`, `polygroups.png`, `insert-mesh.png`, retaken `editor.png` in painted view on the Paint tab
- [x] Docs: README, CHANGELOG, SPEC, DECISIONS, CLI, MCP, PERFORMANCE, ROADMAP
- [x] Release v0.5.0 with 9 assets, verified Linux binary and source archive

Not done in v0.5.0 (stated plainly, not hidden behind controls):

- **Layer-like morph targets.** Not built in this release. They were listed as a possibility for v0.5.0 and are left out; they stay planned for a later release.
- **Fast split by polygroup.** It dropped from 84.3 s to 58.0 s at res 192 (347k triangles) but is still slow, and the cut edge is still voxelized and blocky.
- **Fast insert join remesh.** The join remesh takes 4.7 s (cylinder) to 7.5 s (OBJ cube) on a 347k-triangle sphere at res 192, and it drops masks, polygroups, colour and higher levels on the active level (undo restores).
- **Fast low-level multires propagation.** Not touched in v0.5.0; a base-level stroke with two higher levels took about 10 s on 2 vCPU.
- **Per-subtool material in merged renders.** Still one material per frame (vertex colours work on top of it).
- **Explicit edge-loop flow in retopology, adaptive remesh density, ZSphere-like blockout.** Still open from earlier releases.
- **Windowed interaction and native dialogs on a live desktop, hardware GPU timings and macOS/Windows binaries on the VM.** Still unverified.

## v0.6.0: AI to base sculpt (done)

- [x] Offline text prompt to blockout with a curated shape grammar (10 presets + deterministic hash fallback); same prompt and seed are bit-for-bit identical, and `mushroom house`, `dragon skull`, `round vase with handles` and `robot torso` give clearly different bounds, volume fractions, block counts and silhouettes (IoU under 0.62)
- [x] Offline sketch/image to blockout from PNG, PGM or BMP: silhouette mask + contrast depth, chamfer 2D SDF, rounded-slab inflation with `depth_scale`, optional X mirror and Laplacian smoothing; 64 x 64 `mushroom.png` at res 96 makes 26,220 triangles in 28.7 ms on the build VM
- [x] Writes `.gouge` v4: a new path creates a document; an existing document gets the blockout as a new active subtool (one undo step); brushes, masks, polypaint and subtools work on it at once
- [x] CLI `gouge blockout` (prompt or `--image`), batch step `blockout`, MCP `blockout` and `list_blockout_presets` (48 tools), editor Blockout section in the Subtools tab; headless input test types a prompt and clicks Run blockout at 900 px
- [x] Tests: 95 in total (13 new: 8 core `tests/v06.rs`, 1 editor, 3 CLI, 1 MCP), including determinism, prompt difference, mirror, smoothing, round trip and error cases
- [x] Showcase: six new images in `examples/renders/` from `scripts/build-blockout-showcase.sh`
- [x] Measured blockout times and triangle counts on the named VM (see PERFORMANCE.md)
- [x] Release v0.6.0 with 9 assets, verified Linux binary and source archive

Not done in v0.6.0 (stated plainly, not hidden behind controls):

- **Hosted provider not verified live.** `--provider stability` / MCP `provider: "stability"` / the editor Hosted checkbox call the Stability AI stable-image core endpoint with `GOUGE_STABILITY_KEY`; the request and response path, missing-key and network errors and key non-leak were tested only against a local mock HTTP server. No live call was made (no key on the build VM).
- **Prompt grammar is curated, not a trained language model.** Keywords pick one of 10 hand-built recipes; other prompts get one of six abstract forms. It builds coarse, smooth primitive unions, not detailed or scene-composed meshes.
- **Image blockout is single-view inflation, not 3D reconstruction.** Depth comes from grey-level contrast; thin features, holes and sharp concavities are approximate. PNG (8-bit grey/RGB/RGBA), PGM (P2/P5) and uncompressed BMP (8/24/32-bit) only.
- **Blockout edited only from the Subtools tab.** A sixth inspector tab did not fit the 1440 px layout without overlapping labels; the Blockout section lives at the top of Subtools instead.
- **No mesh export of the prompt recipe itself.** Blockout always goes through the voxel volume; it is not a parametric mesh generator.

## v1.0.0: Parity (done)

Closes the largest gaps from the v0.5.0 audit. Results are in [PERFORMANCE.md](PERFORMANCE.md), the [CHANGELOG](CHANGELOG.md) and the decision records D-51 to D-56.

- [x] **Morph layers** on the active level: add, select, strength (-1..1), mute, remove, bake; strokes recorded into the selected layer as offsets from the exact base; level-local; undoable except select; CLI (`layers`, `layer-*`, batch steps), MCP (7 tools, 55 in total), editor **Morph layers** section at the bottom of the Subtools tab that fits at 900 px (Add layer at y = 714..730)
- [x] **`.gouge` format version 5**: layer headers and delta payload per subtool; v1 to v4 files still open and rewrite as v5; files without layers are the same size as in v4
- [x] **Fast split by polygroup**: grid-based split on every level, keeps all levels, masks, polygroups and polypaint, reports `levels`, `masks_kept`, `groups_kept`, `colors_kept`; 2,079.9 ms at res 192 against 57,993.0 ms in v0.5.0 (27.9x); 2,463.4 ms for a 3-level 96/192/384 sphere
- [x] **Join remesh keeps masks, polygroups, colour and higher levels**: attributes carried to the new grid, higher levels kept by delta propagation, `higher_levels_kept` / `masks_kept` / `groups_kept` / `colors_kept` in the stats; insert join remesh 3,560.3 ms against 4,706.2 ms
- [x] **Faster low-level multires propagation**: only blocks above changed low-level blocks are visited, with a cached trilinear low-field patch; 241 to 277 ms against 9.1 to 9.95 s for the 3-level head base stroke; result tested equal to the full pass
- [x] **Edge-loop retopology**: tangent direction field (guides and curvature), alignment-ranked quad pairing with augmenting paths, straight-through loop tracing; reports quad percent, plain baseline, loops, mean loop length, loop quad percent and surface distance before and after; CLI, MCP, batch and editor controls; exported OBJ/PLY faces match the reported quads; 83.6% quads, 433 loops, mean loop length 8.25, 99.1% of quads on loops of 4+ quads on the stone head at target 2000 (plain baseline 87.4%)
- [x] **Tests**: 106 in total (48 core, 21 mesh, 9 editor, 16 CLI, 12 MCP), including `tests/v10.rs` in core and mesh and one new headless editor, CLI and MCP test each
- [x] **Showcase**: seven new images in `examples/renders/` from `scripts/build-v10-showcase.sh`
- [x] **Docs**: README, ROADMAP, CHANGELOG, SPEC, PERFORMANCE, CLI, MCP and DECISIONS updated for v1.0.0
- [x] **Release v1.0.0** with 9 assets, verified hashes and release notes from the CHANGELOG

Not done in v1.0.0 (stated plainly):

- **Adaptive remesh density.** Requested only if it fit without regressions; it does not fit. The sparse block engine, resampler, dual contouring, multires propagation, split, retopo and the `.gouge` format all assume one resolution per level. A locally finer voxel size would need a variable-resolution grid through all of those paths and changes in every area touched by this release, with a real regression risk on the features shipped here. Left out instead of half-built; one resolution per level stays.
- **Split cut geometry is still voxel-blocky.** The cut follows the voxel-grid polygroup boundary and keeps every level and attribute, but the cut wall is a staircase at voxel resolution and the removed cap can be wider inside than its surface patch. A split drops layers on both parts.
- **Layers are level-local and linear.** Recorded strokes are not propagated to higher levels; the base after non-layer edits is reconstructed as evaluated minus layer sum, approximate where clamping happened.
- **Loop-guided retopo is triangle pairing, not a quad layout.** Quad share is 3 to 4 points below the plain greedy pairing on the stone head; loops can branch or stop at irregular vertices; distance before and after is equal because pairing does not move vertices.
- **Carried over from v0.6.0:** hosted Stability provider mock-tested only; prompt grammar curated; image blockout single-view; windowed desktop app, native file dialogs on a live desktop, hardware GPU timings and macOS/Windows binaries unverified on the VM.

## v1.1.0: Feel (done)

Takes the first things a ZBrush user notices from the v1.0.0 gap list. Results are in [PERFORMANCE.md](PERFORMANCE.md), the [CHANGELOG](CHANGELOG.md) and the decision records D-57 to D-61.

- [x] **Full symmetry**: mirror planes X, Y and Z combine (up to 8 images) and radial copies around Y (1 to 32) dedupe images that land on the same world point; applies to sculpt strokes, polypaint and polygroup paint; `SculptDoc::symmetry()`, `set_symmetry(Symmetry)`; CLI `gouge symmetry`, `--symmetry-y`, `--symmetry-z`, `--radial` on `new` and `brush`; MCP `set_symmetry` with any subset of `x`, `y`, `z`, `radial`, and the new arguments on `create_document` and `apply_stroke`
- [x] **Lazy mouse**: `--lazy R` (world units, 0 = off); the brush anchor stays `R` behind the cursor on a smoothed path and catches up at stroke end; one-shot strokes and live sessions give the same result; tested for jitter smoothing, catch-up, deviation, determinism and zero-lazy identity
- [x] **Editor polish**: Symmetry row (X, Y, Z, Radial) and Lazy mouse slider in the Sculpt tab (replacing Mirror X); camera presets Front, 3/4, Side, Back, Top and a Wire toggle along the viewport bottom; quick keys `[` / `]` (radius x0.9 / x1.1) and `,` / `.` (strength -0.05 / +0.05) when no text field has focus; material swatch stores the material on the active subtool; headless input test clicks the new controls at 1440 x 900
- [x] **Per-subtool materials in merged renders**: shader palette of the four built-in materials with a per-vertex slot from `extract_doc_mesh_materials`; `gouge subtool-material`, MCP `set_subtool_material` (56 tools in total), batch step `subtool_material`; `render --json` and `render_viewport` report `subtool_materials`
- [x] **`.gouge` format version 6**: `symmetry_y`, `symmetry_z`, `radial` in the header; v1 to v5 files still open and rewrite as v6
- [x] **Tests**: 118 in total (53 core, 23 mesh, 10 editor, 18 CLI, 14 MCP), including `tests/v11.rs` in core and mesh and new CLI, MCP and editor tests
- [x] **Showcase**: four new images in `examples/renders/` from `scripts/build-v11-showcase.sh` (`v11-radial-symmetry.png`, `v11-lazy-mouse.png`, `v11-subtool-materials.png`, `v11-editor-sculpt.png`)
- [x] **Docs**: README, ROADMAP, CHANGELOG, SPEC, PERFORMANCE, CLI, MCP and DECISIONS updated for v1.1.0
- [x] **Release v1.1.0** with 9 assets, verified hashes and release notes from the CHANGELOG

Not done in v1.1.0 (stated plainly):

- **Lazy mouse is path smoothing only**: no pressure input, no visible anchor ring in the viewport; radial symmetry is around Y only.
- **Symmetry is not an undo step** and cannot be limited to a viewport region; radial is capped at 32.
- **Per-subtool materials apply to renders, not to OBJ/PLY export** (vertex colour still carries polypaint only), and the four materials have fixed colours.
- **Carried over from v1.0.0:** adaptive remesh density; voxel-blocky split cut; level-local linear layers; loop-guided retopo as triangle pairing, not a quad layout; hosted Stability provider mock-tested only; prompt grammar curated; image blockout single-view; windowed desktop app, live native dialogs, hardware GPU timings and macOS/Windows binaries unverified on the VM.

## v1.2.0: Subdivision, masking, brushes and maps (done)

Closes the biggest gaps from the v1.1.0 parity list. Results are in [PERFORMANCE.md](PERFORMANCE.md), the [CHANGELOG](CHANGELOG.md) and the decision records D-62 to D-66. Brushes are documented in [BRUSHES.md](BRUSHES.md), baking in [BAKING.md](BAKING.md).

- [x] **Subdivision levels**: multires sculpting (a stack of complete sparse levels, sculpt high, step down and edit the base, detail propagated upward and kept) shipped in v0.3.0 and was made fast in v1.0.0; v1.2.0 adds `delete_lower_levels` (the active level becomes the new base), CLI `delete-lower`, MCP `delete_lower_levels`, batch `delete_lower` and the editor **Delete lower** button, all undoable, and a 64 -> 128 -> 256 showcase (`v12-multires.png`)
- [x] **Masking**: masks (paint, group, cavity, grow, shrink, invert, clear, per-level storage and the blue `--view mask` tint) shipped in v0.4.0/v0.5.0; v1.2.0 adds `mask_all`, soft masks with `blur_mask` (1 to 16 box-filter passes) and editor **Mask all** and **Blur** buttons, undoable; masked cells are skipped by every brush and the mask brush weights by the falloff curve; showcase `v12-mask.png`
- [x] **Brush quality**: falloff curve (`Falloff::Curve`, `FalloffCurve` with 33 samples and 2 to 16 control points) with an editor curve graph (drag, click to add, double-click to remove), CLI `--falloff curve --falloff-curve`, MCP `falloff_curve` and batch support; three new brushes **Clay**, **Trim** and **Polish** (11 total) with rail icons; showcase `v12-brushes.png`, `v12-editor-falloff-curve.png`
- [x] **Maps and export**: bake normal (world-space), ambient occlusion and cavity maps to PNG at 16 to 4096 px from six orthographic views; `bake_volume` / `write_bake_files` / `decode_png_map` in core, CLI `bake`, MCP `bake_maps`, batch `bake`, and the editor **Bake maps** panel in the Export tab with view/resolution/map selectors, folder picker, worker thread, progress bar, percent and file sizes; showcases `v12-map-normal.png`, `v12-map-ao.png`, `v12-map-cavity.png`, `v12-editor-bake.png`
- [x] **Tests**: 128 in total (59 core, 23 mesh, 11 editor, 20 CLI, 15 MCP), including `tests/v12.rs` in core, CLI, MCP and the editor (10 new tests)
- [x] **Showcase**: eight new images in `examples/renders/` from `scripts/build-v12-showcase.sh`
- [x] **Docs**: README, ROADMAP, CHANGELOG, SPEC, PERFORMANCE, CLI, MCP and DECISIONS updated, plus new BRUSHES.md and BAKING.md
- [x] **Release v1.2.0** with 9 assets, verified hashes and release notes from the CHANGELOG

Not done in v1.2.0 (stated plainly):

- **No UV unwrap or tangent-space bake.** Maps are orthographic world-space projections of the active level in one view; there is no UV atlas, per-triangle tangent basis, high-to-low detail transfer or alpha. Baking reads the active level only, and maps are 8-bit PNG only.
- **AO is a 12-direction local horizon estimate** and cavity is a single-radius Laplacian; shallow creases stay light and smooth low-resolution shapes show contour rings in the cavity map.
- **Selection is polygroups only**; there is no lasso, rectangle or soft-selection brush beyond the blurred mask.
- **Falloff curve is a 1D radial weight**: no pressure, direction or tilt; no undo in the curve graph; the curve is not stored in `.gouge` (format stays v6).
- **Trim and Polish cut against each dab's local tangent plane** (a long stroke over a curved surface cuts facets, not one plane).
- **Carried over from v1.1.0:** lazy mouse is path smoothing only; radial symmetry is around Y only and capped at 32; symmetry is not an undo step; per-subtool materials shade renders only; adaptive remesh density; voxel-blocky split cut; level-local linear layers; loop-guided retopo as triangle pairing, not a quad layout; hosted Stability provider mock-tested only; prompt grammar curated; image blockout single-view; windowed desktop app, live native dialogs, hardware GPU timings and macOS/Windows binaries unverified on the VM.

## v1.3.0: UVs, UV bake, layers and Primer (done)

Closes the biggest gaps from the v1.2.0 parity list. Results are in [PERFORMANCE.md](PERFORMANCE.md), the [CHANGELOG](CHANGELOG.md) and the decision records D-67 to D-74. UV unwrap and baking are documented in [BAKING.md](BAKING.md), the theme in [BRAND.md](BRAND.md).

- [x] **UV unwrap**: `gouge-mesh::unwrap_mesh` (dihedral seams, topology and failure cuts, LSCM with IC(0)-PCG, min-area-rect + shelf packing, measured distortion and texel density), deterministic; `UvOptions` / `UvLayout` / `UvIsland` in `gouge-core`; format v7 stores one layout per subtool; unwrap/clear undoable; CLI `gouge unwrap`, `gouge uv`, MCP `unwrap_uv`, `uv_info`, batch `unwrap`, `uv`; OBJ export with `vt` and `f v/vt/vn` (`--no-uvs`, MCP, batch)
- [x] **UV view and UV tab**: background unwrap worker with progress, statistics (islands, fallback, distortion mean/max, texel density range, coverage, unwrap time), atlas canvas with checker, island tints, faded wireframe and blue seams (dark and light), **Export OBJ + UVs**
- [x] **UV-space baking**: normal (tangent from per-triangle UV tangents or object space), ambient occlusion, cavity, curvature, thickness and colour through the UV layout; per-map resolution; 8-bit PNG, 16-bit PNG and half-float EXR through `gouge-core/src/imageio.rs`; edge-bleed padding; world-space bake kept (`--space world`); CLI `bake`, MCP `bake_maps`, batch `bake`, editor Bake maps panel with Space, Format, Normals, six maps, resolution drag value + quick buttons, per-map grid, progress and file sizes
- [x] **Polypaint**: palette retained, colour-map export from the Paint tab (`color.png`, sRGB 8-bit through the UV layout, 512 / 1024 / 2048)
- [x] **Sculpt layers**: card UI with mute, move up/down, bake, delete, inline rename and opacity slider; `rename_layer` and `move_layer` in core (undoable), CLI `layer-move`, MCP `move_layer`, batch `layer_move`, editor controls
- [x] **GitHub Primer UI, dark and light**: `@primer/primitives` colour tokens for both themes, 4 px spacing, Primer buttons/inputs/cards, top-bar sun/moon toggle, `--theme dark|light`, light renderer backdrop and floor; **Octicons only** (44 unmodified SVGs rasterized to tinted 64x64 masks by `scripts/gen-octicons.py`, MIT licence included, no typed glyphs or emoji)
- [x] **Measured pass**: failed LSCM charts are cut and re-solved instead of keeping planar fallbacks and sliver triangles are excluded from the distortion maximum; on the res-64 head, mean distortion 0.119 -> 0.008, max 654.2 -> 0.196, fallback islands 4 -> 0, islands 23 -> 56, 629 ms (release); tables in [PERFORMANCE.md](PERFORMANCE.md) and `scripts/bench-v13.sh`
- [x] **Tests**: see [PERFORMANCE.md](PERFORMANCE.md) and the changelog for the counts; new `tests/v13.rs` in core, CLI, MCP and the editor plus `tests/uv.rs` and `tests/uvbake.rs` in mesh
- [x] **Showcase**: new dark and light Primer screenshots in `assets/showcase/` from `scripts/build-v13-showcase.sh`
- [x] **Docs**: README, ROADMAP, CHANGELOG, SPEC, PERFORMANCE, BAKING, BRAND, BRUSHES, CLI, MCP and DECISIONS updated for v1.3.0
- [x] **Release v1.3.0** with 9 assets, verified hashes and release notes

Not done in v1.3.0 (stated plainly):

- **Unwrap is automatic and seam-by-angle only.** No manual seam painting, no UV editing (move/rotate/scale/repack islands), no multiple UV sets or UDIM. Closed or failed charts are cut by centroid planes, so island counts are higher than a hand-cut layout (56 on the res-64 head) with small fragments on sharp details; LSCM is conformal, not area-preserving (texel density 337.8 to 426.2 px/unit, 52.3% atlas coverage on that mesh).
- **Tangent normals use per-triangle tangents** from the UV derivatives, not smoothed per-vertex tangents, so curved surfaces show some faceting; no normal-map hand editing, no cage or high-to-low transfer. The bake shades the active level's own extracted mesh.
- **A UV layout is tied to the mesh it was built for.** After a stroke, subdivide or remesh changes the triangle count it is stale: UV bake and UV export refuse it until you unwrap again (the layout stays saved). Resculpting without changing the triangle count does not refresh baked maps until you bake again.
- **Curvature and AO are single-scale local estimates** (Laplacian curvature, 12-direction horizon AO), cavity is a single-radius Laplacian and thickness is a capped inward march; UV bake has no alpha, tiling or 32-bit float EXR. Curvature, thickness and colour are UV-space only; the world bake stays normal, AO and cavity.
- **Still unverified on the build VM:** the windowed desktop app, live native file dialogs, hardware GPU timings and the macOS/Windows binaries. Software rendering used llvmpipe (LLVM 20.1.2); results labelled as such are CPU/software numbers.
- **Carried over from v1.2.0:** selection is polygroups only; the falloff curve is a 1D radial weight; Trim and Polish cut against each dab's local tangent plane; adaptive remesh density; voxel-blocky split cut; level-local linear layers; loop-guided retopology as triangle pairing, not a quad layout; hosted Stability provider mock-tested only; prompt grammar curated; image blockout single-view; lazy mouse is path smoothing only; radial symmetry is around Y only and capped at 32; symmetry is not an undo step; per-subtool materials shade renders only.

## v1.4.0: Curves, dynamic topology, mask maps and material preview (done)

Closes the next four groups on the parity list. Results are in [PERFORMANCE.md](PERFORMANCE.md), the [CHANGELOG](CHANGELOG.md) and the decision records D-75 to D-80. Curves and dynamic topology are documented in [BRUSHES.md](BRUSHES.md), mask maps in [BAKING.md](BAKING.md).

- [x] **Curve and spline sculpting**: surface curves per subtool as cubic Hermite splines with per-point in/out handles (automatic Catmull-Rom tangents when a handle is zero), 2 to 64 control points, open or closed, with stored brush settings (`add_curve`, `edit_curve`, `remove_curve`, `curves_info`, `curve_samples`, `apply_curve`); sculpt along a curve as one undo step with the document symmetry; saved in `.gouge` format v8; CLI `gouge curve` (`--points`, `--apply`, `--list`, `--edit`, `--remove`, `--point`, `--pos`, `--in`, `--out`, `--add-point`, `--remove-point`), MCP `add_curve`, `edit_curve`, `apply_curve`, `list_curves`, `remove_curve`, batch `curve`; editor Sculpt tab **Curves** card (Draw curve, Edit handles, New curve, prev/next, Sculpt along curve, Remove, Closed, Samples, Auto handles, Use brush) with a viewport overlay of the spline, control points and handle knobs (drag edits once on release, Esc cancels)
- [x] **Dynamic topology on the fly**: when enabled, a stroke whose brush radius covers fewer than `min_radius_voxels` voxels refines the active level in place before the first dab (twice the resolution per step, up to `max_steps` and `max_res`); sculpt layers of the active level are resampled and kept; masks, polygroups and colour are carried; higher multires levels are removed like a remesh (undo restores); strokes report `dyn_topo_steps` and `dyn_topo_res`; saved in `.gouge` format v8; CLI `gouge dyn-topo` (`--enable`, `--disable`, `--min-radius-voxels`, `--max-res`, `--max-steps`, `--refine`) and `gouge brush --dyn-topo`, MCP `set_dynamic_topology`, `refine_topology`, batch `dyn_topo` and `brush.dyn_topo`; editor Sculpt tab **Dynamic topology** card (Refine on the fly, Min radius, Max resolution, Max steps, active grid and last refine readout)
- [x] **Masking improvements**: mask-aware deformation (Grab and Pinch weight by a 7-point blurred soft mask, Draw blends `(1 - mask)` at the centre; unmasked cells keep the exact old path so golden hashes pass); painted mask **export** and **import** through the UV layout as an 8-bit grey PNG (`mask.png`, 255 = masked; 512 / 1024 / 2048 and any 16 to 4096; RGB input uses the red channel; missing or stale layout refused); CLI `gouge mask-export`, `gouge mask-import`, MCP `export_mask_map`, `import_mask_map`, batch `mask_export`, `mask_import`; editor Paint tab **Mask map** card (resolution, folder picker, Export mask, Import mask)
- [x] **Material preview**: `RenderSettings.preview`, `cavity` and `curvature`; per-vertex cavity and curvature computed from the extracted mesh (`mesh_cavity_curvature`, two smoothing passes, soft thresholds in the shader) so the four materials react to sculpt detail; plain render path unchanged when off; CLI `render --preview --cavity --curvature`, MCP `render_viewport`, batch `render.preview`; editor Sculpt Material section **Material preview**, **Cavity**, **Curvature**; screenshot flags `--preview`, `--cavity`, `--curvature`
- [x] **`.gouge` format version 8**: `dyn_topo` at the top level and `curves` per subtool in the JSON header only; payload unchanged from v7; v1 to v7 files open with defaults (dynamic topology off, no curves); `FORMAT_VERSION = 8`
- [x] **CLI, batch, MCP**: 61 commands (adds `curve`, `dyn-topo`, `mask-export`, `mask-import`), batch steps `curve`, `dyn_topo`, `mask_export`, `mask_import` and extended `brush` and `render`, MCP **72 tools** (adds the nine curve, dynamic topology and mask-map tools; `render_viewport` gains `preview`, `cavity`, `curvature`; `sculpt_info` gains `curve_count`, `dynamic_topology`); server version `1.4.0`
- [x] **Tests**: 199 tests pass and 1 UV-bake timing helper is ignored (48 test binaries: core 74, mesh 49, render 5, CLI 28, MCP 20, editor 23); new `crates/gouge-core/tests/v14.rs` (9), `crates/gouge-mesh/tests/v14.rs` (2), `crates/gouge-render/tests/preview.rs` (5), `crates/gouge-cli/tests/v14.rs`, `crates/gouge-mcp/tests/v14.rs`, `crates/gouge-app/tests/v14.rs` (6); `cargo fmt --all -- --check` and `cargo clippy --workspace --all-targets --locked -- -D warnings` pass
- [x] **Measured pass**: `scripts/bench-v14.sh` measured curve sampling/apply, dynamic topology refinement with layer survival, mask export/import at 512 to 2048 px, mask-aware strokes and material preview render cost on the named build VM; tables in [PERFORMANCE.md](PERFORMANCE.md)
- [x] **Showcase**: `scripts/build-v14-showcase.sh` produced 13 real files in `examples/renders/v14-*` and `assets/showcase/` (curve before/after renders, preview renders in clay and stone, plain against preview, the exported 1024 px mask PNG, and editor screenshots of the Curves, Dynamic topology, Material preview and Mask map cards in dark and light)
- [x] **Docs**: README, ROADMAP, CHANGELOG, SPEC (format v8), PERFORMANCE, BRUSHES, BAKING, CLI, MCP, DECISIONS (D-75 to D-80) and `docs/releases/v1.4.0.md`
- [x] **Release v1.4.0** with annotated tag, 9 assets, verified hashes and release notes

Not done in v1.4.0 (stated plainly):

- **Dynamic topology refines the whole active level in place; it is not adaptive density.** Each step doubles the resolution everywhere on that level. One fine stroke on a res-64 head at radius 0.03 refines twice to res 256 and costs about 1.4 s of stroke time on the 2-vCPU VM (2.96 s for the CLI call including load, extraction and save); the res-32 sphere case (2 steps to res 128) costs 0.48 s. Higher multires levels are removed like a remesh (undo restores them); layers on the active level survive because their deltas are resampled. No material removal by dynamic topology, only resolution.
- **Curves are world-space Hermite splines, not Python-style curve stroke types.** Each curve carries one brush (draw, inflate, smooth, flatten, clay, trim, polish, pinch or grab — not mask/unmask) with its radius, strength, falloff, spacing and samples. Control points do not snap to the surface while editing; samples snap when the editor draws the overlay and when a curve is applied. No tablet pressure along a curve.
- **Grab, Pinch and Draw are mask-aware; the other brushes keep the hard cell skip.** Inflate, Smooth, Flatten, Clay, Trim and Polish do not write cells with mask >= 128 and have no soft edge. The mask stays a per-cell grid mask, not a per-vertex weight.
- **Mask maps are UV-only 8-bit PNGs tied to the mesh and its layout.** No world-projection mask map, no 16-bit PNG, no warning when an imported PNG was painted on a different layout of the same vertex and triangle count. Import grows the masked shell through the grid band, so a cavity mask on the res-64 head comes back with about 13% more protected cells than the original (44,513 against 39,529) but the same surface coverage.
- **Material preview is a per-vertex matcap-style shading cue on the four materials.** Cavity and curvature are single-scale measures of the extracted triangle mesh (no bake, no UVs), smoothed over two rings; it is not a PBR material and does not replace the normal/AO/cavity/curvature bakes. The stone variant of the showcase is a document with its subtool material set to stone, because per-subtool materials in a document override the single `--material` flag.
- **Still unverified on the build VM:** the windowed desktop app, live native file dialogs, hardware GPU timings and the macOS/Windows binaries. The new editor cards sit below the fold at 900 px; showcase screenshots of those cards use `--height 1200`. Software rendering used llvmpipe (LLVM 20.1.2); results labelled as such are CPU/software numbers.
- **Carried over from v1.3.0:** unwrap is automatic and seam-by-angle only with no manual seam painting or UV editing, no multiple UV sets or UDIM; tangent normals use per-triangle tangents; no cage or high-to-low bake; curvature, AO, cavity and thickness are single-scale estimates; selection is polygroups only; the falloff curve is a 1D radial weight; Trim and Polish cut against each dab's tangent plane; level-local linear layers; loop-guided retopology is triangle pairing, not a quad layout; hosted Stability provider mock-tested only; prompt grammar curated; image blockout single-view.

## v1.5.0: Hard-surface brushes, deformers, shell extraction and the thickness check (done)

Closes the next four groups on the parity list. Results are in [PERFORMANCE.md](PERFORMANCE.md), the [CHANGELOG](CHANGELOG.md) and the decision records D-81 to D-86. Brushes, deformers, shell and check are documented in [BRUSHES.md](BRUSHES.md).

- [x] **Hard-surface brushes**: six new brushes (`hpolish`, `planar`, `trim-outer`, `trim-inner`, `clip-curve`, `flatten-plane`; 17 total) as field edits in `compute_block` plus the clip-curve half-space cut with higher-level propagation; Planar captures its tangent plane at stroke start; each stroke is one undo step; editor 17-button Octicon rail with tooltips, CLI `brush` and batch step, MCP `apply_stroke`/`apply_stroke_spec`; measured before/after vertex and triangle counts and timings on the VM
- [x] **Editable deformers**: bend, twist, taper and squash per subtool with axis and strength, closed-form forward and inverse maps, applied to the extracted mesh (viewport, exports, renders, CLI `info`, MCP `triangles`), undo/redo per list edit, `bake_deformers` resamples the active level and clears the list (undo restores), saved in `.gouge` format v9; editor **Deform** tab, CLI `deform`, MCP five deformer tools, batch `deform`
- [x] **Mesh extraction and thickness check**: `extract_shell` from a masked, painted or either region with thickness 0.005..0.5 units and 0 to 4 smoothing passes (new subtool, undo removes it); `thickness_check` reports thin cells and percent, thin+cavity cells, min/mean thickness and connected thin regions, with `mark` painting thin cells into the mask; editor **Shell** tab, CLI `extract-shell` / `thickness-check`, MCP `extract_shell` / `thickness_check`, batch steps
- [x] **Full quality UI**: Deform and Shell tabs in an 8-tab 4 x 2 grid (two rows, same height), Primer tokens in light and dark, Octicons only (no typed glyphs or emoji), real hover tooltips, all controls of both tabs and the 17-brush rail inside the 900 px fold; exercised with real headless pointer clicks (17 shelf buttons and every new control) and reproduced in 1440 x 900 screenshots in both themes
- [x] **`.gouge` format version 9**: `deformers` per subtool in the JSON header only; payload unchanged from v8; v1 to v8 open and rewrite as v9 (`FORMAT_VERSION = 9`)
- [x] **CLI, batch, MCP**: 64 commands (adds `deform`, `extract-shell`, `thickness-check`), batch steps `deform`, `extract_shell`, `thickness_check`, MCP **79 tools** (adds `add_deformer`, `set_deformer`, `remove_deformer`, `list_deformers`, `bake_deformers`, `extract_shell`, `thickness_check`; `list_brushes` lists 17); server version `1.5.0`
- [x] **Tests**: new `crates/gouge-core/tests/v15.rs` (7), `crates/gouge-cli/tests/v15.rs` (3), `crates/gouge-mcp/tests/v15.rs` (3), `crates/gouge-app/tests/v15.rs` (5); format-version assertions moved to 9, MCP tool count to 79, brush count to 17; 217 tests pass, 1 ignored, 0 failed (core 81, mesh 49 + 1 ignored, render 5, CLI 31, MCP 23, editor 28); fmt and clippy with `-D warnings` pass
- [x] **Measured pass**: `scripts/bench-v15.sh` measured all six brushes on sphere and head (before/after vertex and triangle counts, blocks, dabs, stroke and extraction ms), deformers live and baked, shell extraction at two resolutions and four settings, and the thickness check at three thresholds plus mark; tables in [PERFORMANCE.md](PERFORMANCE.md)
- [x] **Showcase**: `scripts/build-v15-showcase.sh` produced 14 real files in `examples/renders/v15-*` and `assets/showcase/` (before/after hard-surface renders, clip cut, deform live vs plain vs baked, shell and thin-cell mask renders, and 1440 x 900 editor screenshots of the Deform, Shell and Sculpt tabs in dark and light)
- [x] **Docs**: README, ROADMAP, CHANGELOG, SPEC (format v9), PERFORMANCE, BRUSHES, CLI, MCP, DECISIONS (D-81 to D-86) and `docs/releases/v1.5.0.md`
- [x] **Release v1.5.0** with annotated tag, 9 assets, verified hashes and release notes

Not done in v1.5.0 (stated plainly):

- **Clip curve is a whole-solid half-space cut from a fitted plane, not a mesh boolean.** It needs three or more non-collinear path points, has no dabs (`dabs: 0`) and skips dynamic topology. It cuts the active level and the same plane cuts higher multires levels; it does not cut only under the stroke or join two shells.
- **Hard-surface brushes edit the field at the active resolution.** hPolish, Planar, Trim outer, Trim inner and Flatten by plane act through the voxel grid, so facets follow voxel resolution; Planar keeps one plane per stroke only; `trim-inner` on the benchmark head changed 12 blocks and mesh bytes but not vertex or triangle counts.
- **Deformers are applied at extraction and baked by resampling.** Editing a deformer does not resample the field; the mesh updates on the next extraction. Bake drops higher multires levels (undo restores) and the baked mesh differs slightly from the live deformed mesh (centroid 0.0294 units on the benchmark head). The deform frame is the active subtool's volume bounds. Bend's inverse uses a small-angle series below strength 0.001 (round trip tested to 3e-3 units).
- **Shell extraction does not copy masks, colour, polygroups or layers**, and the shell is a new active subtool. Smoothing and voxel quantization leave thin parts below the requested thickness: the 0.05 shell reads under 0.04 on 29.16% of its cells at res 48 and 4.25% at res 64.
- **The thickness check is a single-ray normal estimate on the active level.** It does not find internal voids, holes or self-intersections; walls thinner than about one voxel read as 0; only the active subtool is checked; `mark` overwrites the protection mask with thin cells rather than adding a separate selection.
- **Still unverified on the build VM:** live windowed interaction (only headless egui pointer frames and headless screenshots), live native file dialogs, hardware GPU timings and the macOS/Windows binaries. Software rendering used llvmpipe (LLVM 20.1.2).
- **Carried over from v1.4.0:** dynamic topology refines the whole active level in place and drops higher levels; curves are world-space Hermite splines with one brush each; mask maps are UV-only 8-bit PNGs; material preview is a per-vertex shading cue; unwrap is automatic seam-by-angle only; tangent normals use per-triangle tangents; no cage or high-to-low bake; selection is polygroups only; the falloff curve is a 1D radial weight; Trim and Polish cut against each dab's tangent plane; level-local linear layers; loop-guided retopology is triangle pairing, not a quad layout; hosted Stability provider mock-tested only; prompt grammar curated; image blockout single-view.

## v1.6.0: Clip-curve dabs, bake keeping levels, shell copies and multi-ray thickness (done)

Closes the top four open rows of v1.5.0. Results are in [PERFORMANCE.md](PERFORMANCE.md), the [CHANGELOG](CHANGELOG.md) and decision records D-87 to D-91. Everything is in the editor, CLI batch and MCP; `.gouge` stays **format version 9** (no new persisted state).

- [x] **Clip-curve dabs and dynamic topology**: `ClipMode::{Plane, Stroke}` in `BrushParams.clip_mode` (default Plane). In **Stroke** mode the path is snapped and dabbed like a normal stroke, one Newell plane is fitted to the whole path and each dab cuts its half-space inside the dab radius weighted by falloff and `(1 - mask)`; symmetry mirrors and rotates the plane, negative strength keeps the other side, the stroke records its dabs for redo, dynamic topology refines the active level in place and layer deltas are resampled; **Plane** mode keeps the v1.5.0 whole-solid cut (`dabs: 0`, skips dynamic topology). Exposed in the Sculpt tab Cut row, `StrokeSpec.clip_mode`, CLI `brush --clip-mode`, batch `brush.clip_mode` and MCP `apply_stroke.clip_mode`
- [x] **Bake keeps higher multires levels**: `bake_deformers` resamples the active level and every higher level on its own grid through the inverse deform, resamples layers on affected levels (`delta_sample`), recomputes layer bases and clears the deformer list; `DeformerBakeStats` adds `levels_baked`, `higher_levels_kept` and `layers_resampled`; undo restores levels, layers and deformers
- [x] **Shell copies masks, colour, polygroups and layers**: `ShellOptions.copy` (default true), `ShellStats` adds `copy`, `masks_copied`, `color_cells`, `groups_copied` and `layers_copied`; `build_shell_full` copies the attributes on the shell band cells and carries active-level layers into the new subtool in the same undo step; Shell tab **Copy attributes** toggle, CLI `extract-shell --no-copy`, batch `copy`, MCP `extract_shell.copy`
- [x] **Multi-ray thickness check with void detection**: `ThicknessOptions.rays` (1..=9, default 5) and `cone_deg` (0..=60, default 30) march one normal ray plus `rays - 1` rays on the cone and report the minimum; the inward ray continues past the first exit to detect solid re-entry and `ThicknessReport` adds `rays`, `cone_deg` and `void_cells`; Shell tab Rays and Cone fields and report line, CLI `thickness-check --rays --cone-deg`, batch and MCP
- [x] **Full quality UI**: Sculpt tab Cut row (Plane / Stroke with tooltips), Shell tab Copy attributes toggle, Rays and Cone drag values and the void-aware report line, all inside the 900 px fold at 1440 x 900; Primer tokens in light and dark, Octicons only, real tooltips; screenshots in both themes for each changed tab
- [x] **CLI, batch, MCP**: 64 commands (same count; new flags `brush --clip-mode`, `extract-shell --no-copy`, `thickness-check --rays --cone-deg`), batch fields `clip_mode`, `copy`, `rays`, `cone_deg`, MCP 79 tools with the same new parameters; server version `1.6.0`
- [x] **Tests**: new `crates/gouge-core/tests/v16.rs` (6), `crates/gouge-cli/tests/v16.rs` (2), `crates/gouge-mcp/tests/v16.rs` (2), `crates/gouge-app/tests/v16.rs` (3); 230 tests pass, 1 ignored, 0 failed (core 87, mesh 49 + 1 ignored, render 5, CLI 33, MCP 25, editor 31); fmt and clippy with `-D warnings` pass
- [x] **Measured pass**: `scripts/bench-v16.sh` measured clip-curve plane against stroke dabs on the sphere and head, clip-curve stroke with dynamic topology, bake keeping two higher levels and a layer, shell copy against `--no-copy`, and the thickness check at 1/5/9 rays and 0/30/60 degrees on the named VM; tables in [PERFORMANCE.md](PERFORMANCE.md)
- [x] **Showcase**: `scripts/build-v16-showcase.sh` produced 12 real files in `examples/renders/v16-*` and `assets/showcase/` (six renders: clip plane against stroke, bake live against baked, shell copy and 9-ray thickness mask; six 1440 x 900 editor screenshots of the Sculpt, Shell and Deform tabs in dark and light)
- [x] **Docs**: README, ROADMAP, CHANGELOG, SPEC (format v9, unchanged), PERFORMANCE, BRUSHES, CLI, MCP, DECISIONS (D-87 to D-91) and `docs/releases/v1.6.0.md`
- [x] **Release v1.6.0** with annotated tag, 9 assets, verified hashes and release notes

Not done in v1.6.0 (stated plainly):

- **Clip-curve Stroke mode cuts a swath along the path, not the whole solid.** A plane is fitted to the entire path, so the cut follows one global plane and only applies inside each dab radius; it does not split the solid into shells or join cuts across a sharp bend. The interactive preview starts cutting once the path has three non-collinear points; a single click does nothing. Clip-curve still has no separate pressure input.
- **Bake still resamples the field, it is not a vertex transfer.** Higher levels are resampled on their own grids and layers through `delta_sample`; detail finer than a level's voxel size is still lost and the baked mesh differs slightly from the live deformed mesh. The bend inverse is exact only above strength 0.001 (series below).
- **Shell copies attributes only on the shell band and only the active level.** Layers copied to the new subtool are the source's active-level layers, clamped to the band cells; UV layouts, curves and deformers are not copied (the shell is a new subtool with an empty list). On a shell copied from a fully masked source, `mark` on thin cells reports the thin cells but adds no new mask blocks because those cells are already protected.
- **The thickness check is still a sampled directional estimate, not a watertight or global test.** Cone rays are local: on curved thin shells a grazing cone ray can leave the wall and hit the same shell again, so `void_cells` can be non-zero on a closed sphere shell (measured below). It checks the active level only; walls thinner than about one voxel read as 0; `mark` still replaces the protection mask with the thin cells.
- **Still unverified on the build VM:** live windowed interaction (only headless egui pointer frames and headless screenshots), native file dialogs on a real desktop, hardware GPU timings and the macOS/Windows binaries. Software rendering used llvmpipe (LLVM 20.1.2).
- **Carried over from v1.5.0:** hPolish, Planar, Trim outer, Trim inner and Flatten by plane act at voxel resolution; Planar keeps one plane per stroke; shell smoothing and voxel quantization leave thin parts below the requested thickness; dynamic topology refines the whole active level in place and drops higher levels; curves are world-space Hermite splines with one brush each; mask maps are UV-only 8-bit PNGs; material preview is a per-vertex shading cue; unwrap is automatic seam-by-angle only; tangent normals use per-triangle tangents; no cage or high-to-low bake; selection is polygroups only; the falloff curve is a 1D radial weight; Trim and Polish cut against each dab's tangent plane; level-local linear layers; loop-guided retopology is triangle pairing, not a quad layout; hosted Stability provider mock-tested only; prompt grammar curated; image blockout single-view.

## v1.7.0: Cage baking, smoothed tangents, lasso selection, seams and UV sets, turntable, multi-scale maps (done)

Closes the top open rows of v1.6.0 and the top "Later ideas". Results are in [PERFORMANCE.md](PERFORMANCE.md), the [CHANGELOG](CHANGELOG.md) and decision records D-92 to D-98; baking details are in [BAKING.md](BAKING.md). `.gouge` moves to **format version 10**.

- [x] **High-to-low cage bake**: `CageBakeOptions`, `bake_cage_maps` from a higher multires level (normal, AO, curvature) or a separate high OBJ mesh (normal only) through a cage ray with `envelope` 0..=2 (default 0.05), BVH over the high mesh, `space: "cage"`, coverage reported; the field-resample bake stays as a separate labelled mode. CLI `bake --space cage`, batch, MCP `bake_maps`, editor Export tab Mode row (Field resample / Cage high-to-low), Envelope, high source, Selected only and a real orange **Cage preview** wireframe in the viewport
- [x] **Smoothed vertex tangents**: per-triangle UV tangents are accumulated per (vertex, quantized uv) key, length-weighted and orthonormalized against the vertex normal; corners store smoothed tangent/bitangent so tangent normal maps stop showing facets
- [x] **Lasso and soft selection**: sparse per-cell selection grid, `SelectMode::{Replace, Add, Subtract}`, Newell-plane lasso projection, feather 0..=1 world units, select all / clear, selection-to-mask and mask-to-selection cell for cell; selective UV and cage bakes blend AO to 1.0 and curvature/cavity to 0.5 by selection weight; CLI `select`, batch `select`, MCP `lasso_select` / `selection_info`, editor Paint tab **Lasso selection** and **Select** view
- [x] **Manual seams and multiple UV sets**: painted seam segments per subtool, `seam_segments` snapping to mesh edges, `unwrap_mesh_with_seams`, a list of UV sets per subtool with active set, add/activate/remove/clear (undoable), seams and sets saved; CLI `seam`, `unwrap --set/--add-set/--no-seams`, `uv --list/--activate/--remove`, MCP `paint_seams` / `clear_seams` / `seams_info` / `uv_sets` / `activate_uv_set` / `remove_uv_set`; editor UV tab UV sets and Seams cards, seams as blue overlay lines in the viewport
- [x] **Turntable and GIF export**: `LineSeg` overlays in the renderer, `render_turntable_frames` around X, Y or Z, `encode_gif` (256-colour palette, LZW, looping GIF89a); CLI `turntable` with frames 1..=720, axis, resolution/width/height, fps, start, material, view, supersample and floor, writing `turntable_000.png`... + `turntable.gif`; batch step and MCP `render_turntable`; editor Export tab **Turntable** row
- [x] **Multi-scale AO and curvature**: `ao_wide` and `curvature_wide` maps next to the existing outputs, defaults 64 and 16 voxels, per-map resolution (8-entry `map_res`), CLI flags, MCP parameters, editor checkboxes, documented in BAKING.md
- [x] **Full quality UI**: UV sets and Seams cards, Bake Mode row, cage preview and settings, multi-scale and Selected only toggles, Lasso selection section, Select view, Turntable row; all inside the 900 px fold at 1440 x 900 in both Primer themes, Octicons only, real tooltips; dark and light screenshots of every changed panel
- [x] **`.gouge` format version 10**: selection blocks per level, `uv_sets`, `active_uv_set` and `seams` per subtool; v1 to v9 files open with defaults (v7-v9 `uv` is read as one set) and rewrite as v10; older Gouge cannot open v10 files
- [x] **CLI, batch, MCP**: 67 commands (adds `select`, `seam`, `turntable`), new batch steps `select`, `seam`, `uv_sets`, `turntable` and extended `unwrap`, `uv`, `bake`, `render`; MCP **88 tools** (adds `lasso_select`, `selection_info`, `paint_seams`, `clear_seams`, `seams_info`, `uv_sets`, `activate_uv_set`, `remove_uv_set`, `render_turntable`; `unwrap_uv`, `uv_info`, `bake_maps`, `render_viewport` extended); server version `1.7.0`
- [x] **Tests**: new `tests/v17.rs` in core, mesh, CLI, MCP and the editor (19 new tests); 249 tests pass, 1 ignored, 0 failed (core 92, mesh 52 + 1 ignored, render 5, CLI 36, MCP 28, editor 36); fmt and clippy with `-D warnings` pass; the Xvfb windowed smoke test runs in CI
- [x] **Measured pass**: `scripts/bench-v17.sh` runs every measured operation 3 times on the named VM (select, seams and UV sets, cage bake, multi-scale and selective bakes, turntable); tables in [PERFORMANCE.md](PERFORMANCE.md)
- [x] **Showcase**: `scripts/build-v17-showcase.sh` produced the v1.7.0 files in `examples/renders/v17-*` and `assets/showcase/` (cage maps against the field resample, multi-scale and selective maps, seam/cage and selection overlays, turntable frame and GIF, and 1440 x 900 dark and light editor screenshots of the UV, Export and Paint panels)
- [x] **Docs**: README, ROADMAP, CHANGELOG, SPEC (format v10), PERFORMANCE, BAKING, BRUSHES, CLI, MCP, DECISIONS (D-92 to D-98) and `docs/releases/v1.7.0.md`
- [x] **Release v1.7.0** with annotated tag, 9 assets, verified hashes and release notes

Not done in v1.7.0 (stated plainly):

- **Cage bake is one ray per texel along the low-poly normal.** It is not an offset-surface projection: strongly curved or concave low regions can miss or hit a far part of the high level (misses show up in `coverage` and stay uncovered apart from padding). A separate high OBJ mesh supports the normal map only; AO and curvature need a higher multires level volume. Envelope is limited to 0..=2 world units.
- **UVs are still not hand-editable and there is no UDIM.** Seams are paint strokes snapped to whole mesh edges; there is no per-edge picking, island move/rotate/scale or packing control, and each UV set is still tied to the mesh it was built for. Unwrap stays LSCM with dihedral plus painted seams.
- **Lasso selection is plane-projected and per-cell.** The loop is projected onto its Newell plane onto the 8 x 8 x 8-cell band; it does not follow the surface or select fractional cells; mask copies keep only the surface cube; the editor Select view is per-vertex at the nearest grid cell, not a per-pixel mask. Selective AO still lets the selected region be occluded by the unselected surface.
- **Multi-scale maps are wider-radius local estimates, not multi-bounce AO.** No cone-traced AO, denoising, tiling or 32-bit float EXR; `all` UV bakes now write 8 maps.
- **Turntable is a fixed-camera spin with a 256-colour GIF.** No camera orbit, easing, captions, depth of field, video container or per-frame GIF palette; delay is whole centiseconds.
- **Still unverified on the build VM:** live windowed interaction (only headless egui pointer frames and headless screenshots), native file dialogs on a real desktop, hardware GPU timings and the macOS/Windows binaries. Software rendering used llvmpipe (LLVM 20.1.2).
- **Carried over from v1.6.0:** clip-curve Stroke mode cuts a swath on one fitted plane, not the whole solid; bake_deformers is a grid resample; shell extraction copies attributes on the band of the active level only; the thickness check is a sampled directional estimate; adaptive remesh density; voxel-blocky split cut; level-local linear layers; loop-guided retopology as triangle pairing, not a quad layout; hosted Stability provider mock-tested only; prompt grammar curated; image blockout single-view; lazy mouse is path smoothing only; radial symmetry is around Y only and capped at 32.

## v1.8.0: hand UV editing and UDIM, offset-shell cage projection, cone AO and 32-bit float EXR, orbit turntable and WebP (done)

Closes the two v1.7.0 cage limits (no per-vertex bake margin and the single cage envelope) and the hand UV editing, cone AO / EXR and orbit turntable rows of "Later ideas". Results are in [PERFORMANCE.md](PERFORMANCE.md), the [CHANGELOG](CHANGELOG.md) and decision records D-99 to D-108; baking details are in [BAKING.md](BAKING.md). `.gouge` moves to **format version 11**.

- [x] **Hand UV editing**: per-edge seam picking by ray or orthographic view (`pick_seam_edge`, `pick_seam_edge_in_view`, editor **Pick edge**, CLI `seam --pick` / `seam --view`, MCP `pick_seam_edge`); island detection (`ensure_tri_island`, `tri_island_valid`, `island_triangles`) and island move/rotate/scale around the bbox centre with UV grid snapping (`edit_island`, CLI `uv --move/--rotate/--scale --snap`, MCP `edit_island`, editor **Islands** section); undoable through `replace_active_uv_layout` and saved in the document
- [x] **Packing controls**: `repack_uv` with a margin in atlas pixels, rotate-to-fit and a reported fill ratio (`UvPackStats.fill_ratio`), `UvOptions.rotate_to_fit` for unwrap; CLI `uv --pack --margin-px [--no-rotate]`, `unwrap --no-rotate`, MCP `pack_uv`, `unwrap_uv.rotate_to_fit`, editor **Packing** section and **Rotate to fit**
- [x] **UDIM tiles**: up to 100 tiles per UV set (1001 to 1100), tile index stored per island (island UVs tile-local), selectable active tile (`active_tile`), undoable `set_island_tile` / `activate_uv_tile`; UV and cage bakes write per-tile files `{map}_{udim}.*`, OBJ export writes global UDIM UVs; CLI `uv --tile/--activate-tile`, MCP `set_island_tile` / `activate_uv_tile`, editor **UDIM tiles** section and active-tile UV canvas
- [x] **Offset-surface cage projection**: `CageMode::{Ray, Offset}` with Cage ray as the default so v1.7.0 output is unchanged; offset shell at `(envelope + margin).max(0)` outer and `margin - envelope` inner, rays in a cone, per-vertex bake margin -0.5..=0.5 and nearest-low-point-hit-wins; **per-map coverage** (`MapCoverage`, `map_coverage`) for every UV and cage bake; CLI/MCP `--cage-mode`, `--margin`, `--cage-rays`, `--cage-cone`, editor **Projection** row and per-file coverage
- [x] **Cone-traced AO with denoise and 32-bit float EXR**: `ao_cone`, `ao_samples` (1..=256), `ao_cone_deg` (0..=90), `ao_denoise` (0..=4 passes, only when cone AO is on); `BakeFormat::Exr32` with `encode_exr_f32` / `decode_exr_f32` (uncompressed 32-bit float OpenEXR, single channel or B, G, R) for AO and curvature; CLI, MCP, batch and editor controls
- [x] **Camera-orbit turntable, per-frame GIF palettes and animated WebP**: `render_orbit_frames` (camera moves, mesh static; start/end azimuth, elevation, radius), `encode_gif_with(..., per_frame_palette)` and pure-Rust `encode_webp_anim`; every turntable export also writes `turntable.webp`; CLI `turntable --path/--end/--elevation/--radius/--gif-palette`, MCP and batch fields, editor **Path**, **GIF** and orbit **End / Elev / Rad** controls
- [x] **Full quality UI**: new UV tab **Islands**, **Packing** and **UDIM tiles** sections, **Pick edge**, **Rotate to fit** and active-tile UV canvas; Export tab **Projection** row, Margin, Rays, Cone, Cone AO / Samples / Cone / Denoise, **EXR 32**, per-file coverage, turntable **Path**, **GIF** and orbit fields; every new control inside the 900 px fold at 1440 x 900 in both Primer themes, Octicons only, real tooltips; dark and light screenshots of every changed panel
- [x] **`.gouge` format version 11**: `active_tile`, `rotate_to_fit` and island `tile` in the UV header, `triangles` u32 island map per UV set in the payload; v1 to v10 files open with defaults (tile 0, active tile 0, rotate-to-fit true, derived island map) and rewrite as v11; older Gouge cannot open v11 files
- [x] **CLI, batch, MCP**: 67 commands (same count; new flags on `uv`, `seam`, `unwrap`, `bake`, `turntable`), new batch step `uv` (show/islands, edit, pack, tile, activate_tile) and new fields on `unwrap`, `seam`, `bake`, `turntable` and `export`; MCP **94 tools** (adds `pick_seam_edge`, `list_uv_islands`, `edit_island`, `pack_uv`, `set_island_tile`, `activate_uv_tile`; `unwrap_uv`, `uv_info`, `bake_maps`, `render_turntable` extended); server version `1.8.0`
- [x] **Tests**: new `crates/gouge-core/tests/imageio.rs` (2) and `tests/media.rs` (5, 1 ignored), `crates/gouge-mesh/tests/uv_edit.rs` (7) and `tests/bake18.rs` (4), `crates/gouge-render/tests/media.rs` (2), `crates/gouge-cli/tests/v18.rs` (7), `crates/gouge-mcp/tests/v18.rs` (3) and `crates/gouge-app/tests/v18.rs` (4) covering every new path; format-version assertions moved to 11, MCP tool count to 94; 282 tests pass, 2 ignored, 0 failed (core 98 + 1 ignored, mesh 63 + 1 ignored, render 7, CLI 43, MCP 31, editor 40); fmt and clippy with `-D warnings` pass; the Xvfb windowed smoke test runs in CI
- [x] **Measured pass**: `scripts/bench-v18.sh` runs every measured operation 3 times on the named VM (hand UV edits, pack, UDIM bake, cage ray against offset with positive and negative margins, cone AO sample counts with and without denoise, EXR formats, spin against orbit and GIF palette against WebP); tables in [PERFORMANCE.md](PERFORMANCE.md)
- [x] **Showcase**: `scripts/build-v18-showcase.sh` produced the v1.8.0 files in `examples/renders/v18-*` and `assets/showcase/` (UDIM bake maps, ray against offset-shell AO with positive and negative margins, EXR 32 files, baseline against cone AO with and without denoise, orbit frames with per-frame GIF and WebP, and 1440 x 900 dark and light editor screenshots of the UV and Export panels)
- [x] **Docs**: README, ROADMAP, CHANGELOG, SPEC (format v11), PERFORMANCE, BAKING, CLI, MCP, DECISIONS (D-99 to D-108) and `docs/releases/v1.8.0.md`
- [x] **Release v1.8.0** with annotated tag, 9 assets, verified hashes and release notes

Not done in v1.8.0 (stated plainly):

- **Offset-shell cage projection is still a local, cone-sampled ray projection.** The shell is the low mesh pushed out along vertex normals by `envelope + margin` and pulled in to `margin - envelope`; it is not an editable cage mesh and has no smoothing or shrinkwrap. Rays inside the cone pick the nearest low point hit in the shell, so deep undercuts or shells that self-intersect can still miss (missed texels stay uncovered and show in per-map coverage). The per-vertex bake margin is one global value (-0.5..=0.5 world units), not painted per vertex. A separate high OBJ mesh still supports the normal map only; AO and curvature need a higher multires level volume.
- **Voxel grid limit on island count (still open, accepted in v1.7.0).** Unwrap still builds charts with LSCM from dihedral and painted seams; on the res-48 head with 778 painted seams it still produces 448 islands. Packing handles them, but there is no chart merging or hand stitch tool.
- **Cone AO is a local cone estimator, not path-traced or multi-bounce AO.** `ao_samples` rays inside the cone around the normal are tested against the sparse field; the denoise pass is a fixed 3 x 3 4/2/1 weighted blur over covered pixels, not a bilateral or temporal filter. Cone AO only affects the AO map; cavity, curvature and wide maps are unchanged local Laplacian / horizon estimates.
- **32-bit float EXR is uncompressed and single- or three-channel.** AO and curvature are written unclamped as float; the writer does not use compression, tiles, mipmaps or alpha, so files are larger than compressed EXR. PNG/EXR maps are not read back into Gouge as a texture.
- **UDIM is per-island tiling, not a multi-tile atlas editor.** Island UVs stay tile-local inside `[0,1]^2`; an island cannot span two tiles; there are up to 100 tiles (1001 to 1100) per UV set; there is no per-tile resolution, no cross-tile packing and no tile-aware viewport preview beyond the active tile in the UV canvas.
- **Turntable orbit moves the camera around a static mesh.** There is no easing, keyframe animation, depth of field, captions or video container. Per-frame GIF palettes increase file size and are opt-in (global palette is the default); the hand-rolled WebP uses VP8L lossless literal frames without LZ77, transforms or a colour cache, so its files are valid and pixel-exact but larger than libwebp output. Delay stays in whole centiseconds for GIF and whole milliseconds for WebP.
- **Still unverified on the build VM:** live windowed interaction (only headless egui pointer frames and headless screenshots), native file dialogs on a real desktop, hardware GPU timings and the macOS/Windows binaries. Software rendering used llvmpipe (LLVM 20.1.2).
- **Carried over from v1.7.0:** the lasso is plane-projected and per-cell; selective AO still lets the selected region be occluded by the unselected surface; clip-curve Stroke mode cuts a swath on one fitted plane; bake_deformers is a grid resample; shell extraction copies attributes on the band of the active level only; the thickness check is a sampled directional estimate; adaptive remesh density; voxel-blocky split cut; level-local linear layers; loop-guided retopology as triangle pairing, not a quad layout; hosted Stability provider mock-tested only; prompt grammar curated; image blockout single-view; lazy mouse is path smoothing only; radial symmetry is around Y only and capped at 32.

## v1.9.0: chart merging and stitching, painted margins, editable cage mesh, bilateral AO and compressed EXR, LZ77 WebP, multi-tile atlas (done)

Closes the 448-island limit workaround, the remaining v1.8.0 cage limits, and the bilateral/EXR and WebP rows of "Later ideas". Results are in [PERFORMANCE.md](PERFORMANCE.md), the [CHANGELOG](CHANGELOG.md) and decision records D-109 to D-116; baking details are in [BAKING.md](BAKING.md). `.gouge` moves to **format version 12**.

- [x] **Chart merging and hand stitching**: `merge_islands` along a shared mesh seam edge, `stitch_edges` on two picked edges with an orientation-preserving similarity fit, `IslandMergeResult` with before/after island counts, `UV_ISLAND_LIMIT = 448` shown in the UV panel and reported in JSON; undoable and saved; CLI `uv-merge`, `uv-stitch`, batch `uv` merge/stitch, MCP `merge_uv_islands`, `stitch_uv_edges`, editor chart count / limit, two-island Merge and Stitch pick tool
- [x] **Painted per-vertex bake margins**: `vertex_margin` on `CageBakeOptions` (NaN = unpainted, fallback `margin`), interpolated per texel and honoured by the offset-shell bounds and all cone rays; doc paint/erase/clear/info as undoable saved state; CLI `margin`, batch `margin`, MCP `paint_margin` / `clear_margin` / `margin_info`, editor **Bake margin** brush rows and viewport brush
- [x] **Editable cage mesh**: `CageMode::Mesh`, `cage_mesh` on the bake options, `auto_cage`, `cage_push`, `cage_smooth` (Laplacian), `cage_inflate` / deflate, `cage_valid`; doc set/clear/info undoable and saved; auto offset shell stays as its own labelled option; coverage per map for every mode; CLI `cage`, batch `cage`, MCP `cage_push` / `cage_smooth` / `cage_inflate` / `cage_reset` / `cage_info`, editor **Projection** row, Push / Smooth / Inflate / Deflate / Reset and cage wire preview
- [x] **Bilateral AO denoise and cone AO presets**: `AoDenoiseMode::{Blur, Bilateral}` (5 x 5 range-weighted, default Bilateral), `DEFAULT_AO_SAMPLES = 32` with `AoQualityPreset::{Default 32, Quality 64, High 128}`; the measured gain from 64 over 32 was small (AO mean 158.01 to 158.01, roughness 7.97 to 7.96), stated plainly in the docs; CLI/MCP/batch fields and editor selectors
- [x] **Compressed and tiled 32-bit float EXR**: `ExrCompression::{None, Zip, Zips}`, `ExrWriteOptions { compression, tiles }`, `encode_exr_f32_with`, `decode_exr_f32`; 512 px ao+curvature 2,114,090 B uncompressed to 827,292 B ZIP (-60.9%), ZIPS 941,350 B, ZIP tile 64 839,044 B; validated with OpenEXR 3.5.5; CLI/MCP/batch fields and editor EXR row
- [x] **Real LZ77 WebP encoder**: LZ77 backward references with lazy matching, 256-entry colour cache, subtract-green and predictor transforms (16 x 16 tiles); measured 2.50x to 2.89x GIF at equal frames (12-frame 256 px spin 2.62x), under the 3x target; pixel-exact tests against Pillow
- [x] **Multi-tile atlas editing**: global UDIM corner UVs, `UvIsland.tiles` and spanning islands, `cross_tile` packing over the used tile-grid rectangle, per-tile resolution (`tile_res`, `res_for_tile`) honoured by baking and per-tile file export; CLI/MCP/batch fields and editor Cross checkbox, Tile res row and spanning-aware active-tile UV canvas
- [x] **Full quality UI**: new controls inside the 900 px fold at 1440 x 900 in both Primer themes, Octicons only, real tooltips; dark and light screenshots `examples/renders/v19-{uv,bake,cage}-{dark,light}.png`
- [x] **`.gouge` format version 12**: global UVs, per-island `tiles`, cage vertices and painted margins in the payload; v1 to v11 files open (tile-local UVs shifted to global, `tiles = [tile]`, no cage or margins) and rewrite as v12
- [x] **CLI, batch, MCP**: 71 commands (adds `uv-merge`, `uv-stitch`, `margin`, `cage`), batch steps `margin`, `cage`, `uv` merge/stitch and `pack.cross_tile`; MCP **104 tools**; server version `1.9.0`
- [x] **Tests**: new `crates/gouge-core/tests/exr19.rs` (6) and `tests/webp.rs` (5), `crates/gouge-mesh/tests/bake19.rs` (4), `crates/gouge-cli/tests/v19.rs` (6), `crates/gouge-mcp/tests/v19.rs` (4), `crates/gouge-app/tests/v19.rs` (3); format-version assertions moved to 12; all tests pass; fmt and clippy with `-D warnings` pass; Xvfb windowed smoke runs in CI
- [x] **Measured pass**: `scripts/bench-v19.sh` runs every measured operation 3 times on the named VM (merge/stitch, cross-tile pack, per-tile res bake, margin paint/erase, cage ops and three cage bake modes, AO presets and blur vs bilateral, EXR compression/tiles, WebP against GIF); tables in [PERFORMANCE.md](PERFORMANCE.md)
- [x] **Showcase**: `scripts/build-v19-showcase.sh` produced 23 v1.9.0 files in `examples/renders/v19-*` and `assets/showcase/` (cross-tile per-tile-res bakes, painted-margin and cage-mesh maps, uncompressed against ZIP-tiled EXR, blur against bilateral AO, WebP against GIF, and 1440 x 900 dark and light editor screenshots of the UV, Bake and Cage panels)
- [x] **Docs**: README, ROADMAP, CHANGELOG, SPEC (format v12), PERFORMANCE, BAKING, CLI, MCP, DECISIONS (D-109 to D-116) and `docs/releases/v1.9.0.md`
- [x] **Release v1.9.0** with annotated tag, 9 assets, verified hashes and release notes

Not done in v1.9.0 (stated plainly):

- **Chart merge only joins islands that share a 3D mesh edge**; other pairs need two picked edges for stitching, the similarity fit cannot mirror a chart and rejects transforms outside the 10 x 10 UV grid, and merged charts are not re-solved for lower distortion.
- **Cross-tile packing is a shelf pack over the used tile-grid rectangle**, not a global atlas optimiser; it can leave unused tile space and per-tile packing leaves spanning islands unchanged.
- **The cage mesh has the low mesh topology** (one position per low vertex) with normal-direction push, Laplacian smooth and inflate/deflate; there is no shrinkwrap, snapping to high features, or topology change. Cage rays still use the low normal cone and nearest-hit rule, so deep undercuts can miss.
- **Bilateral denoise is a fixed 5 x 5 filter** over covered pixels and only runs with cone AO; AO stays a local cone estimate, not path traced.
- **EXR has no mipmaps, alpha or multi-level files**; ZIP/ZIPS/tiled files are validated with the OpenEXR 3.5.5 Python module bit-exact, not opened inside Blender or Nuke on this VM.
- **WebP stays lossless VP8L** (no lossy VP8, no animation optimiser beyond LZ77/cache/transforms): 2.50x to 2.89x GIF, below the 3x target but still larger than GIF.
- **Unwrap remains automatic LSCM** with dihedral and seam cuts; the 448-island limit still applies and the user reduces the count by merging or stitching.
- **Still unverified on the build VM:** live windowed interaction (only headless egui pointer frames and headless screenshots), native file dialogs on a real desktop, hardware GPU timings and the macOS/Windows binaries. Software rendering used llvmpipe (LLVM 20.1.2).


## v1.10.0: lossy WebP (VP8), distortion re-solve after merge and stitch, strong cross-tile packer, mirrored-island bake reuse, per-material bake names (done)

Closes the lossy WebP row of "Later ideas" and the v1.9.0 "merged charts are not re-solved", "cross-tile packing is a shelf pack", "WebP stays lossless", "no mirrored bake reuse" and "no per-material names" gaps. Results are in [PERFORMANCE.md](PERFORMANCE.md), the [CHANGELOG](CHANGELOG.md) and decision records D-117 to D-124; baking details are in [BAKING.md](BAKING.md). `.gouge` stays **format version 12** (no format change).

- [x] **Lossy WebP (VP8) next to lossless**: pure-Rust intra-only keyframe VP8 encoder (`crates/gouge-core/src/vp8.rs`), `encode_webp_anim_lossy(width, height, frames, delay_ms, quality)`, `WEBP_QUALITY_MIN = 50`, `WEBP_QUALITY_MAX = 95`, `WebpPreset::{Small 50, Web 75, Quality 90}`, `webp_preset`; lossless stays the default; CLI `turntable --webp-lossy --webp-quality --webp-preset --webp-report` (GIF, lossless and lossy bytes at all three presets in one run), batch/MCP fields, editor Lossy checkbox + 50 to 95 slider + Small/Web/Quality buttons + report rows
- [x] **Distortion report and automatic re-solve after merge and stitch**: `measure_uv_distortion` (per-island and total angle/area), `resolve_uv_island` (LSCM + orientation-preserving Procrustes fit inside the 10 x 10 grid), `merge_islands_resolved` / `stitch_edges_resolved` with `ResolveStats` before/after numbers; v1.9.0 signatures unchanged; solve accepted only when the island's combined angle + area distortion does not get worse; 448-island limit kept and guarded; CLI `uv-resolve`, `uv-merge` / `uv-stitch --no-resolve`, JSON `auto_resolve` / `resolve`; MCP `auto_resolve` / `no_resolve` and `uv_info.distortion`; editor Distortion panel, Auto toggle, before/after rows and undoable Revert
- [x] **Strong cross-tile packer**: `strong_pack_uv` with `StrongPackOptions { margin_px, rotate_to_fit, tile_count (0/2/4/8), weights }`, MaxRects over five orderings, binary-searched uniform scale, tile layouts 2 -> 2 x 1, 4 -> 2 x 2, 8 -> 4 x 2; `PackCost { fill_ratio, distortion, seam_length, seam_ratio, total, weights }` on `UvPackStats.cost`; v1.9.0 shelf `repack_uv` unchanged; CLI `uv --pack --strong --tiles`, batch/MCP fields, editor Shelf/Strong toggle, Tiles 1/2/4/8 and cost rows
- [x] **Mirrored-island bake reuse**: `detect_mirror_pairs` (3D mirror across X/Y/Z + UV mirror in U or V, same single tile), `UvBakeOptions.mirror_reuse` (default true), `UvBakeResult.mirror` (`MirrorReuseStats`); source baked once, target sampled bilinearly at the mirrored barycentric point; tangent normals flip X for U / Y for V, object normals flip the world axis, other maps copied; CLI `bake --no-mirror-reuse`, batch/MCP fields, editor Mirror checkbox and report row
- [x] **Per-material bake output naming**: `material_slug`, `UvBakeOptions.material` and `CageBakeOptions.material`, `{map}_{slug}_{udim}.{ext}` including `_1001` for single-tile layouts (PNG16 `..._16.png`), v1.9.0 names kept when `None`; CLI `bake --material`, batch `material` / `material_name`, MCP `bake_maps.material`, editor Material names toggle and field
- [x] **Full quality UI**: Export tab WebP Lossy controls and bytes report, UV tab Distortion / Re-solve / Revert and Packing Shelf/Strong + Tiles + cost, Export bake panel Mirror checkbox, Material names toggle and field and mirror report row, all inside the 900 px fold at 1440 x 900; Primer tokens in light and dark, Octicons only, real tooltips; screenshots in both themes
- [x] **CLI, batch, MCP**: 72 commands (adds `uv-resolve`; new flags `turntable --webp-lossy --webp-quality --webp-preset --webp-report`, `uv --pack --strong --tiles`, `bake --material --no-mirror-reuse`, `uv-merge`/`uv-stitch --no-resolve`), batch `turntable` `webp_lossy`/`webp_quality`/`webp_preset`/`webp_report`, `uv` merge/stitch `auto_resolve`/`resolve`/`no_resolve` and pack `strong`/`tiles`/`weights`, bake `material`/`material_name` and UV bake `mirror_reuse`/`no_mirror_reuse`; MCP 104 tools (fields and returns extended on `pack_uv`, `merge_uv_islands`, `stitch_uv_edges`, `render_turntable`, `bake_maps`, `uv_info`), server version `1.10.0`
- [x] **Tests**: new `crates/gouge-core/tests/v110.rs` (3) and `crates/gouge-mesh/tests/v110.rs` (7, including the 448 guard, strong packing at 0/2/4/8 tiles, mirror detection and bake MAE against a direct bake, and material naming for UV and cage bakes); 321 tests pass, 2 ignored, 0 failed; `cargo fmt --all -- --check` and `cargo clippy --workspace --all-targets --locked -- -D warnings` pass
- [x] **Measured pass**: `scripts/bench-v110.sh all` measured WebP GIF/lossless/lossy at Small/Web/Quality in one run, distortion before/after merge and stitch, strong packing against the v1.9 shelf packer on the same mesh at 2/4/8 tiles, mirrored bake reuse time saved and quality loss, and material naming on the named VM; tables in [PERFORMANCE.md](PERFORMANCE.md)
- [x] **Showcase**: `scripts/build-v110-showcase.sh` produced the v1.10.0 files in `examples/renders/v110-*` and `assets/showcase/` (6 editor screenshots in dark and light, 4 material-named PNG bakes, GIF, lossless WebP and the three lossy preset WebP files; 15 files)
- [x] **Docs**: README, ROADMAP, CHANGELOG, SPEC (format v12 unchanged), PERFORMANCE, BAKING, CLI, MCP, DECISIONS (D-117 to D-124) and `docs/releases/v1.10.0.md`
- [x] **Release v1.10.0** with annotated tag, 9 assets, verified hashes and release notes

Not done in v1.10.0 (stated plainly):

- **Lossy WebP is an intra-only VP8 keyframe encoder** (no B_PRED, no loop filter, no inter-frame prediction, default libvpx coefficient probabilities, no alpha): larger than libvpx at a given quality, validated by Pillow decode and MAE against the rendered frames, not by a PSNR/SSIM sweep. Lossless stays the default and is still 2.62x to 2.74x GIF.
- **Auto re-solve only re-flattens disk charts with LSCM** and fits them back; closed or non-disk charts skip it and the acceptance rule is the island's combined angle + area distortion, so one of the two can rise as measured on the stitch (angle 0.0194 -> 0.0620 while area 0.1880 -> 0.0932). Revert restores the pre-merge/stitch layout, not per-island history.
- **Strong packing is about 3x slower than the shelf packer** (103.8 to 111.2 ms against 33.5 to 36.8 ms on the res-48 head) and the seam weight is small at 2 px margins; shelf packing stays the default and `tiles = 0` keeps the tiles already used.
- **Mirror reuse is pair-based and same-tile only**, in UV-space bakes only; it relies on the normal flip following the UV mirror direction and accepts the small bilinear resampling loss (normal MAE 0.00274, AO 0.00557). Auto-unwrapped demo shapes usually have no exact mirrored pair.
- **Material slug is ASCII-only in effect** (lowercase letters, digits and `-`; other character runs become `_`; fallback `material`); single-tile material names always use `_1001`.
- **Still unverified on the build VM:** live windowed interaction (only headless egui pointer frames and headless screenshots), native file dialogs on a real desktop, hardware GPU timings and the macOS/Windows binaries. Software rendering used llvmpipe (LLVM 20.1.2).

## Later ideas (not scheduled)

- Hair and fiber brushes, cloth simulation brushes
- Path-traced or multi-bounce AO, temporal or edge-directed denoise
- Turntable easing and keyframes, video containers (MP4/WebM), an optimised lossy WebP encoder (B_PRED, loop filter, inter-frame)
- Tablet pressure support (wintab/xinput and udev on Linux)



- Hair and fiber brushes, cloth simulation brushes
- Chart merging and hand stitching for the 448-island limit; multi-tile atlas editing and cross-tile packing; painted per-vertex bake margins and an editable cage mesh
- Path-traced or multi-bounce AO, bilateral denoise, compressed and tiled EXR output
- Turntable easing and keyframes, video containers (MP4/WebM), an LZ77/transform WebP encoder
- Tablet pressure support (wintab/xinput and udev on Linux)

## Browser application (planned; not shipped unless checked off)

The native desktop application remains the primary full-capability product. A continuously updated browser version is also a product goal, not merely a marketing page or static demo.

- [ ] Establish a real browser application with its own documented build and deployment pipeline.
- [ ] Keep the browser build continuously updated from approved changes to this repository; use preview deployments for testing and a stable release channel for users.
- [ ] Show the browser app's version/build identifier and make release status clear.
- [ ] Support browser-native project creation, editing, saving, import and export wherever the underlying feature can run safely in a browser.
- [ ] Use WebAssembly and WebGPU where they are supported and appropriate; provide a clear fallback or explain the limitation when a browser lacks a required capability.
- [ ] Keep browser work local-first. Do not make an account, subscription, paid service or cloud storage mandatory.
- [ ] Add browser-specific automated tests and smoke tests, including project round-trips and representative workflows.
- [ ] Track browser support and limitations explicitly. Do not mark a feature complete merely because the desktop implementation exists; verify it in the browser build.
- [ ] Preserve the native desktop application and its existing workflows. Browser limitations must not silently reduce desktop functionality.
- [ ] Do not claim desktop/browser feature parity until each relevant workflow has been tested in both environments.

### Agent instructions

Treat this file as the canonical roadmap for this repository. Update the existing sections and checkboxes in place; do not create a competing roadmap or copy this roadmap into another file. Preserve the current release history, evidence requirements, known limitations and project-specific scope. Never mark work as done without implementation and verification evidence. Browser work is planned until the relevant checkbox is checked with proof. Do not infer that a browser version already exists from this roadmap entry.
