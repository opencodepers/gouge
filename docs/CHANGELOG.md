# Changelog

All notable changes to Gouge are recorded here. The format follows Keep a Changelog and the project uses semantic versioning.

## [0.6.0] - 2026-12-18

AI to base sculpt, offline first. A text prompt, a sketch or an image becomes a coarse base volume (blockout) written into a `.gouge` v4 document as the active subtool, ready for the existing brushes, masks, polypaint and subtools. The offline prompt path is a curated shape grammar (no model weights, no network, no key). The optional hosted provider is off by default and was only tested against a local mock server; no live provider call was made without a key.

### Added

- **Blockout core** (`crates/gouge-core/src/blockout.rs`): `prompt_blockout(prompt, seed, res, smooth)` builds a coarse signed-distance volume from a curated shape grammar of 10 presets plus a deterministic hash-driven fallback grammar. Recognised prompts: `mushroom house`, `dragon skull`, `round vase with handles`, `robot torso`, `stone tower`, `wooden boat`, `old tree`, `chair`, `table lamp`, `small creature` (keywords pick the recipe; unknown prompts get one of six abstract families with hash-driven yaw and proportions). Recipes are smooth unions of ellipsoids, rounded boxes, capsules and tori with smooth subtractions (eye sockets, mouth, vents). Same `(prompt, seed, res, smooth)` is bit-for-bit deterministic; the seed applies a small non-uniform scale so different seeds change proportions. `image_blockout(image, res, depth_scale, smooth, mirror_x)` decodes PNG (8-bit grey/RGB/RGBA), PGM (P2/P5) or BMP (uncompressed 8/24/32-bit) to a mask and depth map, computes a 2D chamfer signed distance, inflates it into a rounded slab whose half-thickness follows depth and the inside rim (`depth_scale` = full thickness as a fraction of the largest image side; largest image dimension maps to 1 world unit), optionally mirrors mask and depth across X = 0, and smooths with the existing Laplacian passes. `tight_solid_bounds` reports geometry bounds from solid grid points. `BlockoutInfo` reports method, preset, blocks, cells, bounds, thickness and memory.
- **Optional hosted provider** (`crates/gouge-core/src/provider.rs`): `provider_blockout` sends a text prompt as a multipart POST to the Stability AI stable-image core endpoint (`https://api.stability.ai/v2beta/stable-image/generate/core`) with `GOUGE_STABILITY_KEY` (read from the environment only; never printed, logged or saved) and decodes the returned PNG through the same image blockout path. `GOUGE_PROVIDER_URL` overrides the endpoint (used by the mock-server test). Clear errors for a missing key, HTTP status errors and network failures; the offline path needs no key and no network. Only text prompts are supported by the hosted path; local image blockout stays offline.
- **CLI**: `gouge blockout <PATH> (--prompt TEXT | --image FILE | --provider stability --prompt TEXT)` with `--seed`, `--res` (default 96), `--smooth` (0 to 4, default 1), `--mirror-x`, `--depth-scale` (default 0.45), `--name`, `--json`. A new path creates a `.gouge` v4 document; an existing path loads it and adds the blockout as a new active subtool (one undo step). JSON reports `method`, `preset`, `bounds_min/max/size`, `active_blocks`, `solid_blocks`, `cells`, `triangles`, `added_subtool`, `blockout_ms`, `extract_ms`, `total_ms`. Batch step `blockout` (`prompt`, `image`, `provider`, `seed`, `res`, `smooth`, `mirror_x`, `depth_scale`, `name`, `out`).
- **MCP**: `blockout` (prompt or image, provider, seed, res, smooth, mirror_x, depth_scale, name, optional `path` for a new document; creates a document when none is open or adds a new active subtool as one undo step) returning stats (`bounds`, `bounds_size`, `active_blocks`, `solid_blocks`, `blocks`, `cells`, `triangles`, `undo_depth`, `blockout_ms`), and `list_blockout_presets` returning the 10 presets and provider contract. 48 tools in total. Refine with the existing `remesh`, `apply_stroke`, `paint_color`, mask and subtool tools.
- **Editor**: a **Blockout** section at the top of the **Subtools** tab (the five-tab layout at 900 px is unchanged; a sixth tab did not fit without overlapping labels, so no tab was added). Fields: prompt, optional image path, seed, resolution, smooth passes, Mirror X, Hosted (Stability) checkbox, **Run blockout** button, preset hint and a result line with bounds, active blocks, cells and triangles. With no document open it starts a new document; with a document open it adds a new active subtool (one undo step). Hosted errors and missing image errors show in the result line and status bar. New headless input test `v06_editor_blockout_controls_and_run_at_900_px` types into the prompt field and clicks Run blockout with real pointer and key events.
- **Tests**: 95 in total (42 core with `tests/v06.rs`, 19 mesh, 8 headless editor input, 15 CLI, 11 MCP). `tests/v06.rs` proves prompt determinism, seed variation, clearly different volumes for the four named prompts (bounds, volume fraction, active blocks, 24 x 24 silhouette IoU under 0.62, unequal field checksums), all 10 presets, fallback prompt difference, PNG/PGM/BMP decode and inflation, X mirror symmetry, smoothing (field change, silhouette kept, lower near-surface gradient), document round trip with one-step subtool undo/redo, and error cases. CLI and MCP tests check the same numbers against the core for the same arguments, batch blockout steps, missing image, bad format, missing key, closed-port network error and a local mock HTTP server (authorization header carried, prompt and seed sent, key never printed or saved). Checked-in fixtures: `examples/blockout/{mushroom.png, arrow.png, tower.pgm, diamond.bmp}` generated by `crates/gouge-core/examples/make_blockout_fixtures.rs`.
- **Showcase** in `examples/renders/` (script `scripts/build-blockout-showcase.sh`): `v06-mushroom-blockout.png` (prompt blockout), `v06-mushroom-refined.png` (same blockout after real draw/inflate/smooth brush strokes and polypaint), `v06-dragon-skull-blockout.png` (a second prompt), `v06-image-mushroom-blockout.png` (image inflation from the checked-in PNG), `v06-image-arrow-mirrored.png` (asymmetric arrow mirrored across X), `v06-editor-blockout.png` (editor Blockout section on the Subtools tab with the refined model).

