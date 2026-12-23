# Brushes and falloff

Gouge v1.7.0 has 17 sculpt brushes: **draw**, **inflate**, **smooth**, **flatten**, **clay**, **trim**, **polish**, **pinch**, **grab**, **mask**, **unmask** and the six hard-surface brushes **hpolish**, **planar**, **trim-outer**, **trim-inner**, **clip-curve** and **flatten-plane**. Every brush runs on the sparse signed-distance field, skips masked cells, and follows the document symmetry (X/Y/Z mirrors and radial around Y). Stroke points snap to the surface, dabs are spaced along the path, and one stroke is one undo step.

## Lasso and soft selection (v1.7.0)

Selection is not a brush and does not edit the field. A **lasso** is a closed loop of world points; the loop is fitted to a plane (Newell normal through the centroid) and every surface-band cell of the active level whose projected position lies inside the polygon is selected. Each cell carries a weight 0..255 in a sparse selection grid that is separate from the protection mask, so either side can be copied to the other.

- **Modes**: *Replace*, *Add* and *Subtract* (`SelectMode::{Replace, Add, Subtract}`, CLI `--mode replace|add|subtract`, MCP `mode`).
- **Feather**: a ramp width in world units from the polygon edge inward. 0 gives a hard edge (weight 255 inside); with a feather above zero the weight falls linearly from 255 at the polygon boundary to 0 at `feather` units inside it, which leaves partial weights that act as a soft selection for selective bakes.
- **Copy to and from the mask**: *To mask* writes the selection into the protection mask block for block and cell for cell (only the 8 x 8 x 8 surface-cube cells, like `mask_all`); *From mask* reads the mask back into the selection. Both are one undo step.
- **Select all** and **Clear** fill every surface-band cell at full weight or empty the selection.
- **Selective bakes**: in a UV or cage bake with `--select` / `select_only`, AO is scaled as `1 - w * (1 - AO)` and cavity, curvature and cage curvature as `0.5 + w * (map - 0.5)` by the selection weight `w` at the sampled point. Unselected texels stay neutral (AO 255, cavity and curvature 128). Normal, thickness and colour are not affected. See [BAKING.md](BAKING.md).

Where it lives:

- **Editor, Paint tab, Lasso selection section**: **Replace** / **Add** / **Subtract** buttons, **Feather** drag value (0 to 1 world units), a **Lasso** toggle tool (a left drag in the viewport collects surface hit points and closes the loop on release as one undo step; the loop is drawn while dragging), **Select all**, **Clear**, **To mask**, **From mask** and a selected-cell readout. The Paint view row adds a **Select** view that shades the selection in blue; the lasso tool does not sculpt.
- **CLI**: `gouge select PATH --points "x,y,z;..." [--mode replace|add|subtract] [--feather F]` and the helpers `--all`, `--clear`, `--to-mask`, `--from-mask`; batch step `select` with the same fields.
- **MCP**: `lasso_select {points, mode?, feather?, all?, clear?, to_mask?, from_mask?}` and `selection_info {}`.

Limits: the lasso is a flat polygon projected onto its fitted plane, so a loop that wraps around the far side of the model selects everything inside the plane projection (both the front and the back); the selection lives on the active level; there is no rectangle, ellipse, brush-style or grow/shrink selection beyond the mask operators on the Topology tab. The **Paint seams** tool on the UV tab (v1.7.0) is a viewport drag in the same style but paints seam edges, not selection: see [BAKING.md](BAKING.md).

## Brush list

