# UVs and baking maps

Gouge v1.3.0 unwraps the active subtool's extracted mesh into a UV atlas and bakes six maps through that layout: **normal**, **ambient occlusion**, **cavity**, **curvature**, **thickness** and **colour**. The v1.2.0 world-space bake (orthographic normal, AO and cavity from six views) stays available with `--space world`.

The code lives in `gouge-mesh/src/uv.rs` (unwrap), `gouge-mesh/src/uvbake.rs` (UV-space bake), `gouge-core/src/uv.rs` (types), `gouge-core/src/bake.rs` (world bake, `UvBakeOptions`, `UV_MAP_NAMES`, `BakeFormat`, `NormalSpace`) and `gouge-core/src/imageio.rs` (PNG 8/16-bit and EXR half-float writers).

## UV unwrap

`gouge-mesh::unwrap_mesh(&Mesh, &UvOptions) -> Result<UvLayout, String>`. Options: `angle_deg` 15..=170 (default 66), `padding_px` 0..=32 (default 2), `atlas_size` 64..=8192 (default 1024, used for the texel-density readout), `iterations` 50..=20000 (default cap of the conformal solve). Deterministic: same mesh and options, same layout.

1. **Seams by dihedral angle.** An interior manifold edge whose two triangles differ by more than `angle_deg` is a seam; charts grow across the remaining edges.
2. **Topology cuts.** Non-disk charts (closed surfaces, handles, multi-hole charts) and charts over 8,000 triangles are split with planes through the centroid along the longest bounding-box axis; each part is solved recursively (up to 12 levels deep).
3. **LSCM flatten.** Every disk chart is flattened with Least Squares Conformal Maps: two linear equations per triangle, solved as a sparse least-squares system on the normal equations with an incomplete-Cholesky (IC(0)) preconditioned conjugate gradient (CGLS fallback when the factorisation is not positive definite), warm-started from a planar projection, with the two farthest boundary vertices pinned.
4. **Failed solves are cut, not kept.** When a solve does not converge, collapses or has mean angular distortion above 1.5, the chart is cut in two and the halves are solved instead. A planar-projection fallback remains only for charts of 32 triangles or fewer that still fail at the recursion limit (`fallback = true`, counted in `fallback_islands`).
5. **Packing.** Each island is rotated to its minimum-area bounding rectangle and shelf-packed into `[0, 1]^2` with uniform scale (binary-searched) and `padding_px` spacing.
6. **Measurements.** Per triangle, angular distortion `s1 / s2 - 1` from the singular values of the UV Jacobian (0 is conformal); sliver triangles with world area at most 1e-10 or UV area at most 1e-12 are left out of the distortion numbers. Texel density is `atlas_size * sqrt(uv_area / world_area)` pixels per world unit. `UvLayout` reports area-weighted mean and maximum angular distortion, mean/min/max texel density, atlas coverage, island and triangle counts, vertex count, fallback island count and solve time in ms, plus one `UvIsland` per island (triangles, world and UV area, atlas bbox, mean distortion, texel density, fallback flag).

`UvLayout.uvs` holds one `[u, v]` pair per triangle corner in mesh index order. The layout is stored per subtool in `.gouge` **format version 7** (quantised `u16` pairs appended after the layer payload), so unwrapping once and reopening the project keeps the atlas. Unwrap and clear are one undo step each (`Entry::Uv`).

### Editor UV tab

The **UV** tab (third tab, second row of the six-tab grid) contains:

- **UV unwrap**: `Seam angle` and `Padding` drag values, `Atlas` size segments 512 / 1024 / 2048, **Unwrap** (green primary button, runs on a background worker with progress) and **Clear**.
- **Statistics**: islands (and fallback count), triangles, angle distortion mean / max, texel density and density range, atlas coverage, unwrap time in ms.
- **UV view**: an atlas image drawn from the layout — checkerboard background, one hue per island, triangle wireframe (faded on dense meshes), blue seams on island borders; it follows the dark or light Primer theme.
- **Export OBJ + UVs**: writes the active mesh as OBJ with `vt` coordinates and `f v/vt/vn` faces. `gouge export` writes UVs automatically when the document has a layout (`--no-uvs` turns them off).

### CLI, batch and MCP for unwrap