### Changed

- **Measured on the build VM in this session** (4 vCPU AMD Ryzen 7 3800X, 7.9 GiB RAM, Linux 7.0.0-38-generic x86_64, llvmpipe LLVM 20.1.2 Vulkan Cpu; see [PERFORMANCE.md](PERFORMANCE.md)): at res 96 and one smoothing pass, release binary, three runs each (median, range): `mushroom house` **118.3 ms** (112.0 to 128.1; 72,704 triangles, 971 active + 160 solid blocks); `dragon skull` **168.0 ms** (149.2 to 206.6; 62,356 triangles); `round vase with handles` **87.9 ms** (85.5 to 127.5; 63,884 triangles); `robot torso` **165.8 ms** (145.7 to 174.7; 81,792 triangles); image `mushroom.png` 64 x 64 **28.7 ms** (28.5 to 29.9; 26,220 triangles, 392 + 28 blocks). Mesh extraction adds 8 to 30 ms. Editor screenshot on the Blockout section with the refined mushroom: 592,333 PNG bytes (1440 x 900); the showcase renders took about 209 ms per 1200 x 1200 render on llvmpipe.
- Version bumped to `0.6.0` in the workspace, Cargo.lock, CLI, MCP server and editor. `.gouge` format stays at version 4 (no format change).
- Added workspace dependencies: `png 0.17` in `gouge-core` (already used by the app) and `ureq 2` with rustls (`tls` feature) for the optional hosted provider.

### Known limitations

