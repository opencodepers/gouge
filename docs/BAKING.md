# Baking maps

`gouge bake`, MCP `bake_maps` and the **Bake maps** panel in the editor Export tab bake up to three maps from the active level of the active subtool:

| Map | File | Encoding |
| --- | --- | --- |
| Normal | `normal.png` | RGB 8-bit, world-space normal encoded `n * 0.5 + 0.5` |
| Ambient occlusion | `ao.png` | 8-bit grey; 255 = fully open, 0 = fully occluded |
| Cavity | `cavity.png` | 8-bit grey; flat = 128, convex ridges brighter, concave cavities darker |

## How it works

The sculpt has no UVs, so each map is an orthographic projection of the **active multires level** in one axis-aligned view (`front`, `back`, `right`, `left`, `top`, `bottom`; the editor also has a **Wrapped 6 views** button that bakes all six). The camera frames the volume bounding box with 4% padding, so the map is square and the model fills its larger side.

For every output pixel a ray is sphere-traced through the sparse signed-distance field from the bounding-box entry, and the hit point is refined with one Newton step:

- **Normal**: central differences of the field at the hit point, normalised, written as `n * 0.5 + 0.5`. Because it is the field gradient it is smooth and matches the renderer's shading normals.
- **AO**: `ao_directions` (default 12) directions over the hemisphere around the normal (golden-angle spiral), each sampled at `ao_steps` (default 6) geometrically spaced distances up to `ao_radius_voxels` voxels (default 16). A direction is occluded where the field near the sample is closer to the surface than the ray height, weighted down with distance. `1 - occluded / weight` is written. On a convex surface the map is 255; shallow creases darken softly (for the stone head at res 128, 2% of covered pixels are below 200 and the minimum is about 180 to 199 depending on radius).
- **Cavity**: the Laplacian of the field at the hit point over the six axis directions at `cavity_radius_voxels` voxels (default 4), written as `0.5 + 0.5 * laplacian * 6`.

Pixels that miss the model are written as black (0, 0, 0) with no alpha channel. A small deterministic dither (+-0.5 of one 8-bit step, hashed from the pixel coordinates) breaks banding on the grey maps. Rows are split across worker threads (`--threads N`, default all cores, capped at 16); every pixel is a pure function of the volume and the options, so the output is identical for one thread and for many. The map bytes are deterministic.

Options: resolution 16 to 4096 square pixels (default 1024), `ao_directions` 1 to 64, `ao_steps` 1 to 16, `ao_radius_voxels` >= 0, `cavity_radius_voxels` >= 0.

## CLI

```bash
# All three maps at 1024 from the front view
gouge bake head.gouge --out maps/ --res 1024 --view front --maps normal,ao,cavity

# One map with custom AO settings, JSON output
gouge bake head.gouge --out maps/ --res 2048 --maps ao --ao-radius-voxels 24 --ao-steps 8 --json
```

| Flag | Default | Meaning |
| --- | --- | --- |
| `--out DIR` | required | Output directory (created when missing) |
| `--res N` | 1024 | Square output size, 16 to 4096 |
| `--view V` | front | `front`, `back`, `right`, `left`, `top`, `bottom` |
| `--maps LIST` | `normal,ao,cavity` | Comma list of `normal`, `ao`, `cavity`, or `all` |
| `--ao-directions N` | 12 | Hemisphere directions (1 to 64) |
| `--ao-steps N` | 6 | Samples per direction (1 to 16) |
| `--ao-radius-voxels R` | 16 | AO trace length in voxels of the active level |
| `--cavity-radius-voxels R` | 4 | Laplacian sample radius in voxels |
| `--json` | off | JSON output |

JSON: `resolution`, `view`, `files` (`map`, `file` name, `path`, `width`, `height`, `bytes`, `ms`), `hits`, `coverage` (0..1), `bake_ms`, `out`, `load_ms`, `threads`. Batch step `bake` takes `out`, `res`, `view`, `maps` (list or comma string), `ao_directions`, `ao_steps`, `ao_radius_voxels`, `cavity_radius_voxels` and saves nothing to the document.

## MCP

Tool `bake_maps { out, res?, view?, maps?, ao_directions?, ao_steps?, ao_radius_voxels?, cavity_radius_voxels? }` — `out` is required, `maps` is an array of `"normal" | "ao" | "cavity"` (default all three; a comma string or `"all"` is also accepted). Returns `resolution`, `view`, `files` (`map`, `file`, `path`, `width`, `height`, `bytes`, `ms`), `hits`, `coverage`, `bake_ms`. See [MCP.md](MCP.md).

## Editor

The **Export** tab starts with the **Bake maps** panel (above Export):

- **Resolution** segment row: **512**, **1024**, **2048**.
- **View** buttons: **Front**, **Back**, **Right**, **Left**, **Top**, **Bottom** (they wrap onto a second row).
- **Normal**, **AO**, **Cavity** checkboxes (all on by default; at least one must stay on).
- **Folder** text field with a folder picker button (default `bake`, relative to the working directory).
- **Bake maps** action button, an egui progress bar with percent while the bake runs on a worker thread, and the viewport stays usable while it bakes.
- After the bake: status line with map count, time and pixel coverage, **Last bake** time, and one row per file with its size in bytes. The status bar also reports the last bake.

Editor test accessors: `bake_button_rect()`, `do_bake()`, `is_baking()`, `wait_for_bake()`, `bake_status()`, `baked_files()`, `set_bake_dir()`, `set_bake_options()`. Headless screenshots can pass `--bake DIR` with `--screenshot` to run a real 512 bake and show the finished panel.

## Limits (stated plainly)

- **No UV unwrap and no tangent-space bake.** Maps are orthographic world-space projections of one view (or six views baked side by side into separate files), not a single UV atlas. A normal map from one view is a world-space normal map of that view; there is no per-triangle tangent basis, no high-to-low detail transfer, and back-facing or occluded surfaces in that view are not baked (coverage on the stone head at res 128 is 31.2%).
- **The bake reads the active level only.** Lower and higher multires levels are not blended. Switch to the level you want to bake first.
- **AO is a local horizon estimate on the voxel field**, not a path tracer: it uses 12 directions by default and a voxel-scaled radius, so it captures creases and cavities on the scale of that radius and is smooth on broad shapes. The stone head's soft clay creases only darken slightly (mean 250 at res 128); raise `--ao-radius-voxels` or lower the normal for stronger occlusion on deeper shapes.
- **Cavity is a Laplacian at one radius** (4 voxels by default). It shows fine creases and ringing on smooth low-resolution shapes (the stone head's blended shapes show contour rings at default settings). It is not a multi-scale curvature map.
- **Maps are 8-bit PNG, no EXR/16-bit/alpha.** AO and cavity are grey; normal is RGB. No colour, group or mask channels are baked.
- **A bake is CPU-bound** and scales with covered pixels and map count, not document complexity. Measured numbers are in [PERFORMANCE.md](PERFORMANCE.md).