- `gouge unwrap <PATH> [--angle DEG] [--padding PX] [--atlas N] [--iterations N] [--json]` unwraps the active subtool and saves the layout in the document (in place); `--clear` removes the stored layout. Defaults: 66 degrees, 2 px padding, 1024 atlas, 4000 iterations.
- `gouge uv <PATH> [--json]` reports the stored layout (islands, distortion, density, coverage) or says there is none.
- `gouge export <PATH> --out FILE --format obj` includes UVs when a layout is stored (`--no-uvs` to omit them).
- Batch steps `unwrap` (options `angle`, `padding`, `atlas`, `iterations`, `clear`) and `uv` (info).
- MCP tools `unwrap_uv { angle?, padding?, atlas?, iterations?, clear? }` (always saves the layout in the open document) and `uv_info {}`.

## UV-space bake

`gouge_mesh::bake_uv_maps(&Volume, &Mesh, &UvLayout, &UvBakeOptions, progress) -> Result<UvBakeResult, String>`; write the files with `write_bake_files(dir, &files)` (in `gouge-core::bake`). Every map is rasterised through the UV layout: a uniform grid over UV space gives the candidate triangles per pixel, the triangle is rasterised with barycentrics, and the interpolated surface point is shaded against the sparse distance field through the public `FieldSampler`. Rows run in parallel; every pixel is a pure function of the mesh, layout, field and options, so output is identical for any thread count.

| Map | `UV_MAP_NAMES` | Channels | What is written |
| --- | --- | --- | --- |
| Normal | `normal` | RGB | Surface normal. **Tangent** space (default): world normal in the per-triangle UV tangent frame (tangent and bitangent from the UV derivatives), encoded `n * 0.5 + 0.5`. **Object** space: world normal, encoded `n * 0.5 + 0.5`. |
| Ambient occlusion | `ao` | Grey | Hemisphere horizon estimate, same sampling as the world bake (`ao_directions` default 12, `ao_steps` default 6, `ao_radius_voxels` default 16). 255 = open. |
| Cavity | `cavity` | Grey | Signed field Laplacian at `cavity_radius_voxels` voxels (default 4), written as `0.5 + 0.5 * laplacian * 6`. Flat = 128. |
| Curvature | `curvature` | Grey | Mean curvature approximation `kappa = lap / (2 |grad|)` (inverse world units), encoded `0.5 + 0.5 * clamp(kappa * r * 2, -1, 1)` with `r` the sample radius; **convex > 0.5**, flat 0.5. |
| Thickness | `thickness` | Grey | Inward march along `-normal` in `thickness_steps` steps (default 64) up to `thickness_max_voxels` (default 48); when the field leaves the solid the exit is refined by bisection; value `t / max_thickness`. Thin parts are dark. |
| Colour | `color` | RGB | Barycentric interpolation of per-vertex polypaint colour, raw and unlit (unpainted vertices use the paint base colour). |

Uncovered pixels are filled by `padding` passes of 4-neighbour dilation (default 4, 0..=32) so mip chains do not bleed background colour. The map is square at its own resolution: `resolution` 16..=4096 (default 1024) and `map_res[6]` per-map overrides in `UV_MAP_NAMES` order (0 = use the default).

Formats (`BakeFormat`): `png` / `Png8` writes `{map}.png` (8-bit RGB for normal and colour, grey for AO/cavity/curvature/thickness); `png16` / `Png16` writes `{map}_16.png` (16-bit); `exr` / `Exr` writes `{map}.exr` (RGB half-float OpenEXR, uncompressed scanlines, `B`, `G`, `R` channels; scalar maps are replicated to RGB). All writers are in `gouge-core/src/imageio.rs`; no external image crate is needed for 16-bit PNG or EXR, and the files open in Blender, GIMP, Krita and ImageMagick.

The world-space bake from v1.2.0 is unchanged: `bake_maps(&Volume, &BakeOptions, progress)` and `write_bake_files` with `normal.png`, `ao.png`, `cavity.png` per view; see the CLI table below for `--space world`.

### CLI