- **Hosted provider is not verified against the live Stability AI service.** No key was available on the build VM. The request format (multipart POST to the v2beta stable-image core endpoint with Bearer key, `prompt`, `output_format=png`, `aspect_ratio=1:1`, `seed`), response decoding, missing-key error, network error and header/body/no-leak behaviour were tested against a local mock HTTP server only. A live call may need a different endpoint or parameter set if Stability changes its API.
- **The prompt grammar is curated, not a trained model.** It recognises keywords for 10 presets and falls back to six abstract forms; it does not understand arbitrary language and makes coarse seams-free blobs, not detailed or rigged meshes. Results are smooth unions of primitives; small features below about two voxels at the chosen resolution disappear.
- **Image blockout quality limits.** Silhouette inflation is a rounded slab with thickness scaled by image contrast, not a true multi-view reconstruction; it works on a single image with a clear foreground (alpha or difference from the border tone). Sharp concavities, thin islands and holes are smoothed by thresholding and chamfer distance; `smooth` passes shrink thin features. Depth is a heuristic (grey-level contrast), not metric depth.
- **Image formats.** PNG (8-bit grey, grey+alpha, RGB, RGBA), PGM (P2/P5, 8/16-bit) and uncompressed BMP (8-bit palette, 24/32-bit BI_RGB). Indexed/RLE BMP, 16-bit PNG and other formats are rejected with a clear error.
- **Editor:** Blockout is in the Subtools tab; there is no separate tab. The hosted checkbox is a real control but a live hosted call from the editor was not made (no key).
- **Unchanged v0.5.0 limits:** morph targets not built; split by polygroup still slow (57.99 s at res 192) and blocky; insert join remesh drops masks/polygroups/colour/higher levels and takes 4.7 to 7.5 s on dense levels; low-level multires propagation remains slow; retopology is quad-dominant without explicit edge loops; adaptive remesh density, per-subtool material in merged renders, hardware GPU timings, live windowed desktop interaction and macOS/Windows binaries on the VM remain unverified.

## [0.5.0] - 2026-12-18

Paint and masks. Surfaces carry polypaint and the viewport renders colour: clay, painted, mask overlay and polygroup views. The mask can be built from concave cavity curvature, insert mesh joins a starter shape or OBJ into the active level, and the editor inspector is split into tabs. The `.gouge` format is now version 4; version 1, 2 and 3 files still open. Layer-like morph targets are **not** built in this release.

### Added

- **Polypaint** (`gouge-core/src/paint.rs`): `Volume.color` stores sparse RGB blocks (729 samples x 3 bytes per 8 x 8 x 8 cell block, 2,187 bytes), per level. `paint_color(points, radius, color, strength)` blends surface cells along snapped points with the falloff; the mask weakens the blend and X symmetry mirrors. `fill_color`, `fill_group_color(group, color)`, `clear_color`, `color_info`, `pick_color(point)`. All undoable and saved. Unpainted cells keep the plain material base; pure black reads as unpainted.
- **View colour** (`gouge-mesh`): the extracted `Mesh` carries optional `colors`, `masks` and `groups` (only when those blocks exist). `view_colors(&mesh, mode)` and `VIEW_MODES = ["clay", "painted", "mask", "polygroup"]`; the mask overlay blends toward blue (0.16, 0.42, 0.95); polygroups use an 8-colour palette. `gouge-render` adds a vertex colour attribute and uses it as albedo when present. `render --view`, `render_viewport` `view` and the editor view switch use it.
- **Export colour**: OBJ writes `v x y z r g b` and PLY writes vertex colours when the mesh has colour; STL has no colour (documented). Decimation averages colours on collapse and keeps the maximum mask. Retopology samples the source colour at its output vertices.
- **Masks**: `mask_by_cavity(threshold, invert)` masks surface cells where the discrete-Laplacian cavity curvature exceeds the threshold (inverse world units, default 1.0); `grow_mask` rewritten with a local block map (79 to 117 ms per step on the res-256 sphere, against 550.5 ms in v0.4.0). Masked cells are skipped by sculpt, colour and fill brushes.
- **Insert mesh**: `insert_volume` builds a starter shape (now also `cylinder`, `cone`, `torus`) or a voxelized OBJ on the active grid and min-unions it into the active level with world position, size of the largest dimension, XYZ Euler rotation in degrees and optional X mirror. `remesh_join` resamples at the same resolution with projection as a second undo step. Exposed as `insert-mesh` (CLI), `insert_mesh` (MCP) and the Insert mesh panel (editor).
- **`.gouge` format version 4**: each level adds `colors` block coordinates and an RGB payload; old versions 1, 2 and 3 open and rewrite as v4; unsupported versions are rejected.
- **CLI**: `paint`, `paint-fill` (`--group`), `paint-clear`, `pick-color`, `mask-cavity` (`--threshold`, `--invert`), `insert-mesh` (`--shape`/`--file`, `--at`, `--size`, `--rotation`, `--mirror-x`, `--no-remesh`), `render --view`; batch steps `paint`, `paint_fill`, `paint_group`, `paint_clear`, `pick_color`, `mask_cavity`, `mask_cavity_inv`, `insert_mesh` and `view` on render; `info` adds paint and colour block info; negative coordinates accepted for all coordinate flags.
- **MCP**: 7 new tools (`paint_color`, `fill_color`, `fill_group_color`, `clear_color`, `pick_color`, `mask_by_cavity`, `insert_mesh`; 46 in total), `view` on `render_viewport` (result adds `view` and `vertex_color`), `color` in `export_mesh`, paint info in `sculpt_info`, server version `0.5.0`.
- **Editor**: inspector tabs **Sculpt, Paint, Topology, Subtools, Export** (fixes the below-fold layout at 900 px); view switch (Clay, Painted, Mask, Groups); colour palette, hex field, Pick, Colour brush drag, Fill, Fill group, Clear paint, Painted cells and colour block readout; Mask cavity with threshold; Insert mesh panel; `--view MODE` and `--tab NAME` startup flags for windowed and screenshot modes; new headless input test `v05_editor_paint_mask_insert_and_tabs_at_900_px`. Meridian look unchanged.
- **Tests**: 82 in total (34 core with `tests/v05.rs`, 19 mesh with `tests/v05.rs`, 7 headless editor input, 12 CLI, 10 MCP), including save/load round trips of colour and masks, export colour checks and CLI/MCP parity.
- **Showcase**: `assets/showcase/polypaint-head.png`, `mask-overlay.png`, `polygroups.png`, `insert-mesh.png` and a retaken `editor.png` in painted view on the Paint tab.

