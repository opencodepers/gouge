<p align="center">
  <img src="assets/showcase/stone-head.png" alt="Gouge sculpt: a stylized stone head carved from the built-in head shape with symmetric strokes" width="100%">
</p>

<h1 align="center">Gouge</h1>

<p align="center"><strong>Free, MIT-licensed sculpting engine for tens of millions of polygons.</strong><br>
Rust and wgpu. Native on Linux, macOS and Windows, with a headless CLI and a built-in MCP server.</p>

<p align="center">
  <a href="https://github.com/opencodepers/gouge/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/opencodepers/gouge/ci.yml?branch=main&style=flat-square&label=ci&labelColor=141415&color=F4F4F5" alt="CI status"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-F4F4F5?style=flat-square&labelColor=141415" alt="MIT license"></a>
  <a href="https://github.com/opencodepers/gouge/releases/tag/v0.6.0"><img src="https://img.shields.io/badge/version-v0.6.0-F4F4F5?style=flat-square&labelColor=141415" alt="Version v0.6.0"></a>
  <img src="https://img.shields.io/badge/rust-1.100.1%20tested-F4F4F5?style=flat-square&labelColor=141415" alt="Tested with Rust 1.100.1">
  <img src="https://img.shields.io/badge/platforms-linux%20%7C%20macOS%20%7C%20windows-F4F4F5?style=flat-square&labelColor=141415" alt="Platforms: Linux, macOS, Windows">
</p>

> **v0.6.0 is the AI-to-base-sculpt release (offline first).** Turn a **text prompt**, a **sketch** or an **image** into a coarse base volume (blockout) and keep sculpting with the existing brushes, masks, polypaint and subtools. The offline prompt path is a curated **shape grammar** with 10 presets (`mushroom house`, `dragon skull`, `round vase with handles`, `robot torso`, `stone tower`, `wooden boat`, `old tree`, `chair`, `table lamp`, `small creature`) plus deterministic fallback forms; the same prompt and seed give the same volume. The offline image path reads **PNG, PGM or BMP** silhouettes/grey images and inflates them with depth scaling, optional X mirror and smoothing. A blockout becomes the active subtool of a `.gouge` v4 document in one undo step. An optional **hosted provider** (Stability AI, key from `GOUGE_STABILITY_KEY`) is off by default and was tested only against a local mock server; no live provider call was made without a key. New in the CLI, MCP (48 tools) and editor (Blockout section in the Subtools tab). Morph targets are still not built, split/join remesh and low-level multires limits from v0.5.0 are unchanged, and the windowed desktop app, hardware GPU timings and macOS/Windows binaries remain unverified below.

## What it is

Gouge is a headless-first sculpt studio. The engine stores the surface in a sparse signed distance field made of 8 x 8 x 8 voxel blocks. Only blocks near the surface hold samples, so memory follows the surface area, not the bounding box. Brushes edit the field. A dual-contouring pass turns the field into a triangle mesh. A wgpu renderer shades that mesh on a dark studio floor.

The same engine powers four front ends:

| Crate | Binary | What it does |
| --- | --- | --- |
| `gouge-core` | library | Sparse voxel/SDF volume, multires level stack, subtools, polygroups, masks, polypaint, cavity masks, insert mesh, brushes, strokes, symmetry, undo/redo, remesh polish, `.gouge` format v4, starter shapes |
| `gouge-mesh` | library | Dual-contouring extraction with colour/mask/group attributes, normals, view colour modes, QEM decimation (plain and weighted), quad-dominant pairing, curvature/guide retopology, split by polygroup, merged subtool extraction, OBJ/PLY/STL export with vertex colour, OBJ import, voxelization |
| `gouge-render` | library | wgpu viewport renderer: orbit camera, clay/stone/terracotta/graphite materials with optional vertex colour, studio floor, optional wireframe overlay, PNG output on software Vulkan |
| `gouge-app` | `gouge-editor` | Desktop editor (eframe/egui 0.31 + wgpu 24): viewport, inspector tabs (Sculpt, Paint, Topology, Subtools, Export), Blockout section in Subtools, view switch, colour brushes and palette, masks, insert mesh, multires, remesh polish, retopology, subtools, file dialogs, headless `--screenshot` |
| `gouge-cli` | `gouge` | Headless commands: `new`, `open`, `info`, `brush`, `remesh`, `subdivide`, `levels`, `set-level`, `delete-higher`, `retopo`, `groups`, `group-*`, `mask-*`, `paint`, `paint-fill`, `paint-clear`, `pick-color`, `insert-mesh`, `subtools`, `subtool-*`, `import`, `export`, `render`, `batch`, `mcp` |
| `gouge-mcp` | library | Built-in Model Context Protocol server over stdio (48 tools) |

