<p align="center">
  <img src="assets/showcase/stone-head.png" alt="Gouge sculpt: a stylized stone head carved from the built-in head shape with symmetric strokes" width="100%">
</p>

<h1 align="center">Gouge</h1>

<p align="center"><strong>Free, MIT-licensed sculpting engine for tens of millions of polygons.</strong><br>
Rust and wgpu. Native on Linux, macOS and Windows, with a headless CLI and a built-in MCP server.</p>

<p align="center">
  <a href="https://github.com/opencodepers/gouge/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/opencodepers/gouge/ci.yml?branch=main&style=flat-square&label=ci&labelColor=141415&color=F4F4F5" alt="CI status"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-F4F4F5?style=flat-square&labelColor=141415" alt="MIT license"></a>
  <a href="https://github.com/opencodepers/gouge/releases/tag/v1.8.0"><img src="https://img.shields.io/badge/version-v1.8.0-F4F4F5?style=flat-square&labelColor=141415" alt="Version v1.8.0"></a>
  <img src="https://img.shields.io/badge/rust-1.100.1%20tested-F4F4F5?style=flat-square&labelColor=141415" alt="Tested with Rust 1.100.1">
  <img src="https://img.shields.io/badge/platforms-linux%20%7C%20macOS%20%7C%20windows-F4F4F5?style=flat-square&labelColor=141415" alt="Platforms: Linux, macOS, Windows">
</p>

> **v1.8.0 "Hand UV editing and UDIM, offset-shell cage projection, cone AO and 32-bit float EXR, orbit turntable and WebP" closes the two v1.7.0 cage limits and the hand UV editing, cone AO / EXR and orbit turntable rows of "Later ideas".** **Hand UV editing**: per-edge seam picking by click, ray or orthographic view; island detection and move / rotate / scale around the island centre with UV grid snapping; **Packing** controls with a margin in atlas pixels, rotate-to-fit and a reported fill ratio; and **UDIM tiles** (`1001` to `1100`, tile index stored per island, island UVs tile-local, selectable active tile, per-tile bake files and global UDIM UVs in OBJ export), all undoable, saved in the document and available in the editor, CLI, batch and MCP. **Offset-surface cage projection**: the new **Offset shell** cage mode pushes the low mesh out by `envelope + margin` and pulls it in to `margin - envelope`, casts rays inside a cone and takes the nearest low hit inside the shell, with a per-vertex bake margin (-0.5 to 0.5 world units) and **coverage reported per map**; the v1.7.0 **Cage ray** stays the default so old bakes are unchanged. **Cone-traced AO with denoising and 32-bit float EXR**: multi-ray cone AO with a sample count, cone angle and denoise passes (only when cone AO is on, so baseline AO is byte-identical), plus an uncompressed 32-bit float OpenEXR writer for AO and curvature. **Camera-orbit turntable**: an **Orbit** path (start/end angle, elevation, radius) next to the fixed spin, per-frame GIF palettes and an animated **WebP** next to PNG and GIF. `.gouge` moves to **format version 11** (island tile, active tile, rotate-to-fit and a triangle-to-island map per UV set; v1 to v10 files still open and rewrite as v11). Limits are stated plainly: islands still cannot span tiles and unwrap is still LSCM, offset-shell is a local cone projection and not an editable cage mesh, cone AO is not path traced, WebP is lossless but larger than libwebp, and the 448-island unwrap limit stays open.
>
> **Earlier, v1.7.0 "Cage baking, smoothed tangents, lasso selection, seams and UV sets, turntable, multi-scale maps" closed the top open rows of v1.6.0 and the top "Later ideas".** **High-to-low cage baking**: bake a higher multires level (or a separate high OBJ mesh) down onto the active low mesh through a cage with an adjustable envelope, into normal, AO and curvature maps, with a real orange cage preview in the viewport; the field-resample bake stays as a separate **Field resample** mode. **Smoothed vertex tangents** replace the per-triangle frame, so tangent normal maps stop showing facets on curved surfaces. **Lasso and soft selection** with replace/add/subtract, feather, select-all/clear and selection-to-mask / mask-to-selection, plus selective AO and curvature bakes that only touch the selected region (blue **Select** view). **Manual seams and multiple UV sets**: paint seams with a viewport drag, unwrap from them, store several UV sets, pick the active set for export and baking, and see seams in the viewport. **Turntable export** as a PNG sequence and a looping GIF from the CLI, batch, MCP and a **Turntable** row in the editor, with frames, axis and resolution. **Multi-scale AO and curvature** (`ao_wide`, `curvature_wide`) next to the existing bake outputs. `.gouge` moves to **format version 10** (selection blocks, UV sets, active set and seams; v1 to v9 files still open and rewrite as v10). Limits are stated plainly: no hand UV editing or UDIM, one cage ray per texel along the low normal, a separate high mesh supports the normal map only, wide maps are wider-radius local estimates, and the GIF has one global 256-colour palette.
>
> **Earlier, v1.6.0 "Clip-curve dabs, bake keeping levels, shell copies and multi-ray thickness" closed the top four open rows of v1.5.0.** **Clip-curve Stroke mode**: the brush now dabs along the snapped path on one fitted plane, cuts each dab's half-space with falloff and `(1 - mask)`, follows symmetry, keeps layers and runs dynamic topology (Plane mode is still the whole-solid cut). **Bake keeps higher multires levels**: `bake_deformers` resamples the active level and every higher level on its own grid and resamples layer deltas. **Shell copies attributes**: extracted shells carry the mask, colour, polygroups and active-level layers by default (`--no-copy` / `copy: false` opts out). **Multi-ray thickness check**: 1 to 9 rays on a 0 to 60 degree cone (default 5 rays, 30 degrees) report the minimum thickness and `void_cells` where a ray re-enters solid. Everything works in the editor, CLI batch and MCP; `.gouge` stays format version 9. Limits are stated plainly: Stroke mode cuts a swath on one global fitted plane, not a split; bake is still a grid resample; shell attributes copy on the shell band only; the thickness check is a sampled directional estimate, not a watertight test.
>
> **Earlier, v1.5.0 "Hard-surface brushes, deformers, shell extraction and the thickness check" closed the next four groups on the parity list.** **Hard-surface brushes**: `hpolish`, `planar`, `trim-outer`, `trim-inner`, `clip-curve` and `flatten-plane` (17 brushes total), each in the viewport, CLI batch and MCP and each one undo step. **Editable deformers**: bend, twist, taper and squash as non-destructive per-subtool modifiers with axis and strength, visible in the viewport, exports and renders, saved in `.gouge` (format version 9), undoable and bakeable to the mesh. **Mesh extraction**: a new shell subtool from a masked or painted region with thickness and smoothness, plus a thickness and cavity check that reports thin regions and can mask them. **Full quality UI**: new Deform and Shell tabs, a 17-brush rail, Primer tokens in light and dark, Octicons only, real tooltips, nothing below the fold at 900 px. Limits are stated plainly: clip-curve cuts the whole solid along the plane fitted to the path and needs three or more points; hard-surface brushes act at voxel resolution; bake resamples the grid and drops higher multires levels (undo restores); the shell carries only the outer and back surface; the thickness check is a single-ray estimate on the active level; the windowed desktop app, hardware GPU timings and the macOS/Windows binaries remain unverified below.
>
> **Earlier, v1.4.0 "Curves, dynamic topology, mask maps and material preview"** added surface curves with handles, dynamic topology that refines the active level in place and keeps sculpt layers, painted mask export/import through the UV layout and material preview (format version 8).
>
> **Earlier, v1.3.0 "UVs, UV bake, sculpt layers and Primer"** added automatic UV unwrap with a UV view, UV-space baking of normal (tangent or object), AO, cavity, curvature, thickness and colour maps in 8-bit PNG, 16-bit PNG and half-float EXR, a colour-map export, sculpt layer cards, and the GitHub Primer dark and light interface with Octicons only (format version 7; a measured pass cut mean unwrap distortion on the res-64 head from 0.119 to 0.008).

## What it is

Gouge is a headless-first sculpt studio. The engine stores the surface in a sparse signed distance field made of 8 x 8 x 8 voxel blocks. Only blocks near the surface hold samples, so memory follows the surface area, not the bounding box. Brushes edit the field. A dual-contouring pass turns the field into a triangle mesh. A wgpu renderer shades that mesh on a dark studio floor.

The same engine powers four front ends:

| Crate | Binary | What it does |
| --- | --- | --- |
| `gouge-core` | library | Sparse voxel/SDF volume, multires level stack (subdivide, delete higher, delete lower), morph layers (rename, reorder, opacity), subtools, polygroups, masks (hard, blurred and mask-aware deformation), lasso and soft selection (Replace/Add/Subtract, feather, selection-to-mask and mask-to-selection), polypaint, cavity masks, insert mesh, 17 brushes (draw, inflate, smooth, flatten, clay, trim, polish, pinch, grab, mask, unmask, hpolish, planar, trim-outer, trim-inner, clip-curve, flatten-plane), falloff curve, surface spline curves with per-point handles and brush settings, dynamic topology (in-place refinement that keeps layers), non-destructive deformers (bend, twist, taper, squash with axis and strength, undoable, bakeable), shell extraction from a masked or painted region with thickness and smoothness, thickness and cavity check with thin regions and marking, strokes, full symmetry (X/Y/Z mirrors and radial around Y), lazy mouse smoothing, undo/redo, remesh polish, UV types with several UV sets, painted seams, a triangle-to-island map and UDIM tiles (v1.8.0), world-space, UV-space (field resample) and high-to-low cage map baking (normal, AO, cavity, curvature, thickness, colour, AO wide, curvature wide; selective bakes; offset-shell cage with a per-vertex bake margin and per-map coverage; cone-traced AO with denoise; 32-bit float EXR; v1.8.0), a GIF89a encoder with optional per-frame palettes and a pure-Rust animated WebP encoder (v1.8.0), PNG 8/16-bit, half-float and 32-bit float EXR image writers, `.gouge` format v11, starter shapes |
| `gouge-mesh` | library | Dual-contouring extraction with colour/mask/group attributes, normals, view colour modes, automatic UV unwrap (seams by dihedral angle plus painted seams, plane cuts, LSCM with IC(0)-PCG, min-area-rect + shelf packing, measured distortion and texel density), per-edge seam picking, island detection and move / rotate / scale with snapping, repack with margin / rotate-to-fit and fill ratio, UDIM tile assignment (v1.8.0), UV-space map baking through the layout with smoothed vertex tangents, multi-scale and selective maps, cone AO with denoise and UDIM per-tile outputs (v1.8.0), high-to-low cage baking from a high multires level or high OBJ mesh (BVH) in Cage ray and Offset shell modes with per-map coverage (v1.8.0), seam picking, cage wire and selection overlays, mask-map export and import through the layout (`mask.png`), OBJ export with `vt`, QEM decimation (plain and weighted), quad-dominant pairing (plain and loop-guided), curvature/guide retopology with edge-loop guidance and loop stats, fast grid-based split by polygroup, merged subtool extraction with per-vertex material slots, deformer application (`deform_frame`, `deform_mesh`) on the extracted mesh, OBJ/PLY/STL export with vertex colour, OBJ import, voxelization |
| `gouge-render` | library | wgpu viewport renderer: orbit camera, clay/stone/terracotta/graphite materials per subtool in merged renders, optional vertex colour, material preview with mesh-derived cavity and curvature (`preview`, `cavity`, `curvature`), dark studio backdrop or light Primer backdrop (`light_background`), studio floor, optional wireframe overlay, overlay line segments (seams, cage wire), turntable frames around X/Y/Z, camera-orbit frames and animated WebP (v1.8.0), PNG output on software Vulkan |
| `gouge-app` | `gouge-editor` | Desktop editor (eframe/egui 0.31 + wgpu 24) in GitHub Primer dark and light themes with Octicons only: viewport, eight-tab inspector grid (Sculpt, Paint, UV, Topology / Deform, Shell, Subtools, Export), 17-brush rail, **Deform** tab (kind, axis, strength, add/update, row list with select and remove, Bake to mesh, Clear) and **Shell** tab (region, thickness with mm, smooth, Copy attributes, Extract shell, result line; minimum thickness, cavity threshold, Rays, Cone, Mark thin cells, Check thickness, void-aware report), falloff presets with the curve editor, **Curves** card (draw, edit handles, sculpt along curve, viewport overlay) and **Dynamic topology** card in Sculpt, **Material preview** with Cavity and Curvature in Sculpt Material, **Mask map** export/import card in Paint, Symmetry X/Y/Z/Radial and Lazy mouse in Sculpt, camera presets and Wire toggle, quick radius/strength keys, UV tab (unwrap worker with progress, statistics, UV atlas view, Export OBJ + UVs), colour-map export in Paint, sculpt layer cards in Subtools, Blockout below them, view switch, colour brushes and palette, mask Blur and Mask all, insert mesh, multires with Delete lower, remesh polish, retopology with loop guidance, subtools, Bake maps panel (World/UV, PNG 8/PNG 16/EXR, tangent/object normals, six maps, per-map resolution, progress) in Export, file dialogs, headless `--screenshot` with `--theme`, `--tab uv`, `--unwrap`, `--curve` (bare, or `"x,y,z;…"` for a surface curve), `--curve-closed`, `--dyn-topo`, `--dyn-min-radius`, `--preview`, `--cavity`, `--curvature`, `--export-mask DIR`, `--import-mask PNG`, `--bake DIR`, `--bake-space`, `--bake-format`, `--bake-maps`, `--bake-res`, `--tab deform|shell`, `--deform kind:axis:strength`, `--shell thickness,smooth,source`, `--thickness-check`, `--thin-min`, `--mark-thin`, `--brush NAME`, `--clip-mode plane|stroke`, `--no-shell-copy`, `--rays N`, `--cone-deg F`; v1.6.0 adds the Sculpt **Cut** row, Shell **Copy attributes**, **Rays** and **Cone** fields and the void-aware report line; v1.7.0 adds the UV tab **UV sets** and **Seams** cards (New set/Prev/Next/Remove, **Paint seams** viewport tool, Clear seams, blue seam lines in the 3D viewport), the Export tab **Turntable** row (Frames, Axis X/Y/Z, Res 512/1024, Export turntable) and the **Bake maps** **Mode** row (**Field resample** / **Cage high-to-low** with Envelope, high-source readout, **Cage preview** orange wire, **AO wide**, **Curvature wide**, **Selected only**), the Paint tab **Lasso selection** section (Replace/Add/Subtract, Feather, Lasso viewport tool, Select all, Clear, To mask, From mask) and the **Select** view, with screenshot flags `--bake-space cage`, `--cage-envelope`, `--cage-preview`, `--bake-select`, `--bake-wide`, `--lasso`, `--lasso-feather`, `--seams`, `--uv-new-set`, `--turntable`; v1.8.0 adds the UV tab **Pick edge**, **Rotate to fit**, **Islands**, **Packing** and **UDIM tiles** controls and an active-tile UV canvas, the Export tab **Projection** row (Cage ray / Offset shell), Margin, Rays, Cone, **Cone AO / Samples / Cone / Denoise**, **EXR 32**, per-file coverage and turntable **Path / GIF** with orbit **End / Elev / Rad**, with screenshot flags `--cage-mode`, `--bake-margin`, `--cage-rays`, `--cage-cone`, `--ao-cone`, `--ao-samples`, `--ao-cone-deg`, `--ao-denoise`, `--uv-island`, `--uv-snap`, `--uv-pack-margin`, `--uv-no-pack-rotate`, `--uv-tile`, `--uv-pick-edge`, `--turntable-orbit`, `--turntable-end`, `--turntable-elevation`, `--turntable-radius`, `--gif-per-frame` |
| `gouge-cli` | `gouge` | Headless commands (67; v1.7.0 added `select`, `seam` and `turntable`, v1.8.0 adds options to `uv`, `seam`, `unwrap`, `bake`, `turntable` and the batch step `uv`): `new`, `open`, `info`, `brush`, `remesh`, `subdivide`, `levels`, `set-level`, `delete-higher`, `delete-lower`, `select`, `seam`, `unwrap`, `uv`, `turntable`, `retopo`, `layers`, `layer-add`, `layer-select`, `layer-strength`, `layer-mute`, `layer-remove`, `layer-bake`, `layer-move`, `curve`, `dyn-topo`, `deform`, `extract-shell`, `thickness-check`, `symmetry`, `groups`, `group-*`, `mask-*`, `mask-all`, `mask-blur`, `mask-export`, `mask-import`, `paint`, `paint-fill`, `paint-clear`, `pick-color`, `insert-mesh`, `subtools`, `subtool-*`, `subtool-material`, `bake`, `import`, `export`, `render`, `batch`, `mcp` |
| `gouge-mcp` | library | Built-in Model Context Protocol server over stdio (94 tools, server version 1.8.0) |