### Changed

- **Measured on the build VM in this session** (4 vCPU AMD Ryzen 7 3800X, 7.9 GiB RAM, Linux 7.0.0-38-generic x86_64, llvmpipe LLVM 20.1.2 Vulkan Cpu; see [PERFORMANCE.md](PERFORMANCE.md); earlier releases were measured on 2-vCPU sessions and on this same 4-vCPU VM): mask grow 1 step **79 to 117 ms** (v0.4.0: 550.5 ms); split by polygroup **57.99 s** (v0.4.0: 84.30 s) at res 192; remesh 600 to 800 v/unit **3.41 s** (v0.4.0: 4.10 s); quickstart blob 128 **63.4 ms** (v0.4.0: 131.6 ms; includes new blob 128 and info); editor screenshot in painted view on the Paint tab **607.5 ms**.
- **Polypaint costs on the res-256 stone head** (750,576 triangles, 9,214 blocks): a 4-point colour stroke radius 0.13 painted 284,680 cells in 370 blocks (28.3 ms); a 2-point stroke radius 0.10 painted 75,189 cells in 153 blocks (5.7 ms); filling the whole head 4,717,568 cells in 9,214 blocks (47.6 ms); filling a polygroup 95,672 cells (4.5 ms); clearing 446 colour blocks (2.0 ms). A painted head saved 28,176,613 bytes (unpainted 20,473,313 bytes), loaded in 49.2 ms and extracted in 235.2 ms.
- **View renders** at 1200 x 1200 supersample 2 on the stone head: clay 282 to 449 ms, painted 312 to 380 ms, mask 290 to 403 ms, polygroup 303 to 439 ms; extraction 210 to 323 ms.
- **Cavity mask** at threshold 1.0: sphere 351,630 protected cells; stone head 644,166 protected cells in 6,614 blocks, 365 to 437 ms.
- **Insert mesh** on a res-192 sphere (346,956 triangles): cylinder with remesh join 4,706.2 ms -> 493,248 triangles; without remesh 469.6 ms -> 385,732 triangles; cone with X mirror and no remesh 450.8 ms -> 520,140 triangles; OBJ cube with remesh join 7,453.8 ms -> 695,216 triangles.
- **Split by polygroup** was made 1.45 times faster (parallel voxelization of triangles, one band scan) but remains slow and the cut edge stays blocky.