## Showcase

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

*Real retopology output: `gouge render head.gouge --retopo 2500 --wireframe` on the stone head at 256 voxels per unit. The rendered mesh is the retopology mesh itself (target 2500 quads; the drawn lines are its triangle edges after quad pairing). It is quad-dominant, not loop-based.*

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

*The editor retaken in painted view: `gouge-editor --screenshot assets/showcase/editor.png --open paint-head.gouge --view painted --tab paint --width 1440 --height 900`. The **Paint** tab is active in the inspector tab row (Sculpt, Paint, Topology, Subtools, Export), with the view switch (Clay, Painted, Mask, Groups), colour palette, hex field and Pick, the colour brush toggle, Fill, Fill group, Clear paint, painted cell and block counts, Insert mesh (shape, size, X/Y/Z rotation, Mirror X, Remesh join, optional OBJ path, Insert) and the start of the Mask section. Tabs keep the 900 px layout usable; the Meridian look is unchanged. Status bar: resolution, triangles, volume memory and undo history memory. Viewport: painted stone head at 256 voxels per unit, 750,576 triangles.*

![13.7 million triangles rendered on llvmpipe](assets/showcase/ten-million.png)

*A sphere at 1200 voxels per unit with one draw stroke: 13,701,380 triangles, rendered at 1024 x 1024 on llvmpipe. See [docs/PERFORMANCE.md](docs/PERFORMANCE.md) for the measured numbers.*

## Features in v0.5.0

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
- `.gouge` files, format version 4: magic, version, JSON header with the subtool list and per level `res`, `origin`, solid columns and sorted block, mask, group and colour coordinates, then each level's sample, mask, group and RGB colour blocks. Versions 1, 2 and 3 files open and rewrite as v4. Deterministic byte output.
- **Polygroups and masks** (v0.4.0): face sets over the grid with ids 1..255 (0 = ungrouped), stored per block per level. `paint_group` (sphere paint on band cells), `fill_group` (whole surface of the active level; does not stop at painted borders), `clear_groups`, `groups_info`. Mask operations: `mask_by_group` with invert, `grow_mask`, `shrink_mask` (6-neighbour layers), `invert_mask`, `clear_mask`. All undoable. Masks and polygroups survive level switches and save/load; a new subdivided level starts empty; remesh drops them on the remeshed level and undo restores them.
- **Subtools** (v0.4.0): several volumes per document, each with its own name, level stack, active level, visibility and material. `add_subtool`, `switch_subtool`, `rename_subtool`, `set_subtool_visible`, `set_subtool_material`, `duplicate_subtool`, `remove_subtool`, `merge_subtool` (boolean union on the active level; source resampled when needed; higher levels of the active subtool dropped), `apply_split`. Undoable and saved. Limit: merge and split keep only the active level of the parts involved.
- **Polypaint** (v0.5.0): colour is stored per grid cell in sparse RGB blocks (`Volume.color`, 729 RGB samples per 8 x 8 x 8 cell block, 2,187 bytes), per level. `paint_color(points, radius, color, strength)` blends surface cells along the snapped points (mask weakens the blend; X symmetry mirrors); `fill_color` fills the whole surface; `fill_group_color` fills one polygroup; `clear_color`; `color_info`; `pick_color` reads the blended colour at a point. Painted cells are saved in `.gouge`; unpainted areas keep the plain base colour. Remesh drops colour on the remeshed level (undo restores); split/merge and retopology sample or transfer colour; decimation averages colours on collapse. **Limit:** colour is per grid cell, so colour resolution follows the voxel grid; pure black reads as unpainted.
- **Masks** (v0.5.0): `mask_by_cavity(threshold, invert)` masks surface cells whose discrete-Laplacian cavity curvature is above the threshold (inverse world units, default 1.0); `grow_mask` now uses a local block map and is 5 to 7 times faster (79 to 117 ms per step on the res-256 sphere). Masked cells are skipped by sculpt, colour and fill brushes.
- **Insert mesh** (v0.5.0): `insert_volume` builds a starter shape (`sphere`, `cube`, `cylinder`, `cone`, `torus`, `head`, `blob`) or a voxelized OBJ on the active grid and min-unions it into the active level: world position, size of the largest dimension, XYZ Euler rotation in degrees, optional X mirror. `remesh_join` then resamples the level at the same resolution with detail projection (`--no-remesh` / `remesh_join: false` skips it). Each step is undoable. **Limit:** the join remesh drops masks, polygroups, colour and higher levels on the active level, and costs 4.7 to 7.5 s on dense levels.
- Starter shapes: `sphere`, `cube`, `cylinder`, `cone`, `torus`, `head`, `blob`.

