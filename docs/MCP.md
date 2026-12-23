# MCP server

`gouge mcp` is a Model Context Protocol server over stdio. It speaks JSON-RPC 2.0, one JSON object per line, on stdin and stdout. Logs and errors never go to stdout, so an MCP client can parse every line.

The server keeps one active document per process. It starts empty. Call `create_document` or `open_document` first.

## Client configuration

Claude Desktop (`claude_desktop_config.json`), Cursor, and other MCP clients that launch stdio servers:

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

On Windows use `gouge.exe`. If you run from source, build first (`cargo build --release -p gouge-cli`) and point `command` at `target/release/gouge`.

## Protocol

| Item | Value |
| --- | --- |
| Transport | stdio, newline-delimited JSON |
| JSON-RPC | 2.0 |
| Server name | `gouge` |
| Server version | `1.10.0` |
| Default protocol version | `2025-03-26` |
| Accepted requested versions | `2025-03-26`, `2024-11-05`; anything else gets the default |

Supported methods:

- `initialize`: returns `protocolVersion`, `capabilities: {"tools": {"listChanged": false}}`, `serverInfo` and `instructions`.
- `notifications/initialized` (and any `notifications/*` without an `id`): no response.
- `ping`: returns `{}`.
- `tools/list`: returns all 104 tool definitions with JSON Schema input schemas.
- `tools/call`: runs a tool. Tool failures are reported inside the result with `"isError": true`, not as JSON-RPC errors.

JSON-RPC errors:

| Code | When |
| --- | --- |
| `-32700` | The line is not valid JSON |
| `-32600` | The request has no `method` |
| `-32601` | Unknown method |
| `-32602` | `tools/call` without a tool `name` |

## Tools

Every tool result has `content: [{"type": "text", "text": "<JSON>"}]` and `isError`. The text is a JSON object, documented per tool below.

### `create_document`

Create a document from a built-in starter shape. Saves it when `path` is given.

| Argument | Type | Default | Notes |
| --- | --- | --- | --- |
| `shape` | string | `blob` | `sphere`, `cube`, `head` or `blob` |
| `res` | number | 128 | Voxels per world unit, clamped to 8 to 8192 |
| `path` | string | none | `.gouge` path to save to. Later edits autosave to this path |
| `name` | string | `Untitled` | Document name |
| `symmetry_x` | boolean | false | X mirror symmetry |
| `symmetry_y` | boolean | false | Y mirror symmetry (v1.1.0) |
| `symmetry_z` | boolean | false | Z mirror symmetry (v1.1.0) |
| `radial` | integer | 1 | Radial copies around the Y axis, 1 to 32 (1 = off; v1.1.0) |

Returns the `sculpt_info` object: `name`, `path`, `format_version`, `triangles`, `vertices`, `bounds {min, max}`, `resolution`, `voxel_size`, `voxel_size_mm`, `mm_per_unit`, `symmetry_x`, `symmetry_y`, `symmetry_z`, `radial`, `active_level`, `level_count`, `undo_depth`, `redo_depth`, `threads`, `volume {active_blocks, solid_blocks, mask_blocks, memory_bytes}`, `history_bytes`, `history_budget_bytes`.

### `open_document`

| Argument | Type | Notes |
| --- | --- | --- |
| `path` | string, required | `.gouge` file |

Returns the `sculpt_info` object. Undo history starts empty.

### `save_document`

| Argument | Type | Notes |
| --- | --- | --- |
| `path` | string | Optional. Sets the save path when given |

Returns `{"saved": "<path>", "bytes": 12345}`. Fails when no path is known.

### `apply_stroke`

Apply one brush stroke along world-space points. Points near the surface snap to it. Each call is one undo step. When the document has a save path, the document is saved after the stroke.

| Argument | Type | Default | Notes |
| --- | --- | --- | --- |
| `points` | array of `[x, y, z]`, required | | Non-empty |
| `brush` | string | `draw` | `draw`, `inflate`, `smooth`, `flatten`, `clay`, `trim`, `polish`, `pinch`, `grab`, `mask`, `unmask` |
| `radius` | number | 0.1 | World units |
| `strength` | number | 0.5 | -1 to 1. Negative strength carves with `inflate`, `flatten`, `pinch`, `smooth` |
| `falloff` | string | `smooth` | `smooth`, `linear`, `dome`, `sharp`, `curve` (v1.2.0) |
| `falloff_curve` | array of `[x, y]` pairs | none | Required for `falloff: "curve"` (v1.2.0): 2 to 16 points, x strictly increasing from 0 to 1 with endpoints at 0 and 1, y in 0..1; a `"x:y,x:y"` string is also accepted |
| `spacing` | number | 0.25 | Fraction of the radius |
| `symmetry_x` | boolean | document setting | Override X symmetry for this stroke only |
| `symmetry_y`, `symmetry_z` | boolean | document setting | Override Y / Z symmetry for this stroke only (v1.1.0) |
| `radial` | integer | document value | Override radial copies around Y for this stroke only, 1 to 32 (v1.1.0) |
| `lazy` | number | 0 | Lazy mouse radius in world units, 0 = off (v1.1.0). The brush anchor stays `lazy` behind the cursor on a smoothed path and catches up at the last point |

Returns `{"brush", "dabs", "blocks_changed", "triangles_before", "triangles_after", "triangles", "undo_depth", "history_bytes", "history_budget_bytes"}`. `triangles` is the extracted mesh after the stroke. The undo entry stores only the blocks the stroke changed plus its dabs, so `history_bytes` stays small on large volumes.

### `apply_stroke_spec`