### Known limitations

- **Layer-like morph targets are not built.** No control, tool or file field exists for them; they stay planned.
- **Split by polygroup is still slow and blocky:** 57.99 s at res 192 (347k triangles) on the VM; both parts lose masks and polygroups and keep only the active level.
- **Insert join remesh is slow and lossy:** 4.7 to 7.5 s on dense levels; it drops masks, polygroups, colour and higher levels on the active level (undo restores).
- **Colour resolution follows the voxel grid.** Colour is stored per grid cell; pure black reads as unpainted. Remesh drops colour on the remeshed level. STL has no colour. Decimation averages colour and retopology samples source colour, so both are approximate.
- **Low-level multires propagation was not fixed.** A base-level stroke with two higher levels took about 10 s on 2 vCPU.
- **Polygroup colour overlay renders now exist**, but the editor viewport and renders still shade all visible subtools with one material; vertex colours layer on top of it.
- **Old limits still open:** retopology is quad-dominant without explicit edge loops (59% to 61% quads on the stone head); adaptive remesh density is not built; windowed interaction and native dialogs on a live desktop, hardware GPU timings and the macOS/Windows binaries are unverified on the VM.

## [0.4.0] - 2026-12-18

Topology tools. A document can hold several sculpted parts as subtools, the surface carries polygroups for masking and splitting, and retopology turns the active level into a curvature-driven, quad-dominant target mesh. The `.gouge` format is now version 3; version 1 and 2 files still open.

### Added