### Mesh (`gouge-mesh`)

- Parallel dual-contouring extraction on the sparse grid: one vertex per sign-changing cell (QEF, regularised and clamped to the cell), one quad per sign-changing grid edge, split into two triangles.
- Normals from the interpolated field gradient. Triangles are wound outward.
- Attribute extraction (v0.5.0): the extracted `Mesh` carries optional `colors` (per-vertex RGB, only when colour blocks exist), `masks` (per-vertex mask, only when mask blocks exist) and `groups` (per-vertex polygroup id, only when group blocks exist). `view_colors(&mesh, mode)` builds the render colours for `clay`, `painted`, `mask` (blend toward blue 0.16, 0.42, 0.95) and `polygroup` (8-colour palette); `VIEW_MODES` lists them.
- Export: OBJ with optional vertex colours (`v x y z r g b` when the mesh has colour) and optional vertex normals, binary PLY with vertex colours (the existing PLY layout already carried them), binary STL with no colour. Decimation averages colours on collapse and keeps the maximum mask. **Limit:** STL has no colour; retopology samples source colour at its output vertices only.
- **Split by polygroup** was made faster in v0.5.0 (the voxelizer now splits triangles across worker threads and scans one band instead of two): 58.0 s against 84.3 s at res 192. It is still slow and the cut edge is still blocky.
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
- One material per frame with optional vertex colour: `render --view clay|painted|mask|polygroup` and `SceneMesh.colors`. The shader uses the vertex colour as albedo when colours are supplied, so polypaint, the blue mask overlay and real polygroup colours are shaded by the same lighting; `clay` renders the material only. Merged subtools are still shaded with a single material. No colour in STL.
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
- **Inspector tabs** (v0.5.0): the inspector is split into **Sculpt**, **Paint**, **Topology**, **Subtools** and **Export** tabs, so the below-fold problem at 900 px is fixed: each tab shows its own controls. `--tab NAME` sets the initial tab.
- **View switch** (v0.5.0): Clay, Painted, Mask and Groups buttons set the viewport view mode; `--view MODE` sets it at start, and dragging a colour brush switches to Painted automatically.
- **Paint tab** (v0.5.0): view switch, 8-swatch palette, hex field and Pick (eyedropper on click), Colour brush toggle (left drag paints in the viewport), Fill, Fill group and Clear paint, painted cell and colour block counts. In the left rail the Mask and Unmask brushes stay; when the colour brush is on, a left drag paints colour instead of sculpting.
- **Insert mesh panel** (in Paint, v0.5.0): shape selector (sphere, cube, cylinder, cone, torus, head, blob), optional size, X/Y/Z rotation in degrees, Mirror X, Remesh join toggle, optional OBJ path and Insert.
- **Mask controls** (in Paint, v0.5.0): Cavity threshold and Mask cavity; the existing polygroup, Grow, Shrink, Invert and Clear controls are under **Topology** with the retopology and subtool tools.
- **Subtool panel** (in Subtools): list with visibility checkbox, select, Merge into active and Remove per row, Add sphere, Duplicate, Split group and Rename. The viewport shows the active subtool.
- Material swatches with a live viewport preview and a floor toggle.
- Undo/redo buttons and shortcuts with the undo history memory readout; file actions (new, open, save `.gouge`, import OBJ, export OBJ/PLY) with native file dialogs; drag-and-drop of `.gouge` and `.obj` files onto the window; document stats and status bar.
- Headless `--screenshot` mode for CI and for the showcase images in this README, `--smoke-test` for the windowed CI check, and `--view MODE` / `--tab NAME` startup flags for both screenshot and windowed modes.

### CLI (`gouge`)