## v1.8.0 "Hand UV editing and UDIM, offset-shell cage projection, cone AO and 32-bit float EXR, orbit turntable and WebP"

Details, limits and measured numbers: [CHANGELOG](docs/CHANGELOG.md), [PERFORMANCE](docs/PERFORMANCE.md), [SPEC](docs/SPEC.md), [BAKING](docs/BAKING.md), [CLI](docs/CLI.md), [MCP](docs/MCP.md), decisions D-99 to D-108, release notes [v1.8.0](docs/releases/v1.8.0.md). Scripts: `scripts/bench-v18.sh`, `scripts/build-v18-showcase.sh`. `.gouge` moves to **format version 11**.

| Area | What shipped |
| --- | --- |
| Hand UV editing | Per-edge seam picking: click an edge in the viewport (**Pick edge** toggle in the UV tab) or pick by ray or orthographic view (`seam --pick --origin/--direction`, `seam --view front|back|left|right|top|bottom --u/--v`, MCP `pick_seam_edge`). Island detection (`tri_island` map, `ensure_tri_island`) and island **Move / Rotate / Scale** around the island bbox centre with UV grid **Snap** (`uv --move/--rotate/--scale --snap`, MCP `edit_island`, editor **Islands** section). All edits are one undo step through `replace_active_uv_layout` and saved in the document |
| Packing controls | **Packing** section and `uv --pack --margin-px F [--no-rotate]`, MCP `pack_uv`: `repack_uv` with a margin in atlas pixels, rotate-to-fit and a reported **fill ratio** (`fill_ratio`, the mean covered fraction of used tiles); `UvOptions.rotate_to_fit` and `unwrap --no-rotate` control rotation during unwrap |
| UDIM tiles | Up to 100 tiles per UV set (`1001` to `1100`), tile index stored per island, island UVs tile-local, selectable active tile (`UvLayout.active_tile`, `udim_label`, `parse_udim`, `udim_uv`); **UDIM tiles** section and `uv --tile/--activate-tile`, MCP `set_island_tile` / `activate_uv_tile`. UV and cage bakes write per-tile files `{map}_{udim}.*`; OBJ export (CLI, batch, editor) writes global UDIM UVs and reports `uv_udim` / `uv_tiles`. The UV canvas shows the active tile only |
| Offset-surface cage projection | **Projection** row in the cage Bake panel: **Cage ray** (the v1.7.0 single inward ray, still the default, unchanged) and **Offset shell** (`CageMode::Offset`): outer shell at `(envelope + margin).max(0)`, inner bound at `margin - envelope`, rays inside a cone around the low normal, nearest low point hit inside the shell wins. Per-vertex bake **Margin** -0.5 to 0.5 world units, **Rays** 1 to 9, **Cone** 0 to 60 degrees. **Coverage per map** (`MapCoverage`, `map_coverage`) is reported for every UV and cage bake in CLI text and JSON, MCP, and next to each file size in the editor. CLI/MCP `--cage-mode`, `--margin`, `--cage-rays`, `--cage-cone` |
| Cone-traced AO, denoise and 32-bit float EXR | **Cone AO** toggle with **Samples** (1 to 256, default 64), **Cone** (0 to 90 degrees, default 60) and **Denoise** passes (0 to 4, default 1; runs only when cone AO is on, so baseline AO is byte-identical) in both UV and cage bake panels; CLI/MCP `--ao-cone`, `--ao-samples`, `--ao-cone-deg`, `--ao-denoise`. **EXR 32** format and `--format exr32` / `format: "exr32"`: uncompressed 32-bit float OpenEXR (`encode_exr_f32`, `decode_exr_f32`) for AO, curvature and any map, unclamped |
| Camera-orbit turntable, per-frame GIF palettes, WebP | Turntable **Path** Spin / Orbit (orbit: camera moves around the static mesh from the start to the **End** azimuth, **Elev** -89 to 89 degrees, **Rad** camera distance), **GIF** palette Global / Frame, and animated **`turntable.webp`** always written next to the PNG frames and `turntable.gif`. `render_orbit_frames`, `encode_gif_with`, pure-Rust `encode_webp_anim` (lossless VP8L literal frames). CLI `turntable --path --end --elevation --radius --gif-palette`, MCP `render_turntable`, batch step `turntable` |
| Format v11, tests, showcase | `.gouge` format v11: `active_tile`, `rotate_to_fit` and island `tile` in the UV header, `triangles` u32 island map per UV set in the payload; v1 to v10 files open with defaults (tile 0, active tile 0, rotate-to-fit true, derived island map) and rewrite as v11. New `tests/v18.rs` in core, mesh, CLI, MCP and editor; 67 CLI commands, 94 MCP tools, server `1.8.0`; dark and light 1440 x 900 editor screenshots of every changed panel; `scripts/bench-v18.sh` and `scripts/build-v18-showcase.sh` produce the `v18-*` showcase set (UDIM bake maps, ray against offset-shell AO at positive and negative margins, EXR 32 files, baseline against cone AO raw and denoised, orbit frames with per-frame GIF and WebP, and the UV and Export editor panels in both themes) | 282 tests pass, 2 ignored, 0 failed (core 98 + 1 ignored, mesh 63 + 1 ignored, render 7, CLI 43, MCP 31, editor 40); `cargo fmt --all -- --check` and `cargo clippy --workspace --all-targets --locked -- -D warnings` pass |

## v1.7.0 "Cage baking, smoothed tangents, lasso selection, seams and UV sets, turntable, multi-scale maps"

Details, limits and measured numbers: [CHANGELOG](docs/CHANGELOG.md), [PERFORMANCE](docs/PERFORMANCE.md), [SPEC](docs/SPEC.md), [BAKING](docs/BAKING.md), [BRUSHES](docs/BRUSHES.md), decisions D-92 to D-98, release notes [v1.7.0](docs/releases/v1.7.0.md). Scripts: `scripts/bench-v17.sh`, `scripts/build-v17-showcase.sh`. `.gouge` moves to **format version 10**.

| Area | What shipped |
| --- | --- |
| High-to-low cage baking | **Mode** row in the Export tab's Bake panel: **Field resample** (the v1.3 UV bake, kept as its own labelled mode) and **Cage high-to-low**; cage mode casts from a cage around the low mesh (active level) at an adjustable **Envelope** (0 to 2 units, default 0.05) to the highest multires level or a separate high OBJ mesh, writes **normal**, **AO** and **curvature** maps into the low mesh's UV layout, and draws a real orange **Cage preview** wire in the viewport. `CageBakeOptions` / `CAGE_MAP_NAMES`, `CageHigh::{Volume, Mesh}`, `bake_cage_maps`; CLI `bake --space cage` (`--envelope`, `--high-level`, `--high-mesh`, `--uv-set`, `--maps`, `--select`), batch and MCP `bake_maps` (`space: "cage"`, `envelope`, `high_level`, `high_mesh`). A high mesh supports the normal map only |
| Smoothed vertex tangents | `uvbake.rs::build_tris` accumulates UV tangents per `(vertex, quantized uv)` key (seam aware), weights by face length and orthonormalises against the vertex normal; `Tri` stores `t` and `bt` per corner; tangent normal maps (UV and cage) use the interpolated smoothed frame instead of the per-triangle frame, so smooth curved surfaces stop showing facets |
| Lasso and soft selection | Lasso tool in the Paint tab (Replace / Add / Subtract, Feather 0 to 1 world units, Select all, Clear, To mask, From mask, selected readout) and the **Select** view; a closed world loop is projected onto its Newell-fitted plane and band cells inside the polygon are selected with a linear feather; selection is a separate sparse weight grid per level; selection-to-mask and mask-to-selection copy cell for cell; selective UV and cage bakes (`--select` / `select_only`) blend AO toward open and cavity/curvature toward flat by the selection weight. CLI `select`, MCP `lasso_select` / `selection_info`, batch `select` |
| Manual seams and multiple UV sets | UV tab **Seams** card: **Paint seams** viewport drag (edges within 0.06 units of the path), **Clear seams**, segment/length readout; seams cut islands on the next unwrap and draw as blue overlay lines in the 3D viewport. **UV sets** card: `Set N of M`, New set, Prev, Next, Remove; the active set is used by export and baking; `unwrap --set|--add-set|--no-seams`, `uv --set|--list|--activate|--remove`, `seam` CLI, MCP `paint_seams`, `clear_seams`, `seams_info`, `uv_sets`, `activate_uv_set`, `remove_uv_set` and extended `unwrap_uv` / `uv_info`; format v10 stores `uv_sets`, `active_uv_set` and `seams` |
| Turntable export | Export tab **Turntable** row (Frames 4 to 120, Axis X/Y/Z, Res 512/1024, Export turntable) writing `turntable_000.png` ... and a looping `turntable.gif` into `<folder>/turntable`; CLI `gouge turntable` and batch step `turntable` (`--out`, `--frames` 1 to 720, `--axis`, `--res`/`--width`/`--height` 64 to 2048, `--fps` 1 to 60, `--start`, `--material`, `--view`, `--supersample`, `--no-floor`); MCP `render_turntable`; in-house GIF89a encoder with one global 256-colour median-cut palette |
| Multi-scale AO and curvature | `UV_MAP_NAMES` now has eight maps; `ao_wide` (default radius 64 voxels) and `curvature_wide` (default radius 16 voxels) are written next to the base maps as `ao_wide.png`, `curvature_wide.png` (+ `_16.png` / `.exr`); **AO wide** and **Curvature wide** checkboxes in the Export tab, `--ao-wide`, `--curvature-wide`, `--ao-wide-radius`, `--curvature-wide-radius`, `--maps all` = 8 maps, MCP `ao_wide`, `curvature_wide`, `ao_wide_radius`, `curvature_wide_radius` and `map_res` names |
| Overlays, format v10, tests, showcase | `SceneMesh.lines` / `LineSeg` draw seams (blue), the cage wire (orange) and wire overlays; `render --seams --cage F --view select`, MCP `render_viewport` `seams` / `cage` / `view: "select"`; `.gouge` format v10 (selection blocks per level, UV sets, active set and seams per subtool; v1 to v9 open and rewrite as v10); 67 CLI commands, 88 MCP tools, server `1.7.0`; new `tests/v17.rs` in core, mesh, CLI, MCP and editor; 1440 x 900 editor screenshots of every changed panel in both Primer themes with Octicons only; `scripts/bench-v17.sh`, `scripts/build-v17-showcase.sh` |

## v1.6.0 "Clip-curve dabs, bake keeping levels, shell copies and multi-ray thickness" (measured on the named VM, release binaries)

Details, limits and numbers: [CHANGELOG](docs/CHANGELOG.md), [PERFORMANCE](docs/PERFORMANCE.md), [SPEC](docs/SPEC.md), [BRUSHES](docs/BRUSHES.md), decisions D-87 to D-91, release notes [v1.6.0](docs/releases/v1.6.0.md). VM reported: Linux 7.0.0-38-generic x86_64, Intel Xeon E-2386G, 4 vCPUs visible, 15,988 MiB RAM (15.6 GiB this session), llvmpipe LLVM 20.1.2. Scripts: `scripts/bench-v16.sh`, `scripts/build-v16-showcase.sh`. `.gouge` stays format version 9.

| Area | What shipped | Measured on the VM (release binaries) |
| --- | --- | --- |
| Clip-curve dabs and dynamic topology | **Cut** row in the Sculpt tab (Plane / Stroke, tooltip); `ClipMode::{Plane, Stroke}` (default Plane); Stroke dabs along the snapped path on one Newell plane fitted to the whole path, cuts each dab's half-space inside the dab radius with falloff and `(1 - mask)`, mirrors and rotates the plane under symmetry, records dabs for redo, runs dynamic topology and resamples active-level layers. Plane stays the whole-solid cut (`dabs: 0`). CLI `brush --clip-mode`, batch `brush.clip_mode`, MCP `apply_stroke.clip_mode` | Sphere res 64 with a draw bump: plane 19,838 -> 11,652 vertices (39,672 -> 23,106 triangles), 296 blocks, 9.84 ms; stroke 19,838 -> 20,234 vertices (39,672 -> 40,464), 15 dabs, 73 blocks, 20.23 ms, one undo step. Head res 64 with bump and dent: plane 23,350 -> 16,014 (46,692 -> 31,838), 8.99 ms; stroke 23,350 -> 23,424, 21 dabs, 22 blocks, 11.11 ms. Stroke with dynamic topology, sphere res 24 radius 0.10: one step to res 48, 26 dabs, 39.56 ms stroke, 10,872 vertices / 21,740 triangles |
| Bake keeping higher multires levels | `bake_deformers` resamples the active level and every higher level on its own grid through the inverse deform, resamples layers via `delta_sample`, updates layer bases and keeps all levels; `DeformerBakeStats` adds `levels_baked`, `higher_levels_kept`, `layers_resampled`; undo restores levels, layers and deformers | Sphere res 24 with three levels (24 / 48 / 96), one layer stroke (4 blocks) and two deformers (bend x 0.35, taper y 0.4): bake 162.12 ms CLI call, `baked=2`, `levels_baked=3`, `higher_levels_kept=2`, `layers_resampled=1`, 64 active blocks, levels 3 at res 24 / 48 / 96 after bake, 1 layer with 4 blocks, 0 deformers, 2,824 vertices / 5,644 triangles (before 2,676 / 5,348) |
| Shell copies masks, colour, polygroups and layers | `ShellOptions.copy` (default true); copies mask, colour and polygroup cells to the shell band cells and carries active-level layers into the new subtool in the same undo step; `ShellStats` adds `copy`, `masks_copied`, `color_cells`, `groups_copied`, `layers_copied`; Shell tab **Copy attributes** toggle; CLI `extract-shell --no-copy`; batch and MCP `copy` | Sphere res 64 masked cap, painted colour, one polygroup and one layer stroke, shell 0.08 smooth 2 (7,096 region cells, 38 blocks, 2,081 vertices / 4,078 triangles): copy 7,096 mask cells, 7,096 colour cells, 6,820 group cells, 1 layer (6 blocks), mask/colour/group blocks 38/38/38, 31.26 ms; `--no-copy` copies 0 and leaves 0 attribute blocks, 36.75 ms |
| Multi-ray thickness check with void detection | `ThicknessOptions.rays` 1..=9 (default 5) and `cone_deg` 0..=60 (default 30); one normal ray plus cone rays take the minimum; `inward_ray` continues past the first exit and reports solid re-entry in `void_cells`; report adds `rays`, `cone_deg`, `void_cells`; Shell tab **Rays** and **Cone** drag values and report line; CLI `thickness-check --rays --cone-deg`, batch and MCP the same fields | Cube res 64 thin shell 0.05, floor 0.07: 40,877 cells; 1 ray 0 deg 35,730 thin (87.41%), min 0.0466, 0 void, 251.02 ms; 5 rays 30 deg 38,906 (95.18%), min 0.0348, 582.93 ms; 9 rays 60 deg 39,531 (96.71%), min 0.0131, 689.88 ms. Sphere res 64 shell 0.05, floor 0.30: 53,453 cells; 1 ray 0 void, 514.49 ms; 5 rays 30 deg 8,153 void cells, 1,742.42 ms; 9 rays 60 deg 15,593 void cells, 2,529.00 ms (grazing cone rays re-enter the curved shell) |
| Editor UI | Sculpt tab **Cut** row (Plane / Stroke), Shell tab **Copy attributes**, **Rays**, **Cone** and the void-aware report line, all inside the 900 px fold at 1440 x 900; Primer tokens light and dark, Octicons only, real tooltips; screenshot flags `--brush`, `--clip-mode`, `--no-shell-copy`, `--rays`, `--cone-deg` | `crates/gouge-app/tests/v16.rs`: 3 tests; Cut and Copy attributes toggles, Rays and Cone fields clicked with real pointer events, rectangles asserted above the fold, clip stroke dragged in the viewport (undo step, dabs and blocks), 6 screenshots at 1440 x 900 in both themes |
| Format v9, CLI, MCP, tests, showcase | `.gouge` stays format v9 (no new persisted state); 64 CLI commands (new flags on `brush`, `extract-shell`, `thickness-check`); 79 MCP tools (same names, new parameters); server `1.6.0`; `scripts/bench-v16.sh`, `scripts/build-v16-showcase.sh`; 12 showcase files in `examples/renders/v16-*` and `assets/showcase/` | 230 tests pass, 1 ignored, 0 failed (core 87, mesh 49 + 1 ignored, render 5, CLI 33, MCP 25, editor 31); `cargo fmt --all -- --check` and `cargo clippy --workspace --all-targets --locked -- -D warnings` pass |