- **Retopology** (`gouge-mesh::retopo`): `retopo_volume(&Volume, &RetopoOptions)` builds a quad-dominant target mesh from the active level. It estimates a working resolution from the target quad count and the active block count, resamples the field there, extracts with dual contouring, then runs curvature- and guide-weighted QEM collapse (`decimate_mesh_weighted`) down to about twice the target triangle count and pairs triangles into quads. Reports quads, triangles, faces, quad percent, vertices, source and retopo resolution, extracted triangles, mean and max surface distance to the active level, open boundary edges, guide count and curvature. Deterministic. **Partial:** there is no explicit edge-loop flow; curvature and guides steer vertex density only. Quad share measured 81% on a sphere and 59% to 61% on the detailed stone head.
- **Polygroups** (`gouge-core`): face sets over the grid, ids 1..255 (0 = ungrouped), stored per block per level. `paint_group(points, radius, group)` (sphere paint on band cells), `fill_group(seed, group)` (whole surface of the active level; does not stop at painted borders), `clear_groups`, `groups_info`. Saved per level. Survive level switches and save/load; a new subdivided level starts empty; remesh drops groups on the remeshed level (undo restores them).
- **Mask operations**: `mask_by_group(group, invert)`, `grow_mask(steps)`, `shrink_mask(steps)`, `invert_mask`, `clear_mask`. Masks are binary (255 protected, 0 free); grow is 6-neighbour dilation, shrink removes cells not surrounded on all 6 sides. All undoable, all saved per level.
- **Subtools** (`gouge-core`): `SubTool` list with its own name, level stack, active level, visibility and material; `add_subtool`, `switch_subtool`, `rename_subtool`, `set_subtool_visible`, `set_subtool_material`, `duplicate_subtool`, `remove_subtool`, `merge_subtool` (boolean union by pointwise minimum on the active level, source resampled when needed, higher levels of the target dropped), `apply_split`. Undoable, saved, and covered by CLI, MCP and the editor. `split_by_polygroup` (`gouge-mesh`) voxelizes the selected polygroup triangles and the remainder into two single-level volumes. **Limit:** split voxelizes two triangle soups; at res 192 (347k triangles) it took 84.3 s on the VM.
- **`.gouge` format version 3**: header lists subtools (`name`, `visible`, `material`, `active_level`, `levels: [{res, origin, solid, blocks, masks, groups}]`), plus `active_subtool`. Payload per subtool and level: field samples, mask bytes, group bytes. Versions 1 and 2 open; version 4+ is rejected.
- **Export and render**: default export is the active subtool; `--all` (CLI) / `"all": true` (MCP) merge all visible subtools into one mesh. `render` and the editor viewport draw all visible subtools merged. Decimation and `--quads` work on the merged export. `--wireframe` overlays the triangle edges in renders; `render --retopo N` renders a retopology mesh of the active level; `subtool-add --offset x,y,z` places a new subtool.
- **CLI**: `retopo`, `subtools`, `subtool-add`, `subtool-select`, `subtool-rename`, `subtool-visible`, `subtool-duplicate`, `subtool-remove`, `subtool-merge`, `subtool-split`, `group-paint`, `group-fill`, `groups`, `group-clear`, `mask-group`, `mask-grow`, `mask-shrink`, `mask-invert`, `mask-clear`; `export --all`; batch steps for all of the new operations; `info` adds `subtools`, `active_subtool`, `groups`, `volume.group_blocks`.
- **MCP**: 19 new tools (`retopo`, `paint_polygroup`, `fill_polygroup`, `polygroups`, `clear_polygroups`, `mask_by_polygroup`, `grow_mask`, `shrink_mask`, `invert_mask`, `clear_mask`, `list_subtools`, `add_subtool`, `select_subtool`, `rename_subtool`, `set_subtool_visible`, `duplicate_subtool`, `remove_subtool`, `merge_subtool`, `split_subtool`; 39 in total), `all` in `export_mesh`, `subtools`/`groups` in `sculpt_info`, server version `0.4.0`.
- **Editor**: Retopology section (target quads, curvature, guide tool, guide count and clear, Run retopo, result stats, Export OBJ), Polygroup & mask section (group id, paint radius, paint at cursor, fill surface, clear groups, mask group / inverse, grow, shrink, invert, clear, mask block count), Subtool panel (list with visibility checkbox, select, Merge into active, Remove, Add sphere, Duplicate, Split group, Rename). Guide strokes are drawn by dragging on the viewport in guide mode. Meridian look unchanged.
- **Tests**: 75 tests (32 core with `v04.rs`, 17 mesh with `topology.rs`, 6 headless editor input tests, 11 CLI, 9 MCP).
- **Showcase**: `assets/showcase/retopo-head.png` (wireframe of the real retopology mesh of the stone head, target 2500), `subtool-split.png` (the polygroup split off a sphere), `subtools.png` (two subtools in one document, merged render), retaken `editor.png`. No polygroup colour view: the renderer does not shade polygroups.

### Changed

- **Measured against v0.3.0 on the same VM** (see [PERFORMANCE.md](PERFORMANCE.md)): remesh 600 to 800 v/unit 3.79 s (v0.3.0) against 4.10 s (v0.4.0); editor screenshot 1.55 s against 1.26 s; quickstart batch (new blob 128 + info) 131.6 ms; render of the 148,324-triangle blob at 64 x 64 240.6 ms. Saved files grow because format v3 stores masks and group bytes per block: blob 128 is 5,332,796 bytes, the 256 v/unit stone head 20,473,301 bytes, the same head with a second 64 v/unit sphere subtool 28,458,433 bytes.
- **Retopology is not interactive.** On llvmpipe/CPU with 4 vCPU: sphere res 256 target 1000 took 5.9 to 7.4 s; target 4000 took 1.8 to 2.5 s; stone head res 256 target 2000 took 3.7 to 4.5 s; target 4000 took 2.4 to 2.8 s.

### Known limitations