```bash
# Unwrap, save, and bake all six maps at 1024 in UV space, 16-bit PNG
gouge unwrap head.gouge --out head.gouge --json
gouge bake head.gouge --out maps/ --space uv --res 1024 --format png16 --maps all

# Tangent-space normals at 2048, AO and curvature at 1024, EXR
gouge bake head.gouge --out maps/ --space uv --format exr --res 1024 \
  --maps normal,ao,curvature --normal-space tangent --map-res normal=2048

# The v1.2.0 world-space bake still works
gouge bake head.gouge --out maps/ --space world --res 1024 --view front --maps normal,ao,cavity
```

| Flag | Default | Meaning |
| --- | --- | --- |
| `--out DIR` | required | Output directory (created when missing) |
| `--space world\|uv` | world | `world` = v1.2.0 orthographic bake; `uv` = bake through the stored UV layout (fails with a clear message when there is none) |
| `--res N` | 1024 | Square output size per map, 16 to 4096 |
| `--format png\|png16\|exr` | png | 8-bit PNG, 16-bit PNG or half-float EXR |
| `--maps LIST` | world: normal,ao,cavity; uv: normal,ao,cavity,curvature,thickness | Comma list of `normal`, `ao`, `cavity`, `curvature`, `thickness`, `color`, or `all` (`curvature`, `thickness`, `color` and `all` include them in UV space; add `color` for polypaint) |
| `--normal-space tangent\|object` | tangent | UV bake only; world bake normals are world-space |
| `--map-res MAP=N,...` | none | Per-map resolution override in UV space (for example `normal=2048,ao=1024`) |
| `--padding N` | 4 | UV bake: dilation passes into uncovered pixels (0 to 32) |
| `--thickness-steps N` | 64 | UV bake: inward march steps (1 to 256) |
| `--thickness-max V` | 48 | UV bake: thickness march length in voxels |
| `--view V` | front | World bake: `front`, `back`, `right`, `left`, `top`, `bottom` |
| `--ao-directions N`, `--ao-steps N`, `--ao-radius-voxels R`, `--cavity-radius-voxels R` | 12, 6, 16, 4 | AO and Laplacian settings, both spaces |
| `--json` | off | JSON output |

Batch step `bake` accepts the same fields (`space`, `format`, `normal_space`, `map_res`, `padding`, `thickness_steps`, `thickness_max`, plus the world-bake fields) and the `export` step writes UVs when the document has a layout.

### MCP

Tool `bake_maps { out, space?, res?, view?, maps?, format?, normal_space?, map_res?, padding?, thickness_steps?, thickness_max?, ao_directions?, ao_steps?, ao_radius_voxels?, cavity_radius_voxels? }` — `out` is required, `maps` accepts the six map names or `all`. Returns the space, formats, per-file data (map, file name, path, width, height, bytes, ms), coverage, UV stats in UV space, bake_ms and the output directory. `unwrap_uv` and `uv_info` are the unwrap tools. See [MCP.md](MCP.md).

### Editor

- **UV tab** (above): unwrap controls, statistics, UV atlas view, **Export OBJ + UVs**.
- **Export tab, Bake maps panel**: **Space** segments **World** / **UV**; **Format** **PNG 8** / **PNG 16** / **EXR**; **Normals** **Object** / **Tangent** (UV only); map checkboxes **Normal**, **AO**, **Cavity**, **Curvature**, **Thickness**, **Colour**; **Resolution** drag value (16 to 4096) with 512 / 1024 / 2048 quick buttons; a **Per-map resolution** grid for the six maps (0 = default, UV only); **View** buttons in world space; **Folder** text field with picker; **Bake maps** button; egui progress bar while the bake runs on a worker thread; after the bake a status line with map count, time and pixel coverage, **Last bake** time and one row per file with its byte size.
- **Paint tab, Colour map**: **Resolution** 512 / 1024 / 2048, **Folder** and **Export colour map** write `color.png` (sRGB, 8-bit) from the painted surface through the UV layout. Without a layout the action is refused with a status message.

Headless screenshots can pass `--tab uv|export|paint|subtools`, `--theme dark|light`, `--unwrap`, `--bake DIR`, `--bake-space world|uv`, `--bake-format png|png16|exr`, `--bake-maps LIST` and `--bake-res N` with `--screenshot FILE`.

## Limits (stated plainly)