## v1.5.0 "Hard-surface brushes, deformers, shell extraction and the thickness check" (measured on the named VM, release binaries)

Details, limits and numbers: [CHANGELOG](docs/CHANGELOG.md), [PERFORMANCE](docs/PERFORMANCE.md), [SPEC](docs/SPEC.md), [BRUSHES](docs/BRUSHES.md), decisions D-81 to D-86, release notes [v1.5.0](docs/releases/v1.5.0.md). VM reported: Linux 7.0.0-38-generic, Intel Xeon E-2386G, 4 vCPUs visible, 7.9 GiB RAM, llvmpipe LLVM 20.1.2. Script: `scripts/bench-v15.sh`.

| Area | What shipped | Measured on the VM (release binaries) |
| --- | --- | --- |
| Hard-surface brushes | Six new brushes in the 17-brush rail (Octicons `sparkle`, `tab`, `zoom-out`, `zoom-in`, `split-view`, `square`, tooltips): `hpolish` clamps peaks and valleys hard to the tangent plane, `planar` keeps one plane captured at stroke start, `trim-outer` cuts peaks, `trim-inner` fills valleys, `flatten-plane` pulls both sides to the exact tangent plane, `clip-curve` fits one plane to the stroke path and cuts the solid to one side (negative strength keeps the other; propagates to higher multires levels). All work in the viewport, CLI `brush`, batch and MCP `apply_stroke`, each one undo step | Sphere res 64 with a draw bump: hpolish 19,838 -> 19,344 vertices (39,672 -> 38,684 triangles), 6 dabs, 64 blocks, 15.57 ms; planar 19,416 vertices, 11.33 ms; trim-outer 19,324, 6.82 ms; trim-inner 19,842, 29.86 ms; flatten-plane 19,352, 42.18 ms; clip-curve 19,838 -> 11,652 vertices (39,672 -> 23,106 triangles), 294 blocks, 5.63 ms. Head res 64 with a bump and dent: hpolish 23,350 -> 23,866, planar 23,732, trim-outer 23,873, trim-inner 23,350 (12 blocks change, mesh bytes change), flatten-plane 23,836, clip-curve 23,350 -> 13,802 (46,692 -> 27,390 triangles); 2.22 to 12.42 ms stroke |
| Editable deformers | `DeformerKind` bend/twist/taper/squash, axis x/y/z, strength -1..1; stored per subtool; closed-form forward and inverse maps (`gouge-core/src/deform.rs`); applied at extraction (`gouge_mesh::deform_mesh`) in the viewport, exports, renders, CLI `info` and MCP; undo/redo per list edit; `bake_deformers` resamples the active level and clears the list; `.gouge` format v9 | Head res 64: 4 live deformers keep 23,332 vertices / 46,660 triangles, exported bounds shift 0.1004 units, 9.67 to 33.46 ms per CLI list edit; bake 149.86 ms, 582 active blocks, mesh 22,320 vertices / 43,974 triangles, list cleared; inverse round trip within 3e-3 (core test) |
| Mesh extraction and check | `extract_shell`: new subtool from mask, paint or any region, thickness 0.005..0.5 units (1 unit = 100 mm), 0 to 4 smoothing passes, undo removes it; `thickness_check`: surface cells, thin cells and percent, thin+cavity, min/mean thickness, connected thin regions, `mark` paints thin cells into the mask as one undo step | Sphere res 64 masked cap, shell 0.05 smooth 2: 6,556 region cells, 32 blocks, 2,082 vertices / 4,128 triangles, 17.56 ms; shell 0.10 smooth 1 1,970 vertices / 3,862 triangles, 11.57 ms; shell 0.20 smooth 2 1,918 vertices, 16.40 ms. Check on the 0.05 shell min 0.30: 3,130 cells, 3,109 thin (99.33%), 911 cavity, 3 regions, min 0.0345, 36.36 ms; mark 3,109 cells 37.82 ms. Sphere without shell min 0.04: 19,314 cells, 0 thin, 32.45 ms. Res 48: 1,498 / 2,954 region cells, 2.31 to 26.76 ms |
| Editor UI | 8-tab 4 x 2 grid adds **Deform** and **Shell** tabs; 17-brush rail; Primer tokens light and dark; Octicons only; real tooltips; nothing below the fold at 1440 x 900 (all new controls inside y 70..855, asserted by real pointer clicks in headless tests); new screenshot flags | `crates/gouge-app/tests/v15.rs`: 5 tests, 17 shelf buttons + all Deform and Shell control rectangles asserted above the fold, real clicks add/edit/remove/bake/clear deformers and extract/check/mark shells with undo; screenshots at 1440 x 900 in both themes |
| Format v9, CLI, MCP, tests, showcase | `.gouge` v9 (`deformers` per subtool header, payload unchanged, v1 to v8 open); 64 CLI commands; 3 new batch steps; MCP 79 tools, server `1.5.0`; `scripts/bench-v15.sh`, `scripts/build-v15-showcase.sh`; 14 showcase files in `examples/renders/v15-*` and `assets/showcase/` | 217 tests pass, 1 ignored, 0 failed (core 81, mesh 49 + 1 ignored, render 5, CLI 31, MCP 23, editor 28); `cargo fmt --all -- --check` and `cargo clippy --workspace --all-targets --locked -- -D warnings` pass |

## v1.4.0 "Curves, dynamic topology, mask maps and material preview" (measured on the named VM, release binaries)

Details, limits and numbers: [CHANGELOG](docs/CHANGELOG.md), [PERFORMANCE](docs/PERFORMANCE.md), [SPEC](docs/SPEC.md), [BRUSHES](docs/BRUSHES.md), [BAKING](docs/BAKING.md), decisions D-75 to D-80, release notes [v1.4.0](docs/releases/v1.4.0.md).

| Item | Shipped | Measured (Linux 7.0.0-38-generic, Intel Xeon E-2386G, 2 vCPUs, 3.9 GiB, llvmpipe LLVM 20.1.2) |
| --- | --- | --- |
| Curve and spline sculpting | Surface curves per subtool: cubic Hermite splines, 2 to 64 control points, in/out handles (automatic Catmull-Rom tangents when zero), open or closed, stored brush (draw, inflate, smooth, flatten, clay, trim, polish, pinch, grab) with radius, strength, falloff, spacing and samples; `add_curve`, `edit_curve`, `remove_curve`, `curves_info`, `curve_samples`, `apply_curve` (one undo step); saved in `.gouge` format v8; CLI `gouge curve`, MCP `add_curve`, `edit_curve`, `apply_curve`, `list_curves`, `remove_curve`, batch `curve`; editor **Curves** card with viewport spline and handle knobs | sphere res 64, 5-point arc (length 0.643), radius 0.1 strength 0.6: samples 12 -> 49 sampled points, 27 dabs, 36 blocks, 15.2 ms stroke (CLI call 23.9 ms); samples 48 -> 193 points, 11.9 ms (23.4 ms). head res 96 clay radius 0.08: 65 points, 30 dabs, 59 blocks, 16.9 ms (29.2 ms). Handles: add 7.2 ms, edit 8.7 ms -> closed curve 100 points, length 1.370; apply 67 dabs, 44 blocks, 31.6 ms (41.7 ms) |
| Dynamic topology on the fly | Stroke with `radius * res < min_radius_voxels` refines the active level in place before the first dab (x2 resolution per step, up to `max_steps` and `max_res`); active-level sculpt layers resampled and kept; masks, polygroups and colour carried; higher levels removed like a remesh (undo restores); `dyn_topo_steps` and `dyn_topo_res` per stroke; saved in format v8; CLI `dyn-topo`, `brush --dyn-topo`, MCP `set_dynamic_topology`, `refine_topology`, batch `dyn_topo`; editor **Dynamic topology** card | sphere res 64 with layer (8 blocks): refine 64 -> 128 in 386.1 ms (layer blocks 8 -> 36), 128 -> 256 in 1,745.4 ms (36 -> 160 blocks, 2 threads, CLI call; the `--refine` command also extracts the mesh to count triangles). sphere res 32, radius 0.04 `--dyn-topo`: 2 steps to res 128, layer blocks 8 -> 44, 483.2 ms stroke (673.2 ms CLI call) against 0.4 ms with dynamic topology off. head res 64, clay radius 0.03: 2 steps to res 256 (746,142 triangles), layer kept (18 blocks), 1,353.8 ms stroke (2,960.7 ms CLI call including load, extraction and save) |
| Masking: mask-aware deformation | Grab and Pinch weight displacement by a 7-point blurred soft mask; Draw blends `(1 - mask)` at the dab centre; unmasked cells keep the exact old path (golden hashes identical) | Grab on the nose of the head res 64 (radius 0.12, strength 0.8): with Mask all on, 0 blocks changed (1.9 ms); with the mask cleared, 4 blocks changed (1.8 to 2.3 ms) |
| Masking: painted mask maps | Export and import through the UV layout as 8-bit grey `mask.png` (255 = masked; 16 to 4096 px; RGB input uses the red channel; cells grow through the grid band on import); refused without a current UV layout; CLI `mask-export`, `mask-import`, MCP `export_mask_map`, `import_mask_map`, batch `mask_export`, `mask_import`; editor **Mask map** card | head res 64, unwrapped, cavity mask (38,984 protected cells, 468 blocks): export 512 px 8,775 B in 79.6 ms; 1024 px 18,440 B in 215.2 ms; 2048 px 45,685 B in 722.8 ms. Import of the 1024 px PNG into a cleared copy: 44,513 protected cells in 297 blocks in 238.7 ms (246.5 ms CLI call); re-export 18,440 B (same surface cells). Missing layout and stale layout both refused with a message |
| Material preview | `RenderSettings.preview`, `cavity`, `curvature`; per-vertex cavity and curvature from the mesh (`mesh_cavity_curvature`, two one-ring smoothing passes, soft shader thresholds); plain shader unchanged when off; CLI `render --preview --cavity --curvature`, MCP `render_viewport`, batch `render.preview`; editor **Material preview**, **Cavity**, **Curvature**; a real 1024 px preview render is in the showcase | head res 128, 1024 x 1024, 1x supersample, llvmpipe: plain 187.4 ms; preview 0/0 201.6 ms; preview 0.8/0.8 198.5 ms (differences are llvmpipe noise). Pixels differing from the plain render by more than 2/255: 20.6% (216,292 of 1,048,576); with cavity and curvature alone (preview 0/0 against 0.8/0.8): 6.5% (68,521 pixels) |
| Format v8, CLI, MCP, tests, showcase | `.gouge` format v8 (`dyn_topo`, per-subtool `curves`, header only); 61 CLI commands; 4 new batch steps; MCP 72 tools, server `1.4.0`; `scripts/bench-v14.sh`, `scripts/build-v14-showcase.sh`; 13 showcase files in `examples/renders/v14-*` and `assets/showcase/` | 199 tests pass, 1 ignored, 0 failed (48 test binaries: core 74, mesh 49, render 5, CLI 28, MCP 20, editor 23); `cargo fmt --all -- --check` and `cargo clippy --workspace --all-targets --locked -- -D warnings` pass |

## v1.3.0 "UVs, UV bake, sculpt layers and Primer" (measured on the named VM, release binaries)

Details, limits and numbers: [CHANGELOG](docs/CHANGELOG.md), [PERFORMANCE](docs/PERFORMANCE.md), [SPEC](docs/SPEC.md), [BAKING](docs/BAKING.md), [BRAND](docs/BRAND.md), decisions D-67 to D-74.

| Item | Shipped | Measured (AMD Ryzen 7 3800X, 2 vCPUs, 3.9 GiB, llvmpipe LLVM 20.1.2) |
| --- | --- | --- |
| UV unwrap | `unwrap_mesh` in `gouge-mesh`: seams by dihedral angle, plane cuts on closed or failed charts (12 levels), LSCM with IC(0)-PCG, min-area-rectangle + shelf packing, measured distortion and texel density; `UvOptions`/`UvLayout`/`UvIsland` in core; CLI `gouge unwrap`, `gouge uv`, MCP `unwrap_uv`, `uv_info`, batch `unwrap`/`uv`; format v7 stores one layout per subtool; unwrap/clear undoable | sphere res 64 (38,460 tris): 20 islands, 0 fallback, mean 0.0041, max 0.0104, 52.7% coverage, 714.8 ms. head res 64 (46,660): 45 islands, mean 0.0079, max 0.1970, 364.5 px/unit (328.1..446.9), 48.6% coverage, 666.4 ms. head res 128 (186,660): 42 islands, mean 0.0036, max 0.1167, 63.7% coverage, 3,996.5 ms |
| Measured pass: unwrap quality | Failed LSCM charts are cut and re-solved instead of keeping planar fallbacks; slivers excluded from the distortion maximum; chart-cut depth 5 -> 12 | res-64 test scene (46,856 tris): islands 23 -> 56, fallback islands 4 -> 0, mean distortion 0.1188 -> 0.0078, max distortion 654.2205 -> 0.1959, coverage 52.2% -> 52.3%, unwrap 665 -> 629 ms (time within noise) |
| UV-space baking | Six maps through the UV layout: normal (tangent from per-triangle UV tangents or object space), AO, cavity, curvature, thickness, colour; per-map resolutions; 8-bit PNG, 16-bit PNG and half-float EXR written in-house; edge-bleed padding; CLI `bake --space uv`, MCP `bake_maps`, batch `bake`, editor **Bake maps** panel (Space, Format, Normals, six maps, resolution, per-map grid, progress, file sizes); world bake kept (`--space world`) | head res 64 UV layout (48.6% coverage), 6 maps at 1024, PNG 8: 8,507.5 ms; PNG 16: 8,938.6 ms; EXR: 8,804.3 ms (6,308,153 B per map); normal only at 2048 EXR: 1,841.2 ms (25,198,905 B); 6 maps at 512 PNG 8: 2,459.8 ms; world 3 maps at 1024: 4,063.3 ms |
| UV view and colour map | **UV tab**: seam angle/padding/atlas, **Unwrap** worker with progress, **Clear**, measured stats, atlas canvas (checker, island tints, seams, theme-aware), **Export OBJ + UVs**; Paint tab **Colour map** export (`color.png`, sRGB 8-bit) | atlas view 256 px rendered as an egui texture; colour-map export 128/512/1024/2048 px from the painted surface |
| Sculpt layers | Cards in Subtools with mute, up, down, bake, delete, inline rename and opacity slider; `rename_layer` and `move_layer` undoable in core; CLI `layer-move`, MCP `move_layer`, batch `layer_move` | 2-layer test scene saved in a 2.27 MB `.gouge` file (head res 64 + UVs); reorder and rename undo with one step each |
| Primer UI and Octicons | `theme.rs` rewritten with `@primer/primitives` tokens for dark and light, 4 px spacing, Primer buttons/inputs/cards; top-bar sun/moon toggle; `--theme dark|light`; light renderer backdrop; 44 unmodified Octicons rasterized to 64x64 RGBA masks by `scripts/gen-octicons.py` (no typed glyphs or emoji); six-tab inspector grid (2 rows x 3) | editor screenshots at 1440 x 900 in both themes via `gouge-editor --screenshot` on llvmpipe (software Vulkan; no hardware GPU on the VM) |
| Tests and showcase | 170 tests (169 pass, 1 UV-bake timing helper ignored) in core 65, mesh 47, app 17, MCP 17, CLI 23; `scripts/bench-v13.sh`, `scripts/build-v13-showcase.sh`; 16 new showcase files in `examples/renders/` and `assets/showcase/` | `cargo test --workspace --locked`, `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings` all pass |

## v1.2.0 "Subdivision, masks, brushes and maps" (measured on the named VM, release binaries)

Four items from the v1.1.0 gap list, all shipped. Details, limits and numbers: [CHANGELOG](docs/CHANGELOG.md), [PERFORMANCE](docs/PERFORMANCE.md), [SPEC](docs/SPEC.md), [BRUSHES](docs/BRUSHES.md), [BAKING](docs/BAKING.md), decisions D-62 to D-66.