- `new`, `open`, `info`, `brush`, `remesh`, `subdivide`, `levels`, `set-level`, `delete-higher`, `retopo`, `groups`, `group-paint`, `group-fill`, `group-clear`, `mask-group`, `mask-grow`, `mask-shrink`, `mask-invert`, `mask-clear`, `mask-cavity`, `paint`, `paint-fill`, `paint-clear`, `pick-color`, `insert-mesh`, `subtools`, `subtool-add`, `subtool-select`, `subtool-rename`, `subtool-visible`, `subtool-duplicate`, `subtool-remove`, `subtool-merge`, `subtool-split`, `import`, `export`, `render`, `batch`, `mcp`, plus `--version` and `--threads N`.
- `remesh` takes `--res`, `--voxel-size-mm`, `--smooth`, `--snap-grid`, `--project`, `--fill-holes` and `--hole-limit`; `export` takes `--decimate <ratio>`, `--quads` and `--all` (merge visible subtools); `render` takes `--wireframe`, `--retopo N` and `--view clay|painted|mask|polygroup`; `paint` takes `--points`, `--color`, `--radius`, `--strength`; `paint-fill` takes `--color` and optional `--group`; `mask-cavity` takes `--threshold` and `--invert`; `insert-mesh` takes `--shape` or `--file`, `--at`, `--size`, `--rotation`, `--mirror-x`, `--no-remesh`; `subtool-add` takes `--offset`; coordinates that can be negative accept hyphen values; batch steps cover all new operations; `info` shows `active_level`, `level_count` and paint info.
- Every command that reports data has a `--json` flag.
- Batch scripts run a pipeline of steps in one process. See [docs/CLI.md](docs/CLI.md).

### MCP server (`gouge mcp`)

- JSON-RPC 2.0 over stdio, protocol version `2025-03-26` (with fallback to older versions requested by the client).
- 46 tools: the 39 v0.4.0 tools plus the seven v0.5.0 tools `paint_color`, `fill_color`, `fill_group_color`, `clear_color`, `pick_color`, `mask_by_cavity` and `insert_mesh`. `render_viewport` takes `view` (`clay`, `painted`, `mask`, `polygroup`) and reports `vertex_color`; `export_mesh` reports `color`; `sculpt_info` adds paint info. Server version `0.5.0`.
- Tool list, schemas and client config in [docs/MCP.md](docs/MCP.md).

## Quick start

### Build from source

You need a stable Rust toolchain (tested with 1.100.1) and the usual Cargo build tools. On Linux you also need the Vulkan loader, Mesa (for the software renderer) and the X11/Wayland client libraries used by `gouge-editor`.