| Brush | CLI / MCP name | What it does | Negative strength |
| --- | --- | --- | --- |
| Draw | `draw` | Smooth-unions a sphere at the dab centre into the field (adds material) | — (use `--strength` 0..1) |
| Inflate | `inflate` | Pushes the surface outward along the field normal, scaled by radius and falloff | Carves |
| Smooth | `smooth` | Blends each sample toward the average of its six axis neighbours | Sharpens |
| Flatten | `flatten` | Pulls the surface toward the plane through the brush centre | Pushes away from the plane |
| Clay | `clay` | Pulls the field toward a plane parallel to the tangent plane shifted outward by `radius * 0.22 * strength`, building a flat layer of material | Cuts a layer |
| Trim | `trim` | Cuts every peak above the tangent plane through the brush centre, and does nothing to valleys | Fills valleys up to the plane |
| Polish | `polish` | Cuts peaks toward the tangent plane (weaker than Trim) and relaxes the field toward its neighbours, rounding hard edges | Trims inward and relaxes |
| Pinch | `pinch` | Resamples the old field at points shifted toward the brush centre in the tangent plane | Spreads material out |
| Grab | `grab` | Shifts the field between the first and last stroke points | — |
| Mask | `mask` | Raises mask values toward 255 with the falloff weight | — |
| Unmask | `unmask` | Lowers mask values toward 0 with the falloff weight | — |
| hPolish | `hpolish` | Clamps peaks **and** valleys hard to the tangent plane, then barely relaxes (very low neighbour blend), leaving a flat facet | — |
| Planar | `planar` | Pulls the surface to one fixed plane captured at the stroke start (`Dab.plane`), so a long stroke stays on one plane instead of following the curve | — |
| Trim outer | `trim-outer` | Cuts peaks above the tangent plane through the brush (same half-space cut as Trim, tuned as an explicit outer trim) | — |
| Trim inner | `trim-inner` | Fills valleys below the tangent plane through the brush (inner trim: the solid grows up to the plane) | — |
| Clip curve | `clip-curve` | Cuts the solid along the plane fitted to the stroke path (Newell normal): the dabs keep the side on the stroke's normal side; negative strength keeps the other side. The cut propagates to higher multires levels and is one undo step | Keeps the other side |
| Flatten by plane | `flatten-plane` | Pulls both sides to the exact tangent plane through the brush centre with no averaged offset | — |

Clay, Trim and Polish are new in v1.2.0. The six hard-surface brushes are new in v1.5.0: Planar captures its plane from the first dab of the stroke. Clip curve has two modes (v1.6.0): **Plane** (the default) clips the whole volume once per stroke from the sampled path points, which need at least three non-collinear points, has no dabs and skips dynamic topology; **Stroke** dabbles along the snapped path like a normal brush, fitting one plane to the whole path and cutting each dab's half-space inside its radius with falloff and `(1 - mask)`, with symmetry, dynamic topology, layers and a dab list for redo.

### Hard-surface brushes in the editor, CLI and MCP

- Editor: all 17 brushes sit in the left brush rail (Octicons only: `sparkle`, `tab`, `zoom-out`, `zoom-in`, `split-view`, `square` for the six new brushes) with real tooltips, and the Sculpt tab shows the brush hint. The rail fits at 900 px.
- CLI: `gouge brush PATH --brush hpolish|planar|trim-outer|trim-inner|clip-curve|flatten-plane --points "x,y,z;..." --radius R --strength S`; the `brush` batch step takes the same brush names. JSON output reports `dabs` (0 for `clip-curve`), `blocks_changed`, `ms` and `undo_depth`.
- MCP: `apply_stroke` and `apply_stroke_spec` accept the new names; `list_brushes` lists all 17. Each stroke is one undo step.
- `clip-curve` with fewer than three usable points fails with an error and leaves the document unchanged. Planar's captured plane lives in the stroke session only; the stored stroke entry keeps the dabs, so undo and redo replay the same plane.

### Deformers (v1.5.0)

Non-destructive **bend**, **twist**, **taper** and **squash** modifiers live per subtool (`SubTool.deformers`, saved in `.gouge` format v9). Each has a kind, an axis (`x`, `y`, `z`) and a strength in -1..=1 (0 is the identity), defined around the volume bounds (`DeformFrame` from the bounds, `gouge_mesh::deform_frame`). `gouge_core::deform::deform_point` maps a world point forward; `inverse_deform_point` maps it back (the bend inverse is closed form, with a small-angle series below 0.001). Deformers apply in list order to the extracted mesh (`gouge_mesh::deform_mesh`) in the viewport, exports, renders, CLI `info` and MCP `triangles`; the stored field is untouched until bake. Undo and redo cover add, set, remove, clear and bake as `Entry::Deformers` and a subtool snapshot. Bake resamples the active level at inverse-mapped grid points, clears the list and drops higher multires levels (undo restores both). Editor: **Deform** tab; CLI `gouge deform`; MCP `add_deformer`, `set_deformer`, `remove_deformer`, `list_deformers`, `bake_deformers`; batch `deform`.