- **Retopology is quad-dominant, not loop-based.** Curvature and guides steer where vertices are kept; there are no explicit edge loops or curvature-aligned edge flow (partial, as planned). Quad share falls to 59% to 61% on the detailed stone head.
- **Retopology works on the active level only** and does not modify the document; it returns a mesh and can be written as OBJ/PLY.
- **Polygroups are surface-cell labels only.** `fill_group` fills the whole surface of the active level and does not stop at painted borders; `split_by_polygroup` is slow on dense meshes (84.3 s at res 192, 347k triangles).
- **Subtools cannot be edited in place with a transform offset from the editor.** `subtool-add --offset` exists in the CLI and MCP; the editor adds at the origin. Merge is a boolean union on the active level and drops the target's higher levels. Split keeps only the active level on both parts and loses their masks and polygroups; the cut edge is voxelized and blocky.
- **One material per viewport/render.** Subtool materials are stored, saved and used when a subtool becomes active, but a merged render or viewport frame shades all visible subtools with one material.
- **The editor viewport shows the active subtool only**; merged visible subtools are used by export `--all`, render and the CLI/MCP render.
- **The new editor sections are below the fold at 900 px.** The inspector is the existing vertical scroll area; Brush, Multires and Remesh come first. No polygroup colour overlay in the viewport.
- **Old limits still open:** adaptive remesh density is not built; low-level multires propagation is slow; windowed interaction and native dialogs on a live desktop, hardware GPU timings and the macOS/Windows binaries are unverified on the VM.

## [0.3.0] - 2026-12-18

Multires and remesh polish. Sculpt coarse, step up for detail, step back down without losing it; remesh can snap, project and fill holes; exports can be decimated and written quad-dominant. The `.gouge` format is now version 2 and version 1 files still open.

### Added

- **Multires levels** (`gouge-core`): `SculptDoc` keeps a stack of complete sparse levels (`levels[0]` base, each higher level doubles the resolution; at most 6 levels and 8192 voxels per unit). `subdivide()`, `set_level(n)`, `delete_higher_levels()`, `levels_info()`, `level_count()`, `active_level()`; `volume` always equals the active level. A lower-level change propagates its low-frequency delta to every higher level, so detail sculpted high up survives stepping down and back up. Undo/redo records the level; undoing a lower-level stroke restores the propagated blocks on all higher levels; a remesh removes higher levels and undo restores them; `set_level` is not an undo step.
- **`.gouge` format version 2**: JSON header with `levels: [{res, origin, solid, blocks, masks}]` and `active_level`, payload per level. Version 1 files open as one-level documents and save back as version 2. Future versions are rejected with a message naming the supported versions.
- **Remesh polish** (`RemeshOptions`): `snap_grid` (origin on a whole new voxel, shape moves at most half a voxel), `project` (up to 4 Newton steps onto the old zero level set, deterministic), `fill_holes` with `hole_limit_blocks` (default 64; enclosed Empty block cavities of that size or smaller become solid). New remesh stats: `snapped_grid`, `projected`, `holes_filled`, `hole_blocks_filled`, `removed_higher_levels`.
- **Export decimation**: `gouge_mesh::decimate_mesh` (deterministic QEM edge collapse, boundary and seam aware with weight-100 constraint planes), `--decimate <ratio>` in the CLI, `decimate` in MCP and an Export slider in the editor. Works for OBJ, PLY and STL.
- **Quad-dominant output**: `gouge_mesh::quad_faces`, `write_obj_quads`, `write_ply_quads`; `--quads` in the CLI, `quads` in MCP, a toggle in the editor. Partial: 89% of faces on the stone head became quads undecimated, 73% after 0.25 decimation; STL with quads is an error. Export JSON adds `triangles_before`, `quads`, `decimate` and `write_ms`.
- **CLI**: `subdivide`, `levels`, `set-level`, `delete-higher`; `remesh --snap-grid --project --fill-holes --hole-limit`; `export --decimate --quads`; `info` adds `active_level` and `level_count`.
- **MCP**: 4 new tools (`subdivide`, `levels`, `set_level`, `delete_higher_levels`, 20 in total), new `remesh` and `export_mesh` arguments, `active_level`/`level_count` in `sculpt_info`. Server version `0.3.0`.
- **Editor**: Multires section (active level `N / M`, Subdivide, Up, Down, Delete higher), Remesh checkboxes (Snap to voxel grid, Project detail, Fill small holes), Export section (Decimate slider, Quad-dominant toggle for OBJ/PLY), level row in Document. Meridian look unchanged.
- **Tests**: `crates/gouge-core/tests/v03.rs` (5 tests: level round trip, detail across down/up with propagation, subdivide/delete/remesh truncation with undo/redo and limits, snap/fill/determinism, projection determinism and accuracy), `crates/gouge-mesh/tests/decimate.rs` and `quads.rs` (5 tests), a headless editor input test for the new controls, new CLI and MCP tests. 66 tests in total.
- **Showcase and docs**: `assets/showcase/multires-low.png`, `multires-high.png`, `multires-high-after-low.png`, `remesh-project-plain.png`, `remesh-project-projected.png` and a retaken `editor.png`; rewritten [PERFORMANCE.md](PERFORMANCE.md) with v0.2.0 against v0.3.0 numbers; D-28 to D-32 in [DECISIONS.md](DECISIONS.md); SPEC, CLI, MCP and README updated.