| Item | Shipped | Measured (AMD Ryzen 7 3800X, 2 vCPUs, 3.9 GiB, llvmpipe) |
| --- | --- | --- |
| Subdivision levels | Multires (subdivide, sculpt high, step down, edit base, detail kept on return) shipped in v0.3.0 and sped up in v1.0.0; v1.2.0 adds `delete_lower_levels` (active level becomes the new base), CLI `delete-lower`, MCP `delete_lower_levels`, batch `delete_lower` and editor **Delete lower**, all undoable; format stays v6 | sphere 64 -> 128 (batch): subdivide 131.8 ms (1,880 blocks); inflate at level 1, 3 dabs, 4.2 ms (65 blocks); inflate at level 0, 1 dab, 67.8 ms (34 blocks plus upward propagation); clay at level 1, 1 dab, 8.6 ms (64 blocks); 2-level file 7,012,860 B |
| Masking and selection | Mask brush, unmask, group/cavity masks, grow, shrink, invert, clear, per-level storage and the blue `--view mask` tint shipped in v0.4.0/v0.5.0; v1.2.0 adds `mask_all`, soft masks with `blur_mask` (1 to 16 box-filter passes), CLI `mask-all`, `mask-blur`, MCP `mask_all`, `blur_mask`, batch steps and editor **Mask all**, **Blur**; selection is polygroups | head res 128: mask brush 24 dabs, 146 blocks, 13.9 ms; grow 1 step 23.1 ms (200 protected cells); blur 1 step 154.0 ms; blur 4 steps 633.2 ms; `mask_all` 36.6 ms (1,195,008 cells, 2,456 blocks); invert 37.9 ms; clear 0.6 ms |
| Brush quality | `Falloff::Curve` + `FalloffCurve` (33 samples, 2 to 16 control points) with editor curve graph (drag, click to add, double-click to remove), CLI `--falloff curve --falloff-curve`, MCP `falloff_curve`, batch; new brushes **clay**, **trim**, **polish** (11 brushes total) with rail icons | sphere res 128, one dab, radius 0.1 strength 0.6: draw 1.5 ms / 39 blocks; clay 1.9 ms / 40; trim 1.5 ms / 4; polish 3.6 ms / 39; inflate linear 1.7 ms / 46; inflate narrow curve 1.5 ms / 4; inflate 9-point curve 1.6 ms / 46 |
| Maps and export | `bake_volume`, `write_bake_files`, `decode_png_map` in core: normal (world-space), AO and cavity PNG maps at 16 to 4096 px from six orthographic views; CLI `bake`, MCP `bake_maps`, batch `bake`, editor **Bake maps** panel in Export with resolution, view, map checkboxes, folder picker, worker thread, progress bar, percent and file sizes | stone head res 128 with stone strokes (188,080 triangles, front view, 31.2% coverage): 256 px 465.9 ms; 512 px 1,766.9 ms; 1024 px 6,720.3 ms on 2 threads (364,731 B normal, 69,434 B AO, 146,472 B cavity) and 11,784.8 ms on 1 thread; editor 512 bake 1,714 ms on the worker thread |

## v1.1.0 "Feel" (measured on the named VM, release binaries)

Four items from the v1.0.0 gap list, all shipped. Details, limits and numbers: [CHANGELOG](docs/CHANGELOG.md), [PERFORMANCE](docs/PERFORMANCE.md), [SPEC](docs/SPEC.md), decisions D-57 to D-61.

| Item | Shipped | Measured (AMD Ryzen 7 3800X, 2 vCPUs, 3.9 GiB, llvmpipe) |
| --- | --- | --- |
| Full symmetry | X, Y, Z mirrors combine with 1 to 32 radial copies around Y; images on the same world point dedupe; applies to sculpt strokes, polypaint and polygroup paint. CLI `symmetry`, `--symmetry-y/z`, `--radial` on `new` and `brush`; MCP `set_symmetry {x,y,z,radial}`; editor X/Y/Z + Radial row in Sculpt; `.gouge` v6 with v1 to v5 still opening | sphere res 128, one inflate dab: plain 1 dab, 36 blocks, 0.9 ms; mirror X 2 dabs, 72 blocks, 1.5 ms; X+Y+Z 8 dabs, 288 blocks, 6.0 ms; radial 4 4 dabs, 144 blocks, 3.0 ms; radial 8 8 dabs, 284 blocks, 6.1 ms; radial 16 + X+Y+Z 64 dabs, 1,136 blocks, 49.6 ms |
| Lazy mouse | `--lazy R` in world units (0 = off); brush anchor stays `R` behind the cursor on a smoothed path and catches up at stroke end; live sessions equal one-shot strokes; editor slider 0 to 0.20 | sphere res 128, 49-point saw-tooth arc radius 0.05: lazy 0 -> 278 dabs, 80 blocks, 64.7 ms; lazy 0.05 -> 51 dabs, 64 blocks, 12.8 ms; lazy 0.12 -> 50 dabs, 64 blocks, 12.1 ms |
| Editor polish | Sculpt tab Symmetry **X** **Y** **Z** buttons, Radial 1 to 16, Lazy mouse slider; viewport **Front**, **3/4**, **Side**, **Back**, **Top** presets and **Wire** toggle; `[` / `]` radius x0.9 / x1.1, `,` / `.` strength -0.05 / +0.05 with no text focus; material swatch stores the active subtool material | headless 1440 x 900 Sculpt-tab screenshot 181.4 ms; headless input test clicks every new control and presses the keys at 900 px |
| Per-subtool materials | `extract_doc_mesh_materials` gives per-vertex material slots; shader palette of the four built-in materials; `subtool-material`, MCP `set_subtool_material` (56 tools), batch `subtool_material`; `render --json` and `render_viewport` report `subtool_materials` | sphere (clay) + torus (terracotta) + cube (graphite), 230,584 triangles: extraction 58.3 ms, render 73.2 ms, PNG 121,448 bytes; all-clay copy: 56.5 ms, 73.3 ms, 121,729 bytes |

## v1.0.0 "Parity" (measured on the named VM, release binaries)

Six requested items, five shipped and one left out with its reason. Details, limits and numbers: [CHANGELOG](docs/CHANGELOG.md), [PERFORMANCE](docs/PERFORMANCE.md), [SPEC](docs/SPEC.md), decisions D-51 to D-56.

| Item | Shipped | Measured (AMD Ryzen 7 3800X, 4 vCPUs, 7.9 GiB, llvmpipe) |
| --- | --- | --- |
| Morph layers | `layers`, `layer-add/select/strength/mute/remove/bake`, batch steps, 7 MCP tools, editor **Morph layers** rows in Subtools at 900 px, `.gouge` v5 with v1 to v4 still opening | stone head res 256: recorded 4-dab stroke 117.6 ms sim (1,271 blocks), strength 117 to 125 ms, mute 135 to 143 ms, bake 146.6 ms (whole CLI call incl. load/save) |
| Fast split by polygroup | grid-based split on every level, keeps all levels, masks, polygroups, polypaint; reports `levels`, `masks_kept`, `groups_kept`, `colors_kept` | res 192 sphere: **2,079.9 ms** (v0.5.0: 57,993 ms, 27.9x); 3-level 96/192/384: 2,463.4 ms, 3 levels and all attributes kept on both parts |
| Join remesh keeps data | attributes carried to the new grid, higher levels kept by delta propagation | res 192 sphere + cylinder: 3,560.3 ms (v0.5.0: 4,706.2 ms); 2-level test: `higher_levels_kept 1`, 45 mask, 45 group and 45 colour blocks kept |
| Faster low-level propagation | only blocks above changed low blocks + cached trilinear patch | 3-level head base stroke: **241 / 266 / 277 ms** (about 9.1 to 9.95 s before) |
| Edge-loop retopology | tangent direction field (guides + curvature), alignment-ranked pairing with augmenting paths, loop tracing, honest baseline and before/after distance | stone head res 128, target 2000: **83.62% quads** (plain 87.44%), 433 loops, mean loop length 8.25, 99.11% of quads on loops of 4+ quads; distance before and after 0.0015 mean / 0.0181 max |
| Adaptive remesh density | **not shipped**; one resolution per level is assumed by the block grid, resampler, extraction, propagation, split, retopo and file format; left out rather than half-built with regression risk | not measured |

## Showcase

### v1.8.0 images (script `scripts/build-v18-showcase.sh`)

![v1.8.0 offset-shell cage and cone AO on the head](assets/showcase/v18-cage-offset-margin-plus-ao.png)

- `v18-uv-udim-normal_1001.png`, `v18-uv-udim-normal_1002.png`, `v18-uv-udim-ao_1001.png`, `v18-uv-udim-ao_1002.png` — per-tile UV bake files of the two-tile (1001 + 1002) layout after hand edits, packing and the edge pick.
- `v18-cage-ray-ao.png`, `v18-cage-offset-margin-plus-ao.png`, `v18-cage-offset-margin-minus-ao.png`, `v18-cage-offset-normal.png` — the same head baked through the Cage ray and the Offset shell at margin +0.02 and -0.02, plus the offset-shell normal map.
- `v18-cage-offset-normal-exr32.exr`, `v18-cage-offset-ao-exr32.exr`, `v18-ao-cone64.exr`, `v18-curvature.exr` — 32-bit float EXR outputs.
- `v18-ao-baseline.png`, `v18-ao-cone64-raw.png`, `v18-ao-cone64-denoised.png` — hemisphere AO against 64-ray cone AO without and with the denoise pass.
- `v18-orbit-frame-000.png`, `v18-orbit-frame-012.png`, `v18-orbit-turntable.gif`, `v18-orbit-turntable.webp` — camera-orbit turntable frames, per-frame-palette GIF and animated WebP.
- `v18-editor-uv-dark.png`, `v18-editor-uv-light.png`, `v18-editor-cage-dark.png`, `v18-editor-cage-light.png`, `v18-editor-orbit-dark.png`, `v18-editor-orbit-light.png` — **UV** and **Export** tabs at 1440 x 900 in both Primer themes.

### v1.6.0 images (script `scripts/build-v16-showcase.sh`)

![v1.6.0 clip-curve stroke mode](assets/showcase/v16-clip-stroke.png)

- `v16-clip-plane.png`, `v16-clip-stroke.png` — the same sphere with a draw bump after a Clip curve cut in Plane mode (whole solid) and Stroke mode (dab swath on one fitted plane).
- `v16-bake-live.png`, `v16-bake-baked.png` — the three-level sphere with two deformers live, and after Bake to mesh (levels 24 / 48 / 96 kept, layer kept).
- `v16-shell-copy.png`, `v16-thickness-multiray.png` — the shell subtool extracted with the copied mask, colour, polygroup and layer, and the Mask view after a 9-ray 60-degree check with Mark thin cells.
- `v16-editor-clip-dark.png`, `v16-editor-clip-light.png` — **Sculpt** tab with the Cut row (Plane / Stroke) and clip-curve selected, in both themes at 1440 x 900.
- `v16-editor-shell-dark.png`, `v16-editor-shell-light.png` — **Shell** tab with Copy attributes, Rays 9, Cone 60, the copied shell result and the void-aware thickness report, in both themes at 1440 x 900.
- `v16-editor-deform-dark.png`, `v16-editor-deform-light.png` — **Deform** tab on the three-level sphere with two deformers, in both themes at 1440 x 900.

### v1.5.0 images (script `scripts/build-v15-showcase.sh`)

![v1.5.0 editable deformers on the head](assets/showcase/v15-deform-live.png)

- `v15-hard-before.png`, `v15-hard-after.png` — the head with raised detail before and after hPolish, Trim outer and Flatten by plane.
- `v15-clip-curve.png` — the same head after one Clip curve cut along a 4-point path.
- `v15-deform-plain.png`, `v15-deform-live.png`, `v15-deform-baked.png` — the head plain, with bend + twist + taper + squash live as deformers, and after Bake to mesh.
- `v15-shell.png`, `v15-thickness-mask.png` — the extracted shell subtool from a masked cap (thickness 0.08, smooth 2) and the same shell with the thin cells masked by `thickness-check --mark`.
- `v15-editor-deform-dark.png`, `v15-editor-deform-light.png` — **Deform** tab with four deformers, in both Primer themes, 1440 x 900 (all controls above the fold).
- `v15-editor-shell-dark.png`, `v15-editor-shell-light.png` — **Shell** tab after extracting a shell and running the thickness check with Mark thin cells at 1440 x 900, in both themes.
- `v15-editor-sculpt-dark.png`, `v15-editor-sculpt-light.png` — **Sculpt** tab with the 17-brush rail and brush hint at 1440 x 900, in both themes.

### v1.4.0 images (script `scripts/build-v14-showcase.sh`)

![v1.4.0 material preview render](assets/showcase/v14-render-preview-clay.png)

- `v14-render-plain.png` against `v14-render-preview-clay.png` — the same sculpted head res 64 without and with material preview (cavity 0.8, curvature 0.8), 1024 x 1024 on llvmpipe.
- `v14-render-preview-stone.png` — the same preview render with the subtool material set to stone.
- `v14-curve-before.png`, `v14-curve-after.png` — the brow curve sculpted along (`gouge curve --apply`) on the head, before and after (the after uses preview).
- `v14-mask-1024.png` — the cavity mask exported through the UV layout as an 8-bit grey `mask.png` (18,440 B).
- `v14-editor-curves-dark.png`, `v14-editor-curves-light.png` — Sculpt tab **Curves** card with a surface spline overlay, control points and handle knobs, in both Primer themes.
- `v14-editor-preview-dark.png`, `v14-editor-preview-light.png` — Sculpt tab with **Material preview**, Cavity and Curvature and the **Dynamic topology** card (`--height 1200` shows the below-fold cards).
- `v14-editor-dyntopo-dark.png` — Refine on the fly on, active grid 192 v/unit, 419,890 triangles after a fine clay stroke refined the active level on the fly.
- `v14-editor-mask-dark.png`, `v14-editor-mask-light.png` — Paint tab mask view after importing `mask.png` through the UV layout, with the **Mask map** card (export and import).

### v1.3.0 images (script `scripts/build-v13-showcase.sh`)

![UV tab in the dark Primer theme: measured unwrap statistics and the UV atlas view](examples/renders/v13-editor-uv-dark.png)
![UV tab in the light Primer theme: measured unwrap statistics and the UV atlas view](examples/renders/v13-editor-uv-light.png)

*The real editor on the new **UV** tab at 1440 x 900 in the dark and light Primer themes after a real unwrap of the stone head (46,660 triangles, 45 islands, 0 fallback, mean distortion 0.008, max 0.197, 364.5 px/unit, 48.6% coverage; the status line shows the time of that run): unwrap controls, measured statistics, the atlas view with island tints and blue seams on the themed checker, and **Export OBJ + UVs**. Software Vulkan `llvmpipe (LLVM 20.1.2, 256 bits)`.*

![Export tab in the light Primer theme after a six-map UV bake](examples/renders/v13-editor-bake-light.png)
![Export tab in the dark Primer theme after a six-map UV bake](examples/renders/v13-editor-bake-dark.png)

*The real **Bake maps** panel after a six-map 512 px UV bake on a worker thread: Space World/UV, Format PNG 8/PNG 16/EXR, Normals Object/Tangent, all six maps, Resolution drag value + quick buttons, per-map resolution grid, folder, progress, status line with coverage and one row per file with its byte size (the time shown is from that run).*

![Subtools tab in the dark Primer theme with sculpt layer cards](examples/renders/v13-editor-layers-dark.png)
![Subtools tab in the light Primer theme with sculpt layer cards](examples/renders/v13-editor-layers-light.png)

*Sculpt layer cards in the Subtools tab: selection badge, mute, move up, move down, bake and delete Octicons, inline name, opacity slider, **Add layer** / **Base** / **Bake all**, with Blockout below and **Run blockout** on its header.*

![Paint tab in the light Primer theme with the colour map export](examples/renders/v13-editor-paint-light.png)
![Sculpt tab in the dark Primer theme](examples/renders/v13-editor-sculpt-dark.png)

*Paint tab with the colour palette, **Export colour map** (512/1024/2048 through the UV layout) and Insert mesh (left); Sculpt tab with the brush controls, falloff presets, Symmetry, Lazy mouse and Multires (right).*

![UV-space baked normal map of the stone head, 1024 px](examples/renders/v13-map-normal.png)
![UV-space baked curvature map, 1024 px](examples/renders/v13-map-curvature.png)
![UV-space baked colour map, 1024 px](examples/renders/v13-map-color.png)

*UV-space maps from `gouge bake head.gouge --out maps --space uv --res 1024 --maps all`: tangent-space normal (per-triangle UV tangent frame, `n * 0.5 + 0.5`), curvature (mean curvature approximation, convex brighter than 0.5, single-radius Laplacian), and the polypaint colour map through the UV layout. `v13-map-ao.png`, `v13-map-cavity.png`, `v13-map-thickness.png`, `v13-map-normal-16.png` (16-bit PNG) and `v13-map-normal.exr` (half-float EXR) are in the same folder. Uncovered pixels are black; the maps are padded by 4 px of edge bleed.*