### Shell extraction and the thickness check (v1.5.0)

`SculptDoc::extract_shell` builds a new subtool from the selected region of the active level (cells whose protection mask is above zero, or with polypaint, or either): the selected surface cells keep the original outer surface and get a back surface `thickness` world units below it, smoothed by `smooth` Laplacian passes (0 to 4) at the region wall. The new subtool becomes active; undo removes it. `SculptDoc::thickness_check` samples surface cells, marches inward along the gradient normal up to `min_thickness`, and reports surface cells, thin cells and percent, thin cells that are also concave (cavity curvature above `cavity_threshold`), minimum and mean measured thickness, and connected thin regions (largest first, up to `max_regions`); with `mark` it writes the thin surface cells into the protection mask as one undo step. Editor: **Shell** tab; CLI `gouge extract-shell`, `gouge thickness-check`; MCP `extract_shell`, `thickness_check`; batch `extract_shell`, `thickness_check`. The thickness check traces a normal ray plus rays on a cone around it (default 5 rays, 30 degree cone) and reports a void when a ray leaves the wall and re-enters solid; walls below one voxel still read as 0 at low resolution. Trim is a dynamic trim (Tangent-plane cuts, like TrimDynamic); Polish trims and relaxes (like hPolish) and is the brush to use on hard creases. Exact formulas are in `crates/gouge-core/src/brush.rs` (`compute_block`) and in [SPEC.md](SPEC.md).

### v1.6.0: Clip-curve Stroke mode, shell copy and multi-ray thickness

- **Clip curve — Plane and Stroke modes** (`BrushParams.clip_mode`, `ClipMode::{Plane, Stroke}`). Plane is the v1.5.0 whole-solid cut: one Newell plane from the path, no dabs, no dynamic topology, higher levels cut with the same plane. Stroke sends the path through the normal dab pipeline: one plane fitted to the whole path, each dab cuts its half-space inside the dab radius with weight `falloff * (1 - mask)`, symmetry mirrors and rotates the plane, negative strength keeps the other side. Stroke mode records dabs (one undo step), runs dynamic topology and keeps active-level layers. Editor: Sculpt tab **Cut** row (Plane / Stroke). CLI `gouge brush --brush clip-curve --clip-mode plane|stroke`, batch `brush.clip_mode`, MCP `apply_stroke.clip_mode`. A stroke needs at least two non-collinear points; the live preview starts cutting once the path has three non-collinear points.
- **Shell copy** (`ShellOptions.copy`, default true). `extract_shell` now carries the protection mask, polypaint, polygroups and active-level sculpt layers from the source onto the shell band cells in the same undo step; `ShellStats` reports `copy`, `masks_copied`, `color_cells`, `groups_copied`, `layers_copied`. Editor Shell tab **Copy attributes**; CLI `--no-copy`; batch `copy`; MCP `extract_shell.copy`.
- **Multi-ray thickness** (`ThicknessOptions.rays` 1..=9 default 5, `cone_deg` 0..=60 default 30). One normal ray plus `rays - 1` cone rays; the minimum thickness wins and any ray that re-enters solid after exiting sets `void_cells`. Editor Shell tab **Rays** and **Cone**; CLI `--rays --cone-deg`; batch and MCP the same fields. `--rays 1 --cone-deg 0` reproduces the v1.5.0 single-ray check.
- **Bake keeps levels**: `bake_deformers` resamples the active level and every higher multires level on its own grid and resamples layer deltas, so deformers are baked without dropping multires detail.

## Falloff and the curve editor

Falloff maps normalised distance `t = dist / radius` (0 at the dab centre, 1 at the rim) to a weight in 0..1.