Apply a JSON stroke spec: the same format as `gouge brush --stroke` (see [CLI.md](CLI.md#stroke-spec-json)). Each path is one undo step.

| Argument | Type | Notes |
| --- | --- | --- |
| `spec` | object | Inline spec |
| `path` | string | Or read the spec from a file |

Pass one of `spec` or `path`. Returns `{"strokes": [<StrokeStats>...], "triangles", "undo_depth"}`.

### `remesh`

| Argument | Type | Default | Notes |
| --- | --- | --- | --- |
| `res` | number | none | New voxels per world unit, 8 to 8192 |
| `voxel_size_mm` | number | none | Target voxel size in millimetres. 1 world unit = 100 mm, so 2.5 mm equals 40 voxels per unit |
| `smooth` | integer | 0 | Laplacian smoothing passes after resampling, 0 to 4 (softens voxel seams and loses the finest detail) |
| `snap_grid` | boolean | false | Snap the new grid origin to a whole new voxel; the shape moves by at most half a new voxel |
| `project` | boolean | false | Project new samples onto the old surface with up to 4 Newton steps (costs up to 4 gradient evaluations per in-band new point; small measured accuracy gain, see [PERFORMANCE.md](PERFORMANCE.md)) |
| `fill_holes` | boolean | false | Fill enclosed Empty block cavities of at most `hole_limit_blocks` blocks and mark them solid |
| `hole_limit_blocks` | integer | 64 | Largest hole in blocks that `fill_holes` fills (0 means the default) |

Pass `res` or `voxel_size_mm`. If both are passed they must agree within half a voxel, otherwise the tool returns an error. Resamples the active level to the new grid, keeps the shape, carries masks, polygroups and colour to the new grid and keeps higher multires levels (propagated delta; since v1.0.0), on multiple threads. Undoable: the undo entry stores the levels before the remesh, and redo runs the same deterministic remesh again. Returns `{"remesh": {"old_res", "new_res", "old_active_blocks", "new_active_blocks", "memory_bytes", "voxel_size_mm", "smooth_passes", "snapped_grid", "projected", "holes_filled", "hole_blocks_filled", "removed_higher_levels" (always 0 since v1.0.0), "higher_levels_kept", "masks_kept", "groups_kept", "colors_kept"}, "levels", "history_bytes", "triangles"}`.

### `subdivide`

No arguments. Resamples the top level at twice its resolution (up to 6 levels and 8192 voxels per unit), makes the new level active and autosaves. Undoable. Returns `{"subdivide": {"from_level", "new_level", "from_res", "new_res", "active_blocks", "memory_bytes", "ms"}, "levels"}`.

### `levels`

No arguments. Returns the multires level stack: `{"active_level", "count", "max_levels", "levels": [{"level", "res", "voxel_size_mm", "active_blocks", "solid_blocks", "memory_bytes", "active"}]}`.

### `set_level`

| Argument | Type | Notes |
| --- | --- | --- |
| `level` | integer, required | Level index to make active (0 = base) |

Not undoable; autosaves (the active level is stored in the file). An out-of-range level returns an error. Returns `{"levels", "triangles"}`.

### `delete_higher_levels`

No arguments. Deletes every level above the active one and autosaves. Undoable. Fails with `no higher levels to delete` when the active level is already the top. Returns `{"levels", "undo_depth"}`.

### `history`

No arguments. Returns `{"undo_depth", "redo_depth", "can_undo", "can_redo", "total_steps", "history_bytes", "history_budget_bytes", "next_undo", "next_redo"}`. `history_bytes` counts the blocks stored by stroke undo entries, the volume before each remesh, and the redo stack.

### `set_history_budget`

| Argument | Type | Notes |
| --- | --- | --- |
| `bytes` | integer, required | Memory budget for undo and redo, at least 65536 (64 KiB) |

Sets the budget and trims the oldest entries at once. The newest undo entry is always kept, even when it alone is larger than the budget. Returns `{"history_budget_bytes", "undo_depth", "history_bytes"}`.

### `set_symmetry`

| Argument | Type | Notes |
| --- | --- | --- |
| `x`, `y`, `z` | boolean, optional | Turn the X, Y or Z mirror plane on or off |
| `radial` | integer, optional | Radial copies around the Y axis, 1 to 32 (1 = off) |

At least one of `x`, `y`, `z`, `radial` is required. Omitted fields keep their current value. Returns `{"symmetry_x", "symmetry_y", "symmetry_z", "radial"}`. Not undoable (it is a document flag).

### `undo` and `redo`

No arguments. Returns `{"undone": "<label>" | null, "can_undo", "can_redo", "undo_depth"}` or `{"redone": "<label>" | null, "can_undo", "can_redo", "undo_depth"}`. Calling `undo` with an empty stack succeeds with `"undone": null`.

### `sculpt_info`

No arguments. Extracts the surface and reports the `sculpt_info` object described under `create_document`, including `voxel_size_mm`, `mm_per_unit` (100), `threads`, `history_bytes` and `history_budget_bytes`. `triangles` and `vertices` are real counts from the extracted mesh.

### `import_obj`

Voxelize an OBJ file into a new active document.

| Argument | Type | Default | Notes |
| --- | --- | --- | --- |
| `path` | string, required | | OBJ file |
| `res` | number | 128 | Voxels per world unit, clamped to 8 to 4096 |
| `out_path` | string | none | Optional `.gouge` path to save to |

Returns the `sculpt_info` object, plus `input_triangles`.

### `export_mesh`

Extract the surface and write OBJ, PLY or STL.

| Argument | Type | Default | Notes |
| --- | --- | --- | --- |
| `path` | string, required | | Output file |
| `format` | string | from extension | `obj`, `ply` or `stl` |
| `normals` | boolean | true | Include vertex normals in OBJ output |
| `decimate` | number | none | QEM decimation target triangle ratio, 0.01 to 1 (0.5 aims for half the triangles) |
| `quads` | boolean | false | Write quad-dominant faces (OBJ and PLY only; STL returns an error). Measured 89% of faces became quads on the stone head undecimated and 73% after 0.25 decimation; the rest stay triangles |
| `uvs` | boolean | true | v1.3.0: write the saved UV layout into OBJ output as `vt` lines and `f v/vt/vn` faces when the layout matches the mesh. Ignored for PLY/STL and when decimation, quads or `all` are used |

Returns `{"exported", "format", "bytes", "triangles", "vertices", "triangles_before", "quads", "uvs", "decimate", "color"}` plus `warning` when UVs were requested but skipped (out-of-date layout, decimation or quads). `color` is true when the mesh had polypaint and vertex colours were written (OBJ `v x y z r g b`, PLY vertex colours; STL has no colour and reports false). `triangles` and `vertices` describe the mesh written (after decimation); `triangles_before` is the extracted count; `quads` is the number of 4-sided faces written (0 when `quads` is off or STL); `uvs` is true when `vt` coordinates were written.

### `render_viewport`

Extract the surface and render a PNG with the wgpu viewport renderer.

| Argument | Type | Default | Notes |
| --- | --- | --- | --- |
| `path` | string, required | | Output PNG |
| `width`, `height` | integer | 1024 | Pixels, 1 to 4096 |
| `yaw`, `pitch`, `distance` | number | auto | Camera overrides. Without them the camera frames the mesh |
| `material` | string | `clay` | `clay`, `stone`, `terracotta`, `graphite` |
| `supersample` | integer | 2 | 1 to 3 |
| `show_floor` | boolean | true | Studio floor grid |
| `view` | string | `clay` | `clay` (material only), `painted` (polypaint), `mask` (blue mask overlay), `polygroup` (polygroup colours) or `select` (lasso selection tint, v1.7.0) |
| `seams` | boolean | false | v1.7.0: draw the painted seams of the active subtool as blue overlay lines |
| `cage` | number | none | v1.7.0: draw the cage wireframe of the active mesh at this envelope (0 to 2 world units) as orange overlay lines |

Returns `{"rendered", "width", "height", "triangles", "bytes", "adapter", "view", "vertex_color", "subtool_materials"}` plus `seams` and `cage` (the envelope or null) since v1.7.0. `rendered` is the output path. `adapter` names the Vulkan adapter, for example `llvmpipe (LLVM 20.1.2, 256 bits) (Vulkan, Cpu)`. `vertex_color` is true when a colour view path was used. Since v1.1.0 the merged mesh carries per-vertex material slots from each visible subtool and the shader shades each subtool with its own stored material (`subtool_materials: true`); vertex colour still wins when supplied.

### `list_brushes`

No arguments. Returns `{"brushes": [...], "falloffs": [...], "shapes": [...], "materials": [...]}` using the names the engine accepts. v1.2.0 lists 11 brushes (including `clay`, `trim`, `polish`) and 5 falloffs (including `curve`).


### Topology tools (v0.4.0)

- `retopo`: `target_quads` (50..500000, default 2000), `guides` (array of polylines, each an array of `[x,y,z]` points or an `"x,y,z;x,y,z"` string), `curvature` (0..1, default 0.5), `loops` (boolean, default true: edge-loop guided quad pairing; false = plain greedy pairing), `out` (optional `.obj` or `.ply`; written with the faces this run chose, so its quad count equals `quads`). Returns the same stats as the CLI `retopo`, including `quad_percent`, `quad_percent_baseline`, `mean_surface_distance_before`, `max_surface_distance_before`, `mean_surface_distance`, `max_surface_distance`, `edge_loops`, `loops`, `mean_loop_length` and `loop_quad_percent`.
- `paint_polygroup`: `points` (`[[x,y,z],...]`) or `points_text`, `radius`, `group` (1..255). Returns `group`, `cells`, `blocks_changed`.
- `fill_polygroup`: `seed` or `seed_text`, `group`. Fills the whole surface of the active level.
- `polygroups`: lists `{group, cells, blocks}` on the active level and `active_level`.
- `clear_polygroups`.
- `mask_by_polygroup`: `group`, optional `invert` (default false).
- `grow_mask`, `shrink_mask`: `steps` (default 1). `invert_mask`, `clear_mask`.
- `list_subtools`: `{active, count, subtools: [{index, name, res, active_level, level_count, visible, material, active_blocks, memory_bytes, active}]}`.
- `add_subtool`: `shape`, `res`, `name`, `material`, optional `offset: [x,y,z]`; becomes active. `offset` is subtracted from the new subtool's grid origin (the same convention as CLI `subtool-add --offset`).
- `select_subtool`, `rename_subtool`, `set_subtool_visible`, `remove_subtool`: `index`; `rename_subtool` needs `name`, `set_subtool_visible` needs `visible`.
- `duplicate_subtool`: copies the active subtool as `<name> copy` and makes it active.
- `merge_subtool`: `index` of the source; merges it into the active subtool (union on the active level, source resampled if needed, source removed, active higher levels dropped). Returns merge stats plus `subtools`.
- `split_subtool`: `group`; splits the polygroup into a new subtool `<name> · group <id>` on the voxel grids of every level (fast, keeps levels, masks, polygroups and colour on both parts; layers are cleared; cut wall is a voxel staircase). Returns `group`, `new_subtool`, `new_triangles`, `remaining_triangles`, `subtools`, `levels`, `masks_kept`, `groups_kept`, `colors_kept`.
- `export_mesh` adds `all` (default false): merge all visible subtools. Decimation and quad pairing apply to whichever mesh is exported; the result adds `all_subtools`.
- `sculpt_info` adds `active_subtool`, `subtools`, `groups` and `volume.group_blocks`.
All mutating tools autosave when the document has a path, are undoable where they change the document, and return their stats as JSON text content.

### Paint, mask and insert tools (v0.5.0)

- `paint_color`: `points` (`[[x,y,z],...]`) or `points_text` (`"x,y,z;x,y,z"`), `radius` (default 0.1), `color` (`[r,g,b]` in 0..1 or hex `#rrggbb`), `strength` (0..1, default 1). Each point snaps to the surface; masked cells are protected and since v1.1.0 the document symmetry images (X/Y/Z mirrors and radial around Y) apply. Returns `action`, `cells`, `blocks_changed`, `color` (0..1 RGB array), `hex`. Undoable.
- `fill_color`: `color`. Fills every surface cell of the active level. Returns `action`, `cells`, `blocks_changed`, `color`. Undoable.
- `fill_group_color`: `group` (1..255), `color`. Fills cells of that polygroup. Returns `action`, `cells`, `blocks_changed`, `color`. Undoable.
- `clear_color`: no arguments. Removes every colour block on the active level. Returns the clear stats plus `paint` (`color_blocks`, `painted_cells`, `painted`). Undoable.
- `pick_color`: `point: [x,y,z]`. Snaps to the surface and returns `rgb` (0..1), `hex` and `painted`.
- `mask_by_cavity`: `threshold` (number >= 0, default 1.0, inverse world units), `invert` (boolean, default false). Masks concave surface cells above the threshold, or every other surface cell with `invert`. Returns `action`, `protected_cells`, `mask_blocks`. Undoable.
- `insert_mesh`: `shape` (`sphere`, `cube`, `cylinder`, `cone`, `torus`, `head`, `blob`) or `path` (saved OBJ), `position: [x,y,z]` (default 0,0,0), `size` (largest dimension in world units; omit to keep size), `rotation_deg: [rx,ry,rz]`, `mirror_x` (default false), `remesh_join` (default true; false skips the second undo step). Returns `source`, `mirrored`, `scale`, `target_res`, `merged_active_blocks`, `remesh` (stats object or null) and `triangles`. Undoable.
- `render_viewport` adds `view` and returns `view` and `vertex_color`.
- `export_mesh` adds `color`; `sculpt_info` adds paint info (`painted`, `painted_cells`, `color_blocks`, `cells`, `color`).

### Morph layer tools (v1.0.0)

- `layers`: no arguments. Returns `{layers: [{index, name, level, strength, muted, blocks, selected, recording, on_active_level}], active_level, active_layer}` for the active subtool.
- `add_layer`: `name` (optional, default `layer N`). Adds an empty layer on the active level and selects it; returns the layer list plus `undo_depth`. Strokes on that level then record into the layer (divided by its strength) when it is unmuted with non-zero strength, else they edit the base.
- `select_layer`: `layer` (integer index or `null` to edit the base again). Not undoable.
- `set_layer_strength`: `layer`, `strength` (-1..1; negative inverts, 0 turns off). Re-evaluates the level; returns the layer list plus `undo_depth`.
- `set_layer_muted`: `layer`, `muted` (boolean). Re-evaluates the level; undoable.
- `remove_layer`: `layer`. Removes the layer and takes its effect out of the level; undoable.
- `bake_layer`: `layer`. Adds the visible effect to the base field and removes the layer; undoable.
- `sculpt_info` adds `layer_count` and `layers`. `remesh` stats add `higher_levels_kept`, `masks_kept`, `groups_kept`, `colors_kept` (`removed_higher_levels` is always 0). `split_subtool` reports the new counters above. `.gouge` files are format version 7 since v1.3.0 (version 6 in v1.1.0 and v1.2.0, version 5 in v1.0.0); v1 to v6 files still open.

### v1.1.0 symmetry, lazy mouse and subtool material

- `set_symmetry` now takes any subset of `x`, `y`, `z` and `radial` (1..=32); see above.
- `create_document` takes `symmetry_y`, `symmetry_z`, `radial`; `apply_stroke` takes `symmetry_y`, `symmetry_z`, `radial` and `lazy`; see above.
- `set_subtool_material`: `index` (integer, subtool index) and `material` (`clay`, `stone`, `terracotta`, `graphite`). Sets the material of subtool `index`; undoable. Returns the `list_subtools` object. Merged renders use each visible subtool's material.
- `sculpt_info` adds `format_version` (6), `symmetry_y`, `symmetry_z` and `radial`; `render_viewport` adds `subtool_materials`.

### v1.2.0 tools (subdivision, masks, brushes, baking)

- `delete_lower_levels {}`: drop every multires level below the active one; the active level becomes the new base and the stack is renumbered. Undoable. Returns `levels` (same shape as `levels`), `undo_depth` and `triangles`.
- `blur_mask {steps?}`: 1 to 16 box-filter passes (default 1) over the mask blocks; softens the mask. Undoable. Returns `action`, `protected_cells`, `mask_blocks`.
- `mask_all {}`: set 255 on every surface cell of the active level. Undoable. Same mask return shape.
- `bake_maps {out, res?, view?, maps?, ao_directions?, ao_steps?, ao_radius_voxels?, cavity_radius_voxels?}`: bake `normal.png` (world-space RGB), `ao.png` and `cavity.png` (8-bit grey) from the active level in one orthographic view (`front` default) into `out` (created when missing). `res` 16..=4096 (default 1024); `maps` is an array of `"normal" | "ao" | "cavity"` (default all three; a comma string or `"all"` is also accepted); `ao_directions` 1..=64 (default 12); `ao_steps` 1..=16 (default 6); `ao_radius_voxels` >= 0 (default 16); `cavity_radius_voxels` >= 0 (default 4). Returns `resolution`, `view`, `files` (`map`, `file`, `path`, `width`, `height`, `bytes`, `ms`), `hits`, `coverage`, `bake_ms`. Does not edit the document. See [BAKING.md](BAKING.md).
- `apply_stroke` and `apply_stroke_spec` accept `falloff: "curve"` with `falloff_curve: [[x, y], ...]` (2 to 16 points, x strictly increasing from 0 to 1 with endpoints at 0 and 1, y in 0..1; a `"x:y,x:y"` string is also accepted). The new brush names `clay`, `trim` and `polish` are valid for `brush`; `list_brushes` returns 11 brushes. Missing `falloff_curve` for `falloff: "curve"` is an error.
- `sculpt_info` and the tool table are otherwise unchanged. **60 tools in total**; server version `1.2.0`.

### v1.3.0 tools (UV unwrapping, UV baking, layer reorder)

- `unwrap_uv {angle?, atlas?, padding?, iterations?, clear?}`: unwrap the active level's mesh into UV islands and save the layout in the document (saved with the project, undoable; `clear: true` removes it). `angle` is the seam angle in degrees (15..170, default 66); `atlas` the pixel size used for the texel-density readout (64..8192, default 1024); `padding` the island spacing in atlas pixels (0..32, default 2); `iterations` the conjugate-gradient cap (50..20000, default 4000). Returns `has_uv: true`, `island_count`, `islands` (`index`, `triangles`, `world_area`, `uv_area`, `bbox` `[u0,v0,u1,v1]`, `angle_distortion`, `texel_density`, `fallback`), `vertices`, `triangles`, `atlas_size`, `angle_deg`, `padding_px`, `angle_distortion` (mean), `max_angle_distortion`, `texel_density` (mean), `texel_density_min`, `texel_density_max` (pixels per world unit), `coverage` (0..1), `fallback_islands`, `ms` and `undo_depth`. Clearing returns `{cleared: true, has_uv: false, undo_depth}`. The layout is tied to the mesh: after a subdivide, remesh or other change to the triangle count, UV baking and UV export treat it as out of date until `unwrap_uv` runs again.
- `uv_info {}`: the same layout statistics, or `{has_uv: false}` when there is none. The large per-corner coordinate array is never sent over MCP.
- `move_layer {from, to}`: move a layer to a new position in the layer stack (0 = first layer). The selected layer follows its layer; the evaluated level is unchanged (layer effects are summed). Undoable; returns the `layers` object plus `undo_depth`.
- `bake_maps` is extended. `space: "world"` (default) keeps the v1.2 orthographic projection bake (normal, ao, cavity; 8-bit PNG) and is now the explicit `"world"` branch of one tool. `space: "uv"` rasterizes the saved UV layout (call `unwrap_uv` first; without a layout it fails with `no UV layout: call unwrap_uv first`, with a stale layout it asks for `unwrap_uv` again) and bakes into the islands:
  - `maps`: array or comma string from `normal`, `ao`, `cavity`, `curvature`, `thickness`, `color`, `all`. UV default is `normal,ao,cavity,curvature,thickness`; `color` is the polypaint vertex-colour map through the UV layout (unpainted surface uses the clay base colour). World space accepts only `normal`, `ao`, `cavity`, `all`.
  - `format`: `png` (8-bit, default), `png16` (16-bit PNG) or `exr` (uncompressed half-float RGB OpenEXR). File names `{map}.png`, `{map}_16.png`, `{map}.exr`.
  - `normal_space`: `tangent` (default; per-triangle UV tangent frame) or `object` (world-space normals).
  - `map_res`: object of map to resolution, e.g. `{"normal": 2048, "ao": 1024}` (16..4096 each; a `"normal=2048"` string is also accepted). Omitted maps use `res`.
  - `padding` (0..32, default 4) edge bleed pixels, `thickness_steps` (1..256, default 64), `thickness_max_voxels` (default 48). AO and cavity settings are shared with world space.
  - Returns `space: "uv"`, `resolution`, `normal_space`, `format`, `islands`, `files` (`map`, `file`, `path`, `width`, `height`, `bytes`, `format`, `ms`), `coverage`, `bake_ms`. The world branch returns the v1.2 fields plus `space: "world"`, `format: "png8"`, `normal_space: "object"` and per-file `format`. `format`, `normal_space`, `map_res`, `curvature`, `thickness` and `color` are rejected in world space with clear errors.
- `export_mesh` adds `uvs` (default true) and returns `uvs` plus an optional `warning`; see above.
- **63 tools in total**; server version `1.3.0`. See [CLI.md](CLI.md) for the matching commands and [BAKING.md](BAKING.md) for the map definitions.

### v1.4.0 tools (curves, dynamic topology, mask maps, material preview)

- `add_curve {points, closed?, brush?, radius?, strength?, falloff?, spacing?, samples?, name?, apply?}`: add a surface spline curve on the active subtool. `points` is `[[x, y, z], ...]` (2 to 64) or the text form `"x,y,z;x,y,z"`. Automatic Catmull-Rom tangents until handles are set with `edit_curve`. With `apply: true` the curve is sculpted along at once as one undo step. Returns `curve` (the summary below), `undo_depth` and, with `apply`, `stroke` (statistics including `dyn_topo_steps`, `dyn_topo_res`).
- `edit_curve {index, point?, pos?, in_handle?, out_handle?, add_point?, remove_point?, closed?, name?, brush?, radius?, strength?, falloff?, spacing?, samples?}`: move a control point (`point` + `pos`), set tangent handles relative to the point (`[0, 0, 0]` restores the automatic tangent), insert a point (`add_point: [index, [x, y, z]]`), remove a point (`remove_point`), open or close the curve, or change its brush settings. Undoable. Returns `curve` and `undo_depth`.
- `apply_curve {index}`: sample the spline, snap every sample to the surface and apply the curve's brush along the whole path as one undo step (with document symmetry). With dynamic topology on, the active level refines in place first when needed. Returns `curve`, `stroke` (with `dyn_topo_steps`, `dyn_topo_res`) and `undo_depth`.
- `list_curves {}`: `curves` (index, name, points, closed, brush, radius, strength, falloff, spacing, samples, sample_points, length), `count`.
- `remove_curve {index}`: remove a curve; returns `removed`, `curves`, `count`, `undo_depth`.
- `set_dynamic_topology {enable?, disable?, min_radius_voxels?, max_res?, max_steps?}`: turn dynamic topology on or off and set its limits. A stroke whose brush radius covers fewer than `min_radius_voxels` voxels (1.5..32, default 4) refines the active level in place before the first dab: twice the resolution per step, up to `max_steps` (1..4, default 2) steps and `max_res` voxels per unit (16..8192, default 1024). Sculpt layers of the active level are resampled and kept; higher levels are removed like a remesh (undo restores). Returns the state: `enabled`, `min_radius_voxels`, `max_res`, `max_steps`, `res`, `level`, `level_count`, `undo_depth`.
- `refine_topology {}`: refine the active level in place once (keeps its layers). Returns `refined_res`, `res`, `level_count`, `undo_depth`.
- `export_mask_map {out, res?}`: write `out/mask.png` (8-bit grey, square, `res` 16..4096, default 1024; 255 = masked) through the saved UV layout. Deterministic. Needs a current UV layout (`unwrap_uv` first). Returns `file`, `resolution`, `bytes`, `masked_cells`, `mask_blocks`, `ms`.
- `import_mask_map {png}`: import an 8-bit grey or RGB PNG (red channel; 255 = masked, 0 = free) through the saved UV layout into the mask of the active level as one undo step. Each texel sets the nearest grid cell to its surface point; masked cells grow through the grid band around the surface. Returns `cells`, `protected_cells`, `mask_blocks`, `ms`, `undo_depth`.
- `apply_stroke`, `apply_stroke_spec`, `add_curve` and `apply_curve` honour dynamic topology: stroke statistics add `dyn_topo_steps` and `dyn_topo_res`.
- `render_viewport` adds `preview` (default false), `cavity` (0..1, default 0.7) and `curvature` (0..1, default 0.6): the material preview shades with mesh-derived cavity and curvature.
- `sculpt_info` adds `curve_count` and `dynamic_topology` (`enabled`, `min_radius_voxels`, `max_res`, `max_steps`).
- **79 tools in total**; server version `1.5.0`.

### Blockout tools (v0.6.0)

#### `blockout`

Builds a coarse base volume from a prompt or an image. When no document is open it creates one (named by `name`, default the preset name or `blockout`; optional `path` saves it and makes edits autosave there). When a document is open it adds the blockout as a new active subtool in one undo step. Refine the result with the existing tools (`remesh`, `apply_stroke`, `paint_color`, `mask_*`, subtool tools).

| Argument | Type | Default | Notes |
| --- | --- | --- | --- |
| `prompt` | string | none | Text prompt for the offline grammar (or the hosted provider) |
| `image` | string | none | PNG, PGM or BMP silhouette/grey image (offline) |
| `provider` | `"stability"` | none | Optional hosted provider for a text prompt; off by default; needs `GOUGE_STABILITY_KEY`; rejects `image` |
| `seed` | integer | 0 | Prompt variation and hosted request seed |
| `res` | number | 96 | Voxels per world unit, 8 to 512 |
| `smooth` | integer | 1 | Smoothing passes, 0 to 4 |
| `mirror_x` | boolean | false | Mirror image blockout across X = 0 |
| `depth_scale` | number | 0.45 | Full thickness at depth 1 as a fraction of the largest image side, (0, 4] |
| `name` | string | preset / `blockout` | New document or subtool name |
| `path` | string | none | Optional `.gouge` path for a new document |

Exactly one of `prompt`, `image` or `provider` + `prompt` is required. Returns JSON: `method` (`prompt`, `image` or `provider`), `preset`, `prompt`, `seed`, `res`, `smooth`, `mirrored`, `depth_scale`, `image_width`, `image_height`, `bounds_min`, `bounds_max`, `bounds_size`, `bounds {min, max}`, `active_blocks`, `solid_blocks`, `blocks`, `cells` (active blocks x 512), `triangles`, `vertices`, `added_subtool`, `path`, `active_subtool`, `undo_depth`, `blockout_ms`, `ms`. Errors: `blockout: pass \`prompt\`, \`image\` or \`provider\` with \`prompt\`.`, `blockout: cannot read image ...`, `blockout: image file has a .png name but no PNG signature`, `hosted provider: no API key found. Set GOUGE_STABILITY_KEY ...`, `hosted provider: network request failed: ...`, `blockout: unknown provider 'x' (supported: stability).`

Example: `{"name": "blockout", "arguments": {"prompt": "mushroom house", "seed": 7, "res": 48, "smooth": 1}}`, then `{"name": "remesh", "arguments": {"res": 64}}`, then `{"name": "apply_stroke", "arguments": {"brush": "draw", "points": [[0.0, 0.5, 0.0]], "radius": 0.15}}`.

#### `list_blockout_presets`

No arguments. Returns `presets` (10 objects `{name, prompt}`), `providers` (`["stability"]`), `provider_key_env` (`GOUGE_STABILITY_KEY`), `provider_url_env` (`GOUGE_PROVIDER_URL`), `default_provider_url` (the Stability AI stable-image core endpoint) and `offline_default: true`.

## Example session

```json
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"example","version":"0.1.0"}}}
{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"create_document","arguments":{"shape":"sphere","res":96,"path":"/tmp/ball.gouge"}}}
{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"apply_stroke","arguments":{"brush":"draw","points":[[0.30,0.10,0.25],[0.36,0.14,0.20]],"radius":0.1,"strength":0.8}}}
{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"set_symmetry","arguments":{"x":true}}}
{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"apply_stroke","arguments":{"brush":"inflate","points":[[0.32,0.05,0.3]],"radius":0.08,"strength":0.6}}}
{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"remesh","arguments":{"res":128}}}
{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"sculpt_info","arguments":{}}}
{"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"export_mesh","arguments":{"path":"/tmp/ball.obj"}}}
{"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"render_viewport","arguments":{"path":"/tmp/ball.png","width":800,"height":800,"supersample":2,"material":"clay"}}}
```

Try it from a shell:

```bash
printf '%s\n' \
  '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"sh","version":"0"}}}' \
  '{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"create_document","arguments":{"shape":"sphere","res":48}}}' \
  '{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"sculpt_info","arguments":{}}}' \
  | gouge mcp
```

### v1.5.0 tools (hard-surface strokes, deformers, shell extraction, thickness check)

- `apply_stroke` and `apply_stroke_spec` accept the six hard-surface brush names `hpolish`, `planar`, `trim-outer`, `trim-inner`, `clip-curve` and `flatten-plane`; `list_brushes` lists all 17 brushes. `clip-curve` returns `dabs: 0`, cuts the active level along the plane fitted to the stroke points (negative strength keeps the other side) and propagates to higher multires levels as one undo step.
- `add_deformer {kind, axis = "y", strength}` adds a `bend`, `twist`, `taper` or `squash` deformer along `x`, `y` or `z` (strength -1..=1) to the active subtool and returns `deformers` and `undo_depth`. `set_deformer {index, kind?, axis?, strength?}`, `remove_deformer {index}`, `list_deformers {}` (returns `count`, `deformers`, `undo_depth`) and `bake_deformers {}` (returns `deformers_baked`, `active_blocks`, `memory_bytes`, `undo_depth`) manage the list; all are undoable. Deformers stay non-destructive, apply to every extracted mesh (`triangles`, `export_mesh`, `render_viewport`, `sculpt_info`) and survive save/open in format v9. Bake resamples the active level at inverse-mapped points and clears the list (drops higher multires levels; undo restores).
- `extract_shell {thickness = 0.05, smooth = 1, source = "mask"|"paint"|"any"}` builds a new shell subtool from the selected region of the active level; returns `source`, `thickness`, `thickness_mm`, `smooth`, `region_cells`, `active_blocks`, `memory_bytes`, `bounds`, `subtool`, `triangles`, `undo_depth`. It fails when the region is empty.
- `thickness_check {min_thickness = 0.04, cavity_threshold = 1.0, max_regions = 16, mark = false}` samples surface cells, marches inward along the normal and returns `res`, `min_thickness`, `cavity_threshold`, `cells_checked`, `thin_cells`, `thin_percent`, `cavity_cells`, `thin_cavity_cells`, `min_measured`, `mean_thickness`, `region_count`, `thin_regions` (`cells`, `center`, `min_thickness`, `cavity_cells`), `masked_cells`, `ms` and `undo_depth`. With `mark: true` the thin cells are written into the protection mask as one undo step.
- **79 tools in total**; server version `1.5.0`. Tests in `crates/gouge-mcp/tests/v15.rs` cover the tool schemas, all six brushes through `apply_stroke` with undo, the deformer lifecycle, shell extraction, the thickness check and its mark step.

### v1.6.0 parameters (clip-curve dabs, bake keeping levels, shell copies, multi-ray thickness)

- `apply_stroke` and `apply_stroke_spec` accept `clip_mode: "plane"|"stroke"` (default `plane`). `plane` is the v1.5.0 whole-solid cut (`dabs: 0`, no dynamic topology). `stroke` dabs along the snapped path, fits one plane to the path, cuts each dab's half-space inside its radius with falloff and `(1 - mask)`, applies symmetry, can refine with dynamic topology and records dabs for redo. Unknown modes are an error; a one-shot stroke needs at least two non-collinear points.
- `bake_deformers {}` now resamples the active level and every higher multires level on its own grid and resamples active-level layers; it keeps all levels. The response adds `levels_baked`, `higher_levels_kept` and `layers_resampled` next to `deformers_baked`, `active_blocks`, `memory_bytes` and `undo_depth`.
- `extract_shell {..., copy = true}` copies the protection mask, polypaint, polygroups and active-level layers onto the shell band in the same undo step; `copy: false` gives the v1.5.0 behaviour. The response adds `copy`, `masks_copied`, `color_cells`, `groups_copied` and `layers_copied`.
- `thickness_check {..., rays = 5, cone_deg = 30}` handles `rays` 1..=9 and `cone_deg` 0..=60; one normal ray plus `rays - 1` cone rays are traced and the minimum thickness wins. The response adds `rays`, `cone_deg` and `void_cells` (rays that re-enter solid after leaving the wall). `rays: 1, cone_deg: 0` reproduces the v1.5.0 single-ray check. Out-of-range values are errors naming the parameter.
- **79 tools in total**; server version `1.6.0`. Tests in `crates/gouge-mcp/tests/v16.rs` cover the new schemas, clip-stroke dabs with dynamic topology, bake keeping two higher levels and a layer, shell copy and `copy: false`, and the 7-ray 45-degree check with void cells.

### v1.7.0 tools (cage baking, lasso selection, seams and UV sets, turntable, multi-scale maps)

- `lasso_select {points?, mode?, feather?, all?, clear?, to_mask?, from_mask?}`: lasso select on the active level, or one selection helper. `points` is a closed world-space loop (array of `[x,y,z]` or an `"x,y,z;..."` string, at least three non-collinear points); the loop is fitted to a plane (Newell normal) and every surface-band cell whose projected position is inside the polygon is selected. `mode` is `replace` (default), `add` or `subtract`; `feather` (world units, default 0) ramps the weight from the polygon edge inward. Instead of `points`, pass exactly one of `all: true` (select the whole surface), `clear: true`, `to_mask: true` (copy the selection into the protection mask, cell for cell) or `from_mask: true` (copy the mask into the selection). Undoable; autosaves. Returns the operation object (`lasso: {mode, inside_cells, cells, blocks_changed, selected_cells, selection_blocks}` or `info` / `mask` for the helpers), plus `selection` (`selected_cells`, `full_cells`, `band_cells`, `selection_blocks`) and `undo_depth`. Errors: missing arguments, mixing `points` with a helper, more than one helper, an unknown mode, collinear points.
- `selection_info {}`: returns `{selection: {selected_cells, full_cells, band_cells, selection_blocks}, has_selection}` for the active level.
- `paint_seams {points, radius?}`: paint manual seams along a world-space stroke (array or string). Points snap to the surface, the active level's mesh is extracted, `seam_segments` picks every mesh edge whose two endpoints lie within `radius` (0.001..=2, default 0.05) of the polyline, and `add_seams` stores them on the active subtool (duplicates and zero-length segments are skipped). Undoable; autosaves. Returns `{seams: {action, segments, added, total_length}, info: {segments, total_length}, undo_depth}`.
- `clear_seams {}`: remove every painted seam of the active subtool. Undoable; autosaves. Returns `{seams: {action, segments, added, total_length}, undo_depth}`.
- `seams_info {}`: returns `{seams: {segments, total_length}, segments: [[[x,y,z],[x,y,z]], ...]}`.
- `uv_sets {}`: returns `{active, count, sets: [{index, active, islands, vertices, triangles, coverage, angle_distortion, texel_density}]}` for the active subtool.
- `activate_uv_set {index}`: make set `index` active (the set export and baking use by default). Undoable; autosaves. Returns `{previous, uv_sets, undo_depth}`; an out-of-range index is an error.
- `remove_uv_set {index}`: remove set `index`. Undoable; autosaves. Returns `{removed, uv_sets, undo_depth}`.
- `unwrap_uv {}` (extended): new arguments `seams` (boolean, default true: pass the painted seams of the subtool to `unwrap_mesh_with_seams`; false uses only automatic seams), `set` (integer: write this UV set, creating it when it is the next free slot) and `add_set` (boolean: append a new set and make it active). Without `set` or `add_set` the layout replaces the active set. The response adds `uv_set`, `uv_set_count` and `painted_seams` (segments used as cuts) and lists `uv_sets` where applicable; `clear: true` now removes every set.
- `uv_info {set?}`: returns the layout statistics of set `set` (default: the active set), or `{has_uv: false}` when there is none, plus `uv_set`, `uv_set_count`, `active_uv_set` and `sets` (the `uv_sets` summary).
- `bake_maps {}` (extended): `space` is now `world` (default), `uv` or `cage`.
  - UV: new arguments `select` (boolean, default false: selective bake), `ao_wide` and `curvature_wide` (boolean, default false: add the wide maps), `ao_wide_radius` (voxels, default 64), `curvature_wide_radius` (voxels, default 16), `uv_set` (default the active set). `maps` accepts `ao_wide` and `curvature_wide` in addition to the six v1.3 names and `all` (now all eight). `map_res` accepts all eight map names. The response adds `select_only`, `ao_wide`, `curvature_wide` and `uv_set`. Tangent normals use the smoothed per-vertex tangent frame since v1.7.0.
  - Cage: `maps` defaults to `normal, ao, curvature` (accepts `all` as those three); `envelope` 0..=2 (default 0.05); `high_level` (multires level index, default the top level; out of range is an error); `high_mesh` (path to a high OBJ mesh; supports the normal map only, so AO or curvature with it fails with "normal map only"); `uv_set`; `format`, `res`, `map_res`, `padding`, `ao_directions`, `ao_steps`, `ao_radius_voxels`, `cavity_radius_voxels` (used as the cage curvature radius) and `select`. A single-level document without `high_mesh` fails with a message that asks to subdivide or pass a high mesh. The response has `space: "cage"`, `resolution`, `envelope`, `high` (`"level N (res R)"` or `"mesh"`), `high_level`, `uv_set`, `normal_space: "tangent"`, `format`, `islands`, `select_only`, `files`, `coverage` and `bake_ms`. See [BAKING.md](BAKING.md).
- `render_turntable {out, frames?, axis?, res?, width?, height?, fps?, start_deg?, material?, view?, supersample?, floor?}`: render a rotating turntable of the active mesh into `out` (created when missing): a PNG sequence `turntable_000.png`, ... (`frames` 1..=720, default 24; the mesh turns `360 / frames` degrees per frame around `axis` `x|y|z`, default `y`, from `start_deg` degrees, default 0) and a looping animated `turntable.gif` at `fps` 1..=60 (default 25; delay `round(100 / fps)` centiseconds, at least 1). `res` (or `resolution`) is the square frame size 64..=2048 (default 512); `width` and `height` override it and must both be 64..=2048. `material` is `clay`, `stone`, `terracotta` or `graphite` (default `clay`); `view` is `clay`, `painted`, `mask`, `polygroup` or `select` (default `clay`); `supersample` is 1..=3 (default 1); `floor` (default true) shows the studio floor. Unknown axes, frames outside 1..=720 and sizes outside 64..=2048 are errors. Returns `{out, frames, axis, width, height, fps, delay_cs, start_deg, view, triangles, gif, gif_bytes, png_count, png_bytes, ms, adapter}`. The GIF uses one global 256-colour median-cut palette, LZW and a NETSCAPE2.0 loop block.
- **88 tools in total**; server version `1.7.0`. `.gouge` format version 10 (selection blocks per level, UV sets with an active index and painted seams per subtool). Tests in `crates/gouge-mcp/tests/v17.rs` cover the schemas of the new tools and parameters, lasso/selection helpers and errors, seams and UV sets with undo and a save/reload round trip, multi-scale and selective UV bakes, cage bakes from a level and from a high OBJ mesh with errors, the seam/cage/select overlays and the turntable PNG sequence and GIF.

### v1.8.0 tools (hand UV editing, packing, UDIM tiles, offset-shell cage, cone AO, EXR 32, orbit turntable, WebP)

Six new tools bring the total to **94**.

- `pick_seam_edge {origin?, direction?, view?, u?, v?, add?}`: pick one mesh edge of the active level as a seam. Pass `origin` and `direction` (arrays of 3 numbers, direction need not be normalised) for a world-space ray, or `view` (`front`, `back`, `left`, `right`, `top`, `bottom`) with `u` and `v` (0..1, `u` 0 = left, `v` 0 = top) for an orthographic view ray. The clicked triangle's edge nearest to the hit point is chosen. `add` defaults to true and adds the edge to the painted seams of the active subtool (undoable, autosaves). Returns `{pick: {triangle, edge, edge_slot, points, midpoint, length}, added, segments, total_length, undo_depth}`; a ray that misses the surface is an error.
- `list_uv_islands {uv_set?}`: list the islands of UV set `uv_set` (default: the active set). Returns `{uv_set, count, active_tile, active_udim, udim, tiles, coverage, islands}` where `tiles` are the UDIM labels in use (`[1001, 1002]`) and each island has `{index, triangles, tile, udim, bbox, uv_area, world_area, angle_distortion, texel_density}`. Errors when there is no layout or the set index is out of range.
- `edit_island {island, edit, du?, dv?, snap?}`: edit one island of the active UV set as one undo step (autosaves). `edit` is `move` (`du`, `dv` in UV units, default 0), `rotate` (`deg` counter-clockwise around the island bbox centre, default 0) or `scale` (`factor` 0.01..=1000 around the centre, default 1). `snap` > 0 is a UV grid step: after the edit the island is translated so its bbox minimum lands on that grid, then UVs are clamped to the island's tile. Returns `{edit, island, bbox_before, bbox_after, snapped, snap, tiles, active_udim, coverage, undo_depth}`. Errors: no layout, island out of range, unknown edit, invalid snap.
- `pack_uv {margin_px?, rotate_to_fit?}`: repack the islands of the active UV set, per UDIM tile, into `[0,1]^2`. `margin_px` is 0..=32 (default 2); `rotate_to_fit` (default true) aligns each island to its minimum-area rectangle and turns tall islands sideways before shelf packing. Undoable; autosaves. Returns `{tiles, islands, fill_ratio, coverage, margin_px, rotate_to_fit, undo_depth}`; `fill_ratio` is the mean covered fraction of the used tiles (0..1).
- `set_island_tile {island, udim}`: move one island of the active UV set into UDIM tile `udim` (1001..=1100). UVs stay local to the tile; baking and OBJ export honour the tile. Undoable; autosaves. Returns `{island, tile, udim, tiles, coverage, undo_depth}` (`tile` is 0-based). Errors: no layout, island out of range, UDIM outside 1001..=1100.
- `activate_uv_tile {udim}`: select the active UDIM tile (1001..=1100) of the active UV set. Undoable; autosaves. Returns `{previous, previous_udim, active_tile, active_udim, tiles, undo_depth}`.

Extended tools:

- `unwrap_uv {}`: new argument `rotate_to_fit` (boolean, default true; false keeps islands in their solved orientation while packing). The response adds `rotate_to_fit`, `tiles` (UDIM labels) and `active_tile`.
- `uv_info {set?}`: the layout response now also reports `is_udim`, `tiles` (UDIM labels), `active_tile`, `active_udim` and `islands` (the same island objects as `list_uv_islands`); `uv_sets` summaries include `tiles` and `active_tile` per set.
- `bake_maps {}` (extended again):
  - UV and cage: new arguments `ao_cone` (boolean, default false: multi-ray cone-traced AO for the AO map only), `ao_samples` (1..=256, default 64), `ao_cone_deg` (0..=90, default 60) and `ao_denoise` (0..=4 passes, default 1; ignored unless `ao_cone` is true). `format` accepts `"exr32"` (32-bit float uncompressed OpenEXR; AO and curvature unclamped) beside `png`, `png16` and `exr`.
  - Cage: new arguments `cage_mode` (`"ray"`, default, the v1.7.0 single ray, or `"offset"`, the offset-shell projection), `margin` (-0.5..=0.5 world units, default 0; offset mode: outer shell at `(envelope + margin).max(0)`, inner bound at `margin - envelope`), `cage_rays` (1..=9, default 5) and `cage_cone` (0..=60 degrees, default 20).
  - Both responses add `map_coverage`: one entry per map per tile `{map, tile, covered, pixels, coverage}` (0-based `tile`, 0 = UDIM 1001), plus the option values (`cage_mode`, `margin`, `cage_rays`, `cage_cone` for cage; `ao_cone`, `ao_samples`, `ao_cone_deg`, `ao_denoise` for both). With a multi-tile layout, UV and cage bakes write one file per used tile: `{map}_{udim}.png`, `{map}_{udim}_16.png` or `{map}_{udim}.exr`; a single-tile layout keeps the old names.
- `render_turntable {}`: new arguments `path` (`"spin"`, default, the v1.7.0 fixed-camera mesh spin, or `"orbit"`, the camera moving around the static mesh), `end_deg` (orbit end azimuth in degrees, default `start_deg + 360`), `elevation_deg` (-89..=89, default 15), `radius` (orbit camera distance in world units, default the fitted camera distance) and `gif_palette` (`"global"`, default, one 256-colour palette for all frames, or `"frame"`, one palette per frame). Every export now also writes `turntable.webp` next to the PNG sequence and `turntable.gif` (lossless VP8L literal frames, delay `round(1000 / fps)` ms, at least 1). Returns `{out, frames, axis, width, height, fps, delay_cs, delay_ms, start_deg, gif_palette, view, triangles, gif, gif_bytes, webp, webp_bytes, png_count, png_bytes, ms, adapter}` plus `end_deg`, `elevation_deg` and `radius` on the orbit path.
- **94 tools in total**; server version `1.8.0`. `.gouge` format version 11 (`active_tile`, `rotate_to_fit` and island `tile` in the UV header, the triangle-to-island map in the UV payload). Tests in `crates/gouge-mcp/tests/v18.rs` cover the 94-tool list and version, per-edge picking by ray and view, island listing, editing and snapping, packing and fill ratio, tile assignment and activation with errors, UDIM bakes with per-map coverage, offset-shell cage bakes with EXR 32, cone AO UV bakes and the orbit turntable with GIF and WebP.

## Error behaviour

Tool errors set `"isError": true` and put a short message in `content[0].text`:

- `No document is open. Call create_document or open_document first.`
- `unknown brush 'melt'`
- `` `points` must be an array of [x, y, z] world points ``
- `Unknown tool 'x'.`

Protocol errors (parse error, unknown method, missing tool name) use the JSON-RPC `error` object with the codes listed above.

## Tests

`crates/gouge-mcp/tests/protocol.rs` covers the handshake, version fallback, notifications, the tool list (63 tools in that test; the current list has 94), a full sculpt session (create, strokes, symmetry, remesh, undo, redo, export in three formats, render, save, reopen, list brushes), the v0.2.0 options (`voxel_size_mm`, `smooth`, `history`, `set_history_budget` and their error paths), v0.3.0 multires (`subdivide`, `levels`, `set_level`, `delete_higher_levels`), remesh polish and export options (`decimate`, `quads`, STL rejection), the v0.5.0 tools (colour strokes, fill, fill by group, pick, cavity mask, insert mesh, render view, colour export, save/load round trip of colour and masks), the v0.6.0 blockout tools (`list_blockout_presets`, prompt and image blockout parity with the core numbers, refine with `remesh`/`apply_stroke`/`paint_color`, one-step subtool undo, blockout errors and missing-key provider error), every error path above, v1.0.0 layer tools (add, select, strength, mute, remove, bake, errors), split counters that keep levels and attributes, remesh kept-attribute counters, retopo with and without loops, v1.1.0 symmetry subsets (X/Y/Z and radial), format v6 with lazy and radial stroke arguments, `set_subtool_material` and the merged material render, and determinism (the same script on two fresh servers gives the same triangle count and byte-identical OBJ output). `crates/gouge-cli/tests/cli.rs` also spawns the real `gouge mcp` process and checks the stdio transcript. `crates/gouge-mcp/tests/v13.rs` covers `unwrap_uv`, `uv_info`, `move_layer`, UV-space `bake_maps` (EXR, 16-bit PNG, per-map resolutions, tangent/object normals, curvature/thickness/colour), UV-aware `export_mesh`, stale layouts and the world-space defaults; `crates/gouge-cli/tests/v13.rs` covers the same surface through the CLI and batch scripts. `crates/gouge-mcp/tests/v17.rs` covers the 88-tool list and the v1.7.0 schemas, lasso and selection tools, painted seams and UV sets, multi-scale and selective UV bakes, cage bakes, the viewport overlays and the turntable export.

## v1.9.0 tools

104 tools: the v1.8.0 94 plus ten new ones. Every tool saves the document and is undoable like its CLI counterpart.

- `merge_uv_islands {island_a, island_b}`: merge two islands that share a 3D mesh seam edge; returns `islands_before`, `islands_after`, `island_limit`, `triangles_merged`, `mesh_edge`, `uv_scale`, `uv_rotation_deg`.
- `stitch_uv_edges {edge_a, edge_b}`: stitch two picked edges across two islands; edges are `{"triangle": T, "slot": S}` objects or `[T, S]` pairs (slot 0 = v0-v1, 1 = v1-v2, 2 = v2-v0); same result fields.
- `paint_margin {points, radius, value, fallback?}`: paint per-vertex bake margins on the active mesh (`points` as `[[x,y,z],...]` or `"x,y,z;..."`, `value` -0.5..=0.5, `fallback` for unpainted vertices); returns `action`, `touched`, `painted`, `unpainted`, `vertices`, `min`, `max`, `mean`, `fallback`.
- `clear_margin {}`: clear all painted margins of the active subtool.
- `margin_info {fallback?}`: report the painted margin summary and counts.
- `cage_push {points, radius, delta, envelope?, fallback_margin?}`: push the cage near the points along the low normals; initialises from the automatic shell if none is stored; returns `moved`, `enabled`, `vertices`.
- `cage_smooth {iterations?, factor?, envelope?, fallback_margin?}`: Laplacian smooth the cage.
- `cage_inflate {delta, envelope?, fallback_margin?}`: inflate (positive) or deflate (negative) the cage along low normals.
- `cage_reset {}`: clear the stored cage back to the automatic offset shell.
- `cage_info {}`: report `enabled` and `vertices` of the stored cage.
- `bake_maps` updates: `cage_mode` adds `mesh`; `ao_samples` default 32; new `ao_preset` (`default|quality|high` = 32/64/128), `ao_denoise_mode` (`blur|bilateral`, default bilateral), `exr_compression` (`none|zip|zips`), `exr_tiles` (16..=4096) and `tile_res` (object/array/string of UDIM=RES) fields; cage bakes use the active subtool's painted margins and stored cage mesh and return `margin_source`, `painted_margins`, `cage_mesh_source`, `exr_compression`, `exr_tiles`, `tile_res`, `ao_samples`, `ao_denoise_mode` and per-tile `map_coverage`.
- `pack_uv` gains `cross_tile` (default false); `uv_info` and `list_uv_islands` report `island_limit` (448), `island_limit_exceeded`, and per-island `tiles` and `spans_tiles`; `unwrap_uv` reports the same limit fields. MCP server version `1.9.0`.

## v1.10.0 tools and parameters

104 tools (same count as v1.9.0); v1.10.0 extends the parameters and results of six existing tools. Server version `1.10.0`.

- `pack_uv {strong?, tiles?, weights?}`: `strong` (bool, default false) switches from the v1.9.0 shelf packer to `strong_pack_uv`; `tiles` is 0, 2, 4 or 8 (target tile layout for the strong packer; 0 = the tiles the layout already uses); `weights` is an object `{fill?, distortion?, seam?}` (defaults 1.0 / 0.5 / 0.25). Returns `packer` (`"shelf"` or `"strong"`), `strong`, `target_tiles` (for strong), `tiles`, `fill_ratio`, `cost` (null for shelf, or `{fill_ratio, distortion, seam_length, seam_ratio, total, weight_fill, weight_distortion, weight_seam}`) and `weights`.
- `merge_uv_islands {island_a, island_b, auto_resolve?, no_resolve?}` and `stitch_uv_edges {edge_a, edge_b, auto_resolve?, no_resolve?}`: the automatic distortion re-solve runs by default (`auto_resolve` default true; `no_resolve: true` is an alias for `auto_resolve: false`). Returns the v1.9.0 fields plus `auto_resolve` and `resolve`: null, or `{island, triangles, angle_before, angle_after, area_before, area_after, total_angle_before, total_angle_after, total_area_before, total_area_after, uv_scale, uv_rotation_deg, solved}`. A solve is kept only when the island's combined angle + area distortion does not get worse; closed/non-disk charts skip it. The 448-island limit stays guarded.
- `render_turntable {..., webp_lossy?, webp_quality?, webp_preset?, webp_report?}`: `webp_lossy` also writes `turntable_lossy.webp` next to the lossless `turntable.webp`; `webp_quality` is 50 to 95; `webp_preset` is `small` (50), `web` (75) or `quality` (90); `webp_report` encodes GIF, lossless WebP and lossy WebP at all three presets in one run (`turntable_lossy_{small,web,quality}.webp`). Returns `webp_lossy` (`{bytes, file, preset, quality, vs_gif, vs_lossless}` or null) and `webp_report` (`{gif_bytes, lossless_webp_bytes, presets[{preset, quality, bytes, file, vs_gif, vs_lossless}]}` or null). Lossless WebP remains the default.
- `bake_maps {..., material?, mirror_reuse?}`: `material` (string) switches UV and cage file names to `{map}_{material}_{udim}.{ext}` (single-tile layouts use `_1001`; PNG16 `..._16.png`; EXR `.exr`; names are slugged with `material_slug`: lowercase ASCII letters, digits and `-`, other runs to `_`, fallback `material`). `mirror_reuse` (bool, default true) enables mirrored-island bake reuse on UV bakes: the source island is shaded once and the target samples it bilinearly at the mirrored barycentric point (tangent normals flip X for U / Y for V; object normals flip the mirrored world axis; other maps copied). UV results add `material`, `mirror_reuse` and `mirror { enabled, pairs, reused_islands, reused_triangles, reused_texels, pair_info }`; cage results add `material`. `--no-mirror-reuse` behaviour is `mirror_reuse: false`.
- `uv_info`: adds `distortion` (per-island and total angle/area: `islands[{island, triangles, angle_mean, angle_max, area_mean, area_max}]`, `total_angle_mean`, `total_angle_max`, `total_area_mean`, `total_area_max`, `uv_area`, `world_area`; null when the layout does not match the mesh).