```bash
cargo build --release --locked -p gouge-cli -p gouge-app
./target/release/gouge --version        # gouge 0.5.0
./target/release/gouge-editor --version # gouge-editor 0.5.0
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

Release **v0.5.0** on the [releases page](https://github.com/opencodepers/gouge/releases/tag/v0.6.0) has 9 assets:

| Asset | Contents |
| --- | --- |
| `gouge-v0.5.0-linux-x86_64.tar.gz` + `.sha256` | `gouge` and `gouge-editor` for Linux x86_64, README, LICENSE, examples |
| `gouge-v0.5.0-macos-arm64.tar.gz` + `.sha256` | `gouge` and `gouge-editor` for macOS arm64, README, LICENSE, examples |
| `gouge-v0.5.0-windows-x86_64.zip` + `.sha256` | `gouge.exe` and `gouge-editor.exe` for Windows x86_64, README, LICENSE, examples |
| `gouge-v0.5.0-source.tar.gz` + `.sha256` | Source tree at tag `v0.5.0` |
| `gouge-v0.5.0-SHA256SUMS.txt` | Combined SHA-256 for every archive |

The Linux archive was built and checked on the build VM. The macOS arm64 and Windows x86_64 archives are built by the release workflow on GitHub runners (`.github/workflows/release.yml`); they were not run on the build VM. Verify downloads with `sha256sum -c gouge-v0.5.0-linux-x86_64.tar.gz.sha256` or compare against `gouge-v0.5.0-SHA256SUMS.txt`.

## Verified and unverified

Verified on the build VM (Freebuff cloud VM, Linux 7.0.0-38-generic x86_64, no display, Rust 1.100.1; this session the VM reported **4 vCPUs of an AMD Ryzen 7 3800X and 7.9 GiB RAM**, earlier sessions 2 vCPU and 3.9 GiB; Vulkan device `llvmpipe (LLVM 20.1.2, 256 bits) (Vulkan, Cpu)`; release binary `gouge 0.5.0`):

- `cargo test --workspace --locked`: **82 tests pass** (34 core: 16 engine, 2 golden against v0.1.0 hashes, 7 v0.2, 5 v0.3, 2 v0.4, 2 v0.5 polypaint/masks/insert; 19 mesh: 7 mesh, 1 golden, 2 decimation, 3 quads, 4 topology/split, 2 v0.5 colour/attribute carry; 7 headless editor input; 12 CLI integration; 10 MCP protocol). `cargo fmt --all -- --check` and `cargo clippy --workspace --all-targets --locked -- -D warnings` pass.
- **Polypaint** (release binary, bench log): stone head res 256 with 9,214 blocks and 750,576 triangles; 4-point terracotta stroke radius 0.13 painted 284,680 cells in 370 blocks (28.3 ms), a 2-point blue stroke radius 0.10 painted 75,189 cells in 153 blocks (5.7 ms); `pick-color` returned `#a8887f` on a painted cell; paint info: 446 colour blocks, 182,971 painted cells; file 28,176,613 bytes (unpainted 20,473,313 bytes), load 49.2 ms, extraction 235.2 ms; fill whole head 4,717,568 cells in 9,214 blocks (47.6 ms); fill by polygroup 95,672 cells (4.5 ms); clear colour 446 blocks (2.0 ms).
- **Views** (1200 x 1200, supersample 2, stone head): clay 282 to 449 ms, painted 312 to 380 ms, mask 290 to 403 ms, polygroup 303 to 439 ms; extraction 210 to 323 ms; vertex colour active only for painted, mask and polygroup. `polypaint-head.png`, `mask-overlay.png`, `polygroups.png` and `insert-mesh.png` were generated from release binaries and checked by eye.
- **Masks** (sphere res 256, 7,232 blocks, batch): group paint 2.3 ms; mask by group 11.3 ms; grow 1 step **78.9 to 117.1 ms** (v0.4.0: 550.5 ms); shrink 1 step 22.7 ms; invert 206.2 ms; clear 15.6 ms; fill 3,702,784 cells 14.0 ms. Cavity mask at threshold 1.0: sphere 351,630 protected cells; stone head 644,166 protected cells in 6,614 blocks, 365.1 to 436.7 ms.
- **Insert mesh** (sphere res 192, 346,956 triangles, 4,144 blocks): cylinder at (0.55,0,0) size 0.4, rotation 0,0,25 with remesh join 4,706.2 ms -> 493,248 triangles, 6,203 blocks; same without remesh 469.6 ms -> 385,732 triangles, 5,768 blocks; cone at (0.6,0.2,0) size 0.35 with X mirror and no remesh 450.8 ms -> 520,140 triangles; OBJ cube insert with remesh 7,453.8 ms -> 695,216 triangles, 8,094 blocks.
- **Split by polygroup** (sphere res 192 + cube res 128 subtool, batch): 6,572 new and 340,384 remaining triangles in **57,993.0 ms** (v0.4.0: 84,299.5 ms; the cut edge is still blocky); merge 461.7 ms; add subtool 16.7 ms; duplicate 0.6 ms.
- **Other**: remesh 600 to 800 v/unit 3,410.9 ms (71,095 blocks; v0.4.0 measured 4,102.1 ms on the same VM type); quickstart (new blob 128 + info) 63.4 ms, file 5,332,799 bytes; editor screenshot 1440 x 900 in painted view on the Paint tab 607.5 ms (v0.4.0 demo screenshot 1.26 s). Extrapolations are not used.
- **Format v4**: round trips of colour blocks, masks, groups and subtools; v1, v2 and v3 files open and rewrite as v4; unsupported versions rejected; history not saved. Tested in core, CLI and MCP.
- **Showcase**: `polypaint-head.png`, `mask-overlay.png`, `polygroups.png`, `insert-mesh.png` and a retaken `editor.png` in painted view on the Paint tab were generated from release binaries and checked by eye. v0.6.0 adds six blockout images in `examples/renders/v06-*.png` (prompt blockouts, a refined blockout with paint, two image blockouts and an editor screenshot), generated by `scripts/build-blockout-showcase.sh` and checked by eye.

## Blockout (v0.6.0)