| Preset | Shape |
| --- | --- |
| `smooth` | Smoothstep-like table, soft shoulder at the rim (default) |
| `linear` | `1 - t` |
| `dome` | Semicircle, widest plateau near the centre |
| `sharp` | Narrow peak, drops quickly |
| `curve` | Custom curve from up to 16 control points (new in v1.2.0) |

The curve is baked into `CURVE_SAMPLES = 33` samples over `t` in [0, 1] and evaluated with linear interpolation; a dab stores its own `FalloffCurve` copy, so changing the curve later does not change recorded strokes. A curve needs 2 to 16 points with strictly increasing `x` from 0 to 1 and `y` in 0..1. The endpoints must be at `x = 0` and `x = 1`. `Falloff::Curve` without a curve falls back to the smooth preset. The API is `FalloffCurve::from_points(&[(f32, f32)])`, `from_fn(f)`, `eval(t)`, `to_points()` and `Default` (the 5-point smooth table).

### Editor

The **Falloff** row in the Sculpt tab always shows five buttons: **Smooth**, **Linear**, **Dome**, **Sharp**, **Curve**. Choosing **Curve** opens the curve editor below the row: a 78 px graph with the weight curve filled in the accent colour, its control points (drag to move within the graph, click empty space to add a point, double-click a point to remove it), and a line with the point count and hints. Picking any preset resets the curve to that preset's 5-point shape so the curve editor always starts from something useful. The Sculpt tab still fits at 1440 x 900; the curve editor appears only when **Curve** is selected. Octicon icons are used in the left brush rail (17 buttons in v1.5.0).

### CLI and batch

```bash
# Curve by control points "x:y,x:y,..." (2 to 16 points)
gouge brush head.gouge --brush clay --points "0.1,0.2,0.45;0.2,0.25,0.42" \
  --radius 0.12 --strength 0.7 --falloff curve --falloff-curve "0:1,0.3:0.8,0.6:0.3,1:0"

gouge brush head.gouge --brush trim --points "0.1,0.2,0.45" --radius 0.1 --strength 1
```

- `brush --brush draw|inflate|smooth|flatten|clay|trim|polish|pinch|grab|mask|unmask|hpolish|planar|trim-outer|trim-inner|clip-curve|flatten-plane`
- `--falloff smooth|linear|dome|sharp|curve`
- `--falloff-curve "x:y,x:y,..."` (required when `--falloff curve`)
- Stroke spec JSON: `"falloff": "curve"`, `"falloff_curve": [[0, 1], [0.3, 0.8], [1, 0]]` (an array of `[x, y]` pairs; a `"x:y,x:y"` string is also accepted).
- Batch steps accept the same fields on `brush`.
- MCP: `apply_stroke` and `apply_stroke_spec` take `falloff: "curve"` and `falloff_curve: [[x, y], ...]`; `list_brushes` lists all 17 brushes with their hints.

## Measured (v1.2.0, AMD Ryzen 7 3800X, 2 vCPUs, 3.9 GiB, llvmpipe)

Sphere res 128, one dab at (0.25, 0.35, 0.25), radius 0.1, strength 0.6, release binary, `scripts/bench-v12.sh brushes`:

| Brush / falloff | Dabs | Blocks changed | Stroke ms (in-process) |
| --- | --- | --- | --- |
| draw, smooth | 1 | 39 | 1.5 |
| clay, smooth | 1 | 40 | 1.9 |
| trim, smooth | 1 | 4 | 1.5 |
| polish, smooth | 1 | 39 | 3.6 |
| inflate, linear | 1 | 46 | 1.7 |
| inflate, curve linear `0:1,1:0` | 1 | 46 | 1.7 |
| inflate, curve smooth table | 1 | 46 | 1.8 |
| inflate, curve narrow `0:1,0.2:0,1:0` | 1 | 4 | 1.5 |
| inflate, curve 9 points | 1 | 46 | 1.6 |

Block count follows where the falloff weight is non-zero: the narrow curve touches 4 blocks instead of 46. Whole CLI call time (load + stroke + save) is dominated by file I/O (about 70 to 90 ms for the res-128 file) and varied between runs on the shared VM.