### v1.2.0 images (script `scripts/build-v12-showcase.sh`)

![Editor Sculpt tab with the falloff curve editor open at 1440 x 900](examples/renders/v12-editor-falloff-curve.png)

*The real editor on the Sculpt tab at 1440 x 900 with **Curve** selected: the five falloff buttons (Smooth, Linear, Dome, Sharp, Curve) fit the inspector column, the curve graph shows the 6-point soft curve with its control points, and the brush rail has 11 buttons including Clay, Trim and Polish. Below the curve editor sit Symmetry, Lazy mouse and Multires with the new **Delete lower** button.*

![Editor Export tab with the Bake maps panel after baking three 512 px maps](examples/renders/v12-editor-bake.png)

*The real editor on the Export tab at 1440 x 900 after a real 512 px front-view bake of the stone head on the worker thread: **Bake maps** panel above Export with resolution, view, Normal/AO/Cavity checkboxes, folder field, **Bake maps** button, status line with time and coverage, **Last bake** and the three file sizes (1,714 ms measured).*

![Baked normal map of the stone head, 1024 px front view](examples/renders/v12-map-normal.png)
![Baked ambient occlusion map of the stone head, 1024 px front view](examples/renders/v12-map-ao.png)
![Baked cavity map of the stone head, 1024 px front view](examples/renders/v12-map-cavity.png)

*Baked maps from `gouge bake head.gouge --out maps --res 1024 --view front`: world-space normal (RGB `n * 0.5 + 0.5`), ambient occlusion (8-bit grey; soft darkening around the brows, nose and cheeks, mean 250 on this smooth clay head) and cavity (8-bit grey Laplacian at 4 voxels; ridges bright, cavities dark, with contour rings on the smooth blended shapes). Miss pixels are black; 31.2% coverage.*

![Multires: fine ridges at level 2 riding on a bulge sculpted at the base level](examples/renders/v12-multires.png)

*Multires: a res-64 sphere subdivided twice to 256 v/unit, four fine ridges sculpted at level 2, a broader arc at level 128, then a large bulge inflated at the base level 64; the render is back at level 2, where the fine detail rides on the base-level bulge.*

![Four rows of brushes: draw bumps, clay pads, trim-cut tops and polished tops](examples/renders/v12-brushes.png)

*Brush rows on a res-144 sphere, top to bottom: five **draw** bumps (reference), five **clay** pads (flat layers), five bumps shaved flat by **trim**, and five bumps rounded by **polish** (trim plus neighbour relaxation). All real CLI strokes, rendered in one clay frame.*

![Masked sphere: blurred blue mask band with inflate bumps outside it](examples/renders/v12-mask.png)

*Soft mask and protection: a mask band painted across the equator of a res-128 sphere, grown 2 steps and blurred 4 steps, then rows of inflate bumps above and below plus one dab in the band centre that changed nothing. Rendered with `--view mask`; the blue tint is the real mask, fading at the band edges.*

### v1.1.0 images (script `scripts/build-v11-showcase.sh`)

![Radial and mirror symmetry: eight folds around Y, mirrored top to bottom](examples/renders/v11-radial-symmetry.png)

*Full symmetry: one inflate stroke on the front of a res-144 sphere with `--radial 8 --symmetry-y`, rendered in stone material (1200 x 1200, supersample 2). Eight radial copies around Y, each mirrored across Y = 0, all from one 5-point path.*

![Lazy mouse against a plain stroke on the same saw-tooth path](examples/renders/v11-lazy-mouse.png)

*Lazy mouse: the same 17-point saw-tooth stroke with radius 0.03 on two res-96 spheres. Left: `--lazy 0.12` follows a smoothed line and still reaches the end point. Right: lazy off records every bump. Both strokes are real CLI strokes on one two-subtool document, rendered in one merged pass.*

![Per-subtool materials in one merged render: clay sphere, terracotta torus, graphite cube](examples/renders/v11-subtool-materials.png)

*Per-subtool materials: one merged render of three subtools set to clay, terracotta and graphite with `--material` on `subtool-add` (1400 x 700, supersample 2). Before v1.1.0 the whole frame took one material.*

![Editor Sculpt tab with symmetry, radial, lazy mouse and camera presets at 1440 x 900](examples/renders/v11-editor-sculpt.png)

*The real editor on the Sculpt tab at 1440 x 900: the **Symmetry** row (X, Y, Z, Radial) and **Lazy mouse** slider sit between Falloff and Multires, and the viewport bottom-left has the **Front**, **3/4**, **Side**, **Back**, **Top** presets and the **Wire** toggle. The hint line sits above them without overlap.*

### v1.0.0 images (script `scripts/build-v10-showcase.sh`)

![Morph layer applied: a brow ridge on the stone head](examples/renders/v10-layers-applied.png)
![Morph layer muted: the same head back at its base](examples/renders/v10-layers-muted.png)

*Morph layer: a 4-dab inflate recorded into the layer "brow ridge" on the res-128 stone head (`v10-layers-applied.png`, left) and the same document with the layer muted (`v10-layers-muted.png`, right; byte-identical render to `v10-layers-base.png`).* 

![Polygroup split: the source part with the removed cap](examples/renders/v10-split-source.png)
![Polygroup split: the new part with its mask, colour and group](examples/renders/v10-split-part.png)

*Fast split by polygroup at the same camera: the source subtool with the brow cap removed (left) and the new subtool `· group 2` (right), both in `--view polygroup`. The cut follows the voxel-grid polygroup boundary and is still a voxel staircase; masks, polygroups and colour are copied to both parts.*

![Loop-guided retopology wireframe](examples/renders/v10-retopo-loops.png)
![Editor Subtools tab with the Morph layers section at 1440 x 900](examples/renders/v10-editor-layers.png)

*Left: `gouge render --retopo 2500 --wireframe` with edge-loop guided quad pairing on the res-128 stone head. Right: the real editor on the Subtools tab at 1440 x 900; the **Morph layers** section sits below the subtool list and the Add layer button is at y = 714..730, inside the viewport without scrolling.*

### v0.6.0 blockout images (script `scripts/build-blockout-showcase.sh`)

![Mushroom house blockout from the offline prompt grammar](examples/renders/v06-mushroom-blockout.png)

*Prompt blockout: `gouge blockout mushroom.gouge --prompt "mushroom house" --seed 7 --res 96 --smooth 1`, rendered at 1200 x 1200 with clay material. The grammar builds a domed cap with a chimney, a thick stem, two window bumps, a door and a base step as one smooth signed-distance union (72,704 triangles).*

![The same mushroom blockout after brush strokes and polypaint](examples/renders/v06-mushroom-refined.png)

*The same generated volume after real sculpting on the blockout: draw passes raised a ridge around the front of the cap and a band on top, an inflate stroke thickened the stem, a smooth pass softened the cap edge, and polypaint coloured the cap red, the stem pale and the door dark (72,784 triangles, painted view).*

![Dragon skull blockout from the offline prompt grammar](examples/renders/v06-dragon-skull-blockout.png)

*`gouge blockout --prompt "dragon skull" --res 96 --smooth 1` in stone material: cranium, snout, lower jaw, brow ridges, cheeks and two swept horns, with subtracted eye sockets, nostrils and a mouth gap (62,356 triangles). It shows a different prompt producing a clearly different volume from the mushroom house.*

![Mushroom silhouette image inflated into a blockout](examples/renders/v06-image-mushroom-blockout.png)

*Image blockout from the checked-in 64 x 64 `examples/blockout/mushroom.png` silhouette (`gouge blockout --image ... --res 96 --smooth 1 --depth-scale 0.45`), terracotta material. The silhouette is inflated into a rounded slab with the cap thicker than the stem; the blocky rim is the coarse res-96 voxel grid, ready for remeshing or brushes (26,220 triangles).*

![Asymmetric arrow image mirrored across X](examples/renders/v06-image-arrow-mirrored.png)

*`gouge blockout --image examples/blockout/arrow.png --res 96 --smooth 1 --depth-scale 0.45 --mirror-x`: the asymmetric arrow PNG is mirrored across X = 0, so the inflated slab is symmetric left to right (17,532 triangles).*

![Editor Blockout section on the Subtools tab](examples/renders/v06-editor-blockout.png)

*The editor after opening the refined mushroom: the **Blockout** section sits at the top of the **Subtools** tab with the prompt, image path hint, seed, resolution, smooth passes, Mirror X, Hosted (Stability), the **Run blockout** button and the preset hint, above the subtool list. The five-tab row is unchanged. The stored prompt shows "mushroom house" because the document was created by the CLI; Run blockout starts a new document or adds a new active subtool.*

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

*Real retopology output: `gouge render head.gouge --retopo 2500 --wireframe` on the stone head at 256 voxels per unit. The rendered mesh is the retopology mesh itself (target 2500 quads; the drawn lines are its triangle edges after quad pairing). It is quad-dominant and, as a v0.6.0 render, uses the plain pairing without edge-loop guidance; v1.0.0 adds loop-guided pairing, shown in `v10-retopo-loops.png` below.*

![A subtool split off by polygroup](assets/showcase/subtool-split.png)
![Two subtools in one document](assets/showcase/subtools.png)

*Subtools: left, the part split off a sphere by polygroup (`gouge subtool-split --group 2`, all other subtools hidden, terracotta): the cut edge is voxelized and blocky, as documented. Right, one document with two subtools at 96 voxels per unit, one moved with `subtool-add --offset`; the merged render shades both with one material, which is a stated limit.*

![Polypainted stone head in colour](assets/showcase/polypaint-head.png)

*Polypaint: the stone head with `gouge paint` colour strokes (terracotta cheeks, gold brow, violet lips, blue around the eyes) rendered with `--view painted` (clay material, 1200 x 1200, supersample 2). Colours are stored per grid cell in the document and exported as vertex colour in OBJ and PLY.*

![Masked sculpt with the blue mask overlay](assets/showcase/mask-overlay.png)

*A protection mask made by painting polygroup 2 on the brow, `gouge mask-group --group 2` and `gouge mask-grow --steps 1`, rendered with `--view mask`. The blue overlay is the real mask; masked cells are skipped by sculpt, colour and fill brushes.*

![Polygroup colour view of the stone head](assets/showcase/polygroups.png)

*Real polygroup view (`--view polygroup`): four groups painted with `gouge group-paint` on the head at 256 voxels per unit, each shaded with a distinct colour through the vertex colour pipeline.*

![Insert mesh: sphere with a rotated cylinder joined by remesh](assets/showcase/insert-mesh.png)

*Insert mesh: sphere at 192 voxels per unit, then `gouge insert-mesh --shape cylinder --at "0.52,0.10,0" --size 0.42 --rotation "0,0,25"`. The default remesh join produced one 505,548-triangle level (stone material, 1200 x 1200, supersample 2).*

![The Gouge editor](assets/showcase/editor.png)

*The editor retaken in painted view: `gouge-editor --screenshot assets/showcase/editor.png --open paint-head.gouge --view painted --tab paint --width 1440 --height 900`. The **Paint** tab is active in the inspector tab row (Sculpt, Paint, Topology, Subtools, Export), with the view switch (Clay, Painted, Mask, Groups), colour palette, hex field and Pick, the colour brush toggle, Fill, Fill group, Clear paint, painted cell and block counts, Insert mesh (shape, size, X/Y/Z rotation, Mirror X, Remesh join, optional OBJ path, Insert) and the start of the Mask section. Tabs keep the 900 px layout usable. This capture predates the v1.3.0 Primer restyle (five tabs, dark Meridian tokens); the current look is shown in the v1.3.0 images above. Status bar: resolution, triangles, volume memory and undo history memory. Viewport: painted stone head at 256 voxels per unit, 750,576 triangles.*

![13.7 million triangles rendered on llvmpipe](assets/showcase/ten-million.png)

*A sphere at 1200 voxels per unit with one draw stroke: 13,701,380 triangles, rendered at 1024 x 1024 on llvmpipe. See [docs/PERFORMANCE.md](docs/PERFORMANCE.md) for the measured numbers.*

## Features (through v1.8.0)

### Sculpt engine (`gouge-core`)

- v1.8.0 additions: hand UV editing (per-edge seam picking, island move / rotate / scale with UV grid snapping, packing with margin, rotate-to-fit and fill ratio, UDIM tiles 1001 to 1100 with per-tile bakes and global OBJ UVs), offset-shell cage projection (`CageMode::Offset`) with a per-vertex bake margin and coverage per map, cone-traced AO with denoise, 32-bit float EXR (`BakeFormat::Exr32`), camera-orbit turntable frames, per-frame GIF palettes and an animated WebP encoder, undoable UV layout edits via `replace_active_uv_layout`, and `.gouge` format v11.
- v1.7.0 additions: high-to-low cage baking (normal, AO, curvature; field-resample bake kept as a separate labelled mode; orange cage preview in the viewport), smoothed vertex tangents in tangent normal maps, lasso and soft selection with selection-to-mask and mask-to-selection, selective AO/curvature bakes, painted seams unwrap and several UV sets, turntable PNG sequence and GIF export, multi-scale `ao_wide` and `curvature_wide` maps, and the **Select** view. `.gouge` moves to format v10.
- v1.6.0 additions: clip-curve **Stroke** mode (dabs on one fitted plane, mask and symmetry aware, dynamic topology, layers and redo dabs; **Plane** mode unchanged); `bake_deformers` keeps every higher multires level and resamples layers; `extract_shell` copies mask, colour, polygroups and active-level layers by default (`copy: false` opts out); `thickness_check` traces 1 to 9 rays on a 0 to 60 degree cone and reports `void_cells` where a ray re-enters solid.
- v1.5.0 additions: hard-surface brushes `hpolish`, `planar`, `trim-outer`, `trim-inner`, `clip-curve`, `flatten-plane` (17 brushes total); non-destructive per-subtool deformers (bend, twist, taper, squash; axis and strength; apply at extraction, undo/redo, `bake_deformers`); shell extraction from a masked, painted or any region with thickness and smoothness; thickness and cavity check with thin regions, min/mean thickness and mark-to-mask; `.gouge` format v9.
- Sparse voxel/SDF volume: 8 x 8 x 8 cell blocks, 9 x 9 x 9 float samples per block, active blocks only near the surface, plus a narrow solid z-range per block column for the interior.
- Brushes (17): **draw**, **inflate**, **smooth**, **flatten**, **clay**, **trim**, **polish**, **pinch**, **grab**, **mask**, **unmask**, **hpolish**, **planar**, **trim-outer**, **trim-inner**, **clip-curve** and **flatten-plane**.
  - Negative strength carves with **inflate**, **flatten**, **pinch** and **smooth**; **clay** cuts a layer; **trim** fills valleys; **polish** trims inward and relaxes.
  - Masked cells are skipped by every brush except unmask.