### Changed

- **Measured against v0.2.0 on the same VM** (2 vCPU, llvmpipe): the res 1200 draw stroke took 3.97 s (v0.2.0: 5.26 to 5.72 s), undo 20.5 ms (11.2 ms), redo 3.66 s (5.57 s), remesh 600 to 800 3.79 s (5.83 s), stone-head batch 4.97 s (5.3 s), quickstart 0.96 s (0.83 s), editor screenshot 1.55 s (about 1.4 s). The saved 3-level stone head is 36.4 MB.
- **Saved files grow by the format change**: the res 1200 sphere after its stroke is 491,628,964 bytes (v0.2.0: 491,628,934 bytes).
- **Remesh costs more with `--project`**: 5.5 times a plain remesh without smoothing (699 ms to 3,849 ms at 224 to 250 v/unit) and 12 to 15 times with one smoothing pass (about 0.97 s to 11.9 s at 64 to 250). Measured surface accuracy gain is small (9.28e-5 to 9.27e-5 world units on a lumpy sphere 96 to 40).
- **Decimation is slower than writing triangles**: on the 574,696-triangle stone head, `--decimate 0.25` took 4.9 s of write time and cut the OBJ from 42.6 MB to 10.0 MB (143,674 triangles); `--decimate 0.1` gave 57,470 triangles, 3.9 MB.

### Known limitations

- **Adaptive remesh density is not implemented.** The block grid, resampler and dual contouring assume one resolution per level. Listed for a later release.
- **Quad output is partial.** 73% to 89% of faces became quads; the rest stay triangles. Not an all-quad mesh and not retopology.
- **Multires propagation is slow at the base level.** A 4-dab inflate on the base of a 3-level head took about 9.1 to 10.1 s on 2 vCPU (77 base blocks changed; the two higher levels also grew). High-level strokes are not affected.
- **Hole filling only sees holes of at least one block (8 voxels) and at most 64 blocks by default.** No holes were found on the smooth showcase sculpts.
- **`--snap-grid` is a no-op for starter shapes** because their origin is already zero; it matters for imported meshes with an offset origin.
- Windowed interaction, native file dialogs on a live desktop, hardware GPU performance and the macOS/Windows binaries are still unverified on the build VM. History is in memory only.

### Measured in this release

- Multires head 64 -> 128 -> 256: subdivide 142 ms then 428 ms; blocks 582, 2,290, 9,146; memory 1.6, 6.4, 25.6 MiB; 3-level file 35.2 MB saved, 63.9 ms to load. Stone strokes at level 2: 2,396 blocks, 240 dabs, 751,390 triangles, 1.32 s wall. Base stroke with propagation: 9.95 s.
- Remesh polish on head 64 + stone to 250 v/unit with one smoothing pass: plain 925 to 968 ms, snap 998 ms, project 11.9 to 14.0 s, snap+project 13.1 s; all 727,272 to 727,296 triangles.
- Decimation on the stone head (574,696 triangles): 0.5 -> 287,348 triangles and 20.6 MB OBJ in 2.9 s; 0.25 -> 143,674 triangles and 10.0 MB in 4.9 s; 0.1 -> 57,470 triangles and 3.9 MB in 5.3 s. Quads on the undecimated mesh: 271,245 quads of 303,451 faces (89%).
- 66 tests pass; format and clippy are clean.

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
