# Brushes and falloff

Gouge v1.2.0 has 11 sculpt brushes: **draw**, **inflate**, **smooth**, **flatten**, **clay**, **trim**, **polish**, **pinch**, **grab**, **mask** and **unmask**. Every brush runs on the sparse signed-distance field, skips masked cells, and follows the document symmetry (X/Y/Z mirrors and radial around Y). Stroke points snap to the surface, dabs are spaced along the path, and one stroke is one undo step.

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

Clay, Trim and Polish are new in v1.2.0. Trim is a dynamic trim (Tangent-plane cuts, like TrimDynamic); Polish trims and relaxes (like hPolish) and is the brush to use on hard creases. Exact formulas are in `crates/gouge-core/src/brush.rs` (`compute_block`) and in [SPEC.md](SPEC.md).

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

The **Falloff** row in the Sculpt tab always shows five buttons: **Smooth**, **Linear**, **Dome**, **Sharp**, **Curve**. Choosing **Curve** opens the curve editor below the row: a 78 px graph with the weight curve filled in the accent colour, its control points (drag to move within the graph, click empty space to add a point, double-click a point to remove it), and a line with the point count and hints. Picking any preset resets the curve to that preset's 5-point shape so the curve editor always starts from something useful. The Sculpt tab still fits at 1440 x 900; the curve editor appears only when **Curve** is selected. Real Lucide icons are used for the three new brushes in the left brush rail (11 buttons total).

### CLI and batch

```bash
# Curve by control points "x:y,x:y,..." (2 to 16 points)
gouge brush head.gouge --brush clay --points "0.1,0.2,0.45;0.2,0.25,0.42" \
  --radius 0.12 --strength 0.7 --falloff curve --falloff-curve "0:1,0.3:0.8,0.6:0.3,1:0"

gouge brush head.gouge --brush trim --points "0.1,0.2,0.45" --radius 0.1 --strength 1
```

- `brush --brush draw|inflate|smooth|flatten|clay|trim|polish|pinch|grab|mask|unmask`
- `--falloff smooth|linear|dome|sharp|curve`
- `--falloff-curve "x:y,x:y,..."` (required when `--falloff curve`)
- Stroke spec JSON: `"falloff": "curve"`, `"falloff_curve": [[0, 1], [0.3, 0.8], [1, 0]]` (an array of `[x, y]` pairs; a `"x:y,x:y"` string is also accepted).
- Batch steps accept the same fields on `brush`.
- MCP: `apply_stroke` and `apply_stroke_spec` take `falloff: "curve"` and `falloff_curve: [[x, y], ...]`; `list_brushes` lists all 11 brushes with their hints.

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