```bash
# Offline text prompt -> coarse base volume (.gouge v4, active subtool)
gouge blockout mushroom.gouge --prompt "mushroom house" --seed 7 --res 96 --smooth 1

# Refine it with the existing brushes and polypaint
gouge brush mushroom.gouge --brush draw --points="-0.24,0.28,0.32;-0.10,0.34,0.38;0.06,0.35,0.38" --radius 0.085 --strength 0.65
gouge paint mushroom.gouge --color "#c24a32" --radius 0.24 --points="-0.16,0.36,0.28;0.16,0.36,0.28"

# Offline image/sketch -> blockout (PNG, PGM or BMP), mirrored across X
gouge blockout sketch.gouge --image examples/blockout/mushroom.png --res 96 --smooth 1 --depth-scale 0.45 --mirror-x

# Existing document: adds a new active subtool (one undo step)
gouge blockout mushroom.gouge --prompt "dragon skull" --res 64

# Optional hosted provider (off by default; needs GOUGE_STABILITY_KEY; not live-tested)
GOUGE_STABILITY_KEY=... gouge blockout hosted.gouge --provider stability --prompt "wooden boat" --res 96
```

MCP: `blockout` (prompt or image, stats back) and `list_blockout_presets`; then refine with `remesh`, `apply_stroke`, `paint_color`, mask and subtool tools. Editor: **Blockout** section at the top of the **Subtools** tab (prompt, optional image path, seed, resolution, smooth, Mirror X, Hosted, Run blockout, result stats).

Not verified on the build VM:

- **Windowed desktop interaction and native dialogs.** `gouge-editor` builds, its UI renders through the headless path, the 8 headless input tests drive the real UI code (including painting by a colour-brush drag, the tabs at 900 px, and typing a prompt and clicking Run blockout), and CI runs a windowed smoke test under Xvfb. No live window was opened on the build VM, and native dialog opening is not automated.
- **Drag-and-drop from a real file manager.** Covered by a headless egui drop-event test; the desktop gesture was not tried on the build VM.
- **Hardware GPU performance.** All render timings come from llvmpipe on the CPU. No GPU was present.
- **macOS arm64 and Windows x86_64 binaries.** Built by the release workflow only; the CI test matrix covers macOS and Windows but has not run the binaries on those systems here.
- **Editor look below the fold at 900 px in a live window.** Tabs were checked in the headless screenshot and input tests; clicking in a live window was not tried.
- **Layer-like morph targets were NOT built in v0.5.0.** They stay in the roadmap; there is no hidden control for them.
- **Not fixed or only partial in v0.5.0:** split by polygroup is still slow (57.99 s at res 192) with a blocky cut edge; the insert join remesh drops masks, polygroups, colour and higher levels on the active level and takes 4.7 to 7.5 s on dense levels; low-level multires propagation is still slow (about 10 s for a base-level stroke with two higher levels on 2 vCPU, not re-measured); retopology stays quad-dominant (59% to 61% quads on the stone head, no edge loops); adaptive remesh density is not built; merged renders shade all subtools with one material; decimation and retopology carry colour approximately (colour averages on collapse, retopology samples source colour); STL has no colour; colour resolution follows the voxel grid and pure black reads as unpainted.
- **Still open from earlier releases:** interactive speed at 10M+ triangles (background extraction, stroke about 4 to 5 s on 2 vCPU); ZSphere-like blockout (separate experiment).

## Documentation

- [docs/SPEC.md](docs/SPEC.md): architecture, data flow, file format, interfaces.
- [docs/CLI.md](docs/CLI.md): every command, flag, JSON shape, stroke spec and batch step.
- [docs/MCP.md](docs/MCP.md): MCP tools, schemas, errors, client config.
- [docs/PERFORMANCE.md](docs/PERFORMANCE.md): the 10M+ triangle proof, named machine, method, limits.
- [docs/ROADMAP.md](docs/ROADMAP.md): v0.1.0 to v0.6.0 (done) and planned releases (v1.0.0 parity push is next).
- [docs/CHANGELOG.md](docs/CHANGELOG.md) and [docs/DECISIONS.md](docs/DECISIONS.md): release notes and numbered design decisions.
- [docs/BRAND.md](docs/BRAND.md): Meridian tokens, the Gouge mark, voice and asset rules.
- [docs/CONTRIBUTING.md](docs/CONTRIBUTING.md): build, test, style, release steps.
- [examples/README.md](examples/README.md): stroke specs and batch scripts.

## License

MIT. See [LICENSE](LICENSE). Bundled fonts are Inter and JetBrains Mono under the SIL Open Font License (`crates/gouge-app/assets/fonts/`). Icons are from Lucide under the ISC License.
