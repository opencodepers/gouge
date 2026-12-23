# UVs and baking maps

Gouge v1.8.0 unwraps the active subtool's extracted mesh into a UV atlas (with optional painted seams, several stored UV sets, hand island editing, packing controls and UDIM tiles) and bakes eight maps through that layout: **normal**, **ambient occlusion**, **cavity**, **curvature**, **thickness**, **colour**, **AO wide** and **curvature wide**. Two modes sit side by side and are labelled as such in the editor:

- **Field resample** (`--space uv`): the active level's own field is sampled through the UV layout. This is the v1.3.0 UV bake, with smoothed vertex tangents, two extra wide-radius maps and selective baking added in v1.7.0.
- **Cage high-to-low** (`--space cage`): projection from the low mesh (the active level's mesh) to a higher multires level or a separate high OBJ mesh, written into the low mesh's UV layout (normal, AO and curvature). Two projections are offered: **Cage ray** (one ray along the low normal per texel from a fixed envelope, unchanged from v1.7.0) and **Offset shell** (v1.8.0: rays fanned inside a cone that march within an offset shell set by the envelope and a per-vertex bake margin).

The v1.2.0 world-space bake (orthographic normal, AO and cavity from six views) stays available with `--space world`.

The code lives in `gouge-mesh/src/uv.rs` (unwrap), `gouge-mesh/src/uvbake.rs` (UV-space and cage bake), `gouge-mesh/src/overlay.rs` (seam picking, cage wire, selection colours), `gouge-core/src/uv.rs` and `gouge-core/src/bake.rs` (types, world bake, `UvBakeOptions`, `CageBakeOptions`, `UV_MAP_NAMES`, `CAGE_MAP_NAMES`, `BakeFormat`, `NormalSpace`) and `gouge-core/src/imageio.rs` (PNG 8/16-bit, EXR half-float and EXR 32-bit float writers), `gouge-mesh/src/uv_edit.rs` (island edits, packing, seam picking), `gouge-core/src/webp.rs` (animated WebP) and `gouge-render/src/lib.rs` (orbit frames).

## UV unwrap

`gouge-mesh::unwrap_mesh(&Mesh, &UvOptions) -> Result<UvLayout, String>`; `unwrap_mesh_with_seams(&Mesh, &UvOptions, &[[[f32; 3]; 2]])` adds painted seams. Options: `angle_deg` 15..=170 (default 66), `padding_px` 0..=32 (default 2), `atlas_size` 64..=8192 (default 1024, used for the texel-density readout), `iterations` 50..=20000 (default cap of the conformal solve). Deterministic: same mesh, seams and options, same layout.

1. **Seams by dihedral angle.** An interior manifold edge whose two triangles differ by more than `angle_deg` is a seam.
2. **Painted seams.** Each segment is a pair of world-space endpoints. `seam_segments(&mesh, &points, radius)` returns every mesh edge whose two endpoints both lie within `radius` of the polyline (callers snap the stroke points to the surface first; `gouge seam` and MCP `paint_seams` do). `unwrap_mesh_with_seams` matches a segment to a mesh edge by quantizing both endpoints to 1e-3 and comparing the pair unordered, and adds those edges to the seam set. Charts grow across the remaining edges, so painted seams cut islands even where the dihedral angle is smooth (for example a ring around the equator).
3. **Topology cuts.** Non-disk charts (closed surfaces, handles, multi-hole charts) and charts over 8,000 triangles are split with planes through the centroid along the longest bounding-box axis; each part is solved recursively (up to 12 levels deep).
4. **LSCM flatten.** Every disk chart is flattened with Least Squares Conformal Maps: two linear equations per triangle, solved as a sparse least-squares system on the normal equations with an incomplete-Cholesky (IC(0)) preconditioned conjugate gradient (CGLS fallback when the factorisation is not positive definite), warm-started from a planar projection, with the two farthest boundary vertices pinned.
5. **Failed solves are cut, not kept.** When a solve does not converge, collapses or has mean angular distortion above 1.5, the chart is cut in two and the halves are solved instead. A planar-projection fallback remains only for charts of 32 triangles or fewer that still fail at the recursion limit (`fallback = true`, counted in `fallback_islands`).
6. **Packing.** Each island is rotated to its minimum-area bounding rectangle and shelf-packed into `[0, 1]^2` with uniform scale (binary-searched) and `padding_px` spacing.
7. **Measurements.** Per triangle, angular distortion `s1 / s2 - 1` from the singular values of the UV Jacobian (0 is conformal); sliver triangles with world area at most 1e-10 or UV area at most 1e-12 are left out of the distortion numbers. Texel density is `atlas_size * sqrt(uv_area / world_area)` pixels per world unit. `UvLayout` reports area-weighted mean and maximum angular distortion, mean/min/max texel density, atlas coverage, island and triangle counts, vertex count, fallback island count and solve time in ms, plus one `UvIsland` per island (triangles, world and UV area, atlas bbox, mean distortion, texel density, fallback flag).

`UvLayout.uvs` holds one `[u, v]` pair per triangle corner in mesh index order.

### UV sets and seams in the document

- A subtool stores **several UV sets** (`SubTool.uv_sets: Vec<UvLayout>`) and an **active set index** (`active_uv_set`). Export (`gouge export`, MCP `export_mesh`, the editor's Export OBJ + UVs) and `bake` use the active set by default; `--uv-set N` / `set` / `uv_set` picks another. `uv_sets_info()` returns `{active, count, sets: [{index, active, islands, vertices, triangles, coverage, angle_distortion, texel_density}]}`.
- `SculptDoc` API: `uv_sets()`, `uv_set_count()`, `active_uv_set()`, `uv_layout()` (active set), `uv_layout_at(i)`, `uv_sets_info()`, `set_uv_layout(layout)` (replace or create the active set), `set_uv_layout_at(i, layout)`, `add_uv_set(layout) -> Result<usize, String>`, `activate_uv_set(i) -> Result<usize, String>`, `remove_uv_set(i)`, `clear_uv_layout()`. Unwrap, set add/remove and set activation are undoable.
- **Painted seams** are world-space segments on the subtool (`seams()`, `seams_info()`, `add_seams(&segments)`, `clear_seams()`). `add_seams` skips zero-length and duplicate segments. Seams are saved in `.gouge` format v10 and drawn in the viewport as blue overlay lines.
- The layout is stored per subtool in `.gouge` **format version 10** (each set's quantised `u16` pairs are appended after the layer payload, in set order); v7 to v9 files with one `uv` read as one set, and older files load with no sets and no seams. See [SPEC.md](SPEC.md).

### Editor UV tab

The **UV** tab holds:

- **UV sets** card: `Set N of M`, **New set** (duplicates the active layout as a new set and makes it active), **Prev**, **Next**, **Remove**.
- **Seams** card: **Paint seams** toggle (a left drag in the viewport paints seam edges along the dragged path, radius 0.06, as one undo step), **Clear seams**, and a `N segments, L units` readout. Painted seams are cut edges on the next unwrap and draw as blue overlay lines in the 3D viewport.
- **UV unwrap**: `Seam angle` and `Padding` drag values, `Atlas` size segments 512 / 1024 / 2048, **Unwrap** (green primary button, runs on a background worker with progress; uses painted seams; replaces the active set or fills the new set) and **Clear**.
- **Statistics**: islands (and fallback count), triangles, angle distortion mean / max, texel density and density range, atlas coverage, unwrap time in ms.
- **UV view**: an atlas image drawn from the active layout — checkerboard background, one hue per island, triangle wireframe (faded on dense meshes), blue seams on island borders; it follows the dark or light Primer theme.
- **Export OBJ + UVs**: writes the active mesh as OBJ with `vt` coordinates and `f v/vt/vn` faces from the active set. `gouge export` writes UVs automatically when the document has a layout (`--no-uvs` turns them off).

### CLI, batch and MCP for unwrap

- `gouge seam <PATH> [--points "x,y,z;..."] [--radius 0.05] [--clear] [--list] [--json]` paints seams along a snapped surface stroke (mesh edges with both endpoints within `radius` of the polyline), clears them or lists them. JSON paint: `action`, `segments`, `added`, `total_length`, `undo_depth`, `saved`, `saved_bytes`; `--list`: `action: "list"`, `segments`, `total_length`, `seams` (the segment list).
- `gouge unwrap <PATH> [--angle DEG] [--padding PX] [--atlas N] [--iterations N] [--set N | --add-set] [--no-seams] [--clear] [--json]` unwraps the active subtool and saves the layout. Painted seams are used by default; `--no-seams` passes none. It writes the active set, or set `N` (creating it when it is the next free slot), or a new appended set with `--add-set`; `--clear` removes every set. JSON adds `uv_set`, `uv_set_count`, `painted_seams`.
- `gouge uv <PATH> [--set N] [--list] [--activate N] [--remove N] [--json]` shows the active (or chosen) set's layout, lists every set under `uv_sets`, activates a set or removes one. `--activate` and `--remove` save the document; JSON for those adds `action`, `previous` or `uv_set_count`.
- `gouge export <PATH> --out FILE --format obj` includes UVs from the active set when its layout is current (`--no-uvs` omits them).
- Batch steps `seam` (`points`, `radius`, `clear`, `list`), `uv_sets` (`action: list | activate | remove`, `index`), `unwrap` (`angle`, `padding`, `atlas`, `iterations`, `clear`, `use_seams`, `set`, `add_set`) and `uv` (info).
- MCP tools: `paint_seams {points, radius?}`, `clear_seams {}`, `seams_info {}`, `uv_sets {}`, `activate_uv_set {index}`, `remove_uv_set {index}`, `unwrap_uv {angle?, padding?, atlas?, iterations?, clear?, seams?, set?, add_set?}` and `uv_info {set?}`.

## UV-space bake (field resample)

`gouge_mesh::bake_uv_maps(&Volume, &Mesh, &UvLayout, &UvBakeOptions, progress) -> Result<UvBakeResult, String>`; write the files with `write_bake_files(dir, &files)` (in `gouge-core::bake`). Every map is rasterised through the UV layout: a uniform grid over UV space gives the candidate triangles per pixel, the triangle is rasterised with barycentrics, and the interpolated surface point is shaded against the sparse distance field through the public `FieldSampler`. Rows run in parallel; every pixel is a pure function of the mesh, layout, field and options, so output is identical for any thread count.

| Map | `UV_MAP_NAMES` | Channels | What is written |
| --- | --- | --- | --- |
| Normal | `normal` | RGB | Surface normal. **Tangent** space (default): world normal in the **smoothed per-vertex tangent frame**, encoded `n * 0.5 + 0.5`. **Object** space: world normal, encoded `n * 0.5 + 0.5`. |
| Ambient occlusion | `ao` | Grey | Hemisphere horizon estimate (`ao_directions` default 12, `ao_steps` default 6, `ao_radius_voxels` default 16). 255 = open. |
| Cavity | `cavity` | Grey | Signed field Laplacian at `cavity_radius_voxels` voxels (default 4), written as `0.5 + 0.5 * laplacian * 6`. Flat = 128. |
| Curvature | `curvature` | Grey | Mean curvature approximation `kappa = lap / (2 |grad|)` (inverse world units), encoded `0.5 + 0.5 * clamp(kappa * r * 2, -1, 1)` with `r` the sample radius; **convex > 0.5**, flat 0.5. |
| Thickness | `thickness` | Grey | Inward march along `-normal` in `thickness_steps` steps (default 64) up to `thickness_max_voxels` (default 48); when the field leaves the solid the exit is refined by bisection; value `t / max_thickness`. Thin parts are dark. |
| Colour | `color` | RGB | Barycentric interpolation of per-vertex polypaint colour, raw and unlit (unpainted vertices use the paint base colour). |
| AO wide | `ao_wide` (v1.7.0) | Grey | The same AO estimator with the wider trace length `ao_wide_radius_voxels` (default 64 voxels). 255 = open. |
| Curvature wide | `curvature_wide` (v1.7.0) | Grey | The same mean-curvature estimator with the wider Laplacian radius `curvature_wide_radius_voxels` (default 16 voxels). Flat 0.5, convex > 0.5. |

### Smoothed tangent normals (v1.7.0)

`build_tris` accumulates the UV-derivative tangent and bitangent of every adjacent triangle per `(vertex index, quantized uv)` key. A vertex on a UV seam therefore keeps one tangent per side, and triangles across the seam do not average into each other; on a smooth interior vertex the tangents of all adjacent triangles are summed, weighted by triangle face length, and orthonormalised against the vertex normal. `Tri` stores `t` and `bt` per corner (`tan(b)`, `bitan(b)`). Tangent-space normal maps interpolate the smoothed frame across the triangle, remove its normal component against the surface normal and take the bitangent sign from the interpolated bitangent. This replaces the v1.3.0 per-triangle frame, which showed facets on curved surfaces.

### Multi-scale and selective bake (v1.7.0)

- `UvBakeOptions` gains `map_res: [u32; 8]` (in `UV_MAP_NAMES` order, 0 = use `resolution`), `ao_wide: bool` and `curvature_wide: bool` (default false), `ao_wide_radius_voxels: f32` (default 64), `curvature_wide_radius_voxels: f32` (default 16) and `select_only: bool` (default false). `validate()` checks the radii, resolutions and that at least one map is enabled.
- The wide maps are the same local estimators with a larger radius, not a global solve: `ao_wide` sees occlusion farther away (broad creases, a neck under a jaw) and `curvature_wide` responds to larger forms where `curvature` picks up fine folds. Both default off; enable with `--maps ao_wide,curvature_wide` (or `all`), `--ao-wide`, `--curvature-wide`, `ao_wide: true`, `curvature_wide: true` or the editor's **AO wide** and **Curvature wide** checkboxes.
- **Selective bake** (`select_only` / `--select`): after the map is evaluated, the lasso selection weight `w` at the sampled world point (0..1, soft feathers give intermediate values) scales AO as `1 - w * (1 - AO)` and cavity and curvature as `0.5 + w * (map - 0.5)`. Unselected texels keep the neutral value (AO 255, cavity and curvature 128); selected texels equal the full bake. Normal, thickness and colour are not affected. With no selection the AO map is neutral everywhere, and selecting the whole surface reproduces the full bake exactly. See [BRUSHES.md](BRUSHES.md) for the lasso itself.

Uncovered pixels are filled by `padding` passes of 4-neighbour dilation (default 4, 0..=32) so mip chains do not bleed background colour. The map is square at its own resolution: `resolution` 16..=4096 (default 1024) and per-map overrides (`map_res`).

Formats (`BakeFormat`): `png` / `Png8` writes `{map}.png` (8-bit RGB for normal and colour, grey for AO/cavity/curvature/thickness); `png16` / `Png16` writes `{map}_16.png` (16-bit); `exr` / `Exr` writes `{map}.exr` (RGB half-float OpenEXR, uncompressed scanlines, `B`, `G`, `R` channels; scalar maps are replicated to RGB). All writers are in `gouge-core/src/imageio.rs`; no external image crate is needed for 16-bit PNG or EXR, and the files open in Blender, GIMP, Krita and ImageMagick.

## High-to-low cage bake (v1.7.0)

`gouge_mesh::bake_cage_maps(&low_mesh, &UvLayout, CageHigh, &CageBakeOptions, progress) -> Result<UvBakeResult, String>`; write the files with `write_bake_files`. The low mesh is the active level's extracted mesh and `UvLayout` must match it (otherwise the call fails with the usual out-of-date layout message). The high source is `CageHigh::Volume(&Volume)` (a higher multires level of the document, default the top level) or `CageHigh::Mesh(&Mesh)` (a separate high mesh loaded from OBJ with `gouge_mesh::load_obj`).

`CageBakeOptions`:

| Field | Default | Meaning |
| --- | --- | --- |
| `resolution` | 1024 | Square output size for maps without their own override, 16..=4096 |
| `map_res` | `[0; 3]` | Per-map resolution in `CAGE_MAP_NAMES` order; 0 uses `resolution` |
| `envelope` | 0.05 | Cage envelope in world units, 0..=2: the ray for every texel starts at `low point + low normal * envelope` and marches inward along `-low normal` |
| `normal`, `ao`, `curvature` | all off in `Default`, on for the CLI/MCP default map list | Maps to bake (`CAGE_MAP_NAMES = ["normal", "ao", "curvature"]`) |
| `format` | png | `png`, `png16` or `exr` (`{map}.png`, `{map}_16.png`, `{map}.exr`) |
| `ao_directions` | 12 | Hemisphere directions, 1..=64 |
| `ao_steps` | 6 | Distance samples per AO direction, 1..=16 |
| `ao_radius_voxels` | 16 | AO trace length in voxels of the high level (for a high mesh: world units are not used; AO is refused) |
| `curvature_radius_voxels` | 4 | Curvature Laplacian radius in voxels of the high level |
| `padding` | 4 | Edge bleed passes around islands, 0..=32 |
| `select_only` | false | Selective bake: AO and curvature blend with the selection weight at the high hit point |

How a texel is baked:

1. The UV texel gives low surface point `p` and low normal `n` from the interpolated low triangle.
2. The ray starts at `origin = p + n * envelope`, direction `-n`, and stops after `max_t = envelope * 2 + high_diagonal` world units (the high level's bounding-box diagonal, or the BVH diagonal for a high mesh).
3. **High level volume**: sphere-trace the high field along the ray (step `0.85 * f` in the band, `1.8 * f` outside, at least 0.25 / 2 voxels; up to 1024 steps). The first sample with `f < 0.35` voxel is refined with one Newton step; the high normal is the normalized gradient there. **High mesh**: a binary BVH over the high triangles returns the first hit and its geometric normal.
4. **No hit** (the ray misses the high surface, or the high surface is farther than `max_t`): the texel stays uncovered and becomes background/bleed like any other uncovered pixel. A too-small envelope on a cavity-heavy high level therefore leaves holes in the maps; raise the envelope to cover them.
5. **Normal** is the high normal expressed in the low mesh's smoothed per-vertex tangent frame, `n * 0.5 + 0.5`. It is always tangent-space; `--normal-space` is refused for cage bakes.
6. **AO** and **curvature** are evaluated on the high field at the hit point with the same estimators and radii as the UV bake (`ao_at`, `curvature_at`). With `CageHigh::Mesh` and `ao` or `curvature` enabled, the bake fails with "a separate high mesh supports the normal map only".
7. With `select_only`, AO is scaled as `1 - w * (1 - AO)` and curvature as `0.5 + w * (curvature - 0.5)` with `w` the selection weight at the high hit point.

The result is a `UvBakeResult` with `space: "cage"`, `normal_space: "tangent"`, `format`, `resolution`, `files`, `coverage`, `islands` and `ms`; the CLI and MCP JSON also report `envelope` and the high source (`high`: `"level N (res R)"` or `"mesh"`). Validation rejects an envelope outside 0..=2, no enabled maps, out-of-range AO/curvature/padding values and per-map resolutions outside 16..=4096. `--high-level N` picks the level; without `--high-mesh` a document with only one level fails with a message that asks to subdivide or supply a high mesh. `--maps` for cage accepts `normal`, `ao`, `curvature`, `all` (default all three); cavity, thickness, colour and the wide maps are refused with a message pointing at `--space uv`.

## World-space bake (unchanged from v1.2.0)

`bake_maps(&Volume, &BakeOptions, progress)` and `write_bake_files` with `normal.png`, `ao.png`, `cavity.png` per view; see the CLI table below for `--space world`.

## CLI

```bash
# Painted seams, two UV sets, unwrap with the painted seams
gouge seam head.gouge --points "0.5,0.04,0;0.35,0.04,0.35;0,0.04,0.5;-0.35,0.04,0.35;-0.5,0.04,0" --radius 0.08 --json
gouge seam head.gouge --list
gouge unwrap head.gouge --json                 # writes the active set using painted seams
gouge unwrap head.gouge --add-set --json       # appends a second set and makes it active
gouge unwrap head.gouge --set 0 --no-seams     # replaces set 0 without painted seams
gouge uv head.gouge --list --json
gouge uv head.gouge --activate 0 --json

# Field-resample UV bake: all eight maps at 1024, 16-bit PNG
gouge bake head.gouge --out maps/ --space uv --res 1024 --format png16 --maps all

# Multi-scale maps and a selective bake of a lasso selection
gouge select head.gouge --points "0.2,0,0.36;0.14,0.14,0.36;0,0.2,0.36;-0.14,0.14,0.36;-0.2,0,0.36;-0.14,-0.14,0.36;0,-0.2,0.36;0.14,-0.14,0.36" --feather 0.06
gouge bake head.gouge --out maps/ --space uv --res 512 --maps ao,curvature,ao_wide,curvature_wide --select

# High-to-low cage bake from the highest multires level, once the low level is active
gouge subdivide head.gouge && gouge set-level head.gouge --level 0 && gouge unwrap head.gouge
gouge bake head.gouge --out cage/ --space cage --res 1024 --envelope 0.06 --maps normal,ao,curvature

# Cage bake of the normal map from a separate high OBJ mesh
gouge bake low.gouge --out cage_mesh/ --space cage --high-mesh high.obj --maps normal --res 2048

# The v1.2.0 world-space bake still works
gouge bake head.gouge --out maps/ --space world --res 1024 --view front --maps normal,ao,cavity
```

| Flag | Default | Meaning |
| --- | --- | --- |
| `--out DIR` | required | Output directory (created when missing) |
| `--space world\|uv\|cage` | world | `world` = v1.2.0 orthographic bake; `uv` = field resample through a stored UV set; `cage` = high-to-low cage bake. `uv` and `cage` fail with a clear message when there is no current layout |
| `--res N` | 1024 | Square output size per map for maps without their own override, 16 to 4096 |
| `--format png\|png16\|exr` | png | 8-bit PNG, 16-bit PNG or half-float EXR (UV and cage) |
| `--maps LIST` | world: normal,ao,cavity; uv: normal,ao,cavity,curvature,thickness; cage: normal,ao,curvature | Comma list. UV accepts `normal`, `ao`, `cavity`, `curvature`, `thickness`, `color`, `ao_wide`, `curvature_wide`, `all` (all eight). Cage accepts `normal`, `ao`, `curvature`, `all`. World accepts `normal`, `ao`, `cavity`, `all` |
| `--normal-space tangent\|object` | tangent | UV bake only (cage is always tangent; world is world-space) |
| `--map-res MAP=N,...` | none | Per-map resolution override (UV: any of the eight map names; cage: `normal`, `ao`, `curvature`) |
| `--padding N` | 4 | UV and cage: dilation passes into uncovered pixels (0 to 32) |
| `--thickness-steps N` | 64 | UV: inward march steps (1 to 256) |
| `--thickness-max V` | 48 | UV: thickness march length in voxels |
| `--ao-wide` / `--curvature-wide` | off | UV: add `ao_wide` / `curvature_wide` even when `--maps` does not list them |
| `--ao-wide-radius R` | 64 | UV: AO trace length of `ao_wide` in voxels of the active level |
| `--curvature-wide-radius R` | 16 | UV: Laplacian radius of `curvature_wide` in voxels of the active level |
| `--select` | off | UV and cage: selective bake (AO, cavity and curvature only change texels inside the lasso selection) |
| `--uv-set N` | active set | UV and cage: UV set to bake into |
| `--envelope F` | 0.05 | Cage: envelope in world units, 0 to 2 |
| `--high-level N` | top level | Cage: multires level used as the high source |
| `--high-mesh PATH` | none | Cage: separate high OBJ mesh; supports the normal map only |
| `--view V` | front | World bake: `front`, `back`, `right`, `left`, `top`, `bottom` |
| `--ao-directions N`, `--ao-steps N`, `--ao-radius-voxels R`, `--cavity-radius-voxels R` | 12, 6, 16, 4 | AO and Laplacian settings in all spaces (`--cavity-radius-voxels` is the cage curvature radius) |
| `--json` | off | JSON output |

Batch step `bake` accepts the same fields (`space: "world" | "uv" | "cage"`, `format`, `normal_space`, `map_res`, `padding`, `thickness_steps`, `thickness_max`, `select`, `ao_wide`, `curvature_wide`, `ao_wide_radius`, `curvature_wide_radius`, `uv_set`, `envelope`, `high_level`, `high_mesh`, maps and the AO/cavity fields), along with the world-bake fields.

JSON: UV results have `space`, `resolution`, `normal_space`, `format`, `islands`, `files` (`map`, `file`, `path`, `width`, `height`, `bytes`, `format`, `ms`), `coverage`, `bake_ms`, `out`, `load_ms`, `threads`, plus `select_only`, `ao_wide`, `curvature_wide` and `uv_set`. Cage results have `space: "cage"`, `resolution`, `envelope`, `high`, `high_level` (null for a mesh), `uv_set`, `normal_space: "tangent"`, `format`, `islands`, `select_only`, `files`, `coverage`, `bake_ms`, `out`, `load_ms`, `threads`. World results keep the v1.2 fields.

### MCP

Tool `bake_maps { out, space?, res?, view?, maps?, format?, normal_space?, map_res?, padding?, thickness_steps?, thickness_max_voxels?, ao_directions?, ao_steps?, ao_radius_voxels?, cavity_radius_voxels?, select?, ao_wide?, curvature_wide?, ao_wide_radius?, curvature_wide_radius?, uv_set?, envelope?, high_level?, high_mesh? }` — `out` is required, `space` is `world` (default), `uv` or `cage`. `maps` accepts `normal`, `ao`, `cavity`, `curvature`, `thickness`, `color`, `ao_wide`, `curvature_wide`, `all` (UV) and `normal`, `ao`, `curvature`, `all` (cage). Returns the space, formats, per-file data (map, file name, path, width, height, bytes, format, ms), coverage, UV stats in UV space and bake_ms; cage adds `envelope`, `high` and `uv_set`; UV adds `select_only`, `ao_wide`, `curvature_wide`, `uv_set`. `unwrap_uv`, `uv_info`, `uv_sets`, `activate_uv_set`, `remove_uv_set`, `paint_seams`, `clear_seams` and `seams_info` handle UV unwrapping, sets and seams. See [MCP.md](MCP.md).

### Editor

- **UV tab** (above): UV sets card, Seams card, unwrap controls, statistics, UV atlas view, **Export OBJ + UVs**.
- **Export tab, Turntable row** (v1.7.0): **Frames** drag value (4 to 120, default 24), **Axis** X / Y / Z, **Res** 512 / 1024, **Export turntable**; writes `turntable_000.png` ... and `turntable.gif` (25 fps) into `<folder>/turntable` on a worker thread, then shows the file count, GIF size and time.
- **Export tab, Bake maps panel** (v1.7.0):
  - **Mode** row: **Field resample** / **Cage high-to-low** (two segmented buttons with tooltips). Only the active mode's controls are shown.
  - **Field resample** mode: **Space** segments **World** / **UV**; **Format** **PNG 8** / **PNG 16** / **EXR**; **Normals** **Object** / **Tangent** (UV only); map checkboxes **Normal**, **AO**, **Cavity**, **Curvature**, **Thickness**, **Colour**, **AO wide** and **Curvature wide** (UV only); **Selected only** toggle; **Resolution** drag value (16 to 4096) with 512 / 1024 / 2048 quick buttons; a **Per-map resolution** grid for the eight UV maps (0 = default, UV only); **View** buttons in world space; **Folder** text field with picker; **Bake maps** button; egui progress bar while the bake runs on a worker thread; after the bake a status line with map count, time and pixel coverage, **Last bake** time and one row per file with its byte size. UV bakes use the active UV set.
  - **Cage high-to-low** mode: **Envelope** drag value (0.0 to 2.0, default 0.05), high-source readout (`Level N (res R)`, or a hint that asks to subdivide when no higher level exists), maps **Normal** / **AO** / **Curvature**, **Format**, **Resolution** with quick buttons, **Selected only**, **Cage preview** toggle (draws the cage wire around the active mesh as orange lines in the viewport at the current envelope), **Folder**, **Bake maps**, progress and file rows. The worker bakes from the highest multires level into the active UV set.
- **Paint tab, Colour map**: **Resolution** 512 / 1024 / 2048, **Folder** and **Export colour map** write `color.png` (sRGB, 8-bit) from the painted surface through the active UV layout. Without a layout the action is refused with a status message.

Headless screenshots can pass `--tab uv|export|paint|subtools`, `--theme dark|light`, `--unwrap`, `--bake DIR`, `--bake-space world|uv|cage`, `--bake-format png|png16|exr`, `--bake-maps LIST`, `--bake-res N`, `--cage-envelope F`, `--cage-preview`, `--bake-select`, `--bake-wide`, `--lasso "x,y,z;..."`, `--lasso-feather F`, `--seams "x,y,z;..."`, `--uv-new-set` and `--turntable` with `--screenshot FILE`.

## v1.8.0: hand UV editing, UDIM, offset-shell cage, cone AO and EXR 32

### Hand UV editing and packing

- **Island map.** Each UV set stores `tri_island` (one island index per triangle), `active_tile` and `rotate_to_fit`; each `UvIsland` stores its `tile`. `UDIM_BASE = 1001`, `MAX_UDIM_TILES = 100`, `udim_label(tile)`, `parse_udim(label)`, `tiles_used()`, `udim_uv(corner)`. Older files derive the island map from UV connectivity.
- **Island edit** (`gouge-mesh/src/uv_edit.rs`): `IslandEdit::{Move{du,dv}, Rotate{deg}, Scale{factor}}` through `edit_island(uv, island, edit, snap)`. Rotate and scale work around the island bounding-box centre; UVs clamp to `[0,1]` inside the island's own tile; with `snap > 0` the move translates the island so its bounding-box minimum is a multiple of `snap`. `set_island_tile(uv, island, tile)` moves a whole island to another tile. Each edit is one undo step in the document and is saved in the file (format v11). CLI `gouge uv --islands|--move ID --du --dv|--rotate ID --deg|--scale ID --factor [--snap F]|--tile ID --udim U|--activate-tile U`; MCP `list_uv_islands`, `edit_island`, `set_island_tile`, `activate_uv_tile`; batch step `uv`.
- **Per-edge seam picking**: `pick_seam_edge(mesh, origin, dir)` casts a ray and picks the triangle edge nearest the hit point in the plane of the hit triangle; `pick_seam_edge_in_view(mesh, view, u, v)` does the same from the orthographic front, back, left, right, top and bottom views. The picked edge is added to the subtool's seam list and Unwrap cuts along it. CLI `seam --pick --origin --direction` / `seam --view --u --v`; MCP `pick_seam_edge`; editor **Pick edge** toggle, then left click in the viewport (Esc closes the tool).
- **Packing**: `UvPackOptions { margin_px, rotate_to_fit }`; `repack_uv(mesh, uv, &opts) -> UvPackStats { tiles, islands, fill_ratio, atlas_size, rotate_to_fit }`. Every used tile is shelf-packed separately with one uniform scale per tile; `fill_ratio` is the mean covered fraction of the used tiles (UV area of the islands over the tile area, after packing). `UvOptions.rotate_to_fit` (default true) controls rotation during unwrap; CLI `unwrap --no-rotate`, `uv --pack --margin-px F [--no-rotate]`, MCP `unwrap_uv.rotate_to_fit`, `pack_uv`; editor **Rotate to fit** checkbox and **Packing** section (Margin, Rotate, Pack, Fill readout).
- **UDIM tiles**: 100 tiles, 1001 to 1100 (10 columns by 10 rows). Island UVs stay tile-local inside their tile; an island never spans two tiles. Activating a tile selects which tile the editor UV view shows; baking and export honour all used tiles.
  - **OBJ export** writes `vt` in global UDIM coordinates through `udim_uv(corner)`: tile `t` adds the UDIM cell offset (1002 adds 1.0 to u, for example). Output reports `uv_udim` and `uv_tiles`.
  - **Baking** writes one file per used tile: `{map}_{udim}.png`, `{map}_{udim}_16.png` or `{map}_{udim}.exr` (for example `normal_1001.png`, `normal_1002.png`). A layout that uses only tile 0 keeps the old unsuffixed names (`normal.png`). The JSON result has `map_coverage` with `map`, `tile`, `covered`, `pixels` and `coverage` per map per tile.
  - Editor **UDIM tiles** section: **Active** tile field (with the used tile list), **Island tile** field for the selected island, and the UV thumbnail draws only the active tile with blue lines for seams.

### Offset-shell cage projection

`CageBakeOptions` adds `mode: CageMode::{Ray, Offset}` (default `Ray`), `margin` (-0.5 to 0.5, default 0), `rays` (1 to 9, default 5) and `cone_deg` (0 to 60, default 20). **Ray** is the v1.7.0 single-ray mode and its output is unchanged. **Offset shell** builds an outer shell at `(envelope + margin).max(0)` and an inner bound at `margin - envelope` along the low mesh's vertex normals, casts `rays` rays inside the cone around the low normal within that shell, and lets the nearest low point hit win. A positive margin moves the detection shell away from the surface, a negative margin moves it in. Each map reports its own `MapCoverage { map, tile, covered, pixels, coverage }` in `map_coverage`. CLI `bake --cage-mode ray|offset --margin --cage-rays --cage-cone` (text `map coverage:` block and JSON `map_coverage`); MCP `bake_maps` same parameters; editor **Projection** row (**Cage ray** / **Offset shell**), **Margin**, **Rays** and **Cone** rows, and per-file coverage in the result rows. Measured cost and coverage are in [PERFORMANCE.md](PERFORMANCE.md): on the benchmark head the offset shell costs about 1.8 to 2.1 times the single ray for the same coverage.

### Cone-traced AO, denoise and 32-bit float EXR

- `UvBakeOptions` and `CageBakeOptions` add `ao_cone` (false), `ao_samples` (64, 1 to 256), `ao_cone_deg` (60, 0 to 90) and `ao_denoise` (1, 0 to 4 passes). With `ao_cone` off the v1.7.0 horizon AO runs unchanged. With `ao_cone` on, the AO map only traces `ao_samples` rays inside the cone around the normal; `ao_denoise` runs a 3 x 3 denoise pass (weights 4/2/1, covered pixels only) and is ignored when `ao_cone` is off.
- **EXR 32**: `BakeFormat::Exr32` (`--format exr32`, extension `.exr`) writes uncompressed 32-bit float OpenEXR through `encode_exr_f32(width, height, channels, data)`: one channel `Y` for single-channel maps (AO, curvature, thickness, cavity) or three channels `B, G, R` where colour is written. AO and curvature stay unclamped. `decode_exr_f32(bytes)` reads it back. The existing `--format exr` (half-float, 3-channel B,G,R) is unchanged.
- CLI `bake --ao-cone --ao-samples N --ao-cone-deg D --ao-denoise N --format exr32`; MCP `format: "exr32"` and the same parameters; editor **EXR 32** format button and **Cone AO / Samples / Cone / Denoise** rows (shown in the Field resample panel and in the Cage panel).

### Orbit turntable, per-frame GIF palettes and animated WebP

- **Orbit path**: `render_orbit_frames` moves the camera around the mesh from `start_deg` to `end_deg` (default 360) at `elevation_deg` (default 20) and `radius` (0 = auto-fit from the mesh bounds) while the mesh stays still. The fixed spin (`--path spin`, mesh rotates around the chosen axis) is the default and unchanged.
- **GIF palettes**: `encode_gif_with(..., per_frame_palette)`. `global` builds one palette for all frames (v1.7.0 behaviour, default); `frame` builds one palette per frame, which costs about 0.7 times more time and gives slightly larger GIFs on the benchmark (see PERFORMANCE.md).
- **Animated WebP**: `encode_webp_anim(width, height, frames, delay_ms, loop_count)` is a pure-Rust writer (RIFF / VP8X / ANIM / ANMF, VP8L lossless literal frames, no LZ77, transforms or colour cache). Files are valid and pixel exact but 10 to 12 times the GIF size on the benchmark; GIF stays the small option. Every turntable run also writes `turntable.webp` next to `turntable_000.png` ... and `turntable.gif`.
- CLI `turntable --path spin|orbit --end --elevation --radius --gif-palette global|frame`; MCP `render_turntable` with `path`, `end_deg`, `elevation_deg`, `radius`, `gif_palette` (result adds `webp`, `webp_bytes`, `path`, `gif_palette`, `delay_ms`, `end_deg`, `elevation_deg`, `radius`); editor **Path** row (Spin / Orbit), **GIF** row (Global / Frame), orbit **End / Elev / Rad** fields and WebP status/files.

### Measured (v1.8.0, build VM, llvmpipe)

All numbers, per-run values and caveats are in [PERFORMANCE.md](PERFORMANCE.md) under v1.8.0. Summary: UV island edits 18 to 22 ms per CLI call (head res 48, 33 islands), pack 21 to 29 ms with fill ratio 0.4522 at 2 px margin and 0.4206 at 8 px; two-tile UDIM pack fill 0.4264; UDIM bake writes per-tile files with coverage 0.481 / 0.372. Cage offset shell 522 ms against ray 303 ms at 256 px with identical coverage 0.460. Cone AO 259 ms (16 samples), 990 ms (64), 3,983 ms (256) against 203 ms baseline; denoise lowers neighbour roughness about 1.5% on the smooth head and cone AO changes the mean only slightly (157.0 to 158.0). EXR 32 and half-float EXR add no measurable time over the bake; a 256 px float32 scalar map is 266,517 bytes. Per-frame GIF palettes cost +0.7 times and add 4.6% to GIF size; animated WebP is 10 to 12 times the GIF size; orbit and spin render at similar per-frame cost.

## Limits (stated plainly)

- **UV layouts are hand-editable now, but they are still tied to the mesh they were built for.** Islands can be moved, rotated, scaled, snapped, moved between UDIM tiles and repacked, and seams can be picked edge by edge; unwrap is still automatic LSCM chart growth with dihedral and plane cuts on top of picked and painted seams, so island counts are higher than a hand-cut layout can be. An island never spans two tiles (UVs stay tile-local inside the tile; up to 100 tiles per set). After a stroke, subdivide, remesh or other change to the triangle count the layout is reported as out of date, and UV bake, cage bake and UV export refuse it until you unwrap again (the stored layout stays in the file). Seam edges picked in the viewport are exact mesh edges; painted seam edges are matched at 1e-3 world units, so a painted seam that is not exactly on a mesh edge snaps to the nearest edges within the paint radius.
- **LSCM is conformal, not area-preserving.** Texel density varies with 3D curvature; island rotation is limited to the minimum-area rectangle, which keeps packing simple.
- **Cage baking uses the low mesh, an offset shell or the edited cage mesh (v1.9.0).** **Cage ray** casts one ray along the low-mesh normal per texel from a fixed envelope (unchanged from v1.7.0). **Offset shell** fans up to 9 rays inside a cone up to 60 degrees, marching within a shell set by the envelope and the painted per-vertex margins (-0.5 to +0.5, fallback default; interpolated per texel). **Cage mesh** fans the same cone from the interpolated edited cage vertex (one position per low vertex, shaped with push, Laplacian smooth, inflate/deflate; reset returns to the automatic shell) and takes the high hit nearest to the low point. None snaps to high features or guarantees no holes on deep cavities; uncovered texels are reported per map in `map_coverage`. A separate high OBJ mesh supports the normal map only: AO and curvature need a high multires level volume. The high level must be a level of the same document; the low level is the active level's mesh and its UV set must be current. Cage normals are always tangent-space in the low mesh's smoothed frame. Cage bakes do not support thickness, colour, cavity or the wide maps, and are not selective for the normal map.
- **Multi-scale maps are wider-radius local estimates, not a second AO bounce or a global curvature solve.** `ao_wide` is the same hemisphere horizon estimator with a longer trace (default 64 voxels against 16); `curvature_wide` is the same Laplacian estimator with a larger radius (default 16 voxels against 4). Both default off. Expect wider, softer responses and more cross-crevice occlusion; neither resolves large-scale occlusion across the whole model like a ray-traced AO bake.
- **Selective bakes change AO, cavity and curvature only.** Normal, thickness and colour are always baked everywhere; the blend uses the selection weight at the sampled point, so a soft selection gives a soft transition between neutral and baked values. Unselected texels keep the neutral value (AO 255, cavity and curvature 128), which is not the same as "no occlusion" in a renderer that expects a baked map.
- **Tangent normals use smoothed per-vertex tangents keyed by vertex and UV position.** The frame is orthonormalised against the vertex normal; on strongly non-orthogonal UVs or at poles it degrades gracefully to the triangle tangent. There is no hand-edit normal map support and no ray-traced high normal smoothing.
- **Thickness is an inward SDF march** along the normal capped at `thickness_max_voxels`; open thin sheets clamp to 1.0. **AO** is a 12-direction local horizon estimate and **cavity** a single-radius Laplacian, as in v1.2.0.
- **The UV bake reads the active level only** and (like the world bake and cage bake) writes no alpha channel. Colour uses raw per-vertex polypaint, so unpainted areas are the paint base colour.
- **EXR output is uncompressed scanline only**: `exr` is half-float 3-channel B,G,R; `exr32` is 32-bit float, one Y channel for scalar maps (AO and curvature unclamped). No tiled, mip-mapped or compressed EXR.

## Painted mask maps (v1.4.0)

The protection mask can leave Gouge as a painted PNG and come back through the active UV layout. This is separate from the baked maps: a mask map is single-channel data, not a bake of the field.

- **Export**: `gouge mask-export head.gouge --out maps --res 1024` (MCP `export_mask_map {out, res}`, editor Paint tab **Mask map** card, **Export mask**) writes `maps/mask.png`: 8-bit greyscale, `res` square (16 to 4096, default 1024), 255 = fully masked, 0 = free. Each covered texel takes the mask value of the grid cell nearest to its surface point (no interpolation, so painted edges stay crisp); uncovered pixels are filled from their neighbours (edge bleed).
- **Import**: `gouge mask-import head.gouge --png painted.png` (MCP `import_mask_map {png}`, editor **Import mask**) reads an 8-bit grey or RGB PNG (RGB uses the red channel; 255 = masked, 0 = free), maps every covered texel to the nearest grid cell (strongest value wins), then grows masked cells through the grid band around the surface into cells no texel claimed (stopping one cell away from an unmasked cell) so the imported mask has the thickness of a mask painted on the document. Cells claimed by zero texels are set to 0. One undo step.
- **Requirements**: both need a current UV layout for the active set of the active subtool (`gouge unwrap PATH` first). A missing layout fails with a message that asks for `gouge unwrap PATH` first; a layout whose triangle count no longer matches the mesh fails with `UV layout does not match the mesh (...)`.

Measured on the build VM (release binary, 2 threads, head res 64, unwrapped, cavity mask with 39,529 protected cells in 477 blocks):

| Step | Result |
| --- | --- |
| `mask-export --res 512` | 8,775 B, 82.8 ms (CLI call 95.3 ms) |
| `mask-export --res 1024` | 18,440 B, 255.0 ms (CLI call 272.3 ms) |
| `mask-export --res 2048` | 45,685 B, 1,060.4 ms (CLI call 1,076.0 ms) |
| `mask-import --png mask.png` (1024 px, into a cleared copy) | 44,513 protected cells in 297 mask blocks, 576.4 ms (CLI call 591.7 ms) |
| Re-export of the imported document at 1024 | 18,440 B; the surface cells are identical, so the PNG matches the original export |

Limits: UV space only (no world-projection mask map); 8-bit PNG only (no 16-bit); the mask is tied to the mesh and its UV layout, so after a remesh or re-unwrap the PNG must be re-imported into the new layout; importing a mask with a different UV layout misplaces it without an error, because only the mesh vertex and triangle counts are checked.

## v1.9.0 baking additions

- **Painted per-vertex bake margin.** `CageBakeOptions.vertex_margin: Option<Vec<f32>>` holds one value per low mesh vertex (`NaN` = unpainted, clamped to -0.5..=0.5 when validated). The fallback `margin` applies to unpainted vertices. The offset shell interpolates the margin barycentrically at each texel and uses it for the outer bound `(envelope + margin).max(0)`, the inner bound `margin - envelope` and all cone rays, so paint and erase brushes shape the capture shell per vertex. Paint in the editor with the **Bake margin** tool (Paint/Erase, value, radius, fallback; drag in the viewport); CLI `gouge margin <doc> --points x,y,z;... --radius R --value V [--erase] [--fallback F]`; MCP `paint_margin`, `clear_margin`, `margin_info`. Saved in format v12; undoable.
- **Editable cage mesh.** `CageMode::Mesh` uses `CageBakeOptions.cage_mesh: Option<Vec<[f32;3]>>` (one cage position per low vertex, same order as the low mesh). `gouge_mesh::auto_cage(low, envelope, vertex_margin, fallback)` builds the automatic offset shell; `cage_push` moves capsule-style along the low normal inside a radius with quadratic falloff, `cage_smooth` runs Laplacian passes over the low mesh adjacency, `cage_inflate` (positive delta) and deflate (negative) move along vertex normals, `cage_valid` checks the vertex count. In Mesh mode each texel interpolates the cage vertex, casts the same cone of rays (`rays`, `cone_deg`) inward along the low normal and keeps the high hit nearest to the low point; ray length is `|cage - p| + envelope * 2 + high diagonal`. **Cage ray** and **Offset shell** stay as labelled options. Every mode reports `map_coverage` per map and tile. CLI `gouge cage`, batch step `cage`, MCP `cage_push`, `cage_smooth`, `cage_inflate`, `cage_reset`, `cage_info`; editor **Projection** row, Push / Smooth / Inflate / Deflate / Reset and the orange cage wireframe.
- **Bilateral AO denoise.** `AoDenoiseMode::Bilateral` (default) is a 5 x 5 range-weighted filter over covered pixels only (spatial sigma 1.5 px, range sigma 0.08 in AO units, sigma_r relative to the centre value), applied per pass up to 4 passes; `Blur` is the v1.8 3 x 3 weighted average (4/2/1). Both run only when `ao_cone` is true. `--ao-denoise-mode blur|bilateral`, MCP field, editor **Blur / Bilateral** selector.
- **Cone AO presets.** Default `ao_samples` is **32** (`DEFAULT_AO_SAMPLES`); `AoQualityPreset::Default` 32, `Quality` 64, `High` 128 (`--ao-preset default|quality|high`, editor **Samples 32 / 64 / 128**). The measured quality change from more samples was small (see PERFORMANCE.md).
- **Compressed and tiled EXR 32.** `exr_compression` = `none|zip|zips` and `exr_tiles` = optional square tile edge (16 to 4096) apply to `--format exr32` UV and cage bakes. Scanline ZIP compresses 16-line blocks, ZIPS one line at a time, tiled files one level with each tile compressed independently; all files decode with OpenEXR. Half-float `exr` is unchanged.
- **Multi-tile bakes and per-tile resolution.** Every triangle whose global UV box overlaps a tile is drawn into that tile in local coordinates, so an island spanning two tiles produces map pixels in both. `tile_res: Vec<(u32, u32)>` (`--tile-res UDIM=RES`, repeatable) overrides the resolution per tile for every map; tiles without an entry use the per-map or default resolution. File names stay `{map}_{udim}.*` for multi-tile layouts.

## v1.10.0: distortion re-solve, mirrored-island reuse and per-material names

### Distortion report and automatic re-solve

`gouge_mesh::measure_uv_distortion(mesh, uv)` reports per-island and total angle and area distortion for the active UV layout (`IslandDistortion { island, triangles, angle_mean, angle_max, area_mean, area_max }`, totals `total_angle_mean`, `total_angle_max`, `total_area_mean`, `total_area_max`, `uv_area`, `world_area`). `uv-merge` and `uv-stitch` run `resolve_uv_island` automatically after the merge or stitch (`merge_islands_resolved` / `stitch_edges_resolved`): the merged chart is re-flattened with LSCM (64 iterations), fitted back onto the old UVs with an orientation-preserving similarity and translated minimally so it stays inside the 10 x 10 tile grid. `ResolveStats` reports the island and total angle/area before and after, `uv_scale`, `uv_rotation_deg` and `solved`. A solve is accepted only when the island's combined angle + area distortion does not get worse; otherwise the merged/stitched layout is kept and `resolve` is null. Closed or non-disk charts skip the solve. `--no-resolve` (CLI/batch) or `auto_resolve: false` (MCP) skips it and reproduces the v1.9.0 layout. The editor Distortion section shows the same numbers, an Auto toggle and a Revert button that restores the pre-merge/stitch layout. The 448-island limit stays guarded.

Measured on head res 24 (39 islands, 6,524 triangles): `uv-resolve` before edits total angle 0.0304, total area 0.5422; merge 3+6 (14.01 ms median) island 3 angle 0.0177 -> 0.0174, area 0.0318 -> 0.0299; stitch 0:0 + 29:0 (16.23 ms) island 28 angle 0.0194 -> 0.0620, area 0.1880 -> 0.0932 (combined 0.2074 -> 0.1552, accepted). The combined acceptance rule means an individual island's angle can rise on a stitch when its area falls more.

### Mirrored-island reuse

`detect_mirror_pairs(mesh, uv)` finds pairs of islands with equal triangle counts whose 3D vertices mirror across an X, Y or Z plane and whose UVs mirror across U (`u_a + u_b = const`, v equal) or V (`v_a + v_b = const`, u equal) in the same single tile. `UvBakeOptions.mirror_reuse` defaults to `true`: the source island is shaded normally and the target island's texels sample the source buffer bilinearly at the mirrored barycentric point. Tangent-space normal maps flip X for a U mirror and Y for a V mirror; object-space normals flip the mirrored world axis; AO, cavity, curvature, thickness and colour maps are copied. UV bakes only; cage bakes report empty `mirror` stats. `UvBakeResult.mirror` reports `MirrorReuseStats { enabled, pairs, reused_islands, reused_triangles, reused_texels, pair_info }`. CLI `bake --no-mirror-reuse` disables it; batch `mirror_reuse` / `no_mirror_reuse`; MCP `bake_maps.mirror_reuse`; editor Export bake panel Mirror checkbox and report row (`N pair · T tris · X tex`, pair list tooltip).

Measured with `cargo run --release -p gouge-mesh --example bench_mirror` (two-island mirrored pair, 256 x 256 px, normal + AO): direct bake median 97.49 ms against 56.33 ms reused (41.16 ms saved, 42.22%), 11,704 reused texels; interior MAE normal 0.00274 (0.70 / 255 per channel) and AO 0.00557 (1.42 / 255). Auto-unwrapped demo shapes usually have no exact mirrored pair, so the editor row reads `0 pair` unless the UV layout mirrors.

### Per-material output names

`gouge_core::bake::material_slug(name)` lowercases the name, keeps ASCII letters, digits and `-`, collapses every other character run to `_`, trims trailing `_` and falls back to `material`. `UvBakeOptions.material` and `CageBakeOptions.material` (`Option<String>`) switch file names to `{map}_{slug}_{udim}.{ext}`: `normal_steel_plate_1001.png`, `normal_steel_plate_1002.png`, `ao_steel_plate_1001.png`. A single-tile layout still gets `_1001` so the name keeps both the material and the tile field; PNG16 is `{map}_{slug}_{udim}_16.png` and EXR is `{map}_{slug}_{udim}.exr`. `None` keeps the v1.9.0 names (`normal.png`, `normal_1001.png`). CLI `bake --material NAME` (UV and cage space), batch `material` / `material_name`, MCP `bake_maps.material`, editor Material names toggle and field. Maps are byte-identical with and without the option; only names change. Non-ASCII material names collapse to `material` or their surviving digits and hyphens.