## Limits (stated plainly)

- The curve is a 1D radial weight. There is no tablet pressure, stroke direction or tilt in the weight, and no alpha texture.
- Curve points snap nowhere: they are free, but `x` cannot leave 0..1 and each new point must stay between its neighbours in `x`. No undo inside the curve editor (closing the preset discards the curve).
- The curve is not stored in `.gouge` strokes (strokes are not stored; `.gouge` format stays v6). The editor keeps the curve in the session and screenshot flags can pass `--curve`.
- Trim and Polish cut against the local tangent plane of each dab, so a long stroke across a strongly curved surface cuts a series of facets, not one global plane (use Flatten for a single plane).

## v1.4.0: sculpting along curves and mask-aware deformation

A **surface curve** is a cubic Hermite spline through 2 to 64 control points (open or closed) with per-point in/out tangent handles. With no handle set on a side, the tangent is the Catmull-Rom tangent from the neighbouring points. Each curve stores the brush settings used to sculpt along it: `brush` (draw, inflate, smooth, flatten, clay, trim, polish, pinch or grab), `radius` (world units, default 0.1), `strength` (-1..1, default 0.5), `falloff` (smooth, linear, dome, sharp or curve; default smooth), `spacing` (fraction of radius, default 0.25) and `samples` (samples per segment, 1 to 64, default 12).

**Sculpting along a curve** (`apply_curve` / `gouge curve --apply` / editor **Sculpt along curve**) samples the spline, snaps every sample to the surface, and applies the curve's brush along the whole path as one undo step with the document symmetry. With dynamic topology on, the active level refines in place first when the brush radius is finer than the voxel grid. `curve_samples` returns the snapped polyline (world points) without sculpting, so the editor can draw it.

```
# Add a curve over the brow, edit its handles, then sculpt along it
gouge curve head.gouge --points "-0.26,0.16,0.24;-0.12,0.20,0.26;0.02,0.21,0.27" --brush clay --radius 0.07 --strength 0.7 --name "brow arc"
gouge curve head.gouge --edit 0 --point 1 --out 0.04,0.10,0.0 --closed --samples 20
gouge curve head.gouge --apply 0
gouge curve --list head.gouge
gouge curve head.gouge --remove 0
```

- **Editor** (Sculpt tab, **Curves** card): **Draw curve** (pencil) places points on the surface; **Edit handles** (grabber) drags control points and handle knobs (the edit is applied once on release; Esc cancels); **New curve** (plus), previous/next, **Sculpt along curve** (pulse), **Remove** (trash), **Closed**, **Samples**, **Auto handles** and **Use brush** (copy the current brush size and strength). The viewport overlays the sampled spline, control points and handle knobs.
- **MCP**: `add_curve`, `edit_curve`, `apply_curve`, `list_curves`, `remove_curve`.

**Dynamic topology during curve and brush strokes.** With **Refine on the fly** on (Sculpt tab, **Dynamic topology** card), a stroke whose radius covers fewer than `min_radius_voxels` voxels (1.5 to 32, default 4) refines the active level in place: twice the resolution per step, up to `max_steps` (1 to 4, default 2) steps and `max_res` voxels per unit (default 1024). Sculpt layers of the active level are resampled and kept; higher multires levels are removed (undo restores). Measured on the build VM: sphere res 32 with layer "detail", radius 0.04 stroke, 2 steps to res 128 in 238 ms of stroke time (CLI call 312 ms); head res 64 with layer "wrinkle", radius 0.03 clay, 2 steps to res 256 (746,142 triangles) in 826 ms (CLI call 1,135 ms).

**Mask-aware deformation.** Grab and Pinch weight their displacement by a 7-point blurred mask instead of skipping masked cells, and Draw blends its push by `(1 - mask)` at the dab centre. The other brushes keep the hard skip of cells with mask >= 128. When no cell in the dab is masked, the old formulas run unchanged (the golden hashes are identical). The Soft mask is not a separate control: paint a mask with the **Mask** brush or `gouge mask-*`, then sculpt with Grab, Pinch or Draw near the edge.