- **Unwrap is automatic and seam-by-angle only.** There is no manual seam painting or cutting tool, no UV editing (moving, rotating, scaling or re-packing islands by hand) and no multiple UV sets or UDIM tiles. One layout per subtool, for the active level's mesh. The layout is tied to the mesh it was built for: after a stroke, subdivide, remesh or other change to the triangle count it is reported as out of date, and UV baking and UV export refuse it until you unwrap again (the stored layout stays in the file).
- **Seams are cut by dihedral angle and by plane cuts on closed or failed charts**, so island count is higher than a hand-cut layout (56 islands on the res-64 head, 0 fallback) and small fragments along sharp details can appear.
- **LSCM is conformal, not area-preserving.** Texel density varies with 3D curvature (337.8 to 426.2 px per world unit on the res-64 head at a 1024 atlas). Island rotation is limited to the minimum-area rectangle, which keeps packing simple (52.3% atlas coverage on that mesh).
- **Tangent-space normals use per-triangle tangents** from the UV derivatives (not per-vertex smoothed tangents), so smooth curved surfaces show some faceting in the tangent normal map. There is no hand-edit normal map support and no cage/high-to-low transfer: the bake shades the active level's extracted mesh against its own field.
- **Thickness is an inward SDF march** along the normal capped at `thickness_max_voxels`; open thin sheets clamp to 1.0. **Curvature** is a single-radius Laplacian curvature approximation, not a multi-scale measure; **AO** is a 12-direction local horizon estimate and **cavity** a single-radius Laplacian, as in v1.2.0.
- **The UV bake reads the active level only** and (like the world bake) writes no alpha channel. Colour uses raw per-vertex polypaint, so unpainted areas are the paint base colour.
- **EXR output is uncompressed half-float scanline RGB** (no tiled, mip-mapped or ZIP-compressed EXR, no float32 option).

## Painted mask maps (v1.4.0)

The protection mask can leave Gouge as a painted PNG and come back through the same UV layout. This is separate from the six baked maps: a mask map is single-channel data, not a bake of the field.

- **Export**: `gouge mask-export head.gouge --out maps --res 1024` (MCP `export_mask_map {out, res}`, editor Paint tab **Mask map** card, **Export mask**) writes `maps/mask.png`: 8-bit greyscale, `res` square (16 to 4096, default 1024), 255 = fully masked, 0 = free. Each covered texel takes the mask value of the grid cell nearest to its surface point (no interpolation, so painted edges stay crisp); uncovered pixels are filled from their neighbours (edge bleed).
- **Import**: `gouge mask-import head.gouge --png painted.png` (MCP `import_mask_map {png}`, editor **Import mask**) reads an 8-bit grey or RGB PNG (RGB uses the red channel; 255 = masked, 0 = free), maps every covered texel to the nearest grid cell (strongest value wins), then grows masked cells through the grid band around the surface into cells no texel claimed (stopping one cell away from an unmasked cell) so the imported mask has the thickness of a mask painted on the document. Cells claimed by zero texels are set to 0. One undo step.
- **Requirements**: both need a current UV layout for the active subtool (`gouge unwrap PATH` first). A missing layout fails with a message that asks for `gouge unwrap PATH` first; a layout whose triangle count no longer matches the mesh fails with `UV layout does not match the mesh (...)`.

Measured on the build VM (release binary, 2 threads, head res 64, unwrapped, cavity mask with 39,529 protected cells in 477 blocks):

| Step | Result |
| --- | --- |
| `mask-export --res 512` | 8,775 B, 82.8 ms (CLI call 95.3 ms) |
| `mask-export --res 1024` | 18,440 B, 255.0 ms (CLI call 272.3 ms) |
| `mask-export --res 2048` | 45,685 B, 1,060.4 ms (CLI call 1,076.0 ms) |
| `mask-import --png mask.png` (1024 px, into a cleared copy) | 44,513 protected cells in 297 mask blocks, 576.4 ms (CLI call 591.7 ms) |
| Re-export of the imported document at 1024 | 18,440 B; the surface cells are identical, so the PNG matches the original export |

Limits: UV space only (no world-projection mask map); 8-bit PNG only (no 16-bit); the mask is tied to the mesh and its UV layout, so after a remesh or re-unwrap the PNG must be re-imported into the new layout; importing a mask with a different UV layout misplaces it without an error, because only the mesh vertex and triangle counts are checked.