- Brush radius, strength, falloff (`smooth`, `linear`, `dome`, `sharp`, or a custom **curve** from 2 to 16 control points baked into 33 samples), and dab spacing. Details in [docs/BRUSHES.md](docs/BRUSHES.md).
- Stroke buffering: points snap to the surface, dabs are spaced along each path, and one stroke is one undo step.
- **Full symmetry** (v1.1.0): mirror planes X = 0, Y = 0 and Z = 0 combine (up to 8 images) and `radial` copies (1 to 32) rotate around the Y axis; images that land on the same world point within 1e-6 units are applied once, so strokes on a plane or axis are not doubled. Applies to sculpt strokes, polypaint and polygroup paint. `SculptDoc::symmetry()`, `set_symmetry(Symmetry)`, `radial_count()`; `BrushParams.symmetry_y`, `symmetry_z`, `radial`; `StrokeSpec` per-call overrides. Symmetry is a document flag, not an undo step.
- **Lazy mouse** (v1.1.0): `BrushParams.lazy` (world units, 0 = off). The dab path becomes a smoothed path sampled every `max(0.2 * lazy, voxel)`, and the brush anchor stays `lazy` behind the cursor, re-spaced with the normal dab spacing; at stroke end the anchor catches up to the final point. Lazy 0 is the plain path, so old strokes and golden hashes are identical.
- Local undo and redo: a stroke entry stores only the first-touch blocks it changed (shared read-only block data) plus its dabs; redo restores them and replays the dabs. A remesh entry stores the volume before the remesh. History budget is 1 GiB by default (adjustable), the oldest entries are dropped over budget and the newest is always kept. History is not saved in `.gouge` files.
- **Multires levels**: a stack of complete sparse levels. `levels[0]` is the base; each `subdivide` doubles the resolution (up to 6 levels and 8192 voxels per unit). Sculpting at a high level stores detail only there; `set-level` switches the active level at any time without an undo step; `delete-higher` drops the levels above the active one; since v1.2.0 `delete-lower` drops the levels below the active one and makes the active level the new base (undoable, layers on kept levels renumbered). A change on a lower level propagates its low-frequency delta into every higher level, so detail sculpted higher up survives stepping down and back up; since v1.0.0 only blocks above changed low blocks are visited and the low-field patch is cached (the 3-level head base stroke takes 0.24 to 0.28 s instead of about 10 s, and the result is tested equal to the full pass). Undo/redo records the level; undoing a lower-level stroke restores the propagated blocks on all higher levels, and undoing a remesh restores the levels it removed. `set_level` is not an undo step.
- **Morph layers** (v1.0.0, UI and list edits in v1.3.0): non-destructive field offsets on the active multires level of the active subtool: `add_layer`, `select_layer`, `set_layer_strength` (-1..1), `set_layer_muted`, `remove_layer`, `bake_layer`, `layers_info`, plus `rename_layer` (non-empty, undoable) and `move_layer` (reorder with selection following, undoable). The evaluated level is `clamp(base + sum(effective * delta))` computed from the exact stored base, so strength changes and mutes do not drift. With a layer selected, strokes on that level record into it divided by its strength instead of editing the base; layers are level-local (no propagation). Strength, mute, remove and bake are undoable (one step each); selecting is not. A split clears layers, remesh and `delete-higher` prune layers on removed levels, merge keeps them on the merged level, and undo/redo restores them.
- **Remesh polish**: trilinear resampling to a new resolution (voxels per unit or millimetres, 100 mm per unit) with 0 to 4 smoothing passes, plus `snap_grid` (origin on a whole new voxel), `project` (up to 4 Newton steps onto the old zero level set) and `fill_holes` with a block limit (default 64) for sealed cavities. Since v1.0.0 remesh **keeps higher levels** (the delta is propagated into them), **carries masks, polygroups and colour** to the new grid by the nearest old grid point (`higher_levels_kept`, `masks_kept`, `groups_kept`, `colors_kept` in its stats) and prunes layers on the remeshed level. Remesh acts on the active level and is undoable. **Adaptive density is not implemented**: one resolution per level is assumed by the block grid and extraction, and that is why the conditional v1.0.0 item was left out.
- Parallel field edits, remesh resampling, smoothing and dual-contouring extraction on all CPU cores (capped at 16 threads), with deterministic output for any thread count (`--threads N`, `GOUGE_THREADS`).
- `.gouge` files, **format version 11**: magic, version, JSON header with the subtool list, the document symmetry (`symmetry_x`, `symmetry_y`, `symmetry_z`, `radial`, v6), each subtool's selected layer and layer list (name, level, strength, muted, delta block coordinates), its UV sets with an active set index, an active UDIM tile, rotate-to-fit, per-island tile and painted seams (v10; `uv` in v7 to v9; tile and island map in v11), curves and dynamic topology (v8) and deformers (v9), then per level `res`, `origin`, solid columns and sorted block, mask, group, colour and selection coordinates, then each level's sample, mask, group, RGB colour and selection blocks, each layer's 729-float delta blocks, the `u16` UV pairs of each set and the `u32` triangle-to-island indices per set (v11). Versions 1 to 10 open with defaults (tile 0 = UDIM 1001, active tile 0, rotate-to-fit true, derived island map) and rewrite as v11; older Gouge builds reject v11 with the version error. Deterministic byte output. See [docs/SPEC.md](docs/SPEC.md).
- **Polygroups and masks** (v0.4.0): face sets over the grid with ids 1..255 (0 = ungrouped), stored per block per level. `paint_group` (sphere paint on band cells), `fill_group` (whole surface of the active level; does not stop at painted borders), `clear_groups`, `groups_info`. Mask operations: `mask_by_group` with invert, `grow_mask`, `shrink_mask` (6-neighbour layers), `invert_mask`, `clear_mask`. All undoable. Masks and polygroups survive level switches and save/load; a new subdivided level starts empty; since v1.0.0 remesh and split keep them (before v1.0.0 a remesh dropped them on the remeshed level).
- **Subtools** (v0.4.0): several volumes per document, each with its own name, level stack, active level, visibility and material. `add_subtool`, `switch_subtool`, `rename_subtool`, `set_subtool_visible`, `set_subtool_material`, `duplicate_subtool`, `remove_subtool`, `merge_subtool` (boolean union on the active level; source resampled when needed; higher levels of the active subtool dropped, layers on the merged level kept with a refreshed base), `apply_split`. Undoable and saved. `split_by_polygroup` since v1.0.0 keeps every level, mask, polygroup and colour on both parts (v0.4.0 kept only the active level and lost masks and polygroups).
- **Polypaint** (v0.5.0): colour is stored per grid cell in sparse RGB blocks (`Volume.color`, 729 RGB samples per 8 x 8 x 8 cell block, 2,187 bytes), per level. `paint_color(points, radius, color, strength)` blends surface cells along the snapped points (mask weakens the blend; since v1.1.0 the full symmetry images apply); `fill_color` fills the whole surface; `fill_group_color` fills one polygroup; `clear_color`; `color_info`; `pick_color` reads the blended colour at a point. Painted cells are saved in `.gouge`; unpainted areas keep the plain base colour. Since v1.0.0 remesh carries colour to the new grid and split copies it to both parts on every level (v0.5.0 remesh dropped colour on the remeshed level); merge and retopology sample or transfer colour; decimation averages colours on collapse. **Limit:** colour is per grid cell, so colour resolution follows the voxel grid; pure black reads as unpainted.
- **Masks** (v0.5.0): `mask_by_cavity(threshold, invert)` masks surface cells whose discrete-Laplacian cavity curvature is above the threshold (inverse world units, default 1.0); `grow_mask` now uses a local block map and is 5 to 7 times faster (79 to 117 ms per step on the res-256 sphere). Masked cells are skipped by sculpt, colour and fill brushes. Since v1.2.0 `mask_all()` masks every surface cell and `blur_mask(steps)` (1 to 16 box-filter passes) makes a soft mask; the mask brush weights by the falloff curve. Selection uses polygroups (paint, fill, mask by group, split by group); there is no lasso or rectangle selection tool.
- **Map baking** (v1.2.0, extended in v1.3.0): the world-space bake `bake_volume(&Volume, &BakeOptions, progress)` still writes `normal.png` (world-space RGB), `ao.png` and `cavity.png` (8-bit grey) by orthographic ray marching in one of six views at 16 to 4096 px. Since v1.3.0 **UV-space baking** (`bake_uv_maps`) rasterises the saved UV layout and writes `normal` (tangent or object space), `ao`, `cavity`, `curvature`, `thickness` and `color` at per-map resolutions in 8-bit PNG (`{map}.png`), 16-bit PNG (`{map}_16.png`) or half-float RGB OpenEXR (`{map}.exr`), with edge-bleed padding and worker-thread rows; deterministic across thread counts. **Limits:** the active level only; tangent normals use per-triangle UV tangents; no cage/high-to-low transfer, alpha, tiling or 32-bit float EXR; curvature/AO are single-scale estimates and thickness is a capped inward march; see [docs/BAKING.md](docs/BAKING.md).
- **UV unwrap and atlas** (v1.3.0): `unwrap_mesh(&Mesh, &UvOptions)` in `gouge-mesh` cuts seams by dihedral angle (15..=170 degrees, default 66), splits non-disk charts, charts over 8,000 triangles and charts whose LSCM solve fails with centroid planes (up to 12 levels deep), flattens disk charts with LCSM solved by IC(0)-PCG (CGLS fallback, planar warm start, two pinned boundary vertices), rotates islands to their minimum-area rectangle and shelf-packs them into `[0,1]^2` with one binary-searched scale and `padding_px` spacing. Reports islands, fallback count, area-weighted mean and max angular distortion, mean/min/max texel density, coverage and time; `UvLayout` stores one `[u, v]` pair per triangle corner and is saved per subtool in `.gouge` format v7 (u16 quantised). Unwrap and clear are undoable. OBJ export writes `vt` and `f v/vt/vn` when the layout is current (`--no-uvs` omits them). **Limits:** automatic seams only (no seam painting or UV editing), no UDIM, LSCM is conformal not area-preserving, and a layout is refused by UV bake/export when the mesh triangle count has changed since it was made.
- **Insert mesh** (v0.5.0): `insert_volume` builds a starter shape (`sphere`, `cube`, `cylinder`, `cone`, `torus`, `head`, `blob`) or a voxelized OBJ on the active grid and min-unions it into the active level: world position, size of the largest dimension, XYZ Euler rotation in degrees, optional X mirror. `remesh_join` then resamples the level at the same resolution with detail projection (`--no-remesh` / `remesh_join: false` skips it). Each step is undoable. Since v1.0.0 the join remesh keeps higher levels and carries masks, polygroups and colour to the new grid; the res-192 sphere + cylinder case takes 3.56 s (v0.5.0: 4.71 s, and it dropped them).
- **Surface curves** (v1.4.0): `add_curve` (2 to 64 world-space control points, closed or open, optional apply), `edit_curve` (`CurveEdit`: point move, in/out handles relative to the point with `[0,0,0]` restoring the automatic tangent, add/remove point, closed, name, brush settings), `remove_curve`, `curves_info`, `curve_samples` (samples snapped to the surface) and `apply_curve` (one undo step, the curve's brush along the whole path with the document symmetry). Cubic Hermite segments with Catmull-Rom automatic tangents; each curve stores one brush (draw, inflate, smooth, flatten, clay, trim, polish, pinch, grab), radius, strength, falloff, spacing and samples per segment. Stored per subtool in `.gouge` format v8; add, edit, remove and apply are undoable. **Limit:** control points do not snap to the surface while editing, there are no Python-style curve stroke types and no pressure along the curve.
- **Dynamic topology** (v1.4.0): `DynamicTopology { enabled, min_radius_voxels (1.5..=32, default 4), max_res (default 1024), max_steps (1..=4, default 2) }`, `dynamic_topology`, `set_dynamic_topology` (a document flag, saved, not an undo step), `refine_active_level` (undoable) and `prepare_dynamic_topology(radius)` called by `begin_stroke`. When on, a stroke whose `radius * res < min_radius_voxels` doubles the resolution of the active level in place before the first dab, repeating up to `max_steps`, `max_res` or until the radius covers enough voxels. Refinement resamples the field, resamples active-level sculpt layer deltas (trilinear, divided by the scale factor), carries masks, polygroups and colour and removes higher levels like a remesh (undo restores). Strokes report `dyn_topo_steps` and `dyn_topo_res`. **Limit:** it refines the whole active level in place; it is not adaptive density.
- **Mask-aware deformation** (v1.4.0): Grab and Pinch weight displacement by a 7-point blurred mask (`soft_mask`), and Draw blends its push by `(1 - mask)` at the dab centre; with no mask in the dab the original formulas run unchanged. Other brushes still skip cells with mask >= 128.
- **Mask maps** (v1.4.0): `export_mask_map(&Volume, &Mesh, &UvLayout, res)` writes an 8-bit grey `mask.png` through the UV layout (nearest grid cell per texel, edge bleed, 16 to 4096 px); `import_mask_map(&Volume, &Mesh, &UvLayout, png)` reads 8-bit grey or RGB (red channel) and returns cells for `paint_mask_cells` (one undo step): each covered texel sets the nearest cell (strongest wins), masked cells grow through the grid band into unclaimed cells up to one step from an unmasked cell, zero texels set their cells to 0. Both refuse a missing or stale layout. **Limits:** UV space only, 8-bit PNG only.
- Starter shapes: `sphere`, `cube`, `cylinder`, `cone`, `torus`, `head`, `blob`.

### Mesh (`gouge-mesh`)

- Parallel dual-contouring extraction on the sparse grid: one vertex per sign-changing cell (QEF, regularised and clamped to the cell), one quad per sign-changing grid edge, split into two triangles.
- Normals from the interpolated field gradient. Triangles are wound outward.
- Attribute extraction (v0.5.0): the extracted `Mesh` carries optional `colors` (per-vertex RGB, only when colour blocks exist), `masks` (per-vertex mask, only when mask blocks exist) and `groups` (per-vertex polygroup id, only when group blocks exist). `view_colors(&mesh, mode)` builds the render colours for `clay`, `painted`, `mask` (blend toward blue 0.16, 0.42, 0.95) and `polygroup` (8-colour palette); `VIEW_MODES` lists them.
- Export: OBJ with optional vertex colours (`v x y z r g b` when the mesh has colour), optional vertex normals and, since v1.3.0, `vt` coordinates with `f v/vt/vn` faces when a UV layout is supplied (`obj_string_uv`, `write_obj_uv`); binary PLY with vertex colours (the existing PLY layout already carried them), binary STL with no colour (PLY and STL carry no UVs). Decimation averages colours on collapse and keeps the maximum mask. **Limit:** STL has no colour; retopology samples source colour at its output vertices only.
- **Split by polygroup** (v1.0.0): grid-based on every level, keeps all levels, masks, polygroups and colour, reports `levels`, `masks_kept`, `groups_kept`, `colors_kept`; 2,079.9 ms at res 192 against 57,993 ms in v0.5.0. The cut follows the voxel-grid polygroup boundary, so the cut wall is still a voxel staircase.
- **Decimation**: deterministic quadric error metric edge collapse with boundary and seam constraints (weight-100 planes; boundary edges collapse only along the boundary; non-manifold edges frozen). Target ratio 0.01 to 1; tested for closure, volume drift under 1% and a vertex error bound of 2.5 mean original edge lengths.
- **Quad-dominant output** (OBJ and PLY): pairs triangles that share an edge into a quad when the four corners are convex and nearly planar with the shared edge as the shorter diagonal. **Partial**: measured 89% of faces became quads on the undecimated stone head and 73% after 0.25 decimation; the remaining faces stay triangles. STL stays triangles and rejects `--quads` with an error.
- Import: OBJ (triangles, quads, negative indices) to a voxelized `.gouge` document.
- **Retopology** (v0.4.0, loop-guided since v1.0.0): `retopo_volume(&Volume, &RetopoOptions)` builds a quad-dominant mesh from the active level with a target quad count, optional guide polylines, a curvature weight and `loops` (edge-loop guidance, default on). It resamples the field at a working resolution derived from the target, extracts, collapses with curvature/guide-weighted QEM, builds a tangent direction field (guide tangents near guides, curvature direction elsewhere, 6 smoothing passes) and pairs triangles into quads ranked by how well the quad edges follow that field, with augmenting paths to keep the quad count up; `--no-loops` uses the plain greedy pairing. Reports quads, triangles, faces, quad percent, the plain baseline quad percent, vertices, loops, mean loop length, loop quad percent, mean and max surface distance before and after (world units), open boundary edges. Deterministic. Measured on the stone head at 128 v/unit, target 2000: 83.62% quads (plain 87.44%), 433 loops, mean loop length 8.25, 99.11% of quads on loops of 4+ quads; distance before and after is the same because pairing does not move vertices. **Partial:** loops follow guides and curvature; it does not build a quad layout from scratch and is not all-quad. Exported OBJ/PLY faces are the faces this run chose, so exported quad counts equal the reported `quads`.
- **Merged extraction**: `extract_doc_mesh(doc, all_visible)` and `merge_meshes` for merged subtool exports; `extract_doc_mesh_materials(doc)` (v1.1.0) also returns a per-vertex material slot (clay 0, stone 1, terracotta 2, graphite 3) from `material_index(name)`.
- Measured polygon count from the extracted mesh, reported by `info`, `sculpt_info` and the editor.

### Renderer (`gouge-render`)

- Shared wgpu 24 renderer used by the CLI, the MCP server and the editor.
- Orbit, pan and zoom camera with ray casting for picking.
- Four materials: clay, stone, terracotta, graphite. Soft studio key and fill light, rim light, contact shadow, faint floor grid.
- Supersampled PNG output (1 to 3) with an optional floor, optional `--wireframe` edge overlay, and `render --retopo N` to render a retopology mesh.
- Since v1.3.0 `RenderSettings.light_background` switches the backdrop and floor to the light Primer colours for the light editor theme and light `--theme` screenshots.
- Material with optional vertex colour: `render --view clay|painted|mask|polygroup` and `SceneMesh.colors`. The shader uses the vertex colour as albedo when colours are supplied, so polypaint, the blue mask overlay and real polygroup colours are shaded by the same lighting; `clay` renders the material only. Since v1.1.0 `SceneMesh.materials` (per-vertex slots) shades each visible subtool with its own built-in material in a merged render, and vertex colour still wins when supplied. No colour in STL.
- **Material preview** (v1.4.0): `RenderSettings.preview`, `cavity` (0..1, default 0.7) and `curvature` (0..1, default 0.6). With preview on, `mesh_cavity_curvature` computes per-vertex cavity and curvature from the extracted mesh (first- and second-ring umbrella estimates, two one-ring smoothing passes) and a matcap-style shader darkens creases toward each material's deep tint and adds a worn highlight on ridges (soft thresholds remove vertex noise). With preview off nothing extra is computed and the output is unchanged. **Limit:** a per-vertex single-scale shading cue on the four materials, not a PBR material or a replacement for the bakes.
- Runs on a software Vulkan device (Mesa lavapipe/llvmpipe), so it works in CI and on servers.

### Editor (`gouge-editor`)

- GitHub Primer UI in a **dark** and a **light** theme (`theme.rs` tokens ported from `@primer/primitives`, 4 px spacing, Primer buttons, inputs and cards), Inter and JetBrains Mono, **GitHub Octicons only** (44 unmodified 16 px SVGs rasterized to tinted 64x64 RGBA masks by `scripts/gen-octicons.py`; no emoji or typed glyphs). The top-bar sun/moon button or `--theme dark|light` switches the theme; the viewport backdrop and UV view follow it.
- Viewport rendered offscreen by `gouge-render` and shown as an egui texture: left drag sculpts, right drag orbits, Shift + right drag or middle drag pans, wheel zooms.
- Brush rail with 17 tool buttons and tooltips (Octicons only; the six hard-surface brushes joined in v1.5.0), plus inspector controls for radius, strength, spacing, falloff (five preset buttons plus the **curve editor**: 78 px graph, drag points, click to add, double-click to remove, shown only when **Curve** is selected), the **Cut** row (Plane / Stroke, v1.6.0), the **Symmetry** row (X, Y, Z buttons and a Radial drag value 1 to 16), a **Lazy mouse** slider (0 to 0.20) and the brush hint. Quick keys while no text field has focus: `[` / `]` scale radius by 0.9 / 1.1; `,` / `.` change strength by -0.05 / +0.05. Viewport bottom-left: **Front**, **3/4**, **Side**, **Back**, **Top** camera preset buttons and a **Wire** toggle for the wireframe overlay.
- Mesh extraction on a background worker thread: the viewport keeps showing the last mesh with a spinner chip and "Extracting mesh" status while the new mesh is built; strokes send only new dabs per drag step.
- Multires section: active level readout (`N / M · v/unit`), Subdivide, Up, Down, Delete higher and **Delete lower** (v1.2.0).
- Remesh control with a voxels-per-unit or millimetre toggle, resolution slider, seam smoothing slider, Snap to voxel grid, Project detail and Fill small holes checkboxes, and a last-remesh summary.
- **Bake maps** panel (v1.2.0, extended in v1.3.0, at the top of the Export tab): **Space** World / UV, **Format** PNG 8 / PNG 16 / EXR, **Normals** Object / Tangent (UV only), map checkboxes for Normal, AO, Cavity, Curvature, Thickness and Colour, **Resolution** drag value (16 to 4096) with 512 / 1024 / 2048 quick buttons, a **per-map resolution** grid for the six maps (0 = default, UV only), six view buttons in world space, output folder field with a picker, **Bake maps** button, progress bar and percent while a worker thread bakes, status line with space, format, map count, time and pixel coverage, **Last bake** time and one row per file with its byte size.
- Export section: Decimate slider (5% to 100%, off at 100%) and a Quad-dominant toggle for OBJ and PLY; the Export and PLY buttons apply these settings and the status line reports the decimation and quad counts.
- **Retopology section** (v0.4.0): target quad slider (100 to 20,000), curvature slider, Guide tool toggle with Clear guides and a guide count; dragging on the viewport in guide mode records a guide polyline snapped to the surface. A **Loop guidance** checkbox (on by default, v1.0.0) selects loop-guided pairing. Run retopo shows quads, quad % against the plain baseline, loops, mean loop length, loop quad %, triangles, faces, vertices, mean and max surface distance before and after, boundary edges and retopo resolution; Export OBJ writes the faces of that run (so exported quads equal the reported `quads`) next to the document. There is no retopology preview in the viewport.
- **Inspector tabs** (v0.5.0, eight tabs since v1.5.0): **Sculpt**, **Paint**, **UV**, **Topology** / **Deform**, **Shell**, **Subtools**, **Export** as a two-row grid of four buttons, so each tab fits at 1440 x 900 without scrolling. The **UV** tab holds the unwrap controls, measured statistics, the UV atlas view and **Export OBJ + UVs**; **Deform** holds the bend/twist/taper/squash list and bake. `--tab NAME` sets the initial tab (`--tab uv`, `--tab deform`, `--tab shell` included).
- **View switch** (v0.5.0): Clay, Painted, Mask and Groups buttons set the viewport view mode; `--view MODE` sets it at start, and dragging a colour brush switches to Painted automatically.
- **Paint tab** (v0.5.0, colour map in v1.3.0): view switch, 8-swatch palette, hex field and Pick (eyedropper on click), Colour brush toggle (left drag paints in the viewport), Fill, Fill group and Clear paint, painted cell and colour block counts, and **Colour map** (Resolution 512 / 1024 / 2048, Folder, **Export colour map** writes `color.png` through the UV layout; refused with a message when there is no layout). In the left rail the Mask and Unmask brushes stay; when the colour brush is on, a left drag paints colour instead of sculpting.
- **Insert mesh panel** (in Paint, v0.5.0): shape selector (sphere, cube, cylinder, cone, torus, head, blob), optional size, X/Y/Z rotation in degrees, Mirror X, Remesh join toggle, optional OBJ path and Insert.
- **Mask controls** (in Paint, v0.5.0): Cavity threshold and Mask cavity, **Mask all** and **Blur** (v1.2.0, Blur applies 1 box-filter pass per click); the existing polygroup, Grow, Shrink, Invert and Clear controls are under **Topology** with the retopology and subtool tools. The mask shows as a blue tint with the **Mask** view.
- **Subtool panel** (in Subtools): list with visibility checkbox, select, Merge into active and Remove per row, Add sphere, Duplicate, Split group and Rename. The viewport shows the active subtool. Below it, **Sculpt layers** (v1.3.0 cards): each layer card has a selection badge, mute, move up, move down, bake and delete Octicon buttons, an inline rename field, an opacity slider (0..1) and an actions row **Add layer**, **Base** and **Bake all**. Below the layers sits **Blockout** with **Run blockout** on the section header so it stays visible at 900 px.
- **Curves** (v1.4.0, Sculpt tab): **Draw curve** (pencil) and **Edit handles** (grabber) tools, **New curve** (plus), previous / next, **Sculpt along curve** (pulse), **Remove** (trash), **Closed**, **Samples**, **Auto handles** and **Use brush**; the viewport overlays the snapped spline, control points and handle knobs; dragging a control point or handle edits the curve once on release, Esc cancels; the status bar names the active curve.
- **Dynamic topology** (v1.4.0, Sculpt tab): **Refine on the fly** checkbox, **Min radius** (voxels), **Max resolution** (v/unit), **Max steps**, the active grid (`N v/unit · X mm voxel`) and the last refine readout; the status bar reports `Dynamic topology: res 32 -> 64, 1 step` after a refining stroke.
- **Material preview** (v1.4.0, Sculpt Material): **Material preview** checkbox with **Cavity** and **Curvature** sliders (0 to 1); the viewport material reacts to sculpt detail while the plain shader returns when it is off.
- **Mask map** (v1.4.0, Paint tab): Resolution 512 / 1024 / 2048, folder field with picker, **Export mask** (download) and **Import mask** (upload) through the UV layout, with errors in the status bar.
- Material swatches with a live viewport preview and a floor toggle; since v1.1.0 choosing a swatch also stores that material on the active subtool, so merged renders use per-subtool materials.
- Undo/redo buttons and shortcuts with the undo history memory readout; file actions (new, open, save `.gouge`, import OBJ, export OBJ/PLY) with native file dialogs; drag-and-drop of `.gouge` and `.obj` files onto the window; document stats and status bar.
- **v1.7.0 panels**: UV tab **UV sets** card (`Set N of M`, New set, Prev, Next, Remove) and **Seams** card (**Paint seams** viewport drag, **Clear seams**, segment readout; seams draw as blue lines in the 3D viewport); Export tab **Turntable** row (Frames, Axis X/Y/Z, Res 512/1024, **Export turntable** writing a PNG sequence and `turntable.gif`) and **Bake maps** **Mode** row (**Field resample** / **Cage high-to-low**) with **Envelope**, high-source readout, **Cage preview** orange wire in the viewport, **AO wide**, **Curvature wide** and **Selected only**; Paint tab **Lasso selection** section (Replace / Add / Subtract, Feather, Lasso tool, Select all, Clear, To mask, From mask) and the **Select** view. All inside the 900 px fold at 1440 x 900 in both Primer themes.
- **v1.8.0 panels**: UV tab adds **Pick edge** next to **Paint seams** (a left click picks the nearest mesh edge as a seam), **Rotate to fit** in the unwrap row, the **Islands** section (Island selector, Snap, Move u/v, Rotate deg, Scale x, Move / Rotate / Scale buttons), the **Packing** section (Margin px, Rotate, Pack, Fill readout) and the **UDIM tiles** section (Active tile, Island tile, used tiles); the UV canvas draws the active tile only and is captioned `UV · 1001` with **Export OBJ**. Export tab adds turntable **Path** (Spin / Orbit) and **GIF** palette (Global / Frame) with orbit **End / Elev / Rad**, the cage **Projection** row (**Cage ray** / **Offset shell**), **Margin**, **Rays**, **Cone**, **Cone AO / Samples / Cone / Denoise**, the **EXR 32** format and per-file coverage next to each file size. All new controls sit inside the 900 px fold at 1440 x 900 in both Primer themes, Octicons only, with real tooltips.
- Headless `--screenshot` mode for CI and for the showcase images in this README, `--smoke-test` for the windowed CI check, `--view MODE` / `--tab NAME` / `--theme dark|light` / `--unwrap` startup flags for both screenshot and windowed modes, and `--curve` (bare opens the curve editor; `--curve "x,y,z;…"` draws and selects a surface curve), `--curve-closed`, `--dyn-topo`, `--dyn-min-radius F`, `--preview`, `--cavity F`, `--curvature F`, `--export-mask DIR`, `--import-mask PNG`, `--bake DIR`, `--bake-space world|uv`, `--bake-format png|png16|exr`, `--bake-maps LIST`, `--bake-res N` to show the curve tools or run a real action before the screenshot.

### CLI (`gouge`)

- `new`, `open`, `info`, `brush`, `remesh`, `subdivide`, `levels`, `set-level`, `delete-higher`, `delete-lower`, `retopo`, `layers`, `layer-add`, `layer-select`, `layer-strength`, `layer-mute`, `layer-remove`, `layer-bake`, `layer-move`, `curve`, `dyn-topo`, `deform`, `extract-shell`, `thickness-check`, `unwrap`, `uv`, `symmetry`, `groups`, `group-paint`, `group-fill`, `group-clear`, `mask-group`, `mask-grow`, `mask-shrink`, `mask-invert`, `mask-clear`, `mask-cavity`, `mask-all`, `mask-blur`, `mask-export`, `mask-import`, `paint`, `paint-fill`, `paint-clear`, `pick-color`, `insert-mesh`, `subtools`, `subtool-add`, `subtool-select`, `subtool-rename`, `subtool-visible`, `subtool-duplicate`, `subtool-remove`, `subtool-merge`, `subtool-split`, `subtool-material`, `bake`, `import`, `export`, `render`, `batch`, `mcp`, plus `--version` and `--threads N`.
- `curve PATH --points "x,y,z;x,y,z" [--closed] [--brush B] [--radius R] [--strength S] [--falloff F] [--spacing F] [--samples N] [--name NAME] [--apply [INDEX]] [--json]`, `curve PATH --list`, `curve PATH --edit INDEX [--point I] [--pos P] [--in D] [--out D] [--add-point "INDEX:x,y,z"] [--remove-point I] [--closed] [--name N] [...]`, `curve PATH --apply INDEX`, `curve PATH --remove INDEX`; `dyn-topo PATH [--enable] [--disable] [--min-radius-voxels F] [--max-res F] [--max-steps N] [--refine] [--json]`; `brush ... --dyn-topo [--dyn-min-radius-voxels F] [--dyn-max-res F]`; `mask-export PATH --out DIR [--res N] [--json]`; `mask-import PATH --png FILE [--json]`; `render ... --preview [--cavity F] [--curvature F]`; v1.4.0 batch steps `curve`, `dyn_topo`, `mask_export`, `mask_import` and extended `brush` and `render`; v1.3.0: `new` and `brush` take `--symmetry-x`, `--symmetry-y`, `--symmetry-z` and `--radial N` (1..=32); `brush` takes `--lazy R` (world units), `--falloff curve` and `--falloff-curve "x:y,x:y"`, and `--brush clay|trim|polish`; `bake PATH --out DIR [--space world|uv] [--res N] [--view V] [--maps m,m] [--format png|png16|exr] [--normal-space tangent|object] [--map-res normal=2048,ao=1024] [--padding PX] [--thickness-steps N] [--thickness-max V] [--ao-directions N] [--ao-steps N] [--ao-radius-voxels R] [--cavity-radius-voxels R] [--json]` bakes world or UV maps; `unwrap PATH [--angle DEG] [--padding PX] [--atlas N] [--iterations N] [--clear] [--json]` unwraps in place; `uv PATH` prints the layout; `export` writes UVs when the layout is current (`--no-uvs` omits them); `layer-move PATH --from A --to B` reorders layers; `delete-lower`, `mask-all` and `mask-blur --steps N` complete multires and masks; `symmetry` sets any subset of `--x`, `--y`, `--z`, `--radial`; `subtool-material --index N --material NAME` sets a subtool material; `remesh` takes `--res`, `--voxel-size-mm`, `--smooth`, `--snap-grid`, `--project`, `--fill-holes` and `--hole-limit`; `export` takes `--decimate <ratio>`, `--quads` and `--all` (merge visible subtools); `render` takes `--wireframe`, `--retopo N` and `--view clay|painted|mask|polygroup`; `paint` takes `--points`, `--color`, `--radius`, `--strength`; `paint-fill` takes `--color` and optional `--group`; `mask-cavity` takes `--threshold` and `--invert`; `insert-mesh` takes `--shape` or `--file`, `--at`, `--size`, `--rotation`, `--mirror-x`, `--no-remesh`; `subtool-add` takes `--offset`; coordinates that can be negative accept hyphen values; batch steps cover all new operations; `info` shows `active_level`, `level_count` and paint info.
- Every command that reports data has a `--json` flag.
- Batch scripts run a pipeline of steps in one process. See [docs/CLI.md](docs/CLI.md).

### MCP server (`gouge mcp`)

- JSON-RPC 2.0 over stdio, protocol version `2025-03-26` (with fallback to older versions requested by the client).
- 94 tools: the 39 v0.4.0 tools, the seven v0.5.0 tools (`paint_color`, `fill_color`, `fill_group_color`, `clear_color`, `pick_color`, `mask_by_cavity`, `insert_mesh`), `blockout` and `list_blockout_presets` (v0.6.0), the seven v1.0.0 morph layer tools (`layers`, `add_layer`, `select_layer`, `set_layer_strength`, `set_layer_muted`, `remove_layer`, `bake_layer`), `set_subtool_material` (v1.1.0), (v1.2.0) `delete_lower_levels`, `blur_mask`, `mask_all` and `bake_maps`, (v1.3.0) `unwrap_uv`, `uv_info` and `move_layer`, and (v1.4.0) `add_curve`, `edit_curve`, `apply_curve`, `list_curves`, `remove_curve`, `set_dynamic_topology`, `refine_topology`, `export_mask_map` and `import_mask_map`, and (v1.5.0) `add_deformer`, `set_deformer`, `remove_deformer`, `list_deformers`, `bake_deformers`, `extract_shell` and `thickness_check`. v1.7.0 added `lasso_select`, `selection_info`, `paint_seams`, `clear_seams`, `seams_info`, `uv_sets`, `activate_uv_set`, `remove_uv_set` and `render_turntable`; v1.8.0 adds `pick_seam_edge`, `list_uv_islands`, `edit_island`, `pack_uv`, `set_island_tile` and `activate_uv_tile` and extends `unwrap_uv` (`rotate_to_fit`), `uv_info` (UDIM tiles, active tile and island list), `bake_maps` (`cage_mode`, `margin`, `cage_rays`, `cage_cone`, `ao_cone`, `ao_samples`, `ao_cone_deg`, `ao_denoise`, `format: "exr32"`, `map_coverage`) and `render_turntable` (`path`, `end_deg`, `elevation_deg`, `radius`, `gif_palette`, WebP); server version `1.8.0`. `render_viewport` takes `preview`, `cavity` and `curvature`; `sculpt_info` reports `curve_count` and `dynamic_topology`; strokes report `dyn_topo_steps` and `dyn_topo_res`. `set_symmetry` takes any subset of `x`, `y`, `z`, `radial`; `create_document` and `apply_stroke` take `symmetry_y`, `symmetry_z`, `radial`, and `apply_stroke` takes `lazy`, `falloff: "curve"` and `falloff_curve: [[x, y], ...]`; `list_brushes` lists 17 brushes; `bake_maps` takes `space: "uv"` with formats, normal space, per-map resolution, padding and thickness settings (or the default world-space `normal.png`, `ao.png`, `cavity.png`); `unwrap_uv` and `uv_info` handle UV layouts; `export_mesh` writes `vt` UVs when the layout is current (`uv: false` omits them); `sculpt_info` reports `format_version`, `symmetry_y`, `symmetry_z`, `radial`, paint and layer info; `render_viewport` takes `view` and reports `vertex_color` and `subtool_materials`; `export_mesh` reports `color`; `retopo` takes `loops` and reports loop and before/after distance stats; `split_subtool` reports levels and attribute counters. Server version `1.6.0`; v1.6.0 adds `clip_mode` to `apply_stroke` and `apply_stroke_spec`, `copy` to `extract_shell`, `rays` and `cone_deg` to `thickness_check`, and `levels_baked`, `higher_levels_kept` and `layers_resampled` to `bake_deformers`; v1.7.0 adds `lasso_select`, `selection_info`, `paint_seams`, `clear_seams`, `seams_info`, `uv_sets`, `activate_uv_set`, `remove_uv_set` and `render_turntable`, adds `seams`, `set` and `add_set` to `unwrap_uv`, `set` to `uv_info`, `space: \"cage\"`, `envelope`, `high_level`, `high_mesh`, `select`, `ao_wide`, `curvature_wide`, `ao_wide_radius`, `curvature_wide_radius` and `uv_set` to `bake_maps` (with `ao_wide` and `curvature_wide` map names), and `seams`, `cage` and `view: \"select\"` to `render_viewport`. Server version `1.7.0`.
- Tool list, schemas and client config in [docs/MCP.md](docs/MCP.md).

## Quick start

### Build from source

You need a stable Rust toolchain (tested with 1.100.1) and the usual Cargo build tools. On Linux you also need the Vulkan loader, Mesa (for the software renderer) and the X11/Wayland client libraries used by `gouge-editor`.

```bash
cargo build --release --locked -p gouge-cli -p gouge-app
./target/release/gouge --version        # gouge 1.8.0
./target/release/gouge-editor --version # gouge-editor 1.8.0
```

### Desktop app

```bash
gouge-editor                      # empty editor: pick New or Open
gouge-editor --demo stone         # head base with the showcase strokes
gouge-editor --open sculpt.gouge
gouge-editor --open painted.gouge --view painted --tab paint   # open in painted view on the Paint tab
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

# Polypaint, masks by cavity and insert mesh
gouge paint head.gouge --points "0.17,0.055,0.43;0.12,0.10,0.44" --radius 0.13 --color "#c94a35"
gouge paint-fill head.gouge --group 2 --color "#d9a441"
gouge pick-color head.gouge --point "0.17,0.055,0.43"
gouge export head.gouge painted.ply            # PLY and OBJ carry vertex colour
gouge render head.gouge --out painted.png --view painted --material clay
gouge mask-cavity head.gouge --threshold 1.0
gouge render head.gouge --out mask.png --view mask
gouge new insert.gouge --shape sphere --res 192
gouge insert-mesh insert.gouge --shape cylinder --at "0.52,0.10,0" --size 0.42 --rotation "0,0,25"
gouge render insert.gouge --out insert.png

# v1.1.0: full symmetry, lazy mouse and per-subtool materials
gouge new sym.gouge --shape sphere --res 144 --radial 8 --symmetry-y
gouge brush sym.gouge --brush inflate --points "0.14,-0.2,0.45;0.14,0.2,0.45" --radius 0.1 --strength 0.7
gouge symmetry sym.gouge --radial 6 --z true
gouge brush head.gouge --brush inflate --stroke examples/strokes/stone.json --lazy 0.05
gouge subtool-add head.gouge --shape torus --res 64 --name ring --material terracotta --offset "1.0,0,0"
gouge subtool-material head.gouge --index 1 --material graphite
gouge render head.gouge --out scene.png --json   # reports "subtool_materials": true

# v1.2.0: falloff curve, new brushes, delete lower, soft masks and baked maps
gouge brush head.gouge --brush clay --points "0.1,0.2,0.45;0.2,0.25,0.42" --radius 0.12 --strength 0.7 \
  --falloff curve --falloff-curve "0:1,0.3:0.8,0.6:0.3,1:0"
gouge set-level head.gouge --level 1 && gouge delete-lower head.gouge
gouge mask-all head.gouge && gouge mask-blur head.gouge --steps 4
gouge bake head.gouge --out maps --res 1024 --view front --maps normal,ao,cavity --json

# v1.3.0: unwrap, UV-space bake (PNG 8/16, EXR, per-map resolution), layer reorder
gouge unwrap head.gouge --atlas 1024 --json
gouge uv head.gouge --json
gouge bake head.gouge --out maps --space uv --res 1024 --maps all --format png --json
gouge bake head.gouge --out maps16 --space uv --res 1024 --maps normal,ao --format png16 --map-res normal=2048
gouge bake head.gouge --out maps-exr --space uv --res 1024 --maps normal --format exr --normal-space tangent
gouge layer-add head.gouge --name "brow" && gouge layer-move head.gouge --from 1 --to 0

# v1.4.0: curves, dynamic topology, mask maps, material preview
gouge curve head.gouge --points "-0.26,0.16,0.24;-0.12,0.20,0.26;0.02,0.21,0.27" --brush clay --radius 0.07 --strength 0.7 --name "brow arc" --apply
gouge curve head.gouge --list --json
gouge dyn-topo head.gouge --enable --min-radius-voxels 4 --max-steps 2
gouge brush head.gouge --brush clay --points "0.0,0.02,0.26" --radius 0.03 --strength 0.8 --dyn-topo --json
gouge mask-export head.gouge --out mask --res 1024 --json
gouge mask-import head.gouge --png mask/mask.png --json
gouge render head.gouge --out preview.png --preview --cavity 0.8 --curvature 0.8

# v1.7.0: lasso selection, painted seams and UV sets, cage bake, multi-scale and selective bakes, turntable
# v1.8.0: hand UV edits, pack, UDIM tiles, edge pick, offset-shell cage, cone AO, EXR 32, orbit turntable + WebP
gouge uv head.gouge --pack --margin-px 2 --json
gouge uv head.gouge --move 0 --du -0.02 --dv 0.03 --snap 0.05 --json
gouge uv head.gouge --tile 0 --udim 1002 --json
gouge seam head.gouge --view front --u 0.5 --v 0.35 --json
gouge bake head.gouge --out bake --space cage --res 512 --cage-mode offset --margin 0.02 --format exr32 --ao-cone --ao-samples 64 --json
gouge turntable head.gouge --out turn --frames 24 --res 512 --path orbit --end 360 --elevation 20 --gif-palette frame --json
gouge select head.gouge --points "0.2,0,0.36;0.14,0.14,0.36;0,0.2,0.36;-0.14,0.14,0.36;-0.2,0,0.36;-0.14,-0.14,0.36;0,-0.2,0.36;0.14,-0.14,0.36" --feather 0.06 --json
gouge seam head.gouge --points "0.5,0.04,0;0.35,0.04,0.35;0,0.04,0.5;-0.35,0.04,0.35;-0.5,0.04,0" --radius 0.08 --json
gouge unwrap head.gouge --add-set --json
gouge uv head.gouge --list --json
gouge bake head.gouge --out cage --space cage --res 512 --envelope 0.06 --json
gouge bake head.gouge --out maps --space uv --res 512 --maps ao,curvature,ao_wide,curvature_wide --select --json
gouge turntable head.gouge --out turn --frames 24 --axis y --res 512 --fps 12 --json

# v1.6.0: clip-curve stroke dabs, bake keeping levels, shell copy, 9-ray thickness check
gouge brush head.gouge --brush clip-curve --clip-mode stroke --points="-0.26,0.30,0.38;-0.09,0.33,0.40;0.09,0.33,0.40;0.26,0.30,0.38" --radius 0.10 --strength 1.0 --json
gouge deform head.gouge --bake --json
gouge extract-shell head.gouge --thickness 0.05 --smooth 2 --source mask --json
gouge thickness-check head.gouge --min-thickness 0.04 --rays 9 --cone-deg 60 --json

# v1.5.0: hard-surface brushes, deformers, shell extraction, thickness check
gouge brush head.gouge --brush hpolish --points "0.0,0.20,0.44;0.08,0.18,0.43" --radius 0.10 --strength 1.0 --json
gouge brush head.gouge --brush clip-curve --points="-0.26,0.30,0.38;-0.09,0.33,0.40;0.09,0.33,0.40;0.26,0.30,0.38" --radius 0.10 --strength 1.0 --json
gouge deform head.gouge --kind bend --axis x --strength 0.35 --json
gouge deform head.gouge --kind twist --axis y --strength 0.45 --json
gouge deform head.gouge --list --json
gouge deform head.gouge --bake --json
gouge extract-shell head.gouge --thickness 0.05 --smooth 2 --source mask --json
gouge thickness-check head.gouge --min-thickness 0.04 --mark --json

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

Release **v1.8.0** on the [releases page](https://github.com/opencodepers/gouge/releases/tag/v1.8.0) has 9 assets:

| Asset | Contents |
| --- | --- |
| `gouge-v1.8.0-linux-x86_64.tar.gz` + `.sha256` | `gouge` and `gouge-editor` for Linux x86_64, README, LICENSE, examples |
| `gouge-v1.8.0-macos-arm64.tar.gz` + `.sha256` | `gouge` and `gouge-editor` for macOS arm64, README, LICENSE, examples |
| `gouge-v1.8.0-windows-x86_64.zip` + `.sha256` | `gouge.exe` and `gouge-editor.exe` for Windows x86_64, README, LICENSE, examples |
| `gouge-v1.8.0-source.tar.gz` + `.sha256` | Source tree at tag `v1.8.0` |
| `gouge-v1.8.0-SHA256SUMS.txt` | Combined SHA-256 for every archive |

The Linux archive was built and checked on the build VM. The macOS arm64 and Windows x86_64 archives are built by the release workflow on GitHub runners (`.github/workflows/release.yml`); they were not run on the build VM. Verify downloads with `sha256sum -c gouge-v1.8.0-linux-x86_64.tar.gz.sha256` or compare against `gouge-v1.8.0-SHA256SUMS.txt`.

## Earlier downloads

The [v1.7.0 release](https://github.com/opencodepers/gouge/releases/tag/v1.7.0) (tag `v1.7.0` -> `668e11f`), the [v1.6.0 release](https://github.com/opencodepers/gouge/releases/tag/v1.6.0) and the [v1.5.0 release](https://github.com/opencodepers/gouge/releases/tag/v1.5.0) keep the same 9-asset layout with the `gouge-v1.7.0-*`, `gouge-v1.6.0-*` and `gouge-v1.5.0-*` names.

## Verified and unverified

Verified on the build VM (Freebuff cloud VM, Linux 7.0.0-38-generic x86_64, no display, Rust 1.100.1; the v1.8.0 session reported **4 vCPUs of an AMD Ryzen 7 3800X 8-Core processor and 15,988 MiB (15.6 GiB) RAM**; earlier sessions reported 2 vCPUs and 3.9 GiB, or 4 vCPUs of an Intel Xeon E-2386G; Vulkan device `llvmpipe (LLVM 20.1.2, 256 bits) (Vulkan, Cpu)`; release binaries `gouge 1.8.0` and `gouge-editor 1.8.0`):

- **v1.8.0 features** (release binaries, `scripts/bench-v18.sh`, `scripts/build-v18-showcase.sh`): hand UV edits with snapping, packing fill ratio, UDIM tiles and per-tile bakes, per-edge seam picking, offset-shell cage with positive and negative bake margins and per-map coverage, cone AO with sample counts and denoise, 32-bit float EXR files, and spin against orbit turntables with global against per-frame GIF palettes and WebP are measured in the v1.8.0 section of [docs/PERFORMANCE.md](docs/PERFORMANCE.md). The `v18-*` showcase files were generated from release binaries and the renders and editor screenshots were checked by eye. Format is v11; v1 to v10 files open and rewrite as v11. The UI was exercised with real headless pointer clicks (island move / rotate / scale / pack, Packing, UDIM and Pick edge controls, cage Offset shell and Cone AO, EXR 32, orbit and palette controls, and every new control at 1440 x 900) and headless screenshots in both themes, not in a live windowed desktop. Live native dialogs, hardware GPU timings, the Xvfb windowed smoke (CI only) and the macOS/Windows binaries were not checked on this VM.
- **v1.7.0 features** (release binaries, `scripts/bench-v17.sh`, `scripts/build-v17-showcase.sh`): cage baking, smoothed tangent normals, lasso and soft selection, selective and multi-scale bakes, painted seams and UV sets, the turntable PNG sequence and GIF, and the viewport overlays are measured in the v1.7.0 section of [docs/PERFORMANCE.md](docs/PERFORMANCE.md). The v1.7.0 showcase files were generated from release binaries and the renders and editor screenshots were checked by eye. Format is v10; v1 to v9 files open and rewrite as v10. The UI was exercised with real headless pointer clicks (seam paint drag, lasso drag, cage bake, turntable export and every new control at 1440 x 900) and headless screenshots in both themes, not in a live windowed desktop. Live native dialogs, hardware GPU timings, the Xvfb windowed smoke (CI only) and the macOS/Windows binaries were not checked on this VM.
- `cargo test --workspace --locked`, `cargo fmt --all -- --check` and `cargo clippy --workspace --all-targets --locked -- -D warnings` pass for v1.8.0 (see [CHANGELOG.md](docs/CHANGELOG.md) and [ROADMAP.md](docs/ROADMAP.md) for the test counts).
- **v1.6.0 features** (release binaries, `scripts/bench-v16.sh`, `scripts/build-v16-showcase.sh`): clip-curve Stroke mode with dynamic topology, bake keeping two higher levels and a layer, shell copying mask/colour/polygroups/layer, and the 1/5/9-ray thickness check with void cells are measured in the table near the top and in [docs/PERFORMANCE.md](docs/PERFORMANCE.md). The 12 v1.6.0 showcase files were generated from release binaries and the renders and editor screenshots were checked by eye. Format stays v9; v1 to v8 files open and rewrite as v9. The UI was exercised with real headless pointer clicks (Cut row, Copy attributes, Rays, Cone, clip stroke drag at 1440 x 900) and screenshots, not in a live windowed desktop. Live native dialogs, hardware GPU timings and the macOS/Windows binaries were not checked on this VM.
- **v1.5.0 features** (release binaries, `scripts/bench-v15.sh`, `scripts/build-v15-showcase.sh`): hard-surface brushes, deformers, shell extraction and the thickness check are measured in the table near the top and in [docs/PERFORMANCE.md](docs/PERFORMANCE.md). The 14 v1.5.0 showcase files were generated from release binaries and the renders and editor screenshots were checked by eye. Format is v9; v1 to v8 files open and rewrite as v9. The UI was exercised with real headless pointer clicks (17 brush shelf buttons and every Deform and Shell control at 1440 x 900) and screenshots, not in a live windowed desktop. Live native dialogs, hardware GPU timings and the macOS/Windows binaries were not checked on this VM.
- **Earlier releases** (v0.1.0 to v1.4.0): measurements for the 13.7 million triangle document, remesh, multires, retopology, blockout, morph layers, symmetry, lazy mouse, merged materials, split, join remesh, low-level propagation, brushes, soft masks, UV unwrap, UV baking, layers, curves, dynamic topology, mask maps and material preview are recorded in [docs/PERFORMANCE.md](docs/PERFORMANCE.md) under their named VMs.

## License

MIT. See [LICENSE](LICENSE). Bundled fonts are Inter and JetBrains Mono under the SIL Open Font License (`crates/gouge-app/assets/fonts/`). Icons are unmodified GitHub Octicons (16 px SVGs in `crates/gouge-app/assets/octicons/`, rasterized by `scripts/gen-octicons.py`) under the MIT License; the licence text is bundled with them.
