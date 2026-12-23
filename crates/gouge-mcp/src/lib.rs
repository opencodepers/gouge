//! Built-in Model Context Protocol server for Gouge over stdio.
//!
//! Speaks JSON-RPC 2.0 with one message per line (the MCP stdio transport). Tools mirror the
//! headless CLI: create/open/save documents, brush strokes, remesh, symmetry, undo/redo,
//! sculpt info, mesh export, OBJ import, map baking and viewport renders. See docs/MCP.md.
#![recursion_limit = "512"]

use gouge_core::bake::{AoDenoiseMode, AoQualityPreset, CageMode, DEFAULT_AO_SAMPLES};
use gouge_core::brush::BrushKind;
use gouge_core::doc::{RemeshOptions, SculptDoc, StrokeSpec};
use gouge_core::imageio::ExrCompression;
use gouge_core::uv::UV_ISLAND_LIMIT;
use gouge_core::{
    bake_maps, build_shape, encode_webp_anim_lossy, image_blockout, load_blockout_image, load_doc,
    prompt_blockout, provider_blockout, save_doc, webp_preset, write_bake_files, BakeFormat,
    BakeOptions, BakeView, BlockoutInfo, BrushParams, CageBakeOptions, ClipMode, CurveEdit,
    CurvePoint, DeformAxis, DeformerKind, Falloff, FalloffCurve, NormalSpace, SelectMode,
    ShellOptions, ShellSource, SplineCurve, Symmetry, ThicknessOptions, UvBakeOptions, UvLayout,
    UvOptions, WebpPreset, CAGE_MAP_NAMES, CURVE_DEFAULT_SAMPLES, PROMPT_PRESETS, SHAPE_NAMES,
    WEBP_QUALITY_MAX, WEBP_QUALITY_MIN,
};
use gouge_mesh::{Mesh, PackCost};
use gouge_render::{Camera, LineSeg, Material, RenderSettings, Renderer, SceneMesh};
use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Newest protocol revision this server implements.
pub const PROTOCOL_VERSION: &str = "2025-03-26";
const SUPPORTED_PROTOCOLS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];

/// JSON-RPC error codes.
const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;

/// Names of the CLI-like tools exposed over MCP.
pub fn tool_names() -> Vec<&'static str> {
    vec![
        "create_document",
        "open_document",
        "save_document",
        "apply_stroke",
        "apply_stroke_spec",
        "remesh",
        "subdivide",
        "levels",
        "layers",
        "add_layer",
        "select_layer",
        "set_layer_strength",
        "set_layer_muted",
        "remove_layer",
        "bake_layer",
        "move_layer",
        "unwrap_uv",
        "uv_info",
        "set_level",
        "delete_higher_levels",
        "delete_lower_levels",
        "set_symmetry",
        "undo",
        "redo",
        "history",
        "set_history_budget",
        "sculpt_info",
        "import_obj",
        "export_mesh",
        "render_viewport",
        "bake_maps",
        "list_brushes",
        "retopo",
        "paint_polygroup",
        "fill_polygroup",
        "polygroups",
        "clear_polygroups",
        "mask_by_polygroup",
        "grow_mask",
        "shrink_mask",
        "blur_mask",
        "mask_all",
        "invert_mask",
        "clear_mask",
        "list_subtools",
        "add_subtool",
        "select_subtool",
        "rename_subtool",
        "set_subtool_visible",
        "set_subtool_material",
        "duplicate_subtool",
        "remove_subtool",
        "merge_subtool",
        "split_subtool",
        "paint_color",
        "fill_color",
        "fill_group_color",
        "clear_color",
        "pick_color",
        "mask_by_cavity",
        "insert_mesh",
        "blockout",
        "list_blockout_presets",
        "add_curve",
        "edit_curve",
        "apply_curve",
        "list_curves",
        "remove_curve",
        "set_dynamic_topology",
        "refine_topology",
        "export_mask_map",
        "import_mask_map",
        "add_deformer",
        "set_deformer",
        "remove_deformer",
        "list_deformers",
        "bake_deformers",
        "extract_shell",
        "thickness_check",
        "lasso_select",
        "selection_info",
        "paint_seams",
        "clear_seams",
        "seams_info",
        "uv_sets",
        "activate_uv_set",
        "remove_uv_set",
        "render_turntable",
        "pick_seam_edge",
        "list_uv_islands",
        "edit_island",
        "pack_uv",
        "set_island_tile",
        "activate_uv_tile",
        "merge_uv_islands",
        "stitch_uv_edges",
        "paint_margin",
        "clear_margin",
        "margin_info",
        "cage_push",
        "cage_smooth",
        "cage_inflate",
        "cage_reset",
        "cage_info",
    ]
}

/// MCP `tools/list` payload.
pub fn tool_definitions() -> Value {
    let brush_enum = BrushKind::ALL.iter().map(|b| b.name()).collect::<Vec<_>>();
    let falloff_enum = Falloff::ALL.iter().map(|f| f.name()).collect::<Vec<_>>();
    let mut tools = json!([
        {
            "name": "create_document",
            "description": "Create a new sculpt document from a built-in starter shape. Saves it to disk when `path` is given.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "shape": {"type": "string", "enum": SHAPE_NAMES, "default": "blob", "description": "Starter shape."},
                    "res": {"type": "number", "default": 128, "description": "Voxels per world unit."},
                    "path": {"type": "string", "description": "Optional .gouge path to save the new document."},
                    "name": {"type": "string", "description": "Document name."},
                    "symmetry_x": {"type": "boolean", "default": false},
                    "symmetry_y": {"type": "boolean", "default": false},
                    "symmetry_z": {"type": "boolean", "default": false},
                    "radial": {"type": "integer", "minimum": 1, "maximum": 32, "default": 1, "description": "Radial symmetry copies around the Y axis (1 = off)."}
                }
            }
        },
        {
            "name": "open_document",
            "description": "Open a .gouge document and make it the active document.",
            "inputSchema": {
                "type": "object",
                "properties": {"path": {"type": "string"}},
                "required": ["path"]
            }
        },
        {
            "name": "save_document",
            "description": "Save the active document to its path, or to `path` when given.",
            "inputSchema": {
                "type": "object",
                "properties": {"path": {"type": "string"}}
            }
        },
        {
            "name": "apply_stroke",
            "description": "Apply one brush stroke along world-space points. Points near the surface snap to it. Each call is one undo step.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "brush": {"type": "string", "enum": brush_enum, "default": "draw"},
                    "points": {
                        "type": "array",
                        "items": {"type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3},
                        "description": "World-space points along the stroke."
                    },
                    "radius": {"type": "number", "default": 0.1, "description": "Brush radius in world units."},
                    "strength": {"type": "number", "default": 0.5, "description": "Brush strength, -1 to 1. Negative strength carves with inflate, flatten, pinch and smooth."},
                    "falloff": {"type": "string", "enum": falloff_enum, "default": "smooth", "description": "Falloff preset, or 'curve' to use falloff_curve."},
                    "falloff_curve": {"type": "array", "items": {"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2}, "minItems": 2, "maxItems": 16, "description": "Control points [[x, y], ...] for falloff 'curve' (2 to 16 points, x strictly increasing from 0 to 1, y in 0..=1)."},
                    "spacing": {"type": "number", "default": 0.25, "description": "Dab spacing as a fraction of the radius."},
                    "symmetry_x": {"type": "boolean", "description": "Override the document X mirror for this stroke."},
                    "symmetry_y": {"type": "boolean", "description": "Override the document Y mirror for this stroke."},
                    "symmetry_z": {"type": "boolean", "description": "Override the document Z mirror for this stroke."},
                    "radial": {"type": "integer", "minimum": 1, "maximum": 32, "description": "Override the document radial symmetry count around the Y axis for this stroke (1 = off)."},
                    "lazy": {"type": "number", "minimum": 0, "default": 0, "description": "Lazy mouse radius in world units: the brush stays this far behind the cursor (0 = off)."},
                    "clip_mode": {"type": "string", "enum": ["plane", "stroke"], "default": "plane", "description": "Clip-curve mode: 'plane' cuts the whole solid along the fitted half-space; 'stroke' applies dabs along the path (falloff inside the dab radius, works with dynamic topology, symmetry and layers)."}
                },
                "required": ["points"]
            }
        },
        {
            "name": "apply_stroke_spec",
            "description": "Apply a JSON stroke specification (the same format as `gouge brush --stroke`). Each path is one undo step.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "spec": {"type": "object", "description": "Stroke specification object."},
                    "path": {"type": "string", "description": "Read the specification from this JSON file instead."}
                }
            }
        },
        {
            "name": "remesh",
            "description": "Resample the active level to a new voxel size while keeping the shape. Pass `res` (voxels per world unit) or `voxel_size_mm` (millimetres; 1 world unit = 100 mm), plus optional smoothing, grid snap, detail projection and hole filling. Removes higher multires levels. Undoable.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "res": {"type": "number", "description": "New voxels per world unit."},
                    "voxel_size_mm": {"type": "number", "description": "Target voxel size in millimetres. Ignored when `res` is given unless they agree."},
                    "smooth": {"type": "integer", "default": 0, "minimum": 0, "maximum": 4, "description": "Light Laplacian smoothing passes after resampling (softens seams and detail)."},
                    "snap_grid": {"type": "boolean", "default": false, "description": "Snap the new grid origin to a whole new voxel (moves the shape by at most half a new voxel)."},
                    "project": {"type": "boolean", "default": false, "description": "Project new samples onto the old surface with up to 4 Newton steps (detail projection; costs extra field samples)."},
                    "fill_holes": {"type": "boolean", "default": false, "description": "Fill enclosed empty cavities of at most `hole_limit_blocks` blocks and mark them solid."},
                    "hole_limit_blocks": {"type": "integer", "default": 64, "minimum": 1, "description": "Largest hole (in blocks) that `fill_holes` fills."}
                }
            }
        },
        {
            "name": "subdivide",
            "description": "Add a new highest multires level at twice the top level resolution (up to 6 levels and 8192 voxels/unit). The new level becomes active. Undoable.",
            "inputSchema": {"type": "object", "properties": {}}
        },
        {
            "name": "levels",
            "description": "Report the multires level stack: active level, count and per-level resolution, block counts and memory.",
            "inputSchema": {"type": "object", "properties": {}}
        },
        {
            "name": "set_level",
            "description": "Switch the active multires level (0 = base). Not undoable. Strokes and remesh act on the active level.",
            "inputSchema": {
                "type": "object",
                "properties": {"level": {"type": "integer", "minimum": 0, "description": "Level index to make active."}},
                "required": ["level"]
            }
        },
        {
            "name": "delete_higher_levels",
            "description": "Delete every multires level above the active one. The active level stays active. Undoable.",
            "inputSchema": {"type": "object", "properties": {}}
        },
        {
            "name": "delete_lower_levels",
            "description": "Delete every multires level below the active one: the active level becomes the new base (level 0) and the stack is renumbered. Layers on removed levels are dropped; layers on kept levels move down with them. Undoable.",
            "inputSchema": {"type": "object", "properties": {}}
        },
        {
            "name": "layers",
            "description": "List the morph layers of the active subtool: index, name, level, strength, muted, delta block count, selected layer and which layer records strokes.",
            "inputSchema": {"type": "object", "properties": {}}
        },
        {
            "name": "add_layer",
            "description": "Add an empty morph layer on the active multires level and select it. Sculpt strokes on that level are then recorded into this layer as offsets (divided by its strength) instead of changing the base field. Layers are level-local: recorded strokes are not propagated to higher levels. Undoable.",
            "inputSchema": {
                "type": "object",
                "properties": {"name": {"type": "string", "description": "Layer name (default: layer N)."}}
            }
        },
        {
            "name": "select_layer",
            "description": "Select the layer that receives recorded strokes, or pass null to edit the base field again. Selection is not undoable.",
            "inputSchema": {
                "type": "object",
                "properties": {"layer": {"type": ["integer", "null"], "minimum": 0, "description": "Layer index, or null for no layer."}},
                "required": ["layer"]
            }
        },
        {
            "name": "set_layer_strength",
            "description": "Set a layer's strength from -1.0 to 1.0 and re-evaluate its level (negative inverts the layer, 0 turns it off). Undoable.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "layer": {"type": "integer", "minimum": 0},
                    "strength": {"type": "number", "minimum": -1, "maximum": 1}
                },
                "required": ["layer", "strength"]
            }
        },
        {
            "name": "set_layer_muted",
            "description": "Mute or unmute a layer and re-evaluate its level. Undoable.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "layer": {"type": "integer", "minimum": 0},
                    "muted": {"type": "boolean"}
                },
                "required": ["layer", "muted"]
            }
        },
        {
            "name": "remove_layer",
            "description": "Remove a layer and take its current effect out of the level. Undoable.",
            "inputSchema": {
                "type": "object",
                "properties": {"layer": {"type": "integer", "minimum": 0}},
                "required": ["layer"]
            }
        },
        {
            "name": "bake_layer",
            "description": "Bake a layer: its current visible effect becomes part of the base field and the layer is removed. Undoable.",
            "inputSchema": {
                "type": "object",
                "properties": {"layer": {"type": "integer", "minimum": 0}},
                "required": ["layer"]
            }
        },
        {
            "name": "move_layer",
            "description": "Move a layer to a new position in the layer stack of the active subtool (0 = first layer). The selected layer follows its layer; layer effects are summed, so the evaluated level does not change. Undoable.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "from": {"type": "integer", "minimum": 0, "description": "Layer index to move."},
                    "to": {"type": "integer", "minimum": 0, "description": "New position in the layer stack."}
                },
                "required": ["from", "to"]
            }
        },
        {
            "name": "set_symmetry",
            "description": "Set mirror symmetry planes (X, Y, Z) and the radial symmetry count around the Y axis for the active document. Pass any subset of `x`, `y`, `z` and `radial`; radial 1 turns radial symmetry off.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "x": {"type": "boolean"},
                    "y": {"type": "boolean"},
                    "z": {"type": "boolean"},
                    "radial": {"type": "integer", "minimum": 1, "maximum": 32}
                }
            }
        },
        {
            "name": "undo",
            "description": "Undo the last edit. Returns the undone step label and whether more steps remain.",
            "inputSchema": {"type": "object", "properties": {}}
        },
        {
            "name": "redo",
            "description": "Redo the last undone edit. Returns the redone step label and whether more steps remain.",
            "inputSchema": {"type": "object", "properties": {}}
        },
        {
            "name": "history",
            "description": "Report the undo/redo depth, history memory in bytes and the history memory budget. History stores only the blocks each stroke or the volume before a remesh changed.",
            "inputSchema": {"type": "object", "properties": {}}
        },
        {
            "name": "set_history_budget",
            "description": "Set the undo/redo memory budget in bytes (at least 65536). Oldest entries are dropped beyond it.",
            "inputSchema": {
                "type": "object",
                "properties": {"bytes": {"type": "integer", "minimum": 65536, "description": "History memory budget in bytes."}},
                "required": ["bytes"]
            }
        },
        {
            "name": "sculpt_info",
            "description": "Extract the current surface and report true vertex and triangle counts, bounds, resolution, voxel size in mm, block counts, memory estimates, history depth and memory, and the worker thread count.",
            "inputSchema": {"type": "object", "properties": {}}
        },
        {
            "name": "import_obj",
            "description": "Voxelize a Wavefront OBJ triangle mesh into a new active document.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": {"type": "string", "description": "OBJ file to import."},
                    "res": {"type": "number", "default": 128},
                    "out_path": {"type": "string", "description": "Optional .gouge path to save the voxelized document."}
                },
                "required": ["path"]
            }
        },
        {
            "name": "export_mesh",
            "description": "Extract the surface and export it as OBJ, PLY or STL. The format follows the file extension unless `format` is set. Optional QEM decimation (`decimate`, target triangle ratio 0.01..1) and quad-dominant pairing (`quads`, OBJ/PLY only; about 73% of faces become quads, the rest stay triangles). OBJ exports include the saved UV layout automatically (`vt` lines, `f v/vt/vn` faces) when the layout matches the mesh; pass `uvs: false` to omit them. UVs are not written with decimation or quads, or for PLY/STL; an out-of-date layout adds a `warning` and exports without UVs.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": {"type": "string"},
                    "format": {"type": "string", "enum": ["obj", "ply", "stl"]},
                    "normals": {"type": "boolean", "default": true, "description": "Include vertex normals in OBJ exports."},
                    "decimate": {"type": "number", "minimum": 0.01, "maximum": 1.0, "description": "Target triangle ratio for QEM decimation (0.5 halves the triangles). Omit for no decimation."},
                    "quads": {"type": "boolean", "default": false, "description": "Write quad-dominant faces (OBJ and PLY only; STL stays triangles)."},
                    "uvs": {"type": "boolean", "default": true, "description": "Write the saved UV layout as OBJ `vt` coordinates (OBJ only; ignored with decimation or quads)."},
                    "all": {"type": "boolean", "default": false, "description": "Export all visible subtools merged (no UVs; the layout belongs to the active subtool)."}
                },
                "required": ["path"]
            }
        },
        {
            "name": "render_viewport",
            "description": "Extract the surface and render it with the wgpu viewport renderer into a PNG. `view` selects clay, painted, mask, polygroup or select (soft lasso selection in blue) shading. `seams: true` overlays the painted seam segments as blue lines and `cage` (an envelope in world units) overlays the cage wireframe as orange lines.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": {"type": "string"},
                    "width": {"type": "integer", "default": 1024},
                    "height": {"type": "integer", "default": 1024},
                    "yaw": {"type": "number"},
                    "pitch": {"type": "number"},
                    "distance": {"type": "number"},
                    "material": {"type": "string", "enum": ["clay", "stone", "terracotta", "graphite"], "default": "clay"},
                    "supersample": {"type": "integer", "default": 2},
                    "show_floor": {"type": "boolean", "default": true},
                    "view": {"type": "string", "enum": ["clay", "painted", "mask", "polygroup", "select"], "default": "clay", "description": "View mode: clay (material only), painted (polypaint), mask (blue mask overlay), polygroup (polygroup colours) or select (soft lasso selection tint)."},
                    "preview": {"type": "boolean", "default": false, "description": "Material preview: shade with mesh-derived cavity and curvature so the material reacts to sculpt detail."},
                    "cavity": {"type": "number", "minimum": 0, "maximum": 1, "default": 0.7, "description": "Cavity darkening strength in material preview (0 disables cavity modulation)."},
                    "curvature": {"type": "number", "minimum": 0, "maximum": 1, "default": 0.6, "description": "Curvature ridge highlight strength in material preview (0 disables curvature modulation)."},
                    "seams": {"type": "boolean", "default": false, "description": "Overlay the painted seams of the active subtool as blue lines."},
                    "cage": {"type": "number", "minimum": 0, "maximum": 2, "description": "Cage preview: overlay the low mesh pushed out along its normals by this envelope (world units) as an orange wireframe."}
                },
                "required": ["path"]
            }
        },
        {
            "name": "bake_maps",
            "description": "Bake texture maps from the active level into `out`. `space: \"world\"` (default) is an orthographic projection in one `view` and writes 8-bit PNG normal (world-space), AO and cavity. `space: \"uv\"` rasterizes the saved UV layout (or `uv_set`) and bakes normal (smoothed per-vertex tangents), AO, cavity, curvature, thickness, vertex-colour (`color`) and the multi-scale maps `ao_wide` and `curvature_wide` into the islands in 8-bit PNG (`png`), 16-bit PNG (`png16`) or half-float OpenEXR (`exr`), with tangent-space or object-space normals, an optional per-map resolution, and `select: true` to bake AO, cavity and curvature only inside the lasso selection (unselected texels stay neutral: AO 1.0, cavity/curvature 0.5). `space: \"cage\"` is a high-to-low cage bake: the low mesh is the active level, the high source is the top multires level or `high_level`, or a separate OBJ `high_mesh` (normal map only); each low point casts from `point + normal * envelope` inward and the high normal is written in the low mesh's smoothed tangent frame, with AO and curvature sampled on the high field. File names are `{map}.png`, `{map}_16.png` or `{map}.exr`; uncovered pixels near islands are padded. With `material` (UV and cage space) file names become `{map}_{material}_{udim}.{ext}` (a single-tile layout uses `_1001`), so bakes of several materials can share one folder. UV bakes detect mirrored UV island pairs (`mirror_reuse`, default true), shade the source island once and reuse its texels for the mirrored target with the mirrored normal channel flipped, and report the saved texels; `mirror_reuse: false` shades every island directly. Deterministic. Returns file names, sizes, resolutions, formats, coverage, mirror reuse statistics and bake time.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "out": {"type": "string", "description": "Output directory (created when missing)."},
                    "space": {"type": "string", "enum": ["world", "uv", "cage"], "default": "world", "description": "Bake space: world projection, the saved UV layout (field resample) or a high-to-low cage bake."},
                    "res": {"type": "integer", "minimum": 16, "maximum": 4096, "default": 1024, "description": "Square output size in pixels for maps without their own map_res."},
                    "format": {"type": "string", "enum": ["png", "png16", "exr", "exr32"], "default": "png", "description": "Output format (UV and cage space): 8-bit PNG, 16-bit PNG, half-float OpenEXR (`exr`) or 32-bit float OpenEXR (`exr32`, unclamped; one Y channel for AO, curvature and the other scalar maps)."},
                    "normal_space": {"type": "string", "enum": ["tangent", "object"], "default": "tangent", "description": "Normal map space (UV space only): tangent uses smoothed per-vertex UV tangents, object writes world-space normals. Cage bakes always write tangent-space normals."},
                    "view": {"type": "string", "enum": ["front", "back", "right", "left", "top", "bottom"], "default": "front", "description": "Orthographic view (world space only)."},
                    "maps": {"type": "array", "items": {"type": "string", "enum": ["normal", "ao", "cavity", "curvature", "thickness", "color", "ao_wide", "curvature_wide", "all"]}, "description": "Maps to bake. World default: normal, ao, cavity. UV default: normal, ao, cavity, curvature, thickness (add color, ao_wide, curvature_wide or all). Cage default: normal, ao, curvature."},
                    "map_res": {"type": "object", "additionalProperties": {"type": "integer", "minimum": 16, "maximum": 4096}, "description": "Per-map resolution overrides for UV and cage baking, e.g. {\"normal\": 2048, \"ao_wide\": 1024}."},
                    "padding": {"type": "integer", "minimum": 0, "maximum": 32, "default": 4, "description": "UV edge bleed in pixels around islands."},
                    "ao_directions": {"type": "integer", "minimum": 1, "maximum": 64, "default": 12},
                    "ao_steps": {"type": "integer", "minimum": 1, "maximum": 16, "default": 6},
                    "ao_radius_voxels": {"type": "number", "minimum": 0, "default": 16},
                    "cavity_radius_voxels": {"type": "number", "minimum": 0, "default": 4, "description": "Cavity and curvature Laplacian radius in voxels (cage curvature radius)."},
                    "thickness_steps": {"type": "integer", "minimum": 1, "maximum": 256, "default": 64, "description": "Inward march steps of the UV thickness map."},
                    "thickness_max_voxels": {"type": "number", "minimum": 0, "default": 48, "description": "March length of the UV thickness map in voxels; thickness is written as distance / this value."},
                    "select": {"type": "boolean", "default": false, "description": "Selective bake (UV and cage): AO, cavity and curvature only change texels inside the lasso selection; soft selection weights blend with the neutral value."},
                    "ao_wide": {"type": "boolean", "default": false, "description": "UV space: also bake `ao_wide` with the wider AO radius."},
                    "curvature_wide": {"type": "boolean", "default": false, "description": "UV space: also bake `curvature_wide` with the wider curvature radius."},
                    "ao_wide_radius": {"type": "number", "minimum": 0, "default": 64, "description": "AO trace length of `ao_wide` in voxels of the active level."},
                    "curvature_wide_radius": {"type": "number", "minimum": 0, "default": 16, "description": "Laplacian radius of `curvature_wide` in voxels of the active level."},
                    "uv_set": {"type": "integer", "minimum": 0, "description": "UV set index to bake into (default: the active set)."},
                    "material": {"type": "string", "description": "Per-material output naming (UV and cage space): file names become {map}_{material}_{udim}.{ext} (single-tile layouts use _1001). The name is slugged (lower-case ASCII, spaces to _)."},
                    "mirror_reuse": {"type": "boolean", "default": true, "description": "UV space: detect mirrored UV island pairs, bake the source island once and reuse its texels for the mirrored target (mirrored normal channel flipped); false shades every island directly."},
                    "envelope": {"type": "number", "minimum": 0, "maximum": 2, "default": 0.05, "description": "Cage space: envelope in world units; rays start at low point + normal * envelope and march inward."},
                    "high_level": {"type": "integer", "minimum": 0, "description": "Cage space: multires level index used as the high source (default: the top level)."},
                    "high_mesh": {"type": "string", "description": "Cage space: path to a separate high OBJ mesh (supports the normal map only)."},
                    "margin": {"type": "number", "minimum": -0.5, "maximum": 0.5, "default": 0, "description": "Cage space: fallback per-vertex bake margin in world units for vertices with no painted margin (offset and mesh modes; positive outward, negative inward). Painted per-vertex margins come from paint_margin."},
                    "cage_rays": {"type": "integer", "minimum": 1, "maximum": 9, "default": 5, "description": "Cage space, offset mode: rays per texel (one centre ray plus cage_rays - 1 tilted rays)."},
                    "cage_cone": {"type": "number", "minimum": 0, "maximum": 60, "default": 20, "description": "Cage space, offset mode: half-angle of the ray cone in degrees."},
                    "cage_mode": {"type": "string", "enum": ["ray", "offset", "mesh"], "default": "ray", "description": "Cage space: `ray` is the v1.7.0 single ray per texel; `offset` pushes the low mesh along its vertex normals by envelope + margin to an outer shell and pulls it in for an inner bound, casts `cage_rays` rays inside a cone of `cage_cone` degrees and takes the high hit nearest to the low point inside the shell; `mesh` starts the rays at the edited cage mesh of the subtool (see cage_push, cage_smooth, cage_inflate; reset with cage_reset) and falls back to the auto shell when none is stored. Painted per-vertex margins are used by offset and mesh modes; `margin` is the fallback for unpainted vertices."},
                    "ao_cone": {"type": "boolean", "default": false, "description": "Cone-traced AO: trace ao_samples rays inside a cone of half-angle ao_cone_deg around the surface normal instead of the horizon estimate (UV ao/ao_wide and cage AO)."},
                    "ao_preset": {"type": "string", "enum": ["default", "quality", "high"], "default": "default", "description": "Named cone AO quality preset: default (32 samples), quality (64) or high (128). Quality and high override ao_samples."},
                    "ao_samples": {"type": "integer", "minimum": 1, "maximum": 256, "default": 32, "description": "Rays per texel in cone-traced AO (default 32)."},
                    "ao_cone_deg": {"type": "number", "minimum": 0, "maximum": 90, "default": 60, "description": "Half-angle of the AO sample cone in degrees (90 is the full hemisphere)."},
                    "ao_denoise": {"type": "integer", "minimum": 0, "maximum": 4, "default": 1, "description": "Denoise passes over the cone-traced AO map (0 leaves the raw trace). Ignored when ao_cone is false."},
                    "ao_denoise_mode": {"type": "string", "enum": ["blur", "bilateral"], "default": "bilateral", "description": "AO denoise filter: blur (v1.8.0 3 x 3 weighted average) or bilateral (5 x 5 edge-preserving range-weighted filter)."},
                    "exr_compression": {"type": "string", "enum": ["none", "zip", "zips"], "default": "none", "description": "Compression of 32-bit float EXR (`exr32`) outputs: none, zip (16 scanline blocks or one tile) or zips (one scanline or one tile)."},
                    "exr_tiles": {"type": "integer", "minimum": 16, "maximum": 4096, "description": "Write `exr32` files as tiled EXRs with this square tile edge in pixels (default: scanline files)."},
                    "tile_res": {"type": "object", "additionalProperties": {"type": "integer", "minimum": 16, "maximum": 4096}, "description": "Per-tile resolution overrides for multi-tile UV and cage bakes, keyed by UDIM label (e.g. {\"1002\": 2048}) or tile index; overrides map_res and res for every map of that tile."}
                },
                "required": ["out"]
            }
        },
        {
            "name": "unwrap_uv",
            "description": "Unwrap the active level's mesh into UV islands and save the layout in the document (saved with the project, undoable). Seams follow the dihedral angle threshold (`angle`) plus the manually painted seams of the subtool when `seams` is true (default); each chart is flattened with least-squares conformal maps and the islands are shelf-packed into the unit square with `padding` pixels of spacing at `atlas` resolution. Writes the active UV set, or UV set `set` when given, or appends a new set when `add_set` is true. Returns the island list, angle distortion (mean/max), texel density (mean/min/max pixels per world unit at `atlas`), atlas coverage, solve time and the UV set index and count. Pass `clear: true` to remove every UV set.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "angle": {"type": "number", "minimum": 15, "maximum": 170, "default": 66, "description": "Seam angle in degrees: edges whose two faces differ by more than this become seams."},
                    "atlas": {"type": "integer", "minimum": 64, "maximum": 8192, "default": 1024, "description": "Atlas size in pixels used for the texel-density readout."},
                    "padding": {"type": "number", "minimum": 0, "maximum": 32, "default": 2, "description": "Island padding in atlas pixels."},
                    "iterations": {"type": "integer", "minimum": 50, "maximum": 20000, "default": 4000, "description": "Conjugate-gradient iteration cap of the conformal solve."},
                    "seams": {"type": "boolean", "default": true, "description": "Use the painted seams of the active subtool as cut edges in addition to the angle seams."},
                    "set": {"type": "integer", "minimum": 0, "description": "Target UV set index (default: the active set; one past the last set appends a new set)."},
                    "add_set": {"type": "boolean", "default": false, "description": "Append the unwrapped layout as a new UV set and make it active."},
                    "rotate_to_fit": {"type": "boolean", "default": true, "description": "Rotate islands to their minimum-area rectangle and turn tall islands sideways while packing (false packs them in their solved orientation)."},
                    "clear": {"type": "boolean", "default": false, "description": "Remove every saved UV set instead of unwrapping."}
                }
            }
        },
        {
            "name": "uv_info",
            "description": "Report a saved UV layout of the active subtool: island list, angle distortion, texel density, atlas coverage and atlas settings, plus the active UV set index, set count and a summary of every set. Also returns `distortion`: per-island and total angle and area distortion (mean and max) measured by the same check the re-solve uses. Pass `set` to inspect another set. Returns `{has_uv: false}` when there is none.",
            "inputSchema": {
                "type": "object",
                "properties": {"set": {"type": "integer", "minimum": 0, "description": "UV set index to report (default: the active set)."}}
            }
        },
        {
            "name": "list_brushes",
            "description": "List the available brushes, falloff curves and starter shape names.",
            "inputSchema": {"type": "object", "properties": {}}
        }
    ]);
    let more = json!([
        {
            "name": "retopo",
            "description": "Build a quad-dominant retopology mesh from the active level. Curvature-weighted QEM collapse steers triangles toward curved areas; guides keep vertices near the guide polylines. Edge-loop guidance (`loops`, default true) builds a tangent direction field from guide tangents and curvature, ranks quad pairs by alignment with it, and traces the quad loops: quads follow loop strips instead of arbitrary patches. Reports quad count and percentage, the plain-pairing baseline percentage, loop count and mean loop length, surface distance of the extracted mesh before retopology and of the result after, and open boundary edges. Deterministic. Optional `out` writes OBJ or PLY.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "target_quads": {"type": "integer", "minimum": 50, "maximum": 500000, "default": 2000},
                    "guides": {"type": "array", "description": "Guide polylines, each an array of [x,y,z] points or a \"x,y,z;x,y,z\" string.", "items": {"type": "string"}},
                    "curvature": {"type": "number", "minimum": 0, "maximum": 1, "default": 0.5, "description": "Curvature weighting: 0 uniform, 1 strong."},
                    "loops": {"type": "boolean", "default": true, "description": "Edge-loop guidance for quad pairing (false = plain greedy pairing)."},
                    "out": {"type": "string", "description": "Optional .obj or .ply file to write the retopology mesh to."}
                }
            }
        },
        {
            "name": "paint_polygroup",
            "description": "Paint a polygroup (1..255) into the surface cells of the active level in a sphere around each point. Undoable.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "points": {"type": "array", "items": {"type": "array", "items": {"type": "number"}}},
                    "points_text": {"type": "string", "description": "Alternative to points: \"x,y,z;x,y,z\"."},
                    "radius": {"type": "number", "default": 0.1},
                    "group": {"type": "integer", "minimum": 1, "maximum": 255, "default": 1}
                }
            }
        },
        {
            "name": "fill_polygroup",
            "description": "Fill every surface cell of the active level with a polygroup (1..255). The seed point must be within one cell of the surface. It does not stop at painted polygroup borders. Undoable.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "seed": {"type": "array", "items": {"type": "number"}},
                    "seed_text": {"type": "string"},
                    "group": {"type": "integer", "minimum": 1, "maximum": 255, "default": 1}
                }
            }
        },
        {
            "name": "polygroups",
            "description": "List the polygroups on the active level: id, surface cell count and block count.",
            "inputSchema": {"type": "object", "properties": {}}
        },
        {
            "name": "clear_polygroups",
            "description": "Remove all polygroup labels on the active level. Undoable.",
            "inputSchema": {"type": "object", "properties": {}}
        },
        {
            "name": "mask_by_polygroup",
            "description": "Set the protection mask from a polygroup: surface cells of that group become protected (255), all other cells 0. `invert` flips the result. Undoable.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "group": {"type": "integer", "minimum": 1, "maximum": 255},
                    "invert": {"type": "boolean", "default": false}
                },
                "required": ["group"]
            }
        },
        {
            "name": "grow_mask",
            "description": "Grow the protection mask by cell layers (6-neighbour dilation). Undoable.",
            "inputSchema": {"type": "object", "properties": {"steps": {"type": "integer", "minimum": 1, "default": 1}}}
        },
        {
            "name": "shrink_mask",
            "description": "Shrink the protection mask by cell layers. Undoable.",
            "inputSchema": {"type": "object", "properties": {"steps": {"type": "integer", "minimum": 1, "default": 1}}}
        },
        {
            "name": "blur_mask",
            "description": "Blur the protection mask with `steps` passes of a 6-neighbour box filter (1 to 16). The mask becomes soft (0..255), so brushes fade across its edge. Undoable.",
            "inputSchema": {"type": "object", "properties": {"steps": {"type": "integer", "minimum": 1, "maximum": 16, "default": 1}}}
        },
        {
            "name": "mask_all",
            "description": "Mask every surface cell of the active level (255). Undoable.",
            "inputSchema": {"type": "object", "properties": {}}
        },
        {
            "name": "invert_mask",
            "description": "Invert the protection mask. Undoable.",
            "inputSchema": {"type": "object", "properties": {}}
        },
        {
            "name": "clear_mask",
            "description": "Remove every mask block. Undoable.",
            "inputSchema": {"type": "object", "properties": {}}
        },
        {
            "name": "list_subtools",
            "description": "List the subtools of the document: name, visibility, material, resolution, level stack, active level and memory.",
            "inputSchema": {"type": "object", "properties": {}}
        },
        {
            "name": "add_subtool",
            "description": "Add a subtool from a built-in shape at its own resolution and make it active. Undoable.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "shape": {"type": "string", "enum": SHAPE_NAMES, "default": "sphere"},
                    "res": {"type": "number", "default": 64},
                    "name": {"type": "string"},
                    "material": {"type": "string", "enum": ["clay", "stone", "terracotta", "graphite"], "default": "clay"},
                    "offset": {"type": "array", "items": {"type": "number"}, "description": "Optional [x,y,z] world offset for the new subtool."}
                }
            }
        },
        {
            "name": "select_subtool",
            "description": "Switch the active subtool by index.",
            "inputSchema": {"type": "object", "properties": {"index": {"type": "integer", "minimum": 0}}, "required": ["index"]}
        },
        {
            "name": "rename_subtool",
            "description": "Rename a subtool.",
            "inputSchema": {"type": "object", "properties": {"index": {"type": "integer"}, "name": {"type": "string"}}, "required": ["index", "name"]}
        },
        {
            "name": "set_subtool_visible",
            "description": "Show or hide a subtool. Hidden subtools are left out of merged exports and renders.",
            "inputSchema": {"type": "object", "properties": {"index": {"type": "integer"}, "visible": {"type": "boolean"}}, "required": ["index", "visible"]}
        },
        {
            "name": "set_subtool_material",
            "description": "Set the material of a subtool: clay, stone, terracotta or graphite. Merged renders (`render_viewport` and `gouge render`) shade each visible subtool with its own material.",
            "inputSchema": {"type": "object", "properties": {"index": {"type": "integer", "minimum": 0}, "material": {"type": "string", "enum": ["clay", "stone", "terracotta", "graphite"]}}, "required": ["index", "material"]}
        },
        {
            "name": "duplicate_subtool",
            "description": "Duplicate the active subtool (all levels) and make the copy active. Undoable.",
            "inputSchema": {"type": "object", "properties": {}}
        },
        {
            "name": "remove_subtool",
            "description": "Remove a subtool by index. The document must keep at least one subtool. Undoable.",
            "inputSchema": {"type": "object", "properties": {"index": {"type": "integer"}}, "required": ["index"]}
        },
        {
            "name": "merge_subtool",
            "description": "Merge a subtool into the active subtool by boolean union (pointwise minimum of the fields) on the active level and remove the source. The source is resampled when its resolution differs. Higher levels of the active subtool are dropped. Undoable.",
            "inputSchema": {"type": "object", "properties": {"index": {"type": "integer", "description": "Source subtool index."}}, "required": ["index"]}
        },
        {
            "name": "split_subtool",
            "description": "Split a polygroup off the active subtool into a new subtool. Both parts are voxelized at the active level's resolution, so higher levels, masks and polygroups of the source are cleared. Undoable.",
            "inputSchema": {"type": "object", "properties": {"group": {"type": "integer", "minimum": 1, "maximum": 255}}, "required": ["group"]}
        },
        {
            "name": "paint_color",
            "description": "Paint polypaint colour on the surface of the active level along world points (each point snaps to the surface). Surface cells within radius blend toward the colour by falloff and strength; the protection mask weakens the blend. With X symmetry on, each point is mirrored across X = 0. Undoable.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "points": {"type": "array", "items": {"type": "array", "items": {"type": "number"}}},
                    "points_text": {"type": "string", "description": "Alternative to points: \"x,y,z;x,y,z\"."},
                    "radius": {"type": "number", "default": 0.1},
                    "color": {"description": "Colour as [r,g,b] in 0..1 or a hex string like \"#e6331a\"."},
                    "strength": {"type": "number", "minimum": 0, "maximum": 1, "default": 1.0}
                }
            }
        },
        {
            "name": "fill_color",
            "description": "Fill every surface cell of the active level with a colour. Undoable.",
            "inputSchema": {
                "type": "object",
                "properties": {"color": {"description": "Colour as [r,g,b] in 0..1 or a hex string like \"#e6331a\"."}},
                "required": ["color"]
            }
        },
        {
            "name": "fill_group_color",
            "description": "Fill surface cells of polygroup `group` (1..255) on the active level with a colour. Undoable.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "group": {"type": "integer", "minimum": 1, "maximum": 255},
                    "color": {"description": "Colour as [r,g,b] in 0..1 or a hex string like \"#e6331a\"."}
                },
                "required": ["group", "color"]
            }
        },
        {
            "name": "clear_color",
            "description": "Remove every polypaint colour block on the active level. Undoable.",
            "inputSchema": {"type": "object", "properties": {}}
        },
        {
            "name": "pick_color",
            "description": "Read the polypaint colour at a world point. The point snaps to the surface; returns rgb (0..1), hex and whether the cell was painted.",
            "inputSchema": {
                "type": "object",
                "properties": {"point": {"type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3}},
                "required": ["point"]
            }
        },
        {
            "name": "mask_by_cavity",
            "description": "Build the protection mask from concave curvature: surface cells with cavity curvature above `threshold` (inverse world units, default 1.0) become masked. With `invert`, every other surface cell is masked. Undoable.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "threshold": {"type": "number", "minimum": 0, "default": 1.0},
                    "invert": {"type": "boolean", "default": false}
                }
            }
        },
        {
            "name": "insert_mesh",
            "description": "Insert a starter shape (`shape`) or a saved OBJ mesh (`path`) into the active level at `position`, optionally scaled so the largest dimension is `size` world units and rotated by `rotation_deg` (XYZ degrees). `mirror_x` also inserts a copy mirrored across X = 0. By default the merged level is remeshed at the same resolution with detail projection (`remesh_join` false skips that second undo step). Undoable.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "shape": {"type": "string", "enum": SHAPE_NAMES},
                    "path": {"type": "string", "description": "Saved OBJ file to voxelize and insert (use instead of shape)."},
                    "position": {"type": "array", "items": {"type": "number"}, "default": [0, 0, 0]},
                    "size": {"type": "number", "description": "Largest source dimension in world units; omit to keep the source size."},
                    "rotation_deg": {"type": "array", "items": {"type": "number"}, "default": [0, 0, 0]},
                    "mirror_x": {"type": "boolean", "default": false},
                    "remesh_join": {"type": "boolean", "default": true}
                }
            }
        },
        {
            "name": "blockout",
            "description": "Build a coarse base volume (blockout) for hand sculpting. Pass `prompt` for the offline text-prompt shape grammar, or `image` for an offline PNG/PGM/BMP silhouette or grey image (silhouette inflation with depth scaling, optional X mirror, smoothing). `provider`:\"stability\" sends the prompt to the optional hosted Stability AI image API (needs the GOUGE_STABILITY_KEY environment variable; off by default). Creates a new document when none is open (optional `path` saves it); with a document open it adds a new active subtool as one undo step. Returns bounds, cells, blocks, triangles and timing. Refine the result with the existing tools (remesh, apply_stroke, paint_color, mask tools, subtools).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "prompt": {"type": "string", "description": "Text prompt for the offline grammar (or the hosted provider)."},
                    "image": {"type": "string", "description": "Path to a PNG, PGM or BMP silhouette or grey image (local files only, offline)."},
                    "provider": {"type": "string", "enum": ["stability"], "description": "Optional hosted provider for a text prompt; off by default."},
                    "seed": {"type": "integer", "default": 0, "minimum": 0, "description": "Seed for prompt variation and hosted requests."},
                    "res": {"type": "number", "default": 96, "description": "Voxels per world unit for the coarse blockout (8 to 512)."},
                    "smooth": {"type": "integer", "default": 1, "minimum": 0, "maximum": 4, "description": "Smoothing passes after building."},
                    "mirror_x": {"type": "boolean", "default": false, "description": "Mirror the image blockout across X = 0."},
                    "depth_scale": {"type": "number", "default": 0.45, "description": "Full thickness at depth 1 as a fraction of the largest image side."},
                    "name": {"type": "string", "description": "New document or subtool name (default: preset name or 'blockout')."},
                    "path": {"type": "string", "description": "Optional .gouge path for a new document created by this call."}
                }
            }
        },
        {
            "name": "list_blockout_presets",
            "description": "List the built-in blockout prompt presets (name and example prompt) and the optional hosted provider contract.",
            "inputSchema": {"type": "object", "properties": {}}
        }
    ]);
    let v14 = json!([
        {
            "name": "add_curve",
            "description": "Add a surface spline curve on the active subtool. `points` is an array of [x, y, z] control points (or the text form \"x,y,z;x,y,z\"). Each point has automatic Catmull-Rom tangents until handles are set with edit_curve. The curve stores brush settings for sculpting along it. Pass `apply: true` to sculpt along the new curve at once (one undo step). With dynamic topology on, a fine brush radius refines the active level before the stroke. Returns the curve summary and, with apply, the stroke statistics.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "points": {"type": "array", "items": {"type": "number"}, "description": "Control points, 2 to 64: either [[x, y, z], ...] or the string \"x,y,z;x,y,z\"."},
                    "closed": {"type": "boolean", "default": false, "description": "Close the curve: the last point joins the first."},
                    "brush": {"type": "string", "enum": brush_enum, "default": "draw", "description": "Brush used to sculpt along the curve."},
                    "radius": {"type": "number", "default": 0.1, "description": "Brush radius in world units."},
                    "strength": {"type": "number", "minimum": -1, "maximum": 1, "default": 0.5},
                    "falloff": {"type": "string", "enum": falloff_enum, "default": "smooth"},
                    "spacing": {"type": "number", "minimum": 0.02, "maximum": 1, "default": 0.25},
                    "samples": {"type": "integer", "minimum": 1, "maximum": 64, "default": 12, "description": "Samples along each segment between two control points."},
                    "name": {"type": "string", "description": "Curve name (default 'curve N')."},
                    "apply": {"type": "boolean", "default": false, "description": "Sculpt along the new curve at once."}
                },
                "required": ["points"]
            }
        },
        {
            "name": "edit_curve",
            "description": "Edit curve `index`: move a control point (`point` + `pos`), change its tangent handles (`in_handle`, `out_handle`, relative to the point position; [0,0,0] restores the automatic tangent), insert a point (`add_point`: [index, [x, y, z]]), remove a point (`remove_point`), open or close the curve, or change its name, brush, radius, strength, falloff, spacing and samples. Undoable. Returns the updated curve summary.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "index": {"type": "integer", "minimum": 0},
                    "point": {"type": "integer", "minimum": 0, "description": "Control point index for pos, in_handle and out_handle."},
                    "pos": {"type": "array", "items": {"type": "number"}, "description": "New position of the point [x, y, z]."},
                    "in_handle": {"type": "array", "items": {"type": "number"}, "description": "In-handle [dx, dy, dz] relative to the point position."},
                    "out_handle": {"type": "array", "items": {"type": "number"}, "description": "Out-handle [dx, dy, dz] relative to the point position."},
                    "add_point": {"type": "array", "description": "[index, [x, y, z]]: insert a control point before index (append when index is past the end)."},
                    "remove_point": {"type": "integer", "minimum": 0, "description": "Remove the control point at this index (at least two points must remain)."},
                    "closed": {"type": "boolean"},
                    "name": {"type": "string"},
                    "brush": {"type": "string", "enum": brush_enum},
                    "radius": {"type": "number"},
                    "strength": {"type": "number", "minimum": -1, "maximum": 1},
                    "falloff": {"type": "string", "enum": falloff_enum},
                    "spacing": {"type": "number", "minimum": 0.02, "maximum": 1},
                    "samples": {"type": "integer", "minimum": 1, "maximum": 64}
                },
                "required": ["index"]
            }
        },
        {
            "name": "apply_curve",
            "description": "Sculpt along curve `index`: sample the spline, snap every sample to the surface and apply the curve's brush along the whole path as one undo step (with the document symmetry). With dynamic topology on, the active level refines in place first when the brush radius is finer than the voxel grid; the stroke statistics report `dyn_topo_steps` and `dyn_topo_res`. Returns the curve summary and stroke statistics.",
            "inputSchema": {
                "type": "object",
                "properties": {"index": {"type": "integer", "minimum": 0}},
                "required": ["index"]
            }
        },
        {
            "name": "list_curves",
            "description": "List the surface curves of the active subtool with index, name, points, closed, brush, radius, strength, falloff, spacing, samples, sampled point count and length.",
            "inputSchema": {"type": "object", "properties": {}}
        },
        {
            "name": "remove_curve",
            "description": "Remove curve `index` from the active subtool. Undoable.",
            "inputSchema": {
                "type": "object",
                "properties": {"index": {"type": "integer", "minimum": 0}},
                "required": ["index"]
            }
        },
        {
            "name": "set_dynamic_topology",
            "description": "Show or change dynamic topology. When enabled, a stroke whose brush radius covers fewer than `min_radius_voxels` voxels refines the active level in place (twice the resolution per step, up to `max_steps` steps and `max_res`) before the first dab. Sculpt layers of the active level are kept (their deltas are resampled); higher multires levels are removed like a remesh. Undo restores the coarser level and its layers. Returns the settings, the active resolution and level.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "enabled": {"type": "boolean", "description": "Turn dynamic topology on or off (default: unchanged)."},
                    "min_radius_voxels": {"type": "number", "minimum": 1.5, "maximum": 32, "default": 4, "description": "Voxels required across the brush radius: a finer stroke refines."},
                    "max_res": {"type": "number", "minimum": 16, "maximum": 8192, "default": 1024, "description": "Highest resolution a stroke may refine to, in voxels per world unit."},
                    "max_steps": {"type": "integer", "minimum": 1, "maximum": 4, "default": 3, "description": "Largest number of refinement steps (each doubles the resolution) per stroke."}
                }
            }
        },
        {
            "name": "refine_topology",
            "description": "Refine the active level in place once: resample the evaluated field to twice the resolution and resample the deltas of the sculpt layers on that level, so layers stay editable. Higher multires levels are removed. Undoable. Returns the previous and new resolution.",
            "inputSchema": {"type": "object", "properties": {}}
        },
        {
            "name": "export_mask_map",
            "description": "Export the painted protection mask through the saved UV layout as an 8-bit greyscale PNG `mask.png` in `out` (255 = fully masked, 0 = free). Needs a current UV layout (call unwrap_uv first). Deterministic. Returns the file path, resolution, byte size, masked cell count and time.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "out": {"type": "string", "description": "Output directory for mask.png (created when missing)."},
                    "res": {"type": "integer", "minimum": 16, "maximum": 4096, "default": 1024, "description": "Square PNG size in pixels."}
                },
                "required": ["out"]
            }
        },
        {
            "name": "import_mask_map",
            "description": "Import a painted mask PNG (8-bit grey or RGB; RGB uses the red channel; 255 = fully masked, 0 = free) through the saved UV layout into the protection mask of the active level. Each texel sets the grid cell nearest to its surface point. One undo step. Needs a current UV layout. Returns the cell count, protected cell count and mask block count.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "png": {"type": "string", "description": "Path to the mask PNG."}
                },
                "required": ["png"]
            }
        }
    ]);
    let v15 = json!([
        {
            "name": "add_deformer",
            "description": "Add a non-destructive deformer to the active subtool: bend, twist, taper or squash along axis x, y or z with strength -1 to 1. Deformers stay editable, apply to the extracted mesh (viewport, exports and renders) and are saved in `.gouge` format v9. Undoable.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "kind": {"type": "string", "enum": ["bend", "twist", "taper", "squash"], "description": "Deformer kind."},
                    "axis": {"type": "string", "enum": ["x", "y", "z"], "default": "y", "description": "Main axis of the deformer."},
                    "strength": {"type": "number", "minimum": -1, "maximum": 1, "description": "Deformer strength (-1 to 1; 0 is the identity)."}
                },
                "required": ["kind", "strength"]
            }
        },
        {
            "name": "set_deformer",
            "description": "Change the kind, axis or strength of deformer `index` on the active subtool. Undoable.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "index": {"type": "integer", "minimum": 0},
                    "kind": {"type": "string", "enum": ["bend", "twist", "taper", "squash"]},
                    "axis": {"type": "string", "enum": ["x", "y", "z"]},
                    "strength": {"type": "number", "minimum": -1, "maximum": 1}
                },
                "required": ["index"]
            }
        },
        {
            "name": "remove_deformer",
            "description": "Remove deformer `index` from the active subtool. Undoable.",
            "inputSchema": {
                "type": "object",
                "properties": {"index": {"type": "integer", "minimum": 0}},
                "required": ["index"]
            }
        },
        {
            "name": "list_deformers",
            "description": "List the deformers of the active subtool in order.",
            "inputSchema": {"type": "object", "properties": {}}
        },
        {
            "name": "bake_deformers",
            "description": "Bake the deformer list into the subtool: the active level and every higher multires level are resampled at the inverse-mapped grid points on their own grids, sculpt layer deltas are resampled the same way, the deformers are cleared and all higher multires levels are kept. Reports levels_baked, higher_levels_kept and layers_resampled. Undoable in one step.",
            "inputSchema": {"type": "object", "properties": {}}
        },
        {
            "name": "extract_shell",
            "description": "Create a new shell subtool from a masked or painted region of the active level: the selected cells keep the original outer surface and get a back surface `thickness` world units below it, with `smooth` Laplacian passes at the region border. With `copy` (default true) the shell also carries the protection mask, polypaint colour, polygroups and the active level's sculpt layers of the source. The new subtool becomes active. Undoable.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "thickness": {"type": "number", "minimum": 0.005, "maximum": 0.5, "default": 0.05, "description": "Shell thickness in world units (1 unit = 100 mm)."},
                    "smooth": {"type": "integer", "minimum": 0, "maximum": 4, "default": 1, "description": "Laplacian smoothing passes on the new shell."},
                    "source": {"type": "string", "enum": ["mask", "paint", "any"], "default": "mask", "description": "Region source: protection mask, polypaint, or either."},
                    "copy": {"type": "boolean", "default": true, "description": "Copy mask, colour, polygroups and active-level sculpt layers onto the shell."}
                }
            }
        },
        {
            "name": "thickness_check",
            "description": "Check thickness and cavity on the active level: samples surface cells, casts `rays` rays per cell (one along the inward normal plus rays on a cone of `cone_deg` around it), marches each up to `min_thickness` and takes the minimum as the thickness, then reports thin cells, concave cavity cells, void cells (solid again behind an air gap after the first exit), measured thickness and connected thin regions. Pass `mark: true` to paint the thin cells into the protection mask as one undo step.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "min_thickness": {"type": "number", "minimum": 0.005, "maximum": 0.5, "default": 0.04, "description": "Minimum thickness in world units."},
                    "cavity_threshold": {"type": "number", "minimum": 0, "maximum": 100, "default": 1.0, "description": "Concave curvature threshold in inverse world units."},
                    "max_regions": {"type": "integer", "minimum": 1, "maximum": 256, "default": 16, "description": "Largest thin regions listed."},
                    "rays": {"type": "integer", "minimum": 1, "maximum": 9, "default": 5, "description": "Rays per surface cell: 1 normal ray plus rays - 1 on the cone."},
                    "cone_deg": {"type": "number", "minimum": 0, "maximum": 60, "default": 30, "description": "Half-angle of the ray cone in degrees (0 = normal ray only)."},
                    "mark": {"type": "boolean", "default": false, "description": "Mask the thin surface cells."}
                }
            }
        }
    ]);
    let v17 = json!([
        {
            "name": "lasso_select",
            "description": "Lasso select on the active level, or run a selection helper. `points` is a closed world-space loop (array of [x,y,z] or a \"x,y,z;...\" string); the loop is fitted to a plane (Newell normal) and every surface-band cell whose projected position is inside the polygon is selected. `mode` is replace, add or subtract; `feather` (world units, 0 = hard edge) ramps the weight from the polygon edge inward. Instead of a lasso, pass `all: true` (select the whole surface), `clear: true` (clear the selection), `to_mask: true` (copy selection to the protection mask) or `from_mask: true` (copy the mask to the selection). Undoable; returns the operation stats, the selection summary and undo_depth.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "points": {"description": "Closed lasso loop: array of [x,y,z] points or a \"x,y,z;...\" string (at least three points).", "oneOf": [{"type": "array", "items": {"type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3}}, {"type": "string"}]},
                    "mode": {"type": "string", "enum": ["replace", "add", "subtract"], "default": "replace"},
                    "feather": {"type": "number", "minimum": 0, "default": 0, "description": "Soft edge ramp width in world units from the lasso edge inward (0 = hard edge)."},
                    "all": {"type": "boolean", "default": false, "description": "Select every surface-band cell instead of using points."},
                    "clear": {"type": "boolean", "default": false, "description": "Clear the selection instead of using points."},
                    "to_mask": {"type": "boolean", "default": false, "description": "Copy the selection into the protection mask."},
                    "from_mask": {"type": "boolean", "default": false, "description": "Copy the protection mask into the selection."}
                }
            }
        },
        {
            "name": "selection_info",
            "description": "Report the lasso selection of the active level: selected cells, full-weight cells, surface-band cells and selection blocks.",
            "inputSchema": {"type": "object", "properties": {}}
        },
        {
            "name": "paint_seams",
            "description": "Paint manual seams along a world-space stroke: every mesh edge of the active level whose two endpoints lie within `radius` of the polyline becomes a seam segment (saved in `.gouge` format v10, undoable). Unwrap uses painted seams as cut edges; rendering can overlay them.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "points": {"description": "Stroke polyline: array of [x,y,z] points or a \"x,y,z;...\" string.", "oneOf": [{"type": "array", "items": {"type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3}}, {"type": "string"}]},
                    "radius": {"type": "number", "minimum": 0.001, "maximum": 2, "default": 0.05, "description": "Pick radius in world units around the stroke."}
                },
                "required": ["points"]
            }
        },
        {
            "name": "clear_seams",
            "description": "Remove every painted seam of the active subtool. Undoable.",
            "inputSchema": {"type": "object", "properties": {}}
        },
        {
            "name": "seams_info",
            "description": "Report the painted seams of the active subtool: segment count, total length and the world-space segments.",
            "inputSchema": {"type": "object", "properties": {}}
        },
        {
            "name": "uv_sets",
            "description": "List the UV sets of the active subtool: count, active index and per-set islands, triangles, coverage, distortion and texel density.",
            "inputSchema": {"type": "object", "properties": {}}
        },
        {
            "name": "activate_uv_set",
            "description": "Make UV set `index` the active set (the set that export and baking use by default). Undoable.",
            "inputSchema": {
                "type": "object",
                "properties": {"index": {"type": "integer", "minimum": 0, "description": "UV set index."}},
                "required": ["index"]
            }
        },
        {
            "name": "remove_uv_set",
            "description": "Remove UV set `index` from the active subtool. Undoable.",
            "inputSchema": {
                "type": "object",
                "properties": {"index": {"type": "integer", "minimum": 0, "description": "UV set index."}},
                "required": ["index"]
            }
        },
        {
            "name": "render_turntable",
            "description": "Render a turntable of the active mesh into `out`: a PNG sequence `turntable_000.png`, ... (frame count `frames`, 360 degrees around `axis`, `frames` steps), an animated looping lossless `turntable.gif` at `fps` and a lossless animated `turntable.webp`. `res` (or `resolution`) sets the square size, `width`/`height` override it. `view` supports clay, painted, mask, polygroup and select. Lossy WebP (VP8) is optional and never replaces the lossless file: `webp_lossy: true` also writes `turntable_lossy.webp` at `webp_quality` (50 to 95) or `webp_preset` (`small` 50, `web` 75, `quality` 90); `webp_report: true` encodes GIF, lossless WebP and lossy WebP at all three presets in one run (`turntable_lossy_small.webp`, `turntable_lossy_web.webp`, `turntable_lossy_quality.webp`) and returns their bytes next to the GIF and lossless bytes. Deterministic and headless.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "out": {"type": "string", "description": "Output directory (created when missing)."},
                    "frames": {"type": "integer", "minimum": 1, "maximum": 720, "default": 24},
                    "axis": {"type": "string", "enum": ["x", "y", "z"], "default": "y", "description": "Rotation axis through the mesh centre."},
                    "res": {"type": "integer", "minimum": 64, "maximum": 2048, "default": 512, "description": "Square output size in pixels."},
                    "width": {"type": "integer", "minimum": 64, "maximum": 2048, "description": "Override output width in pixels."},
                    "height": {"type": "integer", "minimum": 64, "maximum": 2048, "description": "Override output height in pixels."},
                    "fps": {"type": "number", "minimum": 1, "maximum": 60, "default": 25, "description": "GIF frame rate."},
                    "start_deg": {"type": "number", "default": 0, "description": "Rotation angle of frame 0 in degrees."},
                    "material": {"type": "string", "enum": ["clay", "stone", "terracotta", "graphite"], "default": "clay"},
                    "view": {"type": "string", "enum": ["clay", "painted", "mask", "polygroup", "select"], "default": "clay"},
                    "supersample": {"type": "integer", "minimum": 1, "maximum": 3, "default": 1},
                    "floor": {"type": "boolean", "default": true},
                    "path": {"type": "string", "enum": ["spin", "orbit"], "default": "spin", "description": "`spin` rotates the mesh around `axis` with a fixed camera (v1.7.0); `orbit` moves the camera around the mesh from start_deg to end_deg at a fixed elevation_deg and radius."},
                    "end_deg": {"type": "number", "default": 360, "description": "Orbit path: camera azimuth of the last frame in degrees (default start_deg + 360)."},
                    "elevation_deg": {"type": "number", "minimum": -89, "maximum": 89, "default": 15, "description": "Orbit path: camera elevation above the horizon in degrees."},
                    "radius": {"type": "number", "minimum": 0, "description": "Orbit path: camera distance from the mesh centre in world units (default: the fitted camera distance)."},
                    "gif_palette": {"type": "string", "enum": ["global", "frame"], "default": "global", "description": "GIF palette: one global 256-colour palette for all frames, or one palette per frame (local colour table)."},
                    "webp_lossy": {"type": "boolean", "default": false, "description": "Also write an animated lossy (VP8) WebP next to the lossless one as turntable_lossy.webp. Lossless WebP stays the default."},
                    "webp_quality": {"type": "integer", "minimum": 50, "maximum": 95, "description": "Lossy WebP quality, 50 to 95 (default 75, or the preset value when webp_preset is given)."},
                    "webp_preset": {"type": "string", "enum": ["small", "web", "quality"], "description": "Lossy WebP quality preset: small (50), web (75) or quality (90)."},
                    "webp_report": {"type": "boolean", "default": false, "description": "Encode GIF, lossless WebP and lossy WebP at the Small, Web and Quality presets in one run and return the bytes of each (plus ratios to GIF and to lossless)."}
                },
                "required": ["out"]
            }
        },
        {
            "name": "pick_seam_edge",
            "description": "Pick one mesh edge of the active level as a seam by ray casting and (by default) add it to the painted seams. Pass `origin` and `direction` (arrays of 3 numbers) for a world-space ray, or `view` (front/back/left/right/top/bottom) with `u` and `v` (0..1) for an orthographic view ray. The clicked triangle's edge nearest to the hit point is chosen and returned with its endpoints, midpoint and length. Undoable.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "origin": {"type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3, "description": "World-space ray origin."},
                    "direction": {"type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3, "description": "World-space ray direction (need not be normalised)."},
                    "view": {"type": "string", "enum": ["front", "back", "left", "right", "top", "bottom"], "description": "Orthographic view to pick in (alternative to origin and direction)."},
                    "u": {"type": "number", "minimum": 0, "maximum": 1, "default": 0.5},
                    "v": {"type": "number", "minimum": 0, "maximum": 1, "default": 0.5},
                    "add": {"type": "boolean", "default": true, "description": "Add the picked edge to the painted seams (false only reports it)."}
                }
            }
        },
        {
            "name": "list_uv_islands",
            "description": "List the UV islands of a UV set (default: the active set): triangle count, UDIM tile, bounding box, UV area, world area, angle distortion and texel density, plus the tiles used and the active tile.",
            "inputSchema": {"type": "object", "properties": {"uv_set": {"type": "integer", "minimum": 0, "description": "UV set index (default: the active set)."}}}
        },
        {
            "name": "edit_island",
            "description": "Edit one UV island of the active UV set as one undo step: `move` (du, dv in UV units), `rotate` (deg counter-clockwise around the island centre) or `scale` (factor around the centre). `snap` > 0 is a UV grid step: after the edit the island is translated so its bounding-box minimum lands on that grid, then UVs are clamped to the tile. Returns the bounding box before and after and the new coverage.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "island": {"type": "integer", "minimum": 0},
                    "edit": {"type": "string", "enum": ["move", "rotate", "scale"]},
                    "du": {"type": "number", "default": 0},
                    "dv": {"type": "number", "default": 0},
                    "deg": {"type": "number", "default": 0},
                    "factor": {"type": "number", "minimum": 0.01, "maximum": 1000, "default": 1},
                    "snap": {"type": "number", "minimum": 0, "default": 0, "description": "UV snapping grid step (0 disables snapping)."}
                },
                "required": ["island", "edit"]
            }
        },
        {
            "name": "pack_uv",
            "description": "Repack the UV islands of the active UV set. `margin_px` is the spacing between islands in atlas pixels and `rotate_to_fit` aligns each island to its minimum-area rectangle and turns tall islands sideways before shelf packing. By default (`strong: false`) each single-tile island is packed inside its own UDIM tile and islands that already span tiles are left unchanged; with `cross_tile: true` all islands are packed across the whole used tile grid so islands may span tile borders. With `strong: true` the strong cross-tile packer runs instead: it tries several placement orders and scales, targets `tiles` UDIM tiles (0 = the tiles the layout already uses, or 2, 4 or 8 = 2 x 1, 2 x 2, 4 x 2 tiles) and chooses the candidate with the lowest `cost` = weights.fill * (1 - fill_ratio) + weights.distortion * distortion + weights.seam * seam_ratio (default weights 1.0, 0.5, 0.25), where distortion is the layout's mean angle/area distortion and seam is the island boundary length on the outer or internal tile borders. Returns the tiles, island count, fill ratio (mean covered fraction of each used tile), the cross_tile flag, coverage, the packer name and the winning cost. Undoable.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "margin_px": {"type": "number", "minimum": 0, "maximum": 32, "default": 2},
                    "rotate_to_fit": {"type": "boolean", "default": true},
                    "cross_tile": {"type": "boolean", "default": false, "description": "Pack across the whole used tile grid (islands may span tile borders, never crossing the outer grid border or each other)."},
                    "strong": {"type": "boolean", "default": false, "description": "Use the strong cross-tile packer (cost on fill, distortion and seam length; best of several strategies) instead of the v1.9 shelf packer."},
                    "tiles": {"type": "integer", "enum": [0, 2, 4, 8], "default": 0, "description": "Strong packer only: target tiles, 0 = the tiles the layout already uses, or 2, 4, 8 UDIM tiles (2 x 1, 2 x 2, 4 x 2)."},
                    "weights": {"type": "object", "description": "Strong packer cost weights.", "properties": {"fill": {"type": "number", "minimum": 0, "default": 1.0}, "distortion": {"type": "number", "minimum": 0, "default": 0.5}, "seam": {"type": "number", "minimum": 0, "default": 0.25}}}
                }
            }
        },
        {
            "name": "set_island_tile",
            "description": "Move one UV island of the active UV set into a UDIM tile (`udim` 1001 to 1100). UVs stay local to the tile; baking and OBJ export honour the tile. Undoable.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "island": {"type": "integer", "minimum": 0},
                    "udim": {"type": "integer", "minimum": 1001, "maximum": 1100}
                },
                "required": ["island", "udim"]
            }
        },
        {
            "name": "activate_uv_tile",
            "description": "Select the active UDIM tile of the active UV set (`udim` 1001 to 1100). Undoable.",
            "inputSchema": {
                "type": "object",
                "properties": {"udim": {"type": "integer", "minimum": 1001, "maximum": 1100}},
                "required": ["udim"]
            }
        }
    ]);
    let v19 = json!([
        {
            "name": "merge_uv_islands",
            "description": "Merge two UV islands of the active UV set that share a 3D mesh edge (a seam cut) into one chart: the two edges are lined up with a similarity transform (rotation, uniform scale, translation), the second chart's UVs are re-fitted and both become one island. Reduces the island count by one (the UV panel shows the count against the 448 limit). After the merge the merged chart is automatically re-solved with the LSCM unflattener (`auto_resolve`, default true) and the result reports per-island and total angle and area distortion before and after; set `auto_resolve: false` to skip it. Returns the island counts before and after, merged island index, triangles merged, UV scale and rotation, plus the resolve report. Undoable and saved with the document.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "island_a": {"type": "integer", "minimum": 0},
                    "island_b": {"type": "integer", "minimum": 0},
                    "auto_resolve": {"type": "boolean", "default": true, "description": "Re-solve the merged chart and report before/after distortion (default true)."}
                },
                "required": ["island_a", "island_b"]
            }
        },
        {
            "name": "stitch_uv_edges",
            "description": "Stitch two selected edges across two UV islands of the active UV set (hand stitching): `edge_a` and `edge_b` are picked edges given as [triangle, slot] or \"triangle:slot\" (slot 0 = v0-v1, 1 = v1-v2, 2 = v2-v0). The second chart is moved by a similarity transform so its edge lands on the first edge, and both charts become one island. After the stitch the merged chart is automatically re-solved with the LSCM unflattener (`auto_resolve`, default true) and the result reports per-island and total angle and area distortion before and after; set `auto_resolve: false` to skip it. Returns the island counts before and after, merged island index, triangles merged, whether the pair is the same 3D mesh edge, UV scale and rotation, plus the resolve report. Undoable and saved.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "auto_resolve": {"type": "boolean", "default": true, "description": "Re-solve the stitched chart and report before/after distortion (default true)."},
                    "edge_a": {"description": "First picked edge: [triangle, slot] or \"triangle:slot\".", "oneOf": [{"type": "array", "items": {"type": "integer", "minimum": 0}, "minItems": 2, "maxItems": 2}, {"type": "string"}]},
                    "edge_b": {"description": "Second picked edge from another island: [triangle, slot] or \"triangle:slot\".", "oneOf": [{"type": "array", "items": {"type": "integer", "minimum": 0}, "minItems": 2, "maxItems": 2}, {"type": "string"}]}
                },
                "required": ["edge_a", "edge_b"]
            }
        },
        {
            "name": "paint_margin",
            "description": "Paint (or erase with `erase: true`) the per-vertex bake margin of the active subtool: every low-mesh vertex within `radius` of any brush point is blended toward `value` (or cleared to unpainted on erase) with a quadratic falloff. Vertices stay in -0.5..0.5 world units; `fallback` is the margin unpainted vertices use and is also stored with the bake. The margins are honoured by the offset-shell and cage-mesh cage bakes and are saved in format v12. Undoable.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "points": {"description": "Brush points: array of [x,y,z] or a \"x,y,z;...\" string.", "oneOf": [{"type": "array", "items": {"type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3}}, {"type": "string"}]},
                    "radius": {"type": "number", "minimum": 0.001, "maximum": 2, "default": 0.1},
                    "value": {"type": "number", "minimum": -0.5, "maximum": 0.5, "default": 0},
                    "erase": {"type": "boolean", "default": false, "description": "Erase painted margins inside the brush instead of painting."},
                    "fallback": {"type": "number", "minimum": -0.5, "maximum": 0.5, "default": 0, "description": "Fallback margin used by unpainted vertices."}
                },
                "required": ["points"]
            }
        },
        {
            "name": "clear_margin",
            "description": "Remove every painted per-vertex bake margin of the active subtool (all vertices fall back to the default margin). Undoable.",
            "inputSchema": {"type": "object", "properties": {}}
        },
        {
            "name": "margin_info",
            "description": "Report the painted per-vertex bake margins of the active subtool: painted and unpainted vertex counts, fallback margin, painted range and mean.",
            "inputSchema": {"type": "object", "properties": {"fallback": {"type": "number", "minimum": -0.5, "maximum": 0.5, "default": 0}}}
        },
        {
            "name": "cage_push",
            "description": "Push the editable cage mesh of the active subtool along the low vertex normals around `points` (quadratic falloff inside `radius`, `delta` world units; negative pushes inward). The first edit starts from the automatic offset shell (envelope + painted/fallback margins). Undoable and saved in format v12; use it for the `mesh` cage mode.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "points": {"description": "Brush points: array of [x,y,z] or a \"x,y,z;...\" string.", "oneOf": [{"type": "array", "items": {"type": "array", "items": {"type": "number"}, "minItems": 3, "maxItems": 3}}, {"type": "string"}]},
                    "radius": {"type": "number", "minimum": 0.001, "maximum": 2, "default": 0.1},
                    "delta": {"type": "number", "default": 0.02},
                    "envelope": {"type": "number", "minimum": 0, "maximum": 2, "default": 0.05},
                    "fallback_margin": {"type": "number", "minimum": -0.5, "maximum": 0.5, "default": 0}
                },
                "required": ["points"]
            }
        },
        {
            "name": "cage_smooth",
            "description": "Laplacian smooth the editable cage mesh of the active subtool over the low mesh adjacency: `iterations` passes moving each cage vertex toward the mean of its edge neighbours by `factor` (0 to 1). Undoable.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "iterations": {"type": "integer", "minimum": 1, "maximum": 64, "default": 1},
                    "factor": {"type": "number", "minimum": 0, "maximum": 1, "default": 0.5},
                    "envelope": {"type": "number", "minimum": 0, "maximum": 2, "default": 0.05},
                    "fallback_margin": {"type": "number", "minimum": -0.5, "maximum": 0.5, "default": 0}
                }
            }
        },
        {
            "name": "cage_inflate",
            "description": "Inflate (positive `delta`) or deflate (negative `delta`) the editable cage mesh of the active subtool along the low vertex normals. Undoable and saved in format v12.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "delta": {"type": "number", "default": 0.02},
                    "envelope": {"type": "number", "minimum": 0, "maximum": 2, "default": 0.05},
                    "fallback_margin": {"type": "number", "minimum": -0.5, "maximum": 0.5, "default": 0}
                },
                "required": ["delta"]
            }
        },
        {
            "name": "cage_reset",
            "description": "Reset the editable cage mesh of the active subtool to the automatic offset shell (clears the stored cage mesh). Undoable.",
            "inputSchema": {"type": "object", "properties": {}}
        },
        {
            "name": "cage_info",
            "description": "Report the editable cage mesh state of the active subtool: enabled (edited cage stored) and stored vertex count.",
            "inputSchema": {"type": "object", "properties": {}}
        }
    ]);
    if let (Some(a), Some(b)) = (tools.as_array_mut(), more.as_array()) {
        a.extend(b.iter().cloned());
    }
    if let Some(a) = tools.as_array_mut() {
        if let Some(c) = v14.as_array() {
            a.extend(c.iter().cloned());
        }
        if let Some(c) = v15.as_array() {
            a.extend(c.iter().cloned());
        }
        if let Some(c) = v17.as_array() {
            a.extend(c.iter().cloned());
        }
        if let Some(c) = v19.as_array() {
            a.extend(c.iter().cloned());
        }
    }
    tools
}

/// Result of one tool call: Ok(text) or Err(message).
type ToolResult = Result<Value, String>;

/// MCP server state: one active document.
pub struct Server {
    doc: Option<SculptDoc>,
    path: Option<PathBuf>,
}

impl Default for Server {
    fn default() -> Self {
        Self::new()
    }
}

impl Server {
    pub fn new() -> Self {
        Self {
            doc: None,
            path: None,
        }
    }

    fn doc(&mut self) -> Result<&mut SculptDoc, String> {
        self.doc.as_mut().ok_or_else(|| {
            "No document is open. Call create_document or open_document first.".to_owned()
        })
    }

    fn autosave(&self) -> Result<(), String> {
        if let (Some(doc), Some(path)) = (&self.doc, &self.path) {
            save_doc(doc, path)?;
        }
        Ok(())
    }

    fn info_value(&mut self) -> Result<Value, String> {
        let doc = self.doc.as_mut().ok_or_else(|| {
            "No document is open. Call create_document or open_document first.".to_owned()
        })?;
        let mesh = gouge_mesh::extract_doc_mesh(doc, false);
        let stats = doc.volume.stats();
        let subtools = doc.subtools_info();
        let groups = doc.groups_info();
        let paint = doc.color_info();
        let bounds = mesh
            .bounds()
            .map(|(lo, hi)| json!({"min": lo, "max": hi}))
            .unwrap_or(Value::Null);
        Ok(json!({
            "name": doc.name,
            "path": self.path.as_ref().map(|p| p.display().to_string()),
            "triangles": mesh.triangle_count(),
            "vertices": mesh.vertex_count(),
            "bounds": bounds,
            "resolution": stats.res,
            "voxel_size": stats.voxel_size,
            "voxel_size_mm": gouge_core::doc::voxel_mm_for_res(stats.res),
            "mm_per_unit": gouge_core::MM_PER_UNIT,
            "format_version": gouge_core::fileio::FORMAT_VERSION,
            "symmetry_x": doc.symmetry_x,
            "symmetry_y": doc.symmetry_y,
            "symmetry_z": doc.symmetry_z,
            "radial": doc.radial_count(),
            "active_level": doc.active_level(),
            "level_count": doc.level_count(),
            "layer_count": doc.layers_info().layers.len(),
            "layers": doc.layers_info(),
            "curve_count": doc.curves().len(),
            "deformers": doc.deformers(),
            "dynamic_topology": doc.dynamic_topology(),
            "active_subtool": doc.active_subtool(),
            "subtools": subtools,
            "groups": groups,
            "paint": paint,
            "undo_depth": doc.undo_depth(),
            "redo_depth": doc.redo_depth(),
            "threads": gouge_core::threads::count(),
            "volume": {
                "active_blocks": stats.active_blocks,
                "solid_blocks": stats.solid_blocks,
                "mask_blocks": stats.mask_blocks,
                "group_blocks": stats.group_blocks,
                "color_blocks": stats.color_blocks,
                "memory_bytes": stats.memory_bytes
            },
            "history_bytes": doc.history_bytes(),
            "history_budget_bytes": doc.history_budget()
        }))
    }

    /// Execute one tool call.
    pub fn call_tool(&mut self, name: &str, args: &Value) -> ToolResult {
        match name {
            "create_document" => {
                let shape = args.get("shape").and_then(Value::as_str).unwrap_or("blob");
                let res = args.get("res").and_then(Value::as_f64).unwrap_or(128.0) as f32;
                let name = args
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("Untitled")
                    .to_owned();
                let volume = build_shape(shape, res)?;
                let mut doc = SculptDoc::new(name, volume);
                doc.symmetry_x = args
                    .get("symmetry_x")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                doc.symmetry_y = args
                    .get("symmetry_y")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                doc.symmetry_z = args
                    .get("symmetry_z")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                doc.radial = args
                    .get("radial")
                    .and_then(Value::as_u64)
                    .map(|v| (v as u32).clamp(1, 32))
                    .unwrap_or(1);
                self.path = args.get("path").and_then(Value::as_str).map(PathBuf::from);
                self.doc = Some(doc);
                self.autosave()?;
                self.info_value()
            }
            "open_document" => {
                let path = req_str(args, "path")?;
                let doc = load_doc(Path::new(&path))?;
                self.doc = Some(doc);
                self.path = Some(PathBuf::from(path));
                self.info_value()
            }
            "save_document" => {
                if let Some(p) = args.get("path").and_then(Value::as_str) {
                    self.path = Some(PathBuf::from(p));
                }
                let path = self.path.clone().ok_or_else(|| {
                    "No path is set. Pass `path` or open a saved document.".to_owned()
                })?;
                let doc = self.doc()?;
                let bytes = save_doc(doc, &path)?;
                Ok(json!({"saved": path.display().to_string(), "bytes": bytes}))
            }
            "apply_stroke" => {
                let params = stroke_params(
                    args,
                    self.doc.as_ref().map(|d| d.symmetry()).unwrap_or_default(),
                )?;
                let points = stroke_points(args)?;
                let stats = self.doc()?.apply_stroke(&params, &points)?;
                self.autosave()?;
                let mut value = serde_json::to_value(&stats).map_err(|e| e.to_string())?;
                value["triangles"] = json!(gouge_mesh::extract_doc_mesh(
                    self.doc.as_ref().unwrap(),
                    false
                )
                .triangle_count());
                value["undo_depth"] = json!(self.doc.as_ref().unwrap().undo_depth());
                Ok(value)
            }
            "apply_stroke_spec" => {
                let spec: StrokeSpec = if let Some(spec) = args.get("spec") {
                    serde_json::from_value(spec.clone())
                        .map_err(|e| format!("invalid stroke spec: {e}"))?
                } else if let Some(path) = args.get("path").and_then(Value::as_str) {
                    let text = std::fs::read_to_string(path)
                        .map_err(|e| format!("cannot read {path}: {e}"))?;
                    serde_json::from_str(&text)
                        .map_err(|e| format!("invalid stroke spec {path}: {e}"))?
                } else {
                    return Err("Pass `spec` or `path`.".to_owned());
                };
                let stats = self.doc()?.apply_spec(&spec)?;
                self.autosave()?;
                let doc = self.doc.as_ref().unwrap();
                Ok(json!({
                    "strokes": stats,
                    "triangles": gouge_mesh::extract_doc_mesh(doc, false).triangle_count(),
                    "undo_depth": doc.undo_depth()
                }))
            }
            "remesh" => {
                let opts = RemeshOptions {
                    res: args.get("res").and_then(Value::as_f64).map(|v| v as f32),
                    voxel_size_mm: args
                        .get("voxel_size_mm")
                        .and_then(Value::as_f64)
                        .map(|v| v as f32),
                    smooth: args.get("smooth").and_then(Value::as_u64).unwrap_or(0) as u32,
                    snap_grid: args
                        .get("snap_grid")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    project: args
                        .get("project")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    fill_holes: args
                        .get("fill_holes")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    hole_limit_blocks: args
                        .get("hole_limit_blocks")
                        .and_then(Value::as_u64)
                        .unwrap_or(0) as usize,
                };
                if opts.res.is_none() && opts.voxel_size_mm.is_none() {
                    return Err("Pass `res` (voxels per unit) or `voxel_size_mm`.".to_owned());
                }
                let stats = self.doc()?.remesh_with(&opts)?;
                self.autosave()?;
                let doc = self.doc.as_ref().unwrap();
                Ok(json!({
                    "remesh": stats,
                    "levels": doc.levels_info(),
                    "history_bytes": doc.history_bytes(),
                    "triangles": gouge_mesh::extract_doc_mesh(doc, false).triangle_count()
                }))
            }
            "subdivide" => {
                let stats = self.doc()?.subdivide()?;
                self.autosave()?;
                let doc = self.doc.as_ref().unwrap();
                Ok(json!({
                    "subdivide": stats,
                    "levels": doc.levels_info()
                }))
            }
            "levels" => {
                let doc = self.doc.as_ref().ok_or_else(|| {
                    "No document is open. Call create_document or open_document first.".to_owned()
                })?;
                Ok(serde_json::to_value(doc.levels_info()).map_err(|e| e.to_string())?)
            }
            "set_level" => {
                let level = args
                    .get("level")
                    .and_then(Value::as_u64)
                    .ok_or_else(|| "`level` (integer) is required".to_owned())?
                    as usize;
                let info = self.doc()?.set_level(level)?;
                self.autosave()?;
                Ok(json!({
                    "levels": info,
                    "triangles": gouge_mesh::extract_doc_mesh(self.doc.as_ref().unwrap(), false)
                        .triangle_count()
                }))
            }
            "delete_higher_levels" => {
                let info = self.doc()?.delete_higher_levels()?;
                self.autosave()?;
                Ok(json!({
                    "levels": info,
                    "undo_depth": self.doc.as_ref().unwrap().undo_depth()
                }))
            }
            "delete_lower_levels" => {
                let info = self.doc()?.delete_lower_levels()?;
                self.autosave()?;
                Ok(json!({
                    "levels": info,
                    "undo_depth": self.doc.as_ref().unwrap().undo_depth(),
                    "triangles": gouge_mesh::extract_doc_mesh(self.doc.as_ref().unwrap(), false)
                        .triangle_count()
                }))
            }
            "layers" => {
                let doc = self.doc()?;
                Ok(serde_json::to_value(doc.layers_info()).map_err(|e| e.to_string())?)
            }
            "add_layer" => {
                let name = args.get("name").and_then(Value::as_str).unwrap_or("");
                let info = self.doc()?.add_layer(name)?;
                self.autosave()?;
                let mut v = serde_json::to_value(info).map_err(|e| e.to_string())?;
                v["undo_depth"] = json!(self.doc.as_ref().unwrap().undo_depth());
                Ok(v)
            }
            "select_layer" => {
                let index = match args.get("layer") {
                    None => return Err("`layer` (integer or null) is required".to_owned()),
                    Some(Value::Null) => None,
                    Some(v) => Some(
                        v.as_u64()
                            .ok_or_else(|| "`layer` must be an integer or null".to_owned())?
                            as usize,
                    ),
                };
                let info = self.doc()?.select_layer(index)?;
                self.autosave()?;
                Ok(serde_json::to_value(info).map_err(|e| e.to_string())?)
            }
            "set_layer_strength" => {
                let idx = args
                    .get("layer")
                    .and_then(Value::as_u64)
                    .ok_or_else(|| "`layer` (integer) is required".to_owned())?
                    as usize;
                let strength = args
                    .get("strength")
                    .and_then(Value::as_f64)
                    .ok_or_else(|| "`strength` (number) is required".to_owned())?
                    as f32;
                let info = self.doc()?.set_layer_strength(idx, strength)?;
                self.autosave()?;
                let mut v = serde_json::to_value(info).map_err(|e| e.to_string())?;
                v["undo_depth"] = json!(self.doc.as_ref().unwrap().undo_depth());
                Ok(v)
            }
            "set_layer_muted" => {
                let idx = args
                    .get("layer")
                    .and_then(Value::as_u64)
                    .ok_or_else(|| "`layer` (integer) is required".to_owned())?
                    as usize;
                let muted = args
                    .get("muted")
                    .and_then(Value::as_bool)
                    .ok_or_else(|| "`muted` (boolean) is required".to_owned())?;
                let info = self.doc()?.set_layer_muted(idx, muted)?;
                self.autosave()?;
                let mut v = serde_json::to_value(info).map_err(|e| e.to_string())?;
                v["undo_depth"] = json!(self.doc.as_ref().unwrap().undo_depth());
                Ok(v)
            }
            "remove_layer" => {
                let idx = args
                    .get("layer")
                    .and_then(Value::as_u64)
                    .ok_or_else(|| "`layer` (integer) is required".to_owned())?
                    as usize;
                let info = self.doc()?.remove_layer(idx)?;
                self.autosave()?;
                let mut v = serde_json::to_value(info).map_err(|e| e.to_string())?;
                v["undo_depth"] = json!(self.doc.as_ref().unwrap().undo_depth());
                Ok(v)
            }
            "bake_layer" => {
                let idx = args
                    .get("layer")
                    .and_then(Value::as_u64)
                    .ok_or_else(|| "`layer` (integer) is required".to_owned())?
                    as usize;
                let info = self.doc()?.bake_layer(idx)?;
                self.autosave()?;
                let mut v = serde_json::to_value(info).map_err(|e| e.to_string())?;
                v["undo_depth"] = json!(self.doc.as_ref().unwrap().undo_depth());
                Ok(v)
            }
            "move_layer" => {
                let from = args
                    .get("from")
                    .and_then(Value::as_u64)
                    .ok_or_else(|| "`from` (integer) is required".to_owned())?
                    as usize;
                let to = args
                    .get("to")
                    .and_then(Value::as_u64)
                    .ok_or_else(|| "`to` (integer) is required".to_owned())?
                    as usize;
                let info = self.doc()?.move_layer(from, to)?;
                self.autosave()?;
                let mut v = serde_json::to_value(info).map_err(|e| e.to_string())?;
                v["undo_depth"] = json!(self.doc.as_ref().unwrap().undo_depth());
                Ok(v)
            }
            "unwrap_uv" => {
                if args.get("clear").and_then(Value::as_bool).unwrap_or(false) {
                    self.doc()?.clear_uv_layout()?;
                    self.autosave()?;
                    return Ok(json!({
                        "cleared": true,
                        "has_uv": false,
                        "uv_set_count": 0,
                        "undo_depth": self.doc.as_ref().unwrap().undo_depth()
                    }));
                }
                let opts = UvOptions {
                    angle_deg: arg_f32(args, "angle", 66.0)?,
                    atlas_size: arg_u32(args, "atlas", 1024)?,
                    padding_px: arg_f32(args, "padding", 2.0)?,
                    iterations: arg_u32(args, "iterations", 4000)?,
                    rotate_to_fit: args
                        .get("rotate_to_fit")
                        .and_then(Value::as_bool)
                        .unwrap_or(true),
                };
                opts.validate()?;
                let use_seams = args.get("seams").and_then(Value::as_bool).unwrap_or(true);
                let add_set = args
                    .get("add_set")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let set = match args.get("set") {
                    None | Some(Value::Null) => None,
                    Some(v) => Some(
                        v.as_u64()
                            .ok_or_else(|| "`set` must be a non-negative integer".to_owned())?
                            as usize,
                    ),
                };
                let mesh = gouge_mesh::extract_doc_mesh(self.doc()?, false);
                if mesh.triangle_count() == 0 {
                    return Err("cannot unwrap: the active level has no surface".to_owned());
                }
                let painted_count = self.doc()?.seams().len();
                let seams: Vec<[[f32; 3]; 2]> = if use_seams {
                    self.doc()?.seams().to_vec()
                } else {
                    Vec::new()
                };
                let layout = gouge_mesh::unwrap_mesh_with_seams(&mesh, &opts, &seams)?;
                let uv_set = {
                    let doc = self.doc()?;
                    if add_set {
                        doc.add_uv_set(layout)?
                    } else if let Some(i) = set {
                        doc.set_uv_layout_at(i, layout)?;
                        i
                    } else {
                        doc.set_uv_layout(layout)?;
                        doc.active_uv_set()
                    }
                };
                self.autosave()?;
                let doc = self.doc.as_ref().unwrap();
                let uv = doc.uv_layout().cloned().unwrap_or_default();
                let mut v = uv_stats_value(&uv);
                v["has_uv"] = json!(true);
                v["uv_set"] = json!(uv_set);
                v["uv_set_count"] = json!(doc.uv_set_count());
                v["painted_seams"] = json!(if use_seams { painted_count } else { 0 });
                v["tiles"] = tiles_value(&uv);
                v["active_tile"] = json!(uv.active_tile);
                v["active_udim"] = json!(gouge_core::uv::udim_label(uv.active_tile));
                v["undo_depth"] = json!(doc.undo_depth());
                Ok(v)
            }
            "uv_info" => {
                let set = match args.get("set") {
                    None | Some(Value::Null) => None,
                    Some(v) => Some(
                        v.as_u64()
                            .ok_or_else(|| "`set` must be a non-negative integer".to_owned())?
                            as usize,
                    ),
                };
                let doc = self.doc()?;
                let count = doc.uv_set_count();
                let active = doc.active_uv_set();
                let sets = doc.uv_sets_info();
                let idx = set.unwrap_or(active);
                match doc.uv_layout_at(idx) {
                    Some(uv_owned) => {
                        let mut uv = uv_owned.clone();
                        let mesh = gouge_mesh::extract_doc_mesh(doc, false);
                        let mut distortion = Value::Null;
                        if uv.matches_mesh(mesh.positions.len(), mesh.triangle_count()) {
                            gouge_mesh::ensure_tri_island(&mesh, &mut uv);
                            distortion =
                                distortion_value(&gouge_mesh::measure_uv_distortion(&mesh, &uv));
                        }
                        let mut v = uv_stats_value(&uv);
                        v["distortion"] = distortion;
                        v["has_uv"] = json!(true);
                        v["uv_set"] = json!(idx);
                        v["uv_set_count"] = json!(count);
                        v["active_uv_set"] = json!(active);
                        v["tiles"] = tiles_value(&uv);
                        v["active_tile"] = json!(uv.active_tile);
                        v["active_udim"] = json!(gouge_core::uv::udim_label(uv.active_tile));
                        v["is_udim"] = json!(uv.is_udim());
                        v["islands"] = islands_value(&uv);
                        v["sets"] = serde_json::to_value(&sets).map_err(|e| e.to_string())?;
                        Ok(v)
                    }
                    None => Ok(json!({
                        "has_uv": false,
                        "uv_set_count": count,
                        "uv_set": idx
                    })),
                }
            }
            "uv_sets" => {
                let doc = self.doc()?;
                Ok(serde_json::to_value(doc.uv_sets_info()).map_err(|e| e.to_string())?)
            }
            "activate_uv_set" => {
                let index = args
                    .get("index")
                    .and_then(Value::as_u64)
                    .ok_or_else(|| "`index` (integer) is required".to_owned())?
                    as usize;
                let (previous, sets, undo_depth) = {
                    let doc = self.doc()?;
                    let previous = doc.activate_uv_set(index)?;
                    (previous, doc.uv_sets_info(), doc.undo_depth())
                };
                self.autosave()?;
                Ok(json!({
                    "previous": previous,
                    "uv_sets": serde_json::to_value(&sets).map_err(|e| e.to_string())?,
                    "undo_depth": undo_depth
                }))
            }
            "remove_uv_set" => {
                let index = args
                    .get("index")
                    .and_then(Value::as_u64)
                    .ok_or_else(|| "`index` (integer) is required".to_owned())?
                    as usize;
                let (sets, undo_depth) = {
                    let doc = self.doc()?;
                    doc.remove_uv_set(index)?;
                    (doc.uv_sets_info(), doc.undo_depth())
                };
                self.autosave()?;
                Ok(json!({
                    "removed": index,
                    "uv_sets": serde_json::to_value(&sets).map_err(|e| e.to_string())?,
                    "undo_depth": undo_depth
                }))
            }
            "lasso_select" => {
                let do_all = args.get("all").and_then(Value::as_bool).unwrap_or(false);
                let do_clear = args.get("clear").and_then(Value::as_bool).unwrap_or(false);
                let do_to_mask = args
                    .get("to_mask")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let do_from_mask = args
                    .get("from_mask")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let helpers = [do_all, do_clear, do_to_mask, do_from_mask]
                    .iter()
                    .filter(|&&b| b)
                    .count();
                if helpers > 1 {
                    return Err(
                        "pass at most one of `all`, `clear`, `to_mask` or `from_mask`".to_owned(),
                    );
                }
                let has_points = args.get("points").map(|v| !v.is_null()).unwrap_or(false);
                if helpers == 0 && !has_points {
                    return Err(
                        "pass `points` (a closed lasso loop) or one of `all`, `clear`, `to_mask`, `from_mask`"
                            .to_owned(),
                    );
                }
                if helpers > 0 && has_points {
                    return Err(
                        "`points` cannot be combined with `all`, `clear`, `to_mask` or `from_mask`"
                            .to_owned(),
                    );
                }
                let (result, undo_depth) = {
                    let doc = self.doc()?;
                    let value = if do_all {
                        json!({"info": doc.select_all()?})
                    } else if do_clear {
                        json!({"info": doc.clear_selection()?})
                    } else if do_to_mask {
                        json!({"mask": doc.selection_to_mask()?})
                    } else if do_from_mask {
                        json!({"mask": doc.mask_to_selection()?})
                    } else {
                        let points = tool_points(args, "points", "points")?;
                        let mode_name = args
                            .get("mode")
                            .and_then(Value::as_str)
                            .unwrap_or("replace");
                        let mode = SelectMode::parse(mode_name).ok_or_else(|| {
                            format!(
                                "unknown select mode '{mode_name}' (expected replace, add or subtract)"
                            )
                        })?;
                        let feather = arg_f32(args, "feather", 0.0)?;
                        json!({"lasso": doc.lasso_select(&points, mode, feather)?})
                    };
                    (value, doc.undo_depth())
                };
                self.autosave()?;
                let info = self.doc.as_ref().unwrap().selection_info();
                let mut v = result;
                v["selection"] = serde_json::to_value(&info).map_err(|e| e.to_string())?;
                v["undo_depth"] = json!(undo_depth);
                Ok(v)
            }
            "selection_info" => {
                let info = self.doc()?.selection_info();
                let has = info.selected_cells > 0;
                Ok(json!({"selection": info, "has_selection": has}))
            }
            "paint_seams" => {
                let radius = arg_f32(args, "radius", 0.05)?;
                if !(0.001..=2.0).contains(&radius) {
                    return Err(format!(
                        "`radius` must be between 0.001 and 2 (got {radius})"
                    ));
                }
                let points = tool_points(args, "points", "points")?;
                let (stats, info, undo_depth) = {
                    let doc = self.doc()?;
                    let snapped: Vec<glam::Vec3> = points
                        .iter()
                        .map(|&p| doc.volume.snap_world(p).unwrap_or(p))
                        .collect();
                    let mesh = gouge_mesh::extract_doc_mesh(doc, false);
                    let segs = gouge_mesh::seam_segments(&mesh, &snapped, radius);
                    let stats = doc.add_seams(&segs)?;
                    (stats, doc.seams_info(), doc.undo_depth())
                };
                self.autosave()?;
                Ok(json!({
                    "seams": stats,
                    "info": info,
                    "undo_depth": undo_depth
                }))
            }
            "clear_seams" => {
                let (stats, undo_depth) = {
                    let doc = self.doc()?;
                    let stats = doc.clear_seams()?;
                    (stats, doc.undo_depth())
                };
                self.autosave()?;
                Ok(json!({"seams": stats, "undo_depth": undo_depth}))
            }
            "seams_info" => {
                let doc = self.doc()?;
                Ok(json!({
                    "seams": doc.seams_info(),
                    "segments": doc.seams()
                }))
            }
            "history" => {
                let doc = self.doc.as_ref().ok_or_else(|| {
                    "No document is open. Call create_document or open_document first.".to_owned()
                })?;
                Ok(json!({
                    "undo_depth": doc.undo_depth(),
                    "redo_depth": doc.redo_depth(),
                    "can_undo": doc.can_undo(),
                    "can_redo": doc.can_redo(),
                    "total_steps": doc.total_steps(),
                    "history_bytes": doc.history_bytes(),
                    "history_budget_bytes": doc.history_budget(),
                    "next_undo": doc.next_undo_label(),
                    "next_redo": doc.next_redo_label()
                }))
            }
            "set_history_budget" => {
                let bytes = args
                    .get("bytes")
                    .and_then(Value::as_u64)
                    .ok_or_else(|| "`bytes` (integer) is required".to_owned())?
                    as usize;
                let doc = self.doc()?;
                doc.set_history_budget(bytes);
                Ok(json!({
                    "history_budget_bytes": doc.history_budget(),
                    "undo_depth": doc.undo_depth(),
                    "history_bytes": doc.history_bytes()
                }))
            }
            "set_symmetry" => {
                let x = args.get("x").and_then(Value::as_bool);
                let y = args.get("y").and_then(Value::as_bool);
                let z = args.get("z").and_then(Value::as_bool);
                let radial = args.get("radial").and_then(Value::as_u64).map(|v| v as u32);
                if x.is_none() && y.is_none() && z.is_none() && radial.is_none() {
                    return Err(
                        "pass at least one of `x`, `y`, `z` (boolean) or `radial` (1 to 32)"
                            .to_owned(),
                    );
                }
                if let Some(r) = radial {
                    if !(1..=32).contains(&r) {
                        return Err(
                            "`radial` must be 1 to 32 (1 turns radial symmetry off)".to_owned()
                        );
                    }
                }
                let doc = self.doc()?;
                if let Some(v) = x {
                    doc.symmetry_x = v;
                }
                if let Some(v) = y {
                    doc.symmetry_y = v;
                }
                if let Some(v) = z {
                    doc.symmetry_z = v;
                }
                if let Some(r) = radial {
                    doc.radial = r;
                }
                let sym = doc.symmetry();
                self.autosave()?;
                Ok(json!({
                    "symmetry_x": sym.x,
                    "symmetry_y": sym.y,
                    "symmetry_z": sym.z,
                    "radial": sym.radial_count()
                }))
            }
            "undo" => {
                let label = self.doc()?.undo();
                self.autosave()?;
                let doc = self.doc.as_ref().unwrap();
                Ok(
                    json!({"undone": label, "can_undo": doc.can_undo(), "can_redo": doc.can_redo(), "undo_depth": doc.undo_depth()}),
                )
            }
            "redo" => {
                let label = self.doc()?.redo();
                self.autosave()?;
                let doc = self.doc.as_ref().unwrap();
                Ok(
                    json!({"redone": label, "can_undo": doc.can_undo(), "can_redo": doc.can_redo(), "undo_depth": doc.undo_depth()}),
                )
            }
            "sculpt_info" => self.info_value(),
            "import_obj" => {
                let path = req_str(args, "path")?;
                let res = args.get("res").and_then(Value::as_f64).unwrap_or(128.0) as f32;
                let mesh = gouge_mesh::load_obj(Path::new(&path))?;
                let volume = gouge_core::voxelize_mesh(&mesh.positions, &mesh.indices, res)?;
                let name = Path::new(&path)
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| "Imported".to_owned());
                self.doc = Some(SculptDoc::new(name, volume));
                self.path = args
                    .get("out_path")
                    .and_then(Value::as_str)
                    .map(PathBuf::from);
                self.autosave()?;
                let mut value = self.info_value()?;
                value["imported_from"] = json!(path);
                Ok(value)
            }
            "export_mesh" => {
                let path = req_str(args, "path")?;
                let normals = args.get("normals").and_then(Value::as_bool).unwrap_or(true);
                let format = match args.get("format").and_then(Value::as_str) {
                    Some(f) => f.to_ascii_lowercase(),
                    None => Path::new(&path)
                        .extension()
                        .map(|e| e.to_string_lossy().to_ascii_lowercase())
                        .unwrap_or_default(),
                };
                let decimate = args
                    .get("decimate")
                    .and_then(Value::as_f64)
                    .map(|v| v as f32);
                let quads = args.get("quads").and_then(Value::as_bool).unwrap_or(false);
                let want_uvs = args.get("uvs").and_then(Value::as_bool).unwrap_or(true);
                let all = args.get("all").and_then(Value::as_bool).unwrap_or(false);
                let mut opts = ExportOptions {
                    normals,
                    decimate,
                    quads,
                    uvs: None,
                };
                let mut uv_warning: Option<String> = None;
                let doc = self.doc()?;
                let mesh = gouge_mesh::extract_doc_mesh(doc, all);
                if format == "obj" && want_uvs {
                    match doc.uv_layout() {
                        Some(uv)
                            if uv.matches_mesh(mesh.positions.len(), mesh.triangle_count()) =>
                        {
                            if quads {
                                uv_warning = Some(
                                    "quad-dominant faces carry no UVs; UVs were not written (set quads to false to export UVs)"
                                        .to_owned(),
                                );
                            } else if decimate.is_some() {
                                uv_warning = Some(
                                    "decimation changes the mesh topology; UVs were not written (omit decimate to export UVs)"
                                        .to_owned(),
                                );
                            } else {
                                opts.uvs = Some(uv.uvs.clone());
                            }
                        }
                        Some(uv) => {
                            uv_warning = Some(format!(
                                "UV layout is out of date for this mesh ({} triangles; layout was built for {}): call unwrap_uv again; exported without UVs",
                                mesh.triangle_count(),
                                uv.triangles
                            ));
                        }
                        None => {}
                    }
                }
                let color = if format == "stl" {
                    if mesh.colors.is_some() {
                        "unsupported"
                    } else {
                        "none"
                    }
                } else if mesh.colors.is_some() {
                    "vertex"
                } else {
                    "none"
                };
                let out = export_with_options(Path::new(&path), &mesh, &format, &opts)?;
                let mut v = json!({
                    "exported": path,
                    "format": format,
                    "bytes": out.bytes,
                    "triangles": out.triangles_after,
                    "vertices": out.vertices,
                    "triangles_before": out.triangles_before,
                    "quads": out.quads,
                    "uvs": out.uvs,
                    "decimate": opts.decimate,
                    "all_subtools": all,
                    "color": color
                });
                if let Some(w) = uv_warning {
                    v["warning"] = json!(w);
                }
                Ok(v)
            }
            "render_viewport" => {
                let path = req_str(args, "path")?;
                let doc = self.doc()?;
                let (mesh, material_slots) = gouge_mesh::extract_doc_mesh_materials(doc);
                let view = args
                    .get("view")
                    .and_then(Value::as_str)
                    .unwrap_or("clay")
                    .to_ascii_lowercase();
                let colors = if view == "select" {
                    Some(gouge_mesh::selection_colors(&doc.volume, &mesh))
                } else {
                    gouge_mesh::view_colors(&mesh, &view)?
                };
                let show_seams = args.get("seams").and_then(Value::as_bool).unwrap_or(false);
                let cage_env = match args.get("cage") {
                    None | Some(Value::Null) => None,
                    Some(v) => {
                        let e = v.as_f64().ok_or_else(|| {
                            "`cage` must be a number (envelope in world units)".to_owned()
                        })? as f32;
                        if !(e.is_finite() && (0.0..=2.0).contains(&e)) {
                            return Err(format!(
                                "`cage` envelope must be between 0 and 2 (got {e})"
                            ));
                        }
                        Some(e)
                    }
                };
                let mut overlay: Vec<LineSeg> = Vec::new();
                if show_seams {
                    for seg in doc.seams() {
                        overlay.push(LineSeg {
                            a: seg[0],
                            b: seg[1],
                            color: [0.24, 0.52, 0.95],
                        });
                    }
                }
                if let Some(env) = cage_env {
                    for seg in gouge_mesh::cage_wire(&mesh, env) {
                        overlay.push(LineSeg {
                            a: seg[0],
                            b: seg[1],
                            color: [1.0, 0.55, 0.15],
                        });
                    }
                }
                let mut settings = RenderSettings {
                    width: args.get("width").and_then(Value::as_u64).unwrap_or(1024) as u32,
                    height: args.get("height").and_then(Value::as_u64).unwrap_or(1024) as u32,
                    supersample: args.get("supersample").and_then(Value::as_u64).unwrap_or(2)
                        as u32,
                    show_floor: args
                        .get("show_floor")
                        .and_then(Value::as_bool)
                        .unwrap_or(true),
                    ..RenderSettings::default()
                };
                if let Some(m) = args.get("material").and_then(Value::as_str) {
                    settings.material =
                        Material::parse(m).ok_or_else(|| format!("unknown material '{m}'"))?;
                }
                if let Some(b) = args.get("preview").and_then(Value::as_bool) {
                    settings.preview = b;
                }
                if let Some(c) = args.get("cavity").and_then(Value::as_f64) {
                    if !(0.0..=1.0).contains(&c) {
                        return Err(format!("`cavity` must be between 0 and 1 (got {c})."));
                    }
                    settings.cavity = c as f32;
                }
                if let Some(c) = args.get("curvature").and_then(Value::as_f64) {
                    if !(0.0..=1.0).contains(&c) {
                        return Err(format!("`curvature` must be between 0 and 1 (got {c})."));
                    }
                    settings.curvature = c as f32;
                }
                let mut camera = Camera::default();
                if let Some(yaw) = args.get("yaw").and_then(Value::as_f64) {
                    camera.yaw = yaw as f32;
                }
                if let Some(pitch) = args.get("pitch").and_then(Value::as_f64) {
                    camera.pitch = pitch as f32;
                }
                if let Some(distance) = args.get("distance").and_then(Value::as_f64) {
                    camera.distance = distance as f32;
                }
                if args.get("yaw").is_none()
                    && args.get("pitch").is_none()
                    && args.get("distance").is_none()
                {
                    if let Some((lo, hi)) = mesh.bounds() {
                        camera.fit_bounds(
                            lo,
                            hi,
                            settings.width as f32 / settings.height.max(1) as f32,
                        );
                    }
                }
                settings.camera = camera;
                let mut renderer = Renderer::new()?;
                let scene = SceneMesh {
                    key: 1,
                    positions: &mesh.positions,
                    normals: &mesh.normals,
                    colors: colors.as_deref(),
                    materials: (!material_slots.is_empty()).then_some(material_slots.as_slice()),
                    indices: &mesh.indices,
                    lines: if overlay.is_empty() {
                        None
                    } else {
                        Some(overlay.as_slice())
                    },
                };
                let rgba = renderer.render_rgba(Some(scene), &settings)?;
                let bytes = gouge_render::write_png(
                    Path::new(&path),
                    settings.width,
                    settings.height,
                    &rgba,
                )?;
                Ok(json!({
                    "rendered": path,
                    "width": settings.width,
                    "height": settings.height,
                    "triangles": mesh.triangle_count(),
                    "bytes": bytes,
                    "adapter": renderer.adapter_description(),
                    "view": view,
                    "preview": settings.preview,
                    "cavity": ((settings.cavity as f64) * 1000.0).round() / 1000.0,
                    "curvature": ((settings.curvature as f64) * 1000.0).round() / 1000.0,
                    "vertex_color": colors.is_some(),
                    "subtool_materials": !material_slots.is_empty(),
                    "seams": show_seams,
                    "cage": cage_env
                }))
            }
            "render_turntable" => {
                let out = req_str(args, "out")?;
                let frames = match args.get("frames") {
                    None | Some(Value::Null) => 24u32,
                    Some(v) => v
                        .as_u64()
                        .ok_or_else(|| "`frames` must be an integer".to_owned())?
                        as u32,
                };
                if !(1..=720).contains(&frames) {
                    return Err(format!("`frames` must be between 1 and 720 (got {frames})"));
                }
                let axis = args
                    .get("axis")
                    .and_then(Value::as_str)
                    .unwrap_or("y")
                    .to_ascii_lowercase();
                if !gouge_render::turntable_axis_valid(&axis) {
                    return Err(format!(
                        "unknown turntable axis '{axis}' (expected x, y or z)"
                    ));
                }
                let res = match args.get("resolution").or_else(|| args.get("res")) {
                    None | Some(Value::Null) => 512u32,
                    Some(v) => v
                        .as_u64()
                        .ok_or_else(|| "`res` must be an integer".to_owned())?
                        as u32,
                };
                let width = match args.get("width") {
                    None | Some(Value::Null) => res,
                    Some(v) => v
                        .as_u64()
                        .ok_or_else(|| "`width` must be an integer".to_owned())?
                        as u32,
                };
                let height = match args.get("height") {
                    None | Some(Value::Null) => res,
                    Some(v) => v
                        .as_u64()
                        .ok_or_else(|| "`height` must be an integer".to_owned())?
                        as u32,
                };
                if !(64..=2048).contains(&width) || !(64..=2048).contains(&height) {
                    return Err(format!(
                        "turntable width and height must be between 64 and 2048 (got {width} x {height})"
                    ));
                }
                let fps = arg_f32(args, "fps", 25.0)?;
                if !(fps.is_finite() && (1.0..=60.0).contains(&fps)) {
                    return Err(format!("`fps` must be between 1 and 60 (got {fps})"));
                }
                let start_deg = arg_f32(args, "start_deg", 0.0)?;
                if !start_deg.is_finite() {
                    return Err("`start_deg` must be a number".to_owned());
                }
                let path_name = args
                    .get("path")
                    .and_then(Value::as_str)
                    .unwrap_or("spin")
                    .to_ascii_lowercase();
                if path_name != "spin" && path_name != "orbit" {
                    return Err(format!(
                        "unknown turntable path '{path_name}' (expected spin or orbit)"
                    ));
                }
                let orbit = path_name == "orbit";
                let end_deg = match args.get("end_deg") {
                    None | Some(Value::Null) => start_deg + 360.0,
                    Some(_) => arg_f32(args, "end_deg", start_deg + 360.0)?,
                };
                if orbit && !end_deg.is_finite() {
                    return Err("`end_deg` must be a number".to_owned());
                }
                let elevation_deg = arg_f32(args, "elevation_deg", 15.0)?;
                if orbit && !(elevation_deg.is_finite() && (-89.0..=89.0).contains(&elevation_deg))
                {
                    return Err(format!(
                        "`elevation_deg` must be between -89 and 89 (got {elevation_deg})"
                    ));
                }
                let radius_arg = match args.get("radius") {
                    None | Some(Value::Null) => None,
                    Some(_) => Some(arg_f32(args, "radius", 0.0)?),
                };
                if let Some(r) = radius_arg {
                    if !(r.is_finite() && r > 0.0) {
                        return Err(format!("`radius` must be positive (got {r})"));
                    }
                }
                let gif_palette = args
                    .get("gif_palette")
                    .and_then(Value::as_str)
                    .unwrap_or("global")
                    .to_ascii_lowercase();
                if gif_palette != "global" && gif_palette != "frame" {
                    return Err(format!(
                        "unknown gif_palette '{gif_palette}' (expected global or frame)"
                    ));
                }
                let per_frame_palette = gif_palette == "frame";
                let webp_lossy = args
                    .get("webp_lossy")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let webp_report = args
                    .get("webp_report")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let webp_quality_arg = match args.get("webp_quality") {
                    None | Some(Value::Null) => None,
                    Some(v) => {
                        let q = v
                            .as_u64()
                            .ok_or_else(|| "`webp_quality` must be an integer".to_owned())?;
                        if !(WEBP_QUALITY_MIN as u64..=WEBP_QUALITY_MAX as u64).contains(&q) {
                            return Err(format!(
                                "`webp_quality` must be between {} and {} (got {q})",
                                WEBP_QUALITY_MIN, WEBP_QUALITY_MAX
                            ));
                        }
                        Some(q as u8)
                    }
                };
                let webp_preset_arg = match args.get("webp_preset") {
                    None | Some(Value::Null) => None,
                    Some(v) => {
                        let name = v
                            .as_str()
                            .ok_or_else(|| "`webp_preset` must be a string".to_owned())?;
                        Some(webp_preset(name).ok_or_else(|| {
                            format!("unknown WebP preset '{name}' (expected small, web or quality)")
                        })?)
                    }
                };
                let lossy_quality = match (webp_quality_arg, webp_preset_arg) {
                    (Some(q), _) => q,
                    (None, Some(p)) => p.quality(),
                    (None, None) => WebpPreset::Web.quality(),
                };
                let material_name = args
                    .get("material")
                    .and_then(Value::as_str)
                    .unwrap_or("clay");
                let material = Material::parse(material_name)
                    .ok_or_else(|| format!("unknown material '{material_name}'"))?;
                let supersample = match args.get("supersample") {
                    None | Some(Value::Null) => 1u32,
                    Some(v) => v
                        .as_u64()
                        .ok_or_else(|| "`supersample` must be an integer".to_owned())?
                        as u32,
                };
                if !(1..=3).contains(&supersample) {
                    return Err(format!(
                        "`supersample` must be between 1 and 3 (got {supersample})"
                    ));
                }
                let show_floor = args.get("floor").and_then(Value::as_bool).unwrap_or(true);
                let view = args
                    .get("view")
                    .and_then(Value::as_str)
                    .unwrap_or("clay")
                    .to_ascii_lowercase();
                let t = Instant::now();
                let doc = self.doc()?;
                let (mesh, material_slots) = gouge_mesh::extract_doc_mesh_materials(doc);
                if mesh.positions.is_empty() {
                    return Err(
                        "cannot render a turntable: the active level has no surface".to_owned()
                    );
                }
                let colors = if view == "select" {
                    Some(gouge_mesh::selection_colors(&doc.volume, &mesh))
                } else {
                    gouge_mesh::view_colors(&mesh, &view)?
                };
                let mut settings = RenderSettings {
                    width,
                    height,
                    material,
                    show_floor,
                    supersample,
                    ..RenderSettings::default()
                };
                let mut camera = Camera::default();
                if let Some((lo, hi)) = mesh.bounds() {
                    camera.fit_bounds(lo, hi, width as f32 / height.max(1) as f32);
                }
                let fitted_distance = camera.distance;
                settings.camera = camera;
                let orbit_radius = radius_arg.unwrap_or(fitted_distance);
                let mut renderer = Renderer::new()?;
                let images = if orbit {
                    gouge_render::render_orbit_frames(
                        &mut renderer,
                        &mesh,
                        colors.as_deref(),
                        (!material_slots.is_empty()).then_some(material_slots.as_slice()),
                        &settings,
                        frames,
                        start_deg,
                        end_deg,
                        elevation_deg,
                        orbit_radius,
                    )?
                } else {
                    gouge_render::render_turntable_frames(
                        &mut renderer,
                        &mesh,
                        colors.as_deref(),
                        (!material_slots.is_empty()).then_some(material_slots.as_slice()),
                        &settings,
                        frames,
                        &axis,
                        start_deg,
                    )?
                };
                let dir = Path::new(&out);
                std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {out}: {e}"))?;
                let digits = frames.to_string().len().max(3);
                let mut png_count = 0u32;
                let mut png_bytes = 0u64;
                for (i, rgba) in images.iter().enumerate() {
                    let name = format!("turntable_{i:0digits$}.png");
                    let path = dir.join(&name);
                    png_bytes += gouge_render::write_png(&path, width, height, rgba)?;
                    png_count += 1;
                }
                let delay_cs = ((100.0f32 / fps).round() as u16).max(1);
                let delay_ms = ((1000.0f32 / fps).round() as u32).max(1);
                let gif = gouge_core::encode_gif_with(
                    width,
                    height,
                    &images,
                    delay_cs,
                    per_frame_palette,
                )?;
                let gif_path = dir.join("turntable.gif");
                std::fs::write(&gif_path, &gif)
                    .map_err(|e| format!("cannot write {}: {e}", gif_path.display()))?;
                let webp = gouge_core::encode_webp_anim(width, height, &images, delay_ms, 0)?;
                let webp_path = dir.join("turntable.webp");
                std::fs::write(&webp_path, &webp)
                    .map_err(|e| format!("cannot write {}: {e}", webp_path.display()))?;
                let mut lossy_value = Value::Null;
                if webp_lossy {
                    let rgb = rgba_frames_to_rgb(&images);
                    let lossy =
                        encode_webp_anim_lossy(width, height, &rgb, delay_ms, lossy_quality)?;
                    let lossy_path = dir.join("turntable_lossy.webp");
                    std::fs::write(&lossy_path, &lossy)
                        .map_err(|e| format!("cannot write {}: {e}", lossy_path.display()))?;
                    lossy_value = json!({
                        "file": lossy_path.display().to_string(),
                        "bytes": lossy.len(),
                        "quality": lossy_quality,
                        "preset": webp_preset_arg.map(|p| p.name()),
                        "vs_gif": lossy.len() as f64 / gif.len().max(1) as f64,
                        "vs_lossless": lossy.len() as f64 / webp.len().max(1) as f64,
                    });
                }
                let mut report_value = Value::Null;
                if webp_report {
                    let rgb = rgba_frames_to_rgb(&images);
                    let mut entries: Vec<Value> = Vec::new();
                    for preset in [WebpPreset::Small, WebpPreset::Web, WebpPreset::Quality] {
                        let q = preset.quality();
                        let lossy = encode_webp_anim_lossy(width, height, &rgb, delay_ms, q)?;
                        let path = dir.join(format!("turntable_lossy_{}.webp", preset.name()));
                        std::fs::write(&path, &lossy)
                            .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
                        entries.push(json!({
                            "preset": preset.name(),
                            "quality": q,
                            "file": path.display().to_string(),
                            "bytes": lossy.len(),
                            "vs_gif": lossy.len() as f64 / gif.len().max(1) as f64,
                            "vs_lossless": lossy.len() as f64 / webp.len().max(1) as f64,
                        }));
                    }
                    report_value = json!({
                        "gif_bytes": gif.len(),
                        "lossless_webp_bytes": webp.len(),
                        "presets": entries,
                    });
                }
                let ms = t.elapsed().as_secs_f64() * 1000.0;
                let mut value = json!({
                    "out": out,
                    "path": path_name,
                    "frames": frames,
                    "axis": axis,
                    "width": width,
                    "height": height,
                    "fps": ((fps as f64) * 1000.0).round() / 1000.0,
                    "delay_cs": delay_cs,
                    "delay_ms": delay_ms,
                    "start_deg": start_deg,
                    "gif_palette": gif_palette,
                    "view": view,
                    "triangles": mesh.triangle_count(),
                    "gif": gif_path.display().to_string(),
                    "gif_bytes": gif.len(),
                    "webp": webp_path.display().to_string(),
                    "webp_bytes": webp.len(),
                    "webp_lossy": lossy_value,
                    "webp_report": report_value,
                    "png_count": png_count,
                    "png_bytes": png_bytes,
                    "ms": ms,
                    "adapter": renderer.adapter_description()
                });
                if orbit {
                    value["end_deg"] = json!(end_deg);
                    value["elevation_deg"] = json!(elevation_deg);
                    value["radius"] = json!(((orbit_radius as f64) * 10000.0).round() / 10000.0);
                }
                Ok(value)
            }
            "retopo" => {
                let doc = self.doc()?;
                let mut guides: Vec<Vec<[f32; 3]>> = Vec::new();
                if let Some(list) = args.get("guides").and_then(Value::as_array) {
                    for g in list {
                        if let Some(t) = g.as_str() {
                            let pts = parse_points_text(t)?;
                            if pts.len() >= 2 {
                                guides.push(pts.iter().map(|p| p.to_array()).collect());
                            }
                        } else if let Some(arr) = g.as_array() {
                            let mut line = Vec::new();
                            for p in arr {
                                let c = p
                                    .as_array()
                                    .filter(|c| c.len() == 3)
                                    .ok_or("each guide point must be [x,y,z]")?;
                                line.push([
                                    c[0].as_f64().unwrap_or(0.0) as f32,
                                    c[1].as_f64().unwrap_or(0.0) as f32,
                                    c[2].as_f64().unwrap_or(0.0) as f32,
                                ]);
                            }
                            if line.len() >= 2 {
                                guides.push(line);
                            }
                        }
                    }
                }
                let opts = gouge_mesh::RetopoOptions {
                    target_quads: args
                        .get("target_quads")
                        .and_then(Value::as_u64)
                        .unwrap_or(2000) as usize,
                    guides,
                    curvature: args.get("curvature").and_then(Value::as_f64).unwrap_or(0.5) as f32,
                    loops: args.get("loops").and_then(Value::as_bool).unwrap_or(true),
                };
                let t = std::time::Instant::now();
                let res = gouge_mesh::retopo_volume(&doc.volume, &opts)?;
                let ms = t.elapsed().as_secs_f64() * 1000.0;
                let mut out_value = Value::Null;
                if let Some(out) = args.get("out").and_then(Value::as_str) {
                    let fmt = Path::new(out)
                        .extension()
                        .map(|e| e.to_string_lossy().to_ascii_lowercase())
                        .unwrap_or_default();
                    match fmt.as_str() {
                        "obj" => {
                            gouge_mesh::write_obj_faces(
                                Path::new(out),
                                &res.mesh,
                                true,
                                &res.faces,
                            )?;
                        }
                        "ply" => {
                            gouge_mesh::write_ply_faces(Path::new(out), &res.mesh, &res.faces)?;
                        }
                        _ => return Err("retopo `out` must end in .obj or .ply".to_owned()),
                    }
                    out_value = json!(out);
                }
                let st = &res.stats;
                Ok(json!({
                    "target_quads": st.target_quads,
                    "quads": st.quads,
                    "triangles": st.triangles,
                    "faces": st.faces,
                    "quad_percent": st.quad_percent,
                    "quad_percent_baseline": st.quad_percent_baseline,
                    "vertices": st.vertices,
                    "source_res": st.source_res,
                    "retopo_res": st.retopo_res,
                    "extracted_triangles": st.extracted_triangles,
                    "mean_surface_distance": st.mean_surface_distance,
                    "max_surface_distance": st.max_surface_distance,
                    "mean_surface_distance_before": st.mean_surface_distance_before,
                    "max_surface_distance_before": st.max_surface_distance_before,
                    "boundary_edges": st.boundary_edges,
                    "guides": st.guides,
                    "curvature": st.curvature,
                    "edge_loops": st.edge_loops,
                    "loops": st.loops,
                    "mean_loop_length": st.mean_loop_length,
                    "loop_quad_percent": st.loop_quad_percent,
                    "ms": ms,
                    "output": out_value
                }))
            }
            "paint_polygroup" => {
                let pts = tool_points(args, "points", "points_text")?;
                let radius = args.get("radius").and_then(Value::as_f64).unwrap_or(0.1) as f32;
                let group = args.get("group").and_then(Value::as_u64).unwrap_or(1) as u8;
                let doc = self.doc()?;
                let stats = doc.paint_group(&pts, radius, group)?;
                self.autosave()?;
                Ok(serde_json::to_value(stats).map_err(|e| e.to_string())?)
            }
            "fill_polygroup" => {
                let pts = tool_points(args, "seed", "seed_text")?;
                let seed = *pts.first().ok_or("seed point is missing")?;
                let group = args.get("group").and_then(Value::as_u64).unwrap_or(1) as u8;
                let doc = self.doc()?;
                let stats = doc.fill_group(seed, group)?;
                self.autosave()?;
                Ok(serde_json::to_value(stats).map_err(|e| e.to_string())?)
            }
            "polygroups" => {
                let doc = self.doc()?;
                Ok(json!({"groups": doc.groups_info(), "active_level": doc.active_level()}))
            }
            "clear_polygroups" => {
                let doc = self.doc()?;
                let stats = doc.clear_groups()?;
                self.autosave()?;
                Ok(serde_json::to_value(stats).map_err(|e| e.to_string())?)
            }
            "mask_by_polygroup" => {
                let group = args
                    .get("group")
                    .and_then(Value::as_u64)
                    .ok_or("`group` is required")? as u8;
                let invert = args.get("invert").and_then(Value::as_bool).unwrap_or(false);
                let doc = self.doc()?;
                let stats = doc.mask_by_group(group, invert)?;
                self.autosave()?;
                Ok(serde_json::to_value(stats).map_err(|e| e.to_string())?)
            }
            "grow_mask" | "shrink_mask" => {
                let steps = args.get("steps").and_then(Value::as_u64).unwrap_or(1) as usize;
                let doc = self.doc()?;
                let stats = if name == "grow_mask" {
                    doc.grow_mask(steps)?
                } else {
                    doc.shrink_mask(steps)?
                };
                self.autosave()?;
                Ok(serde_json::to_value(stats).map_err(|e| e.to_string())?)
            }
            "blur_mask" => {
                let steps = args.get("steps").and_then(Value::as_u64).unwrap_or(1) as usize;
                let doc = self.doc()?;
                let stats = doc.blur_mask(steps)?;
                self.autosave()?;
                Ok(serde_json::to_value(stats).map_err(|e| e.to_string())?)
            }
            "mask_all" => {
                let doc = self.doc()?;
                let stats = doc.mask_all()?;
                self.autosave()?;
                Ok(serde_json::to_value(stats).map_err(|e| e.to_string())?)
            }
            "invert_mask" => {
                let doc = self.doc()?;
                let stats = doc.invert_mask()?;
                self.autosave()?;
                Ok(serde_json::to_value(stats).map_err(|e| e.to_string())?)
            }
            "clear_mask" => {
                let doc = self.doc()?;
                let stats = doc.clear_mask()?;
                self.autosave()?;
                Ok(serde_json::to_value(stats).map_err(|e| e.to_string())?)
            }
            "list_subtools" => {
                let doc = self.doc()?;
                Ok(json!(doc.subtools_info()))
            }
            "add_subtool" => {
                let shape = args
                    .get("shape")
                    .and_then(Value::as_str)
                    .unwrap_or("sphere");
                let res = args.get("res").and_then(Value::as_f64).unwrap_or(64.0) as f32;
                let material = args
                    .get("material")
                    .and_then(Value::as_str)
                    .unwrap_or("clay");
                let mut vol = build_shape(shape, res)?;
                if let Some(arr) = args.get("offset").and_then(Value::as_array) {
                    if arr.len() == 3 {
                        vol.origin -= glam::Vec3::new(
                            arr[0].as_f64().unwrap_or(0.0) as f32,
                            arr[1].as_f64().unwrap_or(0.0) as f32,
                            arr[2].as_f64().unwrap_or(0.0) as f32,
                        );
                    }
                }
                let doc = self.doc()?;
                let name = args
                    .get("name")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("subtool {}", doc.subtools_info().count));
                doc.add_subtool(&name, vol, material)?;
                self.autosave()?;
                let doc = self.doc()?;
                Ok(json!(doc.subtools_info()))
            }
            "select_subtool" => {
                let index = args
                    .get("index")
                    .and_then(Value::as_u64)
                    .ok_or("`index` is required")? as usize;
                let doc = self.doc()?;
                doc.switch_subtool(index)?;
                self.autosave()?;
                let doc = self.doc()?;
                Ok(json!(doc.subtools_info()))
            }
            "rename_subtool" => {
                let index = args
                    .get("index")
                    .and_then(Value::as_u64)
                    .ok_or("`index` is required")? as usize;
                let new_name = req_str(args, "name")?;
                let doc = self.doc()?;
                doc.rename_subtool(index, &new_name)?;
                self.autosave()?;
                let doc = self.doc()?;
                Ok(json!(doc.subtools_info()))
            }
            "set_subtool_visible" => {
                let index = args
                    .get("index")
                    .and_then(Value::as_u64)
                    .ok_or("`index` is required")? as usize;
                let visible = args.get("visible").and_then(Value::as_bool).unwrap_or(true);
                let doc = self.doc()?;
                doc.set_subtool_visible(index, visible)?;
                self.autosave()?;
                let doc = self.doc()?;
                Ok(json!(doc.subtools_info()))
            }
            "set_subtool_material" => {
                let index = args
                    .get("index")
                    .and_then(Value::as_u64)
                    .ok_or("`index` is required")? as usize;
                let material = req_str(args, "material")?;
                let doc = self.doc()?;
                doc.set_subtool_material(index, &material)?;
                self.autosave()?;
                let doc = self.doc()?;
                Ok(json!(doc.subtools_info()))
            }
            "duplicate_subtool" => {
                let doc = self.doc()?;
                doc.duplicate_subtool()?;
                self.autosave()?;
                let doc = self.doc()?;
                Ok(json!(doc.subtools_info()))
            }
            "remove_subtool" => {
                let index = args
                    .get("index")
                    .and_then(Value::as_u64)
                    .ok_or("`index` is required")? as usize;
                let doc = self.doc()?;
                doc.remove_subtool(index)?;
                self.autosave()?;
                let doc = self.doc()?;
                Ok(json!(doc.subtools_info()))
            }
            "merge_subtool" => {
                let index = args
                    .get("index")
                    .and_then(Value::as_u64)
                    .ok_or("`index` is required")? as usize;
                let doc = self.doc()?;
                let stats = doc.merge_subtool(index)?;
                self.autosave()?;
                let mut v = serde_json::to_value(&stats).map_err(|e| e.to_string())?;
                let doc = self.doc()?;
                v["subtools"] = json!(doc.subtools_info());
                Ok(v)
            }
            "split_subtool" => {
                let group = args
                    .get("group")
                    .and_then(Value::as_u64)
                    .ok_or("`group` is required")? as u8;
                let doc = self.doc()?;
                let res = gouge_mesh::split_by_polygroup(doc, group)?;
                self.autosave()?;
                let mut v = json!({
                    "group": res.group,
                    "new_subtool": res.new_subtool,
                    "new_triangles": res.new_triangles,
                    "remaining_triangles": res.remaining_triangles,
                    "levels": res.levels,
                    "masks_kept": res.masks_kept,
                    "groups_kept": res.groups_kept,
                    "colors_kept": res.colors_kept
                });
                let doc = self.doc()?;
                v["subtools"] = json!(doc.subtools_info());
                Ok(v)
            }
            "paint_color" => {
                let points = if let Some(arr) = args.get("points") {
                    parse_points_value(arr)?
                } else if let Some(text) = args.get("points_text").and_then(Value::as_str) {
                    parse_points_text(text)?
                } else {
                    return Err("Pass `points` ([[x,y,z],...]) or `points_text`.".to_owned());
                };
                let color = parse_color_arg(args.get("color"))?;
                let radius = args.get("radius").and_then(Value::as_f64).unwrap_or(0.1) as f32;
                let strength = args.get("strength").and_then(Value::as_f64).unwrap_or(1.0) as f32;
                let doc = self.doc()?;
                let stats = doc.paint_color(&points, radius, color, strength)?;
                self.autosave()?;
                let mut v = serde_json::to_value(stats).map_err(|e| e.to_string())?;
                v["hex"] = json!(color_hex(
                    v["color"]
                        .as_array()
                        .map(|a| {
                            [
                                a[0].as_f64().unwrap_or(0.0) as f32,
                                a[1].as_f64().unwrap_or(0.0) as f32,
                                a[2].as_f64().unwrap_or(0.0) as f32,
                            ]
                        })
                        .unwrap_or([0.0; 3])
                ));
                Ok(v)
            }
            "fill_color" => {
                let color = parse_color_arg(args.get("color"))?;
                let doc = self.doc()?;
                let stats = doc.fill_color(color)?;
                self.autosave()?;
                Ok(serde_json::to_value(stats).map_err(|e| e.to_string())?)
            }
            "fill_group_color" => {
                let group = args
                    .get("group")
                    .and_then(Value::as_u64)
                    .ok_or_else(|| "Pass `group` (1..255).".to_owned())?
                    as u8;
                let color = parse_color_arg(args.get("color"))?;
                let doc = self.doc()?;
                let stats = doc.fill_group_color(group, color)?;
                self.autosave()?;
                Ok(serde_json::to_value(stats).map_err(|e| e.to_string())?)
            }
            "clear_color" => {
                let doc = self.doc()?;
                let stats = doc.clear_color()?;
                let info = doc.color_info();
                self.autosave()?;
                let mut v = serde_json::to_value(stats).map_err(|e| e.to_string())?;
                v["paint"] = serde_json::to_value(info).map_err(|e| e.to_string())?;
                Ok(v)
            }
            "pick_color" => {
                let p = parse_vec3_arg(args.get("point"), "point")?;
                let doc = self.doc()?;
                let (rgb, painted) = doc.pick_color(p)?;
                Ok(json!({"rgb": rgb, "hex": color_hex(rgb), "painted": painted}))
            }
            "mask_by_cavity" => {
                let threshold = args.get("threshold").and_then(Value::as_f64).unwrap_or(1.0) as f32;
                let invert = args.get("invert").and_then(Value::as_bool).unwrap_or(false);
                let doc = self.doc()?;
                let stats = doc.mask_by_cavity(threshold, invert)?;
                self.autosave()?;
                Ok(serde_json::to_value(stats).map_err(|e| e.to_string())?)
            }
            "insert_mesh" => {
                let position = match args.get("position") {
                    Some(v) if !v.is_null() => parse_vec3_arg(Some(v), "position")?,
                    _ => glam::Vec3::ZERO,
                };
                let rot = match args.get("rotation_deg") {
                    Some(v) if !v.is_null() => parse_vec3_arg(Some(v), "rotation_deg")?,
                    _ => glam::Vec3::ZERO,
                };
                let rotation_deg = [rot.x, rot.y, rot.z];
                let size = args.get("size").and_then(Value::as_f64).map(|v| v as f32);
                let mirror = args
                    .get("mirror_x")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let remesh = args
                    .get("remesh_join")
                    .and_then(Value::as_bool)
                    .unwrap_or(true);
                let shape = args.get("shape").and_then(Value::as_str);
                let path = args.get("path").and_then(Value::as_str);
                let stats = match (shape, path) {
                    (Some(shape), None) => {
                        let doc = self.doc()?;
                        doc.insert_shape(shape, position, size, rotation_deg, mirror, remesh)?
                    }
                    (None, Some(path)) => {
                        let mesh = gouge_mesh::load_obj(Path::new(path))?;
                        let doc = self.doc()?;
                        let res = doc.volume.res;
                        let vol = gouge_core::voxelize_mesh(&mesh.positions, &mesh.indices, res)?;
                        let name = Path::new(path)
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_else(|| "obj".to_owned());
                        doc.insert_volume(
                            &vol,
                            &name,
                            position,
                            size,
                            rotation_deg,
                            mirror,
                            remesh,
                        )?
                    }
                    _ => return Err("Pass exactly one of `shape` or `path`.".to_owned()),
                };
                self.autosave()?;
                let mut v = serde_json::to_value(stats).map_err(|e| e.to_string())?;
                if let Some(doc) = &self.doc {
                    v["triangles"] =
                        json!(gouge_mesh::extract_doc_mesh(doc, false).triangle_count());
                }
                Ok(v)
            }
            "blockout" => {
                let prompt = args.get("prompt").and_then(Value::as_str);
                let image = args.get("image").and_then(Value::as_str);
                let provider = args.get("provider").and_then(Value::as_str);
                let seed = args.get("seed").and_then(Value::as_u64).unwrap_or(0);
                let res = args.get("res").and_then(Value::as_f64).unwrap_or(96.0) as f32;
                let smooth = args.get("smooth").and_then(Value::as_u64).unwrap_or(1) as u32;
                let mirror_x = args
                    .get("mirror_x")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let depth_scale = args
                    .get("depth_scale")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.45) as f32;
                if !(res.is_finite() && (8.0..=512.0).contains(&res)) {
                    return Err(
                        "blockout: `res` must be between 8 and 512 voxels per unit.".to_owned()
                    );
                }
                if smooth > 4 {
                    return Err("blockout: `smooth` must be 0 to 4 passes.".to_owned());
                }
                let t = Instant::now();
                let (vol, info): (gouge_core::Volume, BlockoutInfo) = if let Some(provider) =
                    provider
                {
                    if !provider.eq_ignore_ascii_case("stability") {
                        return Err(format!(
                            "blockout: unknown provider '{provider}' (supported: stability)."
                        ));
                    }
                    if image.is_some() {
                        return Err("blockout: `provider` is only for text prompts; local image blockout is offline.".to_owned());
                    }
                    let prompt =
                        prompt.ok_or_else(|| "blockout: `provider` needs `prompt`.".to_owned())?;
                    let (vol, info, _img) =
                        provider_blockout(prompt, seed, res, smooth, depth_scale, mirror_x)?;
                    (vol, info)
                } else {
                    match (prompt, image) {
                        (Some(prompt), None) => prompt_blockout(prompt, seed, res, smooth)?,
                        (None, Some(image)) => {
                            let img = load_blockout_image(Path::new(image))
                                .map_err(|e| format!("blockout: {e}"))?;
                            image_blockout(&img, res, depth_scale, smooth, mirror_x)?
                        }
                        (Some(_), Some(_)) => {
                            return Err(
                                "blockout: pass exactly one of `prompt` or `image`.".to_owned()
                            )
                        }
                        (None, None) => {
                            return Err(
                                "blockout: pass `prompt`, `image` or `provider` with `prompt`."
                                    .to_owned(),
                            )
                        }
                    }
                };
                let blockout_ms = t.elapsed().as_secs_f64() * 1000.0;
                let explicit = args.get("name").and_then(Value::as_str);
                let name = if let Some(n) = explicit {
                    n.to_owned()
                } else if info.method == "prompt" {
                    info.preset.clone()
                } else if info.method == "provider" {
                    "hosted blockout".to_owned()
                } else {
                    "image blockout".to_owned()
                };
                let added_subtool = self.doc.is_some();
                if let Some(d) = self.doc.as_mut() {
                    d.add_subtool(&name, vol, "clay")?;
                } else {
                    self.doc = Some(SculptDoc::new(name, vol));
                    self.path = args.get("path").and_then(Value::as_str).map(PathBuf::from);
                }
                self.autosave()?;
                let doc = self
                    .doc
                    .as_ref()
                    .ok_or_else(|| "No document is open after blockout.".to_owned())?;
                let mesh = gouge_mesh::extract_doc_mesh(doc, false);
                Ok(json!({
                    "method": info.method,
                    "preset": info.preset,
                    "prompt": info.prompt,
                    "seed": info.seed,
                    "res": info.res,
                    "smooth": info.smooth,
                    "mirrored": info.mirrored,
                    "depth_scale": info.depth_scale,
                    "image_width": info.image_width,
                    "image_height": info.image_height,
                    "bounds_min": info.bounds_min,
                    "bounds_max": info.bounds_max,
                    "bounds_size": info.bounds_size,
                    "bounds": info.bounds_min.zip(info.bounds_max).map(|(lo, hi)| json!({"min": lo, "max": hi})),
                    "active_blocks": info.active_blocks,
                    "solid_blocks": info.solid_blocks,
                    "blocks": info.active_blocks + info.solid_blocks,
                    "cells": info.cells(),
                    "triangles": mesh.triangle_count(),
                    "vertices": mesh.vertex_count(),
                    "added_subtool": added_subtool,
                    "path": self.path.as_ref().map(|p| p.display().to_string()),
                    "active_subtool": doc.active_subtool(),
                    "undo_depth": doc.undo_depth(),
                    "blockout_ms": blockout_ms,
                    "ms": blockout_ms
                }))
            }
            "list_blockout_presets" => Ok(json!({
                "presets": PROMPT_PRESETS
                    .iter()
                    .map(|(name, prompt)| json!({"name": name, "prompt": prompt}))
                    .collect::<Vec<_>>(),
                "providers": gouge_core::provider::PROVIDERS,
                "provider_key_env": gouge_core::PROVIDER_KEY_ENV,
                "provider_url_env": gouge_core::PROVIDER_URL_ENV,
                "default_provider_url": gouge_core::provider::STABILITY_URL,
                "offline_default": true
            })),
            "bake_maps" => {
                let out = req_str(args, "out")?;
                let space = args
                    .get("space")
                    .and_then(Value::as_str)
                    .unwrap_or("world")
                    .to_ascii_lowercase();
                match space.as_str() {
                    "world" => self.bake_maps_world(&out, args),
                    "uv" => self.bake_maps_uv(&out, args),
                    "cage" => self.bake_maps_cage(&out, args),
                    other => Err(format!(
                        "unknown bake space '{other}' (expected world, uv or cage)"
                    )),
                }
            }
            "list_brushes" => Ok(json!({
                "brushes": BrushKind::ALL.iter().map(|b| b.name()).collect::<Vec<_>>(),
                "falloffs": Falloff::ALL.iter().map(|f| f.name()).collect::<Vec<_>>(),
                "shapes": SHAPE_NAMES,
                "materials": Material::ALL.iter().map(|m| m.name()).collect::<Vec<_>>()
            })),
            "add_curve" => {
                let brush = args
                    .get("brush")
                    .and_then(Value::as_str)
                    .unwrap_or("draw")
                    .to_owned();
                let falloff = args
                    .get("falloff")
                    .and_then(Value::as_str)
                    .unwrap_or("smooth")
                    .to_owned();
                let pts = tool_points(args, "points", "points")?;
                let curve = SplineCurve {
                    name: args
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned(),
                    closed: args.get("closed").and_then(Value::as_bool).unwrap_or(false),
                    points: pts.iter().map(|&p| CurvePoint::new(p)).collect(),
                    brush,
                    radius: arg_f32(args, "radius", 0.1)?,
                    strength: arg_f32(args, "strength", 0.5)?,
                    falloff,
                    spacing: arg_f32(args, "spacing", 0.25)?,
                    samples: args
                        .get("samples")
                        .and_then(Value::as_u64)
                        .map(|v| v as u32)
                        .unwrap_or(CURVE_DEFAULT_SAMPLES),
                };
                let apply = args.get("apply").and_then(Value::as_bool).unwrap_or(false);
                let (mut v, stroke, undo_depth) = {
                    let doc = self.doc()?;
                    let info = doc.add_curve(curve)?;
                    let index = info.index;
                    let stroke = if apply {
                        Some(doc.apply_curve(index)?)
                    } else {
                        None
                    };
                    (
                        serde_json::to_value(info).map_err(|e| e.to_string())?,
                        stroke,
                        doc.undo_depth(),
                    )
                };
                if let Some(stats) = stroke {
                    v["stroke"] = serde_json::to_value(stats).map_err(|e| e.to_string())?;
                }
                v["undo_depth"] = json!(undo_depth);
                self.autosave()?;
                Ok(v)
            }
            "edit_curve" => {
                let index = args
                    .get("index")
                    .and_then(Value::as_u64)
                    .ok_or_else(|| "`index` (integer) is required".to_owned())?
                    as usize;
                let vec3_opt = |key: &str| -> Result<Option<[f32; 3]>, String> {
                    match args.get(key) {
                        Some(v) if !v.is_null() => {
                            Ok(Some(parse_vec3_arg(Some(v), key)?.to_array()))
                        }
                        _ => Ok(None),
                    }
                };
                let add_point = match args.get("add_point") {
                    Some(v) if !v.is_null() => {
                        let arr = v
                            .as_array()
                            .filter(|a| a.len() == 2)
                            .ok_or("`add_point` must be [index, [x, y, z]].")?;
                        let at = arr[0]
                            .as_u64()
                            .ok_or("`add_point` index must be a non-negative integer.")?
                            as usize;
                        let pos = parse_vec3_arg(Some(&arr[1]), "add_point")?.to_array();
                        Some((at, pos))
                    }
                    _ => None,
                };
                let edit = CurveEdit {
                    point: args
                        .get("point")
                        .and_then(Value::as_u64)
                        .map(|v| v as usize),
                    pos: vec3_opt("pos")?,
                    in_handle: vec3_opt("in_handle")?,
                    out_handle: vec3_opt("out_handle")?,
                    closed: args.get("closed").and_then(Value::as_bool),
                    name: args.get("name").and_then(Value::as_str).map(str::to_owned),
                    brush: args.get("brush").and_then(Value::as_str).map(str::to_owned),
                    radius: args.get("radius").and_then(Value::as_f64).map(|v| v as f32),
                    strength: args
                        .get("strength")
                        .and_then(Value::as_f64)
                        .map(|v| v as f32),
                    falloff: args
                        .get("falloff")
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                    spacing: args
                        .get("spacing")
                        .and_then(Value::as_f64)
                        .map(|v| v as f32),
                    samples: args
                        .get("samples")
                        .and_then(Value::as_u64)
                        .map(|v| v as u32),
                    add_point,
                    remove_point: args
                        .get("remove_point")
                        .and_then(Value::as_u64)
                        .map(|v| v as usize),
                };
                let (info, undo_depth) = {
                    let doc = self.doc()?;
                    let info = doc.edit_curve(index, &edit)?;
                    (info, doc.undo_depth())
                };
                self.autosave()?;
                let mut v = serde_json::to_value(info).map_err(|e| e.to_string())?;
                v["undo_depth"] = json!(undo_depth);
                Ok(v)
            }
            "apply_curve" => {
                let index = args
                    .get("index")
                    .and_then(Value::as_u64)
                    .ok_or_else(|| "`index` (integer) is required".to_owned())?
                    as usize;
                let (info, stats, undo_depth) = {
                    let doc = self.doc()?;
                    let info = doc.curves_info()?.into_iter().nth(index).ok_or_else(|| {
                        format!(
                            "curve {index} does not exist (curves 0..{})",
                            doc.curves().len().saturating_sub(1)
                        )
                    })?;
                    let stats = doc.apply_curve(index)?;
                    (info, stats, doc.undo_depth())
                };
                self.autosave()?;
                Ok(json!({
                    "curve": info,
                    "stroke": stats,
                    "undo_depth": undo_depth
                }))
            }
            "list_curves" => {
                let doc = self.doc()?;
                let list = doc.curves_info()?;
                Ok(json!({ "curves": list, "count": list.len() }))
            }
            "remove_curve" => {
                let index = args
                    .get("index")
                    .and_then(Value::as_u64)
                    .ok_or_else(|| "`index` (integer) is required".to_owned())?
                    as usize;
                let (info, undo_depth) = {
                    let doc = self.doc()?;
                    let info = doc.remove_curve(index)?;
                    (info, doc.undo_depth())
                };
                self.autosave()?;
                Ok(json!({ "removed": info, "undo_depth": undo_depth }))
            }
            "set_dynamic_topology" => {
                let (mut value, undo_depth) = {
                    let doc = self.doc()?;
                    let mut dt = doc.dynamic_topology().clone();
                    if let Some(b) = args.get("enabled").and_then(Value::as_bool) {
                        dt.enabled = b;
                    }
                    if let Some(v) = args.get("min_radius_voxels").and_then(Value::as_f64) {
                        dt.min_radius_voxels = v as f32;
                    }
                    if let Some(v) = args.get("max_res").and_then(Value::as_f64) {
                        dt.max_res = v as f32;
                    }
                    if let Some(v) = args.get("max_steps").and_then(Value::as_u64) {
                        dt.max_steps = v as u32;
                    }
                    let dt = doc.set_dynamic_topology(dt)?;
                    let value = json!({
                        "enabled": dt.enabled,
                        "min_radius_voxels": dt.min_radius_voxels,
                        "max_res": dt.max_res,
                        "max_steps": dt.max_steps,
                        "res": doc.volume.res,
                        "level": doc.active_level()
                    });
                    (value, doc.undo_depth())
                };
                self.autosave()?;
                value["undo_depth"] = json!(undo_depth);
                Ok(value)
            }
            "refine_topology" => {
                let (before, refined, undo_depth) = {
                    let doc = self.doc()?;
                    let before = doc.volume.res;
                    let refined = doc.refine_active_level()?;
                    (before, refined, doc.undo_depth())
                };
                self.autosave()?;
                Ok(json!({
                    "previous_res": before,
                    "res": refined,
                    "refined": true,
                    "undo_depth": undo_depth
                }))
            }
            "export_mask_map" => {
                let out = req_str(args, "out")?;
                let res = arg_u32(args, "res", 1024)?;
                if !(16..=4096).contains(&res) {
                    return Err(format!("`res` must be between 16 and 4096 (got {res})"));
                }
                let doc = self.doc()?;
                let uv = doc.uv_layout().ok_or_else(|| {
                    "No UV layout: call unwrap_uv first, or pass clear to remove it.".to_owned()
                })?;
                let mesh = gouge_mesh::extract_doc_mesh(doc, false);
                let t = Instant::now();
                let png = gouge_mesh::export_mask_map(&doc.volume, &mesh, uv, res)?;
                std::fs::create_dir_all(&out).map_err(|e| format!("cannot create {out}: {e}"))?;
                let file = Path::new(&out).join("mask.png");
                std::fs::write(&file, &png)
                    .map_err(|e| format!("cannot write {}: {e}", file.display()))?;
                let ms = t.elapsed().as_secs_f64() * 1000.0;
                Ok(json!({
                    "file": file.display().to_string(),
                    "resolution": res,
                    "bytes": png.len(),
                    "masked_cells": masked_cell_count_mcp(&doc.volume),
                    "mask_blocks": doc.volume.stats().mask_blocks,
                    "ms": ms
                }))
            }
            "import_mask_map" => {
                let png_path = req_str(args, "png")?;
                let (value, undo_depth) = {
                    let doc = self.doc()?;
                    let uv = doc.uv_layout().cloned().ok_or_else(|| {
                        "No UV layout: call unwrap_uv first, or pass clear to remove it.".to_owned()
                    })?;
                    let png = std::fs::read(&png_path)
                        .map_err(|e| format!("cannot read {png_path}: {e}"))?;
                    let t = Instant::now();
                    let mesh = gouge_mesh::extract_doc_mesh(doc, false);
                    let cells = gouge_mesh::import_mask_map(&doc.volume, &mesh, &uv, &png)?;
                    let stats = doc.paint_mask_cells(&cells)?;
                    let ms = t.elapsed().as_secs_f64() * 1000.0;
                    let value = json!({
                        "png": png_path,
                        "cells": cells.len(),
                        "protected_cells": stats.protected_cells,
                        "mask_blocks": stats.mask_blocks,
                        "ms": ms
                    });
                    (value, doc.undo_depth())
                };
                self.autosave()?;
                let mut value = value;
                value["undo_depth"] = json!(undo_depth);
                Ok(value)
            }
            "add_deformer" => {
                let kind_name = req_str(args, "kind")?;
                let kind = DeformerKind::parse(&kind_name).ok_or_else(|| {
                    format!("unknown deformer kind '{kind_name}' (bend, twist, taper or squash)")
                })?;
                let axis_name = args.get("axis").and_then(Value::as_str).unwrap_or("y");
                let axis = DeformAxis::parse(axis_name)
                    .ok_or_else(|| format!("unknown axis '{axis_name}' (x, y or z)"))?;
                let strength = args
                    .get("strength")
                    .and_then(Value::as_f64)
                    .ok_or_else(|| "`strength` (number) is required".to_owned())?
                    as f32;
                let (list, undo_depth) = {
                    let doc = self.doc()?;
                    let list = doc.add_deformer(kind, axis, strength)?;
                    (list, doc.undo_depth())
                };
                self.autosave()?;
                Ok(json!({ "deformers": list, "undo_depth": undo_depth }))
            }
            "set_deformer" => {
                let index = args
                    .get("index")
                    .and_then(Value::as_u64)
                    .ok_or_else(|| "`index` (integer) is required".to_owned())?
                    as usize;
                let kind = match args.get("kind").and_then(Value::as_str) {
                    Some(k) => Some(
                        DeformerKind::parse(k)
                            .ok_or_else(|| format!("unknown deformer kind '{k}'"))?,
                    ),
                    None => None,
                };
                let axis = match args.get("axis").and_then(Value::as_str) {
                    Some(a) => {
                        Some(DeformAxis::parse(a).ok_or_else(|| format!("unknown axis '{a}'"))?)
                    }
                    None => None,
                };
                let strength = args
                    .get("strength")
                    .and_then(Value::as_f64)
                    .map(|v| v as f32);
                let (list, undo_depth) = {
                    let doc = self.doc()?;
                    let list = doc.set_deformer(index, kind, axis, strength)?;
                    (list, doc.undo_depth())
                };
                self.autosave()?;
                Ok(json!({ "deformers": list, "undo_depth": undo_depth }))
            }
            "remove_deformer" => {
                let index = args
                    .get("index")
                    .and_then(Value::as_u64)
                    .ok_or_else(|| "`index` (integer) is required".to_owned())?
                    as usize;
                let (list, undo_depth) = {
                    let doc = self.doc()?;
                    let list = doc.remove_deformer(index)?;
                    (list, doc.undo_depth())
                };
                self.autosave()?;
                Ok(json!({ "deformers": list, "undo_depth": undo_depth }))
            }
            "list_deformers" => {
                let doc = self.doc()?;
                Ok(
                    json!({ "count": doc.deformers().len(), "deformers": doc.deformers(), "undo_depth": doc.undo_depth() }),
                )
            }
            "bake_deformers" => {
                let (stats, undo_depth) = {
                    let doc = self.doc()?;
                    let stats = doc.bake_deformers()?;
                    (stats, doc.undo_depth())
                };
                self.autosave()?;
                let mut value = serde_json::to_value(&stats).map_err(|e| e.to_string())?;
                value["undo_depth"] = json!(undo_depth);
                Ok(value)
            }
            "extract_shell" => {
                let thickness = args
                    .get("thickness")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.05) as f32;
                let smooth = args.get("smooth").and_then(Value::as_u64).unwrap_or(1) as u32;
                let source_name = args.get("source").and_then(Value::as_str).unwrap_or("mask");
                let source = ShellSource::parse(source_name).ok_or_else(|| {
                    format!("unknown shell source '{source_name}' (mask, paint or any)")
                })?;
                let opts = ShellOptions {
                    thickness,
                    smooth,
                    source,
                    copy: args.get("copy").and_then(Value::as_bool).unwrap_or(true),
                };
                let (stats, subtool, undo_depth, triangles) = {
                    let doc = self.doc()?;
                    let stats = doc.extract_shell(&opts)?;
                    let mesh = gouge_mesh::extract_doc_mesh(doc, false);
                    (
                        stats,
                        doc.active_subtool(),
                        doc.undo_depth(),
                        mesh.triangle_count(),
                    )
                };
                self.autosave()?;
                let mut value = serde_json::to_value(&stats).map_err(|e| e.to_string())?;
                value["subtool"] = json!(subtool);
                value["triangles"] = json!(triangles);
                value["undo_depth"] = json!(undo_depth);
                Ok(value)
            }
            "thickness_check" => {
                let opts = ThicknessOptions {
                    min_thickness: args
                        .get("min_thickness")
                        .and_then(Value::as_f64)
                        .unwrap_or(0.04) as f32,
                    cavity_threshold: args
                        .get("cavity_threshold")
                        .and_then(Value::as_f64)
                        .unwrap_or(1.0) as f32,
                    max_regions: args
                        .get("max_regions")
                        .and_then(Value::as_u64)
                        .unwrap_or(16) as usize,
                    rays: args
                        .get("rays")
                        .and_then(Value::as_u64)
                        .unwrap_or(5)
                        .min(255) as u8,
                    cone_deg: args.get("cone_deg").and_then(Value::as_f64).unwrap_or(30.0) as f32,
                };
                let mark = args.get("mark").and_then(Value::as_bool).unwrap_or(false);
                let (report, undo_depth) = {
                    let doc = self.doc()?;
                    let report = doc.thickness_check(&opts, mark)?;
                    (report, doc.undo_depth())
                };
                self.autosave()?;
                let mut value = serde_json::to_value(&report).map_err(|e| e.to_string())?;
                value["undo_depth"] = json!(undo_depth);
                Ok(value)
            }
            "pick_seam_edge" => {
                let doc = self.doc()?;
                let mesh = gouge_mesh::extract_doc_mesh(doc, false);
                if mesh.positions.is_empty() {
                    return Err(
                        "cannot pick a seam edge: the active level has no surface".to_owned()
                    );
                }
                let pick = if args.get("origin").is_some() && args.get("direction").is_some() {
                    let origin = vec3_from_arg(args, "origin")?;
                    let direction = vec3_from_arg(args, "direction")?;
                    gouge_mesh::pick_seam_edge(&mesh, origin, direction)
                } else if let Some(view) = args.get("view").and_then(Value::as_str) {
                    let u = arg_f32(args, "u", 0.5)?;
                    let v = arg_f32(args, "v", 0.5)?;
                    gouge_mesh::pick_seam_edge_in_view(&mesh, view, u, v)
                } else {
                    return Err(
                        "pass `origin` and `direction` (arrays of 3 numbers), or `view` with `u` and `v` (0..1)"
                            .to_owned(),
                    );
                }
                .ok_or_else(|| "the pick ray did not hit the surface".to_owned())?;
                let add = args.get("add").and_then(Value::as_bool).unwrap_or(true);
                let added = if add {
                    let stats = doc.add_seams(&[[pick.points[0], pick.points[1]]])?;
                    stats.added
                } else {
                    0
                };
                let info = doc.seams_info();
                let undo_depth = doc.undo_depth();
                self.autosave()?;
                Ok(json!({
                    "pick": {
                        "triangle": pick.triangle,
                        "edge": pick.edge,
                        "edge_slot": pick.edge_slot,
                        "points": pick.points,
                        "midpoint": pick.midpoint,
                        "length": pick.length
                    },
                    "added": added,
                    "segments": info.segments,
                    "total_length": info.total_length,
                    "undo_depth": undo_depth
                }))
            }
            "list_uv_islands" => {
                let set = match args.get("uv_set") {
                    None | Some(Value::Null) => None,
                    Some(v) => Some(
                        v.as_u64()
                            .ok_or_else(|| "`uv_set` must be a non-negative integer".to_owned())?
                            as usize,
                    ),
                };
                let doc = self.doc()?;
                let active = doc.active_uv_set();
                let idx = set.unwrap_or(active);
                let mut uv = doc.uv_layout_at(idx).cloned().ok_or_else(|| {
                    if doc.uv_set_count() == 0 {
                        "no UV layout: call unwrap_uv first".to_owned()
                    } else {
                        format!(
                            "UV set {idx} does not exist (the subtool has {} set(s))",
                            doc.uv_set_count()
                        )
                    }
                })?;
                let mesh = gouge_mesh::extract_doc_mesh(doc, false);
                if uv.matches_mesh(mesh.positions.len(), mesh.triangle_count()) {
                    gouge_mesh::ensure_tri_island(&mesh, &mut uv);
                }
                Ok(json!({
                "uv_set": idx,
                "count": uv.islands.len(),
                "island_limit": UV_ISLAND_LIMIT,
                "island_limit_exceeded": uv.islands.len() > UV_ISLAND_LIMIT,
                "active_tile": uv.active_tile,
                            "active_udim": gouge_core::uv::udim_label(uv.active_tile),
                            "udim": uv.is_udim(),
                            "tiles": tiles_value(&uv),
                            "coverage": uv.coverage,
                            "islands": islands_value(&uv)
                        }))
            }
            "edit_island" => {
                let island = args
                    .get("island")
                    .and_then(Value::as_u64)
                    .ok_or_else(|| "`island` (integer) is required".to_owned())?
                    as usize;
                let edit_name = req_str(args, "edit")?;
                let snap = arg_f32(args, "snap", 0.0)?;
                let edit = match edit_name.as_str() {
                    "move" => gouge_mesh::IslandEdit::Move {
                        du: arg_f32(args, "du", 0.0)?,
                        dv: arg_f32(args, "dv", 0.0)?,
                    },
                    "rotate" => gouge_mesh::IslandEdit::Rotate {
                        deg: arg_f32(args, "deg", 0.0)?,
                    },
                    "scale" => gouge_mesh::IslandEdit::Scale {
                        factor: arg_f32(args, "factor", 1.0)?,
                    },
                    other => {
                        return Err(format!(
                            "unknown island edit '{other}' (expected move, rotate or scale)"
                        ))
                    }
                };
                let (result, tiles, active_tile, coverage, undo_depth) = {
                    let doc = self.doc()?;
                    let mesh = gouge_mesh::extract_doc_mesh(doc, false);
                    let mut uv = doc
                        .uv_layout()
                        .cloned()
                        .ok_or_else(|| "no UV layout: call unwrap_uv first".to_owned())?;
                    gouge_mesh::ensure_tri_island(&mesh, &mut uv);
                    let result = gouge_mesh::edit_island(&mut uv, island, edit, snap)?;
                    let tiles = tiles_value(&uv);
                    let active_tile = uv.active_tile;
                    let coverage = uv.coverage;
                    doc.replace_active_uv_layout(uv, "edit UV island")?;
                    (result, tiles, active_tile, coverage, doc.undo_depth())
                };
                self.autosave()?;
                Ok(json!({
                    "edit": edit_name,
                    "island": result.island,
                    "bbox_before": result.bbox_before,
                    "bbox_after": result.bbox_after,
                    "snapped": result.snapped,
                    "snap": snap,
                    "tiles": tiles,
                    "active_tile": active_tile,
                    "active_udim": gouge_core::uv::udim_label(active_tile),
                    "coverage": coverage,
                    "undo_depth": undo_depth
                }))
            }
            "pack_uv" => {
                let margin_px = arg_f32(args, "margin_px", 2.0)?;
                let rotate_to_fit = args
                    .get("rotate_to_fit")
                    .and_then(Value::as_bool)
                    .unwrap_or(true);
                let cross_tile = args
                    .get("cross_tile")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let strong = args.get("strong").and_then(Value::as_bool).unwrap_or(false);
                let tile_count = match args.get("tiles") {
                    None | Some(Value::Null) => 0u32,
                    Some(v) => {
                        let n = v
                            .as_u64()
                            .ok_or_else(|| "`tiles` must be an integer".to_owned())?;
                        if !matches!(n, 0 | 1 | 2 | 4 | 8) {
                            return Err(format!("`tiles` {n} is not supported (use 0, 2, 4 or 8)"));
                        }
                        if n == 1 {
                            0
                        } else {
                            n as u32
                        }
                    }
                };
                let weights = {
                    let d = gouge_mesh::PackCostWeights::default();
                    let w = args.get("weights");
                    let get = |key: &str, default: f32| {
                        w.and_then(|v| v.get(key))
                            .and_then(Value::as_f64)
                            .map(|v| v as f32)
                            .unwrap_or(default)
                    };
                    gouge_mesh::PackCostWeights {
                        fill: get("fill", d.fill),
                        distortion: get("distortion", d.distortion),
                        seam: get("seam", d.seam),
                    }
                };
                let strong_opts = gouge_mesh::StrongPackOptions {
                    margin_px,
                    rotate_to_fit,
                    tile_count,
                    weights,
                };
                strong_opts.validate()?;
                let (stats, coverage, undo_depth) = {
                    let doc = self.doc()?;
                    let mesh = gouge_mesh::extract_doc_mesh(doc, false);
                    let mut uv = doc
                        .uv_layout()
                        .cloned()
                        .ok_or_else(|| "no UV layout: call unwrap_uv first".to_owned())?;
                    let stats = if strong {
                        gouge_mesh::strong_pack_uv(&mesh, &mut uv, &strong_opts)?
                    } else {
                        let opts = gouge_mesh::UvPackOptions {
                            margin_px,
                            rotate_to_fit,
                            cross_tile,
                        };
                        gouge_mesh::repack_uv(&mesh, &mut uv, &opts)?
                    };
                    let coverage = uv.coverage;
                    doc.replace_active_uv_layout(uv, "pack UV islands")?;
                    (stats, coverage, doc.undo_depth())
                };
                self.autosave()?;
                Ok(json!({
                    "packer": if strong { "strong" } else { "shelf" },
                    "strong": strong,
                    "tiles": stats.tiles,
                    "udim_tiles": stats.tiles.iter().map(|&t| gouge_core::uv::udim_label(t)).collect::<Vec<u32>>(),
                    "target_tiles": tile_count,
                    "islands": stats.islands,
                    "fill_ratio": stats.fill_ratio,
                    "coverage": coverage,
                    "atlas_size": stats.atlas_size,
                    "margin_px": margin_px,
                    "rotate_to_fit": stats.rotate_to_fit,
                    "cross_tile": stats.cross_tile,
                    "cost": stats.cost.as_ref().map(pack_cost_value),
                    "weights": if strong { Some(json!({"fill": weights.fill, "distortion": weights.distortion, "seam": weights.seam})) } else { None },
                    "island_limit": UV_ISLAND_LIMIT,
                    "undo_depth": undo_depth
                }))
            }
            "set_island_tile" => {
                let island = args
                    .get("island")
                    .and_then(Value::as_u64)
                    .ok_or_else(|| "`island` (integer) is required".to_owned())?
                    as usize;
                let tile = arg_udim_tile(args, "udim")?;
                let (tiles, coverage, undo_depth) = {
                    let doc = self.doc()?;
                    let mesh = gouge_mesh::extract_doc_mesh(doc, false);
                    let mut uv = doc
                        .uv_layout()
                        .cloned()
                        .ok_or_else(|| "no UV layout: call unwrap_uv first".to_owned())?;
                    gouge_mesh::ensure_tri_island(&mesh, &mut uv);
                    gouge_mesh::set_island_tile(&mut uv, island, tile)?;
                    let tiles = tiles_value(&uv);
                    let coverage = uv.coverage;
                    doc.replace_active_uv_layout(uv, "assign UV tile")?;
                    (tiles, coverage, doc.undo_depth())
                };
                self.autosave()?;
                Ok(json!({
                    "island": island,
                    "tile": tile,
                    "udim": gouge_core::uv::udim_label(tile),
                    "tiles": tiles,
                    "coverage": coverage,
                    "undo_depth": undo_depth
                }))
            }
            "activate_uv_tile" => {
                let tile = arg_udim_tile(args, "udim")?;
                let (previous, tiles, undo_depth) = {
                    let doc = self.doc()?;
                    let previous = doc.activate_uv_tile(tile)?;
                    let tiles = doc
                        .uv_layout()
                        .map(tiles_value)
                        .unwrap_or_else(|| json!([]));
                    (previous, tiles, doc.undo_depth())
                };
                self.autosave()?;
                Ok(json!({
                    "previous": previous,
                    "previous_udim": gouge_core::uv::udim_label(previous),
                    "active_tile": tile,
                    "active_udim": gouge_core::uv::udim_label(tile),
                    "tiles": tiles,
                    "undo_depth": undo_depth
                }))
            }
            "merge_uv_islands" => {
                let a = args
                    .get("island_a")
                    .and_then(Value::as_u64)
                    .ok_or_else(|| "`island_a` (integer) is required".to_owned())?
                    as usize;
                let b = args
                    .get("island_b")
                    .and_then(Value::as_u64)
                    .ok_or_else(|| "`island_b` (integer) is required".to_owned())?
                    as usize;
                let auto_resolve = args
                    .get("auto_resolve")
                    .and_then(Value::as_bool)
                    .unwrap_or(true)
                    && !args
                        .get("no_resolve")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                let (res, resolve, tiles, coverage, undo_depth) = {
                    let doc = self.doc()?;
                    let mesh = gouge_mesh::extract_doc_mesh(doc, false);
                    let mut uv = doc
                        .uv_layout()
                        .cloned()
                        .ok_or_else(|| "no UV layout: call unwrap_uv first".to_owned())?;
                    gouge_mesh::ensure_tri_island(&mesh, &mut uv);
                    if !gouge_mesh::tri_island_valid(&uv) {
                        return Err(
                            "UV islands cannot be matched to the mesh: call unwrap_uv again"
                                .to_owned(),
                        );
                    }
                    let (res, resolve) =
                        gouge_mesh::merge_islands_resolved(&mesh, &mut uv, a, b, auto_resolve)?;
                    let tiles = tiles_value(&uv);
                    let coverage = uv.coverage;
                    doc.replace_active_uv_layout(uv, "merge UV islands")?;
                    (res, resolve, tiles, coverage, doc.undo_depth())
                };
                self.autosave()?;
                Ok(json!({
                    "action": "merge",
                    "island_a": a,
                    "island_b": b,
                    "island": res.island,
                    "islands_before": res.islands_before,
                    "islands_after": res.islands_after,
                    "island_limit": UV_ISLAND_LIMIT,
                    "auto_resolve": auto_resolve,
                    "resolve": resolve.as_ref().map(resolve_value),
                    "triangles_merged": res.triangles_merged,
                    "mesh_edge": res.mesh_edge,
                    "uv_scale": res.uv_scale,
                    "uv_rotation_deg": res.uv_rotation_deg,
                    "tiles": tiles,
                    "coverage": coverage,
                    "undo_depth": undo_depth
                }))
            }
            "stitch_uv_edges" => {
                let ea = mcp_edge(args, "edge_a")?;
                let eb = mcp_edge(args, "edge_b")?;
                let auto_resolve = args
                    .get("auto_resolve")
                    .and_then(Value::as_bool)
                    .unwrap_or(true)
                    && !args
                        .get("no_resolve")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                let (res, resolve, tiles, coverage, undo_depth) = {
                    let doc = self.doc()?;
                    let mesh = gouge_mesh::extract_doc_mesh(doc, false);
                    let mut uv = doc
                        .uv_layout()
                        .cloned()
                        .ok_or_else(|| "no UV layout: call unwrap_uv first".to_owned())?;
                    gouge_mesh::ensure_tri_island(&mesh, &mut uv);
                    if !gouge_mesh::tri_island_valid(&uv) {
                        return Err(
                            "UV islands cannot be matched to the mesh: call unwrap_uv again"
                                .to_owned(),
                        );
                    }
                    let (res, resolve) =
                        gouge_mesh::stitch_edges_resolved(&mesh, &mut uv, ea, eb, auto_resolve)?;
                    let tiles = tiles_value(&uv);
                    let coverage = uv.coverage;
                    doc.replace_active_uv_layout(uv, "stitch UV edges")?;
                    (res, resolve, tiles, coverage, doc.undo_depth())
                };
                self.autosave()?;
                Ok(json!({
                    "action": "stitch",
                    "edge_a": [ea.0, ea.1],
                    "edge_b": [eb.0, eb.1],
                    "island": res.island,
                    "islands_before": res.islands_before,
                    "islands_after": res.islands_after,
                    "island_limit": UV_ISLAND_LIMIT,
                    "auto_resolve": auto_resolve,
                    "resolve": resolve.as_ref().map(resolve_value),
                    "triangles_merged": res.triangles_merged,
                    "mesh_edge": res.mesh_edge,
                    "uv_scale": res.uv_scale,
                    "uv_rotation_deg": res.uv_rotation_deg,
                    "tiles": tiles,
                    "coverage": coverage,
                    "undo_depth": undo_depth
                }))
            }
            "paint_margin" => {
                let erase = args.get("erase").and_then(Value::as_bool).unwrap_or(false);
                let fallback = arg_f32(args, "fallback", 0.0)?;
                let radius = arg_f32(args, "radius", 0.1)?;
                let value = arg_f32(args, "value", 0.0)?;
                let pts = tool_points(args, "points", "points")?;
                let flat: Vec<[f32; 3]> = pts.iter().map(|p| p.to_array()).collect();
                let (st, info, undo_depth) = {
                    let doc = self.doc()?;
                    let mesh = gouge_mesh::extract_doc_mesh(doc, false);
                    let st = doc.paint_bake_margins(
                        &mesh.positions,
                        &flat,
                        radius,
                        if erase { None } else { Some(value) },
                        fallback,
                    )?;
                    (st, doc.bake_margin_info(fallback), doc.undo_depth())
                };
                self.autosave()?;
                Ok(json!({
                    "action": st.action,
                    "touched": st.touched,
                    "erased": st.erased,
                    "vertices": info.vertices,
                    "painted": info.painted,
                    "unpainted": info.unpainted,
                    "fallback": info.fallback,
                    "min": info.min,
                    "max": info.max,
                    "mean": info.mean,
                    "undo_depth": undo_depth
                }))
            }
            "clear_margin" => {
                let fallback = arg_f32(args, "fallback", 0.0)?;
                let (st, info, undo_depth) = {
                    let doc = self.doc()?;
                    let st = doc.clear_bake_margins()?;
                    (st, doc.bake_margin_info(fallback), doc.undo_depth())
                };
                self.autosave()?;
                Ok(json!({
                    "action": st.action,
                    "erased": st.erased,
                    "vertices": info.vertices,
                    "painted": info.painted,
                    "unpainted": info.unpainted,
                    "fallback": info.fallback,
                    "min": info.min,
                    "max": info.max,
                    "mean": info.mean,
                    "undo_depth": undo_depth
                }))
            }
            "margin_info" => {
                let fallback = arg_f32(args, "fallback", 0.0)?;
                let doc = self.doc()?;
                let info = doc.bake_margin_info(fallback);
                Ok(serde_json::to_value(&info).map_err(|e| e.to_string())?)
            }
            "cage_push" | "cage_smooth" | "cage_inflate" => {
                let envelope = arg_f32(args, "envelope", 0.05)?;
                let fallback_margin = arg_f32(args, "fallback_margin", 0.0)?;
                let delta = arg_f32(args, "delta", 0.02)?;
                let mut moved = 0usize;
                let (info, undo_depth) = {
                    let doc = self.doc()?;
                    let mesh = gouge_mesh::extract_doc_mesh(doc, false);
                    if mesh.positions.is_empty() {
                        return Err("the active level has no mesh to edit the cage on".to_owned());
                    }
                    let mut cage = mcp_current_cage(doc, &mesh, envelope, fallback_margin);
                    if cage.len() != mesh.positions.len() {
                        return Err(format!(
                            "stored cage mesh has {} vertices for a mesh with {} vertices: call cage_reset first",
                            cage.len(),
                            mesh.positions.len()
                        ));
                    }
                    let label = if name == "cage_push" {
                        let pts = tool_points(args, "points", "points")?;
                        let radius = arg_f32(args, "radius", 0.1)?;
                        let flat: Vec<[f32; 3]> = pts.iter().map(|p| p.to_array()).collect();
                        let (next, n) = gouge_mesh::cage_push(&cage, &mesh, &flat, radius, delta);
                        cage = next;
                        moved = n;
                        "push cage mesh"
                    } else if name == "cage_smooth" {
                        let iterations = arg_u32(args, "iterations", 1)?;
                        let factor = arg_f32(args, "factor", 0.5)?;
                        cage = gouge_mesh::cage_smooth(&cage, &mesh, iterations, factor);
                        "smooth cage mesh"
                    } else {
                        cage = gouge_mesh::cage_inflate(&cage, &mesh, delta);
                        "inflate cage mesh"
                    };
                    doc.set_cage_mesh(cage, label)?;
                    let info = doc.cage_info();
                    (info, doc.undo_depth())
                };
                self.autosave()?;
                let action = match name {
                    "cage_push" => "push",
                    "cage_smooth" => "smooth",
                    _ => "inflate",
                };
                Ok(json!({
                    "action": action,
                    "enabled": info.enabled,
                    "vertices": info.vertices,
                    "moved": moved,
                    "delta": delta,
                    "envelope": envelope,
                    "undo_depth": undo_depth
                }))
            }
            "cage_reset" => {
                let (info, undo_depth) = {
                    let doc = self.doc()?;
                    let info = doc.clear_cage_mesh()?;
                    (info, doc.undo_depth())
                };
                self.autosave()?;
                Ok(json!({
                    "action": "reset",
                    "enabled": info.enabled,
                    "vertices": info.vertices,
                    "undo_depth": undo_depth
                }))
            }
            "cage_info" => {
                let doc = self.doc()?;
                let info = doc.cage_info();
                Ok(serde_json::to_value(&info).map_err(|e| e.to_string())?)
            }
            other => Err(format!("Unknown tool '{other}'.")),
        }
    }

    /// World-space projection bake (normal, AO, cavity in one orthographic view).
    fn bake_maps_world(&mut self, out: &str, args: &Value) -> Result<Value, String> {
        let view_name = args.get("view").and_then(Value::as_str).unwrap_or("front");
        let view =
            BakeView::parse(view_name).ok_or_else(|| format!("unknown view '{view_name}'"))?;
        let format_name = args.get("format").and_then(Value::as_str).unwrap_or("png");
        let format = BakeFormat::parse(format_name).ok_or_else(|| {
            format!("unknown format '{format_name}' (expected png, png16 or exr)")
        })?;
        if format != BakeFormat::Png8 {
            return Err(format!(
                "format '{}' is only supported with space: \"uv\" (the world-space bake writes 8-bit PNG)",
                format.label()
            ));
        }
        if args
            .get("normal_space")
            .and_then(Value::as_str)
            .and_then(NormalSpace::parse)
            == Some(NormalSpace::Object)
        {
            return Err("normal_space is only supported with space: \"uv\"".to_owned());
        }
        if args.get("map_res").is_some_and(|v| !v.is_null()) {
            return Err("map_res is only supported with space: \"uv\"".to_owned());
        }
        let maps = parse_maps_arg(args.get("maps"), false)?;
        let mut opts = BakeOptions {
            resolution: arg_u32(args, "res", 1024)?,
            view,
            normal: false,
            ao: false,
            cavity: false,
            ao_directions: arg_u32(args, "ao_directions", 12)?,
            ao_steps: arg_u32(args, "ao_steps", 6)?,
            ao_radius_voxels: arg_f32(args, "ao_radius_voxels", 16.0)?,
            cavity_radius_voxels: arg_f32(args, "cavity_radius_voxels", 4.0)?,
        };
        for name in &maps {
            match name.as_str() {
                "normal" => opts.normal = true,
                "ao" => opts.ao = true,
                "cavity" => opts.cavity = true,
                _ => {}
            }
        }
        let doc = self.doc()?;
        let result = bake_maps(&doc.volume, &opts, &|_| {})?;
        let paths = write_bake_files(Path::new(out), &result.files)?;
        let files: Vec<Value> = result
            .files
            .iter()
            .zip(paths.iter())
            .map(|(f, p)| {
                json!({
                    "map": f.map,
                    "file": f.file_name,
                    "path": p.display().to_string(),
                    "width": f.width,
                    "height": f.height,
                    "bytes": f.bytes,
                    "format": f.format,
                    "ms": result.ms
                })
            })
            .collect();
        Ok(json!({
            "space": "world",
            "resolution": result.resolution,
            "view": result.view,
            "format": "png8",
            "normal_space": "object",
            "files": files,
            "hits": result.hits,
            "coverage": result.coverage,
            "bake_ms": result.ms
        }))
    }

    /// UV-space bake into the saved UV layout: normal (tangent or object space), AO, cavity,
    /// curvature, thickness and vertex-colour maps, each with its own resolution.
    fn bake_maps_uv(&mut self, out: &str, args: &Value) -> Result<Value, String> {
        let format_name = args.get("format").and_then(Value::as_str).unwrap_or("png");
        let format = BakeFormat::parse(format_name).ok_or_else(|| {
            format!("unknown format '{format_name}' (expected png, png16, exr or exr32)")
        })?;
        let normal_name = args
            .get("normal_space")
            .and_then(Value::as_str)
            .unwrap_or("tangent");
        let normal_space = NormalSpace::parse(normal_name).ok_or_else(|| {
            format!("unknown normal_space '{normal_name}' (expected object or tangent)")
        })?;
        let maps = parse_maps_arg(args.get("maps"), true)?;
        let mut selected = [false; 8];
        for name in &maps {
            if let Some(i) = UvBakeOptions::map_index(name) {
                selected[i] = true;
            }
        }
        let ao_wide = args
            .get("ao_wide")
            .and_then(Value::as_bool)
            .unwrap_or(false)
            || selected[6];
        let curvature_wide = args
            .get("curvature_wide")
            .and_then(Value::as_bool)
            .unwrap_or(false)
            || selected[7];
        let mut map_res = [0u32; 8];
        parse_map_res_value(args.get("map_res"), &mut map_res)?;
        let opts = UvBakeOptions {
            resolution: arg_u32(args, "res", 1024)?,
            map_res,
            normal: selected[0],
            ao: selected[1],
            cavity: selected[2],
            curvature: selected[3],
            thickness: selected[4],
            color: selected[5],
            ao_wide,
            curvature_wide,
            ao_wide_radius_voxels: arg_f32(args, "ao_wide_radius", 64.0)?,
            curvature_wide_radius_voxels: arg_f32(args, "curvature_wide_radius", 16.0)?,
            select_only: args.get("select").and_then(Value::as_bool).unwrap_or(false),
            format,
            normal_space,
            ao_directions: arg_u32(args, "ao_directions", 12)?,
            ao_steps: arg_u32(args, "ao_steps", 6)?,
            ao_radius_voxels: arg_f32(args, "ao_radius_voxels", 16.0)?,
            cavity_radius_voxels: arg_f32(args, "cavity_radius_voxels", 4.0)?,
            thickness_steps: arg_u32(args, "thickness_steps", 64)?,
            thickness_max_voxels: arg_f32(args, "thickness_max_voxels", 48.0)?,
            padding: arg_u32(args, "padding", 4)?,
            ao_cone: args
                .get("ao_cone")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            ao_samples: mcp_ao_samples(args, DEFAULT_AO_SAMPLES)?,
            ao_cone_deg: arg_f32(args, "ao_cone_deg", 60.0)?,
            ao_denoise: arg_u32(args, "ao_denoise", 1)?,
            ao_denoise_mode: mcp_ao_denoise_mode(args)?,
            exr_compression: mcp_exr_compression(args)?,
            exr_tiles: args
                .get("exr_tiles")
                .and_then(Value::as_u64)
                .map(|v| v as u32),
            tile_res: mcp_tile_res(args)?,
            material: args
                .get("material")
                .and_then(Value::as_str)
                .map(str::to_owned),
            mirror_reuse: args
                .get("mirror_reuse")
                .and_then(Value::as_bool)
                .unwrap_or(true),
        };
        opts.validate()?;
        let uv_set_arg = args
            .get("uv_set")
            .and_then(Value::as_u64)
            .map(|v| v as usize);
        let doc = self.doc()?;
        let uv_set = uv_set_arg.unwrap_or_else(|| doc.active_uv_set());
        let uv = doc.uv_layout_at(uv_set).ok_or_else(|| {
            if doc.uv_set_count() == 0 {
                "no UV layout: call unwrap_uv first".to_owned()
            } else {
                format!(
                    "UV set {uv_set} does not exist (the subtool has {} set(s))",
                    doc.uv_set_count()
                )
            }
        })?;
        let mesh = gouge_mesh::extract_doc_mesh(doc, false);
        if !uv.matches_mesh(mesh.positions.len(), mesh.triangle_count()) {
            return Err(format!(
                "UV layout is out of date for this mesh ({} triangles; the layout was built for {}): call unwrap_uv again",
                mesh.triangle_count(),
                uv.triangles
            ));
        }
        let result = gouge_mesh::bake_uv_maps(&doc.volume, &mesh, uv, &opts, &|_| {})?;
        let paths = write_bake_files(Path::new(out), &result.files)?;
        let files: Vec<Value> = result
            .files
            .iter()
            .zip(paths.iter())
            .map(|(f, p)| {
                json!({
                    "map": f.map,
                    "file": f.file_name,
                    "path": p.display().to_string(),
                    "width": f.width,
                    "height": f.height,
                    "bytes": f.bytes,
                    "format": f.format,
                    "ms": result.ms
                })
            })
            .collect();
        Ok(json!({
            "space": "uv",
            "resolution": result.resolution,
            "normal_space": result.normal_space,
            "format": result.format,
            "islands": result.islands,
            "uv_set": uv_set,
            "material": opts.material.clone(),
            "mirror_reuse": opts.mirror_reuse,
            "mirror": &result.mirror,
            "is_udim": uv.is_udim(),
            "tiles": tiles_value(uv),
            "select_only": opts.select_only,
            "ao_wide": opts.ao_wide,
            "curvature_wide": opts.curvature_wide,
            "ao_cone": opts.ao_cone,
            "ao_samples": opts.ao_samples,
            "ao_preset": mcp_ao_preset_name(args),
            "ao_cone_deg": opts.ao_cone_deg,
            "ao_denoise": opts.ao_denoise,
            "ao_denoise_mode": opts.ao_denoise_mode.name(),
            "exr_compression": opts.exr_compression.as_str(),
            "exr_tiles": opts.exr_tiles,
            "tile_res": opts
                .tile_res
                .iter()
                .map(|(t, r)| json!([gouge_core::uv::udim_label(*t), r]))
                .collect::<Vec<_>>(),
            "files": files,
            "coverage": result.coverage,
            "map_coverage": result.map_coverage,
            "bake_ms": result.ms
        }))
    }

    /// High-to-low cage bake (`space: "cage"`): the active level mesh is the low mesh, the
    /// high source is a multires level or a separate OBJ mesh.
    fn bake_maps_cage(&mut self, out: &str, args: &Value) -> Result<Value, String> {
        let format_name = args.get("format").and_then(Value::as_str).unwrap_or("png");
        let format = BakeFormat::parse(format_name).ok_or_else(|| {
            format!("unknown format '{format_name}' (expected png, png16, exr or exr32)")
        })?;
        let cage_mode_name = args
            .get("cage_mode")
            .and_then(Value::as_str)
            .unwrap_or("ray");
        let cage_mode = CageMode::parse(cage_mode_name).ok_or_else(|| {
            format!("unknown cage_mode '{cage_mode_name}' (expected ray, offset or mesh)")
        })?;
        let margin = arg_f32(args, "margin", 0.0)?;
        let cage_rays = arg_u32(args, "cage_rays", 5)?;
        let cage_cone = arg_f32(args, "cage_cone", 20.0)?;
        let ao_cone = args
            .get("ao_cone")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let ao_samples = mcp_ao_samples(args, DEFAULT_AO_SAMPLES)?;
        let ao_cone_deg = arg_f32(args, "ao_cone_deg", 60.0)?;
        let ao_denoise = arg_u32(args, "ao_denoise", 1)?;
        let ao_denoise_mode = mcp_ao_denoise_mode(args)?;
        let exr_compression = mcp_exr_compression(args)?;
        let exr_tiles = args
            .get("exr_tiles")
            .and_then(Value::as_u64)
            .map(|v| v as u32);
        let tile_res = mcp_tile_res(args)?;
        let mut sel = [false; 3];
        let maps = args.get("maps");
        if args.get("normal").and_then(Value::as_bool).unwrap_or(false) {
            sel[0] = true;
        }
        if args.get("ao").and_then(Value::as_bool).unwrap_or(false) {
            sel[1] = true;
        }
        if args
            .get("curvature")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            sel[2] = true;
        }
        let any_flag = sel.iter().any(|&b| b);
        let mut names: Vec<String> = Vec::new();
        match maps {
            None | Some(Value::Null) => {
                if !any_flag {
                    names = CAGE_MAP_NAMES.iter().map(|s| (*s).to_owned()).collect();
                }
            }
            Some(Value::Array(items)) => {
                for it in items {
                    let s = it
                        .as_str()
                        .ok_or_else(|| "maps must be an array of names".to_owned())?;
                    push_cage_map(&mut names, s)?;
                }
            }
            Some(Value::String(s)) => {
                for part in s.split(',') {
                    push_cage_map(&mut names, part)?;
                }
            }
            Some(_) => return Err("maps must be an array of names".to_owned()),
        }
        for (i, name) in CAGE_MAP_NAMES.iter().enumerate() {
            if sel[i] && !names.iter().any(|n| n == name) {
                names.push((*name).to_owned());
            }
        }
        let mut map_res = [0u32; 3];
        parse_cage_map_res(args.get("map_res"), &mut map_res)?;
        let envelope = arg_f32(args, "envelope", 0.05)?;
        let mut opts = CageBakeOptions {
            resolution: arg_u32(args, "res", 1024)?,
            map_res,
            envelope,
            normal: names.iter().any(|n| n == "normal"),
            ao: names.iter().any(|n| n == "ao"),
            curvature: names.iter().any(|n| n == "curvature"),
            format,
            ao_directions: arg_u32(args, "ao_directions", 12)?,
            ao_steps: arg_u32(args, "ao_steps", 6)?,
            ao_radius_voxels: arg_f32(args, "ao_radius_voxels", 16.0)?,
            curvature_radius_voxels: arg_f32(args, "cavity_radius_voxels", 4.0)?,
            padding: arg_u32(args, "padding", 4)?,
            select_only: args.get("select").and_then(Value::as_bool).unwrap_or(false),
            mode: cage_mode,
            margin,
            vertex_margin: None,
            cage_mesh: None,
            rays: cage_rays,
            cone_deg: cage_cone,
            ao_cone,
            ao_samples,
            ao_cone_deg,
            ao_denoise,
            ao_denoise_mode,
            exr_compression,
            exr_tiles,
            tile_res,
            material: args
                .get("material")
                .and_then(Value::as_str)
                .map(str::to_owned),
        };
        let high_mesh_path = args
            .get("high_mesh")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let high_level_arg = args
            .get("high_level")
            .and_then(Value::as_u64)
            .map(|v| v as usize);
        let uv_set_arg = args
            .get("uv_set")
            .and_then(Value::as_u64)
            .map(|v| v as usize);
        let doc = self.doc()?;
        opts.vertex_margin = mcp_margin_values(doc);
        opts.cage_mesh = mcp_cage_values(doc);
        opts.validate()?;
        let uv_set = uv_set_arg.unwrap_or_else(|| doc.active_uv_set());
        let uv = doc.uv_layout_at(uv_set).ok_or_else(|| {
            if doc.uv_set_count() == 0 {
                "no UV layout: call unwrap_uv first".to_owned()
            } else {
                format!(
                    "UV set {uv_set} does not exist (the subtool has {} set(s))",
                    doc.uv_set_count()
                )
            }
        })?;
        let low_mesh = gouge_mesh::extract_doc_mesh(doc, false);
        let (high_label, high_mesh_opt, high_volume_idx) = if let Some(path) = &high_mesh_path {
            let mesh = gouge_mesh::load_obj(Path::new(path))?;
            (format!("mesh {path}"), Some(mesh), None)
        } else {
            let count = doc.level_count();
            let idx = match high_level_arg {
                Some(i) => {
                    if i >= count {
                        return Err(format!(
                            "`high_level` {i} is out of range (the document has {count} level(s))"
                        ));
                    }
                    i
                }
                None => {
                    if count < 2 {
                        return Err(
                            "cage baking needs a high source: subdivide first (a higher multires level), pass `high_level`, or pass `high_mesh` with an OBJ file"
                                .to_owned(),
                        );
                    }
                    count - 1
                }
            };
            (format!("level {idx}"), None, Some(idx))
        };
        let result = if let Some(high_mesh) = high_mesh_opt.as_ref() {
            gouge_mesh::bake_cage_maps(
                &low_mesh,
                uv,
                gouge_mesh::CageHigh::Mesh(high_mesh),
                &opts,
                &|_| {},
            )?
        } else {
            let idx = high_volume_idx.expect("high level index");
            let high_vol = doc
                .levels()
                .get(idx)
                .ok_or_else(|| format!("high level {idx} does not exist"))?;
            gouge_mesh::bake_cage_maps(
                &low_mesh,
                uv,
                gouge_mesh::CageHigh::Volume(high_vol),
                &opts,
                &|_| {},
            )?
        };
        let paths = write_bake_files(Path::new(out), &result.files)?;
        let files: Vec<Value> = result
            .files
            .iter()
            .zip(paths.iter())
            .map(|(f, p)| {
                json!({
                    "map": f.map,
                    "file": f.file_name,
                    "path": p.display().to_string(),
                    "width": f.width,
                    "height": f.height,
                    "bytes": f.bytes,
                    "format": f.format,
                    "ms": result.ms
                })
            })
            .collect();
        Ok(json!({
            "space": "cage",
            "resolution": result.resolution,
            "normal_space": result.normal_space,
            "format": result.format,
            "cage_mode": opts.mode.name(),
            "margin": ((margin as f64) * 10000.0).round() / 10000.0,
            "margin_source": if opts.vertex_margin.is_some() { "painted" } else { "fallback" },
            "painted_margins": opts
                .vertex_margin
                .as_ref()
                .map(|m| m.iter().filter(|v| !v.is_nan()).count())
                .unwrap_or(0),
            "cage_mesh_source": if opts.cage_mesh.is_some() { "edited" } else { "auto" },
            "cage_rays": opts.rays,
            "cage_cone": opts.cone_deg,
            "envelope": ((envelope as f64) * 10000.0).round() / 10000.0,
            "high": high_label,
            "uv_set": uv_set,
            "material": opts.material.clone(),
            "select_only": opts.select_only,
            "ao_cone": opts.ao_cone,
            "ao_samples": opts.ao_samples,
            "ao_preset": mcp_ao_preset_name(args),
            "ao_cone_deg": opts.ao_cone_deg,
            "ao_denoise": opts.ao_denoise,
            "ao_denoise_mode": opts.ao_denoise_mode.name(),
            "exr_compression": opts.exr_compression.as_str(),
            "exr_tiles": opts.exr_tiles,
            "tile_res": opts
                .tile_res
                .iter()
                .map(|(t, r)| json!([gouge_core::uv::udim_label(*t), r]))
                .collect::<Vec<_>>(),
            "islands": result.islands,
            "files": files,
            "coverage": result.coverage,
            "map_coverage": result.map_coverage,
            "bake_ms": result.ms
        }))
    }

    /// Handle one JSON-RPC line. Returns the response line, or `None` for notifications.
    pub fn handle_line(&mut self, line: &str) -> Option<String> {
        let line = line.trim();
        if line.is_empty() {
            return None;
        }
        let msg: Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(err) => {
                return Some(
                    json!({"jsonrpc": "2.0", "id": Value::Null, "error": {"code": PARSE_ERROR, "message": format!("Parse error: {err}")}})
                        .to_string(),
                );
            }
        };
        let id = msg.get("id").cloned();
        let method = match msg.get("method").and_then(Value::as_str) {
            Some(m) => m.to_owned(),
            None => {
                let id = id.unwrap_or(Value::Null);
                return Some(error_response(
                    id,
                    INVALID_REQUEST,
                    "Invalid Request: missing method",
                ));
            }
        };
        // Notifications carry no id and need no response.
        if id.is_none() && method.starts_with("notifications/") {
            return None;
        }
        let id = id.unwrap_or(Value::Null);
        let params = msg.get("params").cloned().unwrap_or_else(|| json!({}));
        let response = match method.as_str() {
            "initialize" => {
                let requested = params.get("protocolVersion").and_then(Value::as_str);
                let version = match requested {
                    Some(v) if SUPPORTED_PROTOCOLS.contains(&v) => v,
                    _ => PROTOCOL_VERSION,
                };
                json!({
                    "protocolVersion": version,
                    "capabilities": {"tools": {"listChanged": false}},
                    "serverInfo": {"name": "gouge", "title": "Gouge sculpt engine", "version": VERSION},
                    "instructions": "Sculpt in a sparse voxel volume. Call create_document or open_document first, then apply_stroke, remesh, sculpt_info, export_mesh or render_viewport."
                })
            }
            "ping" => json!({}),
            "tools/list" => json!({"tools": tool_definitions()}),
            "tools/call" => {
                let Some(name) = params.get("name").and_then(Value::as_str) else {
                    return Some(error_response(
                        id,
                        INVALID_PARAMS,
                        "Invalid params: missing tool name",
                    ));
                };
                let args = params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                match self.call_tool(name, &args) {
                    Ok(value) => {
                        let text =
                            serde_json::to_string(&value).unwrap_or_else(|_| "{}".to_owned());
                        json!({
                            "content": [{"type": "text", "text": text}],
                            "isError": false
                        })
                    }
                    Err(message) => json!({
                        "content": [{"type": "text", "text": message}],
                        "isError": true
                    }),
                }
            }
            other => {
                return Some(error_response(
                    id,
                    METHOD_NOT_FOUND,
                    &format!("Method not found: {other}"),
                ));
            }
        };
        Some(json!({"jsonrpc": "2.0", "id": id, "result": response}).to_string())
    }

    /// Run the stdio transport until stdin closes. Returns a process exit code.
    pub fn run_stdio(&mut self) -> i32 {
        let stdin = std::io::stdin();
        let stdout = std::io::stdout();
        let mut out = stdout.lock();
        for line in stdin.lock().lines() {
            let Ok(line) = line else {
                return 1;
            };
            if let Some(resp) = self.handle_line(&line) {
                if writeln!(out, "{resp}").is_err() || out.flush().is_err() {
                    return 1;
                }
            }
        }
        0
    }
}

/// Count protected cells the same way the mask tools do: cells of active blocks whose mask
/// value is 128 or above.
fn masked_cell_count_mcp(vol: &gouge_core::Volume) -> usize {
    let mut cells = 0usize;
    for b in vol.active_coords() {
        if vol.mask_block_at(b).is_none() {
            continue;
        }
        let base = [b[0] * 8, b[1] * 8, b[2] * 8];
        for lx in 0..8i32 {
            for ly in 0..8i32 {
                for lz in 0..8i32 {
                    if vol.mask_at([base[0] + lx, base[1] + ly, base[2] + lz]) >= 128 {
                        cells += 1;
                    }
                }
            }
        }
    }
    cells
}

fn error_response(id: Value, code: i64, message: &str) -> String {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}).to_string()
}

fn parse_vec3_arg(value: Option<&Value>, what: &str) -> Result<glam::Vec3, String> {
    let arr = value
        .and_then(Value::as_array)
        .filter(|a| a.len() == 3)
        .ok_or_else(|| format!("`{what}` must be [x, y, z]."))?;
    let mut out = [0.0f32; 3];
    for i in 0..3 {
        out[i] = arr[i]
            .as_f64()
            .ok_or_else(|| format!("`{what}` coordinates must be numbers."))?
            as f32;
    }
    Ok(glam::Vec3::from_array(out))
}

fn parse_points_value(value: &Value) -> Result<Vec<glam::Vec3>, String> {
    let arr = value
        .as_array()
        .ok_or_else(|| "`points` must be an array of [x, y, z].".to_owned())?;
    if arr.is_empty() {
        return Err("`points` must not be empty.".to_owned());
    }
    arr.iter()
        .map(|p| parse_vec3_arg(Some(p), "point"))
        .collect()
}

/// Parse a colour given as [r,g,b] in 0..1 or a string "#rrggbb" / "r,g,b".
fn parse_color_arg(value: Option<&Value>) -> Result<[f32; 3], String> {
    let v = value.ok_or_else(|| "Pass `color` ([r,g,b] in 0..1 or \"#rrggbb\").".to_owned())?;
    if let Some(arr) = v.as_array() {
        if arr.len() != 3 {
            return Err("`color` array must have 3 numbers (r, g, b) in 0..1.".to_owned());
        }
        let mut out = [0.0f32; 3];
        for i in 0..3 {
            let x = arr[i]
                .as_f64()
                .ok_or_else(|| "`color` components must be numbers.".to_owned())?
                as f32;
            if !x.is_finite() || x < 0.0 {
                return Err("`color` components must be zero or positive.".to_owned());
            }
            out[i] = x.clamp(0.0, 1.0);
        }
        return Ok(out);
    }
    let text = v
        .as_str()
        .ok_or_else(|| "`color` must be [r,g,b] or a string.".to_owned())?
        .trim();
    let hex = text.strip_prefix('#').unwrap_or(text);
    if !text.contains(',') {
        if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(format!(
                "bad colour '{text}' (expected #rrggbb or r,g,b in 0..1)"
            ));
        }
        let mut out = [0.0f32; 3];
        for i in 0..3 {
            out[i] = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16)
                .map_err(|_| format!("bad colour '{text}'"))? as f32
                / 255.0;
        }
        return Ok(out);
    }
    let parts: Vec<&str> = text.split(',').collect();
    if parts.len() != 3 {
        return Err(format!("bad colour '{text}' (expected r,g,b)"));
    }
    let mut vals = [0.0f32; 3];
    for i in 0..3 {
        vals[i] = parts[i]
            .trim()
            .parse::<f32>()
            .map_err(|_| format!("bad colour component '{}'", parts[i]))?;
        if !vals[i].is_finite() || vals[i] < 0.0 {
            return Err(format!("bad colour component '{}'", parts[i]));
        }
    }
    let scale = if vals.iter().any(|&v| v > 1.0) {
        1.0 / 255.0
    } else {
        1.0
    };
    Ok([
        (vals[0] * scale).clamp(0.0, 1.0),
        (vals[1] * scale).clamp(0.0, 1.0),
        (vals[2] * scale).clamp(0.0, 1.0),
    ])
}

fn color_hex(c: [f32; 3]) -> String {
    format!(
        "#{:02x}{:02x}{:02x}",
        (c[0].clamp(0.0, 1.0) * 255.0).round() as u8,
        (c[1].clamp(0.0, 1.0) * 255.0).round() as u8,
        (c[2].clamp(0.0, 1.0) * 255.0).round() as u8
    )
}

fn parse_points_text(text: &str) -> Result<Vec<glam::Vec3>, String> {
    let mut pts = Vec::new();
    for part in text.split(';') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let mut c = [0.0f32; 3];
        let mut n = 0;
        for piece in part.split(',') {
            if n >= 3 {
                return Err(format!("expected 3 coordinates in '{part}'"));
            }
            c[n] = piece
                .trim()
                .parse::<f32>()
                .map_err(|_| format!("invalid number '{}'", piece.trim()))?;
            n += 1;
        }
        if n != 3 {
            return Err(format!("expected 3 coordinates in '{part}'"));
        }
        pts.push(glam::Vec3::from_array(c));
    }
    if pts.is_empty() {
        return Err("no points given".to_owned());
    }
    Ok(pts)
}

/// Convert RGBA8 frames to RGB8 frames for the lossy WebP (VP8) encoder.
fn rgba_frames_to_rgb(frames: &[Vec<u8>]) -> Vec<Vec<u8>> {
    frames
        .iter()
        .map(|f| {
            let mut rgb = Vec::with_capacity(f.len() / 4 * 3);
            for px in f.as_chunks::<4>().0 {
                rgb.extend_from_slice(&px[..3]);
            }
            rgb
        })
        .collect()
}

fn distortion_value(r: &gouge_mesh::UvDistortionReport) -> Value {
    json!({
        "islands": r.islands.iter().map(|i| json!({
            "island": i.island,
            "triangles": i.triangles,
            "angle_mean": i.angle_mean,
            "angle_max": i.angle_max,
            "area_mean": i.area_mean,
            "area_max": i.area_max
        })).collect::<Vec<_>>(),
        "total_angle_mean": r.total_angle_mean,
        "total_angle_max": r.total_angle_max,
        "total_area_mean": r.total_area_mean,
        "total_area_max": r.total_area_max,
        "world_area": r.world_area,
        "uv_area": r.uv_area
    })
}

fn resolve_value(r: &gouge_mesh::ResolveStats) -> Value {
    json!({
        "island": r.island,
        "triangles": r.triangles,
        "angle_before": r.angle_before,
        "angle_after": r.angle_after,
        "area_before": r.area_before,
        "area_after": r.area_after,
        "total_angle_before": r.total_angle_before,
        "total_angle_after": r.total_angle_after,
        "total_area_before": r.total_area_before,
        "total_area_after": r.total_area_after,
        "uv_scale": r.uv_scale,
        "uv_rotation_deg": r.uv_rotation_deg,
        "solved": r.solved
    })
}

fn pack_cost_value(c: &PackCost) -> Value {
    json!({
        "fill_ratio": c.fill_ratio,
        "distortion": c.distortion,
        "seam_length": c.seam_length,
        "seam_ratio": c.seam_ratio,
        "total": c.total,
        "weight_fill": c.weight_fill,
        "weight_distortion": c.weight_distortion,
        "weight_seam": c.weight_seam
    })
}

fn tool_points(args: &Value, key: &str, text_key: &str) -> Result<Vec<glam::Vec3>, String> {
    if let Some(t) = args.get(text_key).and_then(Value::as_str) {
        return parse_points_text(t);
    }
    if let Some(arr) = args.get(key).and_then(Value::as_array) {
        let mut pts = Vec::new();
        for p in arr {
            let c = p
                .as_array()
                .filter(|c| c.len() == 3)
                .ok_or_else(|| format!("each entry in `{key}` must be [x,y,z]"))?;
            pts.push(glam::Vec3::new(
                c[0].as_f64().unwrap_or(0.0) as f32,
                c[1].as_f64().unwrap_or(0.0) as f32,
                c[2].as_f64().unwrap_or(0.0) as f32,
            ));
        }
        if !pts.is_empty() {
            return Ok(pts);
        }
    }
    Err(format!("pass `{key}` or `{text_key}`"))
}

/// Read a required `[x, y, z]` number array argument.
fn vec3_from_arg(args: &Value, key: &str) -> Result<[f32; 3], String> {
    let arr = args
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| format!("`{key}` must be an array of 3 numbers"))?;
    if arr.len() != 3 {
        return Err(format!("`{key}` must be an array of 3 numbers"));
    }
    let mut out = [0.0f32; 3];
    for (i, v) in arr.iter().enumerate() {
        out[i] = v
            .as_f64()
            .ok_or_else(|| format!("`{key}` must be an array of 3 numbers"))?
            as f32;
    }
    Ok(out)
}

/// UDIM labels of the tiles used by a layout.
fn tiles_value(uv: &UvLayout) -> Value {
    json!(uv
        .tiles_used()
        .into_iter()
        .map(gouge_core::uv::udim_label)
        .collect::<Vec<u32>>())
}

/// One summary entry per island with its UDIM tile.
fn islands_value(uv: &UvLayout) -> Value {
    Value::Array(
        uv.islands
            .iter()
            .map(|i| {
                json!({
                    "index": i.index,
                    "triangles": i.triangles,
                    "tile": i.tile,
                    "udim": gouge_core::uv::udim_label(i.tile),
                    "tiles": i.island_tiles().iter().map(|&t| gouge_core::uv::udim_label(t)).collect::<Vec<_>>(),
                    "spans_tiles": i.island_tiles().len() > 1,
                    "bbox": i.bbox,
                    "uv_area": i.uv_area,
                    "world_area": i.world_area,
                    "angle_distortion": i.angle_distortion,
                    "texel_density": i.texel_density
                })
            })
            .collect(),
    )
}

/// Parse a `udim` argument (1001 to 1100) into a tile index.
fn arg_udim_tile(args: &Value, key: &str) -> Result<u32, String> {
    let udim = args
        .get(key)
        .and_then(Value::as_u64)
        .ok_or_else(|| format!("`{key}` (UDIM number 1001 to 1100) is required"))?
        as u32;
    gouge_core::uv::parse_udim(udim).ok_or_else(|| {
        format!(
            "`{key}` {udim} is outside the supported UDIM range 1001..={}",
            gouge_core::uv::UDIM_BASE + gouge_core::uv::MAX_UDIM_TILES - 1
        )
    })
}

/// UV layout statistics without the large corner coordinate array.
fn uv_stats_value(uv: &UvLayout) -> Value {
    let mut v = serde_json::to_value(uv).unwrap_or(Value::Null);
    if let Some(obj) = v.as_object_mut() {
        obj.remove("uvs");
        obj.insert("island_count".to_owned(), json!(uv.islands.len()));
        obj.insert("island_limit".to_owned(), json!(UV_ISLAND_LIMIT));
        obj.insert(
            "island_limit_exceeded".to_owned(),
            json!(uv.islands.len() > UV_ISLAND_LIMIT),
        );
    }
    v
}

fn arg_u32(args: &Value, key: &str, default: u32) -> Result<u32, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(v) => v
            .as_u64()
            .map(|n| n as u32)
            .ok_or_else(|| format!("`{key}` must be a non-negative integer")),
    }
}

fn arg_f32(args: &Value, key: &str, default: f32) -> Result<f32, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(v) => v
            .as_f64()
            .map(|n| n as f32)
            .ok_or_else(|| format!("`{key}` must be a number")),
    }
}

fn mcp_exr_compression(args: &Value) -> Result<ExrCompression, String> {
    match args.get("exr_compression").and_then(Value::as_str) {
        None => Ok(ExrCompression::None),
        Some(name) => match name.to_ascii_lowercase().as_str() {
            "none" => Ok(ExrCompression::None),
            "zip" => Ok(ExrCompression::Zip),
            "zips" => Ok(ExrCompression::Zips),
            other => Err(format!(
                "unknown exr_compression '{other}' (expected none, zip or zips)"
            )),
        },
    }
}

fn mcp_tile_res(args: &Value) -> Result<Vec<(u32, u32)>, String> {
    let parse_entry = |s: &str| -> Result<(u32, u32), String> {
        let (tile_text, res_text) = s
            .split_once('=')
            .or_else(|| s.split_once(':'))
            .ok_or_else(|| format!("bad tile_res entry '{s}' (expected UDIM=RES)"))?;
        let tile_n: u32 = tile_text
            .trim()
            .parse()
            .map_err(|_| format!("bad tile '{tile_text}' in tile_res"))?;
        let res: u32 = res_text
            .trim()
            .parse()
            .map_err(|_| format!("bad resolution '{res_text}' in tile_res"))?;
        Ok((tile_n, res))
    };
    let tile_index = |n: u32| -> Result<u32, String> {
        if n >= 1000 {
            gouge_core::uv::parse_udim(n).ok_or_else(|| {
                format!(
                    "tile_res UDIM {n} is outside 1001..={}",
                    gouge_core::uv::udim_label(gouge_core::uv::MAX_UDIM_TILES - 1)
                )
            })
        } else if n < gouge_core::uv::MAX_UDIM_TILES {
            Ok(n)
        } else {
            Err(format!("tile_res tile {n} is outside 0..99"))
        }
    };
    match args.get("tile_res") {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::String(s)) => s
            .split(',')
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .map(|p| {
                let (t, r) = parse_entry(p)?;
                Ok((tile_index(t)?, r))
            })
            .collect(),
        Some(Value::Array(items)) => items
            .iter()
            .map(|v| match v {
                Value::String(s) => {
                    let (t, r) = parse_entry(s)?;
                    Ok((tile_index(t)?, r))
                }
                Value::Array(a) if a.len() == 2 => {
                    let t = a[0]
                        .as_u64()
                        .ok_or_else(|| "tile_res tile must be an integer".to_owned())?
                        as u32;
                    let r = a[1]
                        .as_u64()
                        .ok_or_else(|| "tile_res resolution must be an integer".to_owned())?
                        as u32;
                    Ok((tile_index(t)?, r))
                }
                _ => Err("each tile_res entry must be \"UDIM=RES\" or [UDIM, RES]".to_owned()),
            })
            .collect(),
        Some(Value::Object(obj)) => obj
            .iter()
            .map(|(k, v)| {
                let t: u32 = k
                    .trim()
                    .parse()
                    .map_err(|_| format!("bad tile '{k}' in tile_res"))?;
                let r = v
                    .as_u64()
                    .ok_or_else(|| "tile_res resolution must be an integer".to_owned())?
                    as u32;
                Ok((tile_index(t)?, r))
            })
            .collect(),
        Some(_) => {
            Err("`tile_res` must be an object, an array or a \"UDIM=RES,...\" string".to_owned())
        }
    }
}

fn mcp_ao_preset_name(args: &Value) -> &'static str {
    match args.get("ao_preset").and_then(Value::as_str) {
        Some(name) => AoQualityPreset::parse(name)
            .map(|p| p.name())
            .unwrap_or("custom"),
        None => {
            if args
                .get("ao_samples")
                .map(|v| !v.is_null())
                .unwrap_or(false)
            {
                "custom"
            } else {
                "default"
            }
        }
    }
}

fn mcp_ao_samples(args: &Value, default: u32) -> Result<u32, String> {
    let explicit = args
        .get("ao_samples")
        .and_then(Value::as_u64)
        .map(|v| v as u32);
    match args.get("ao_preset").and_then(Value::as_str) {
        None => Ok(explicit.unwrap_or(default)),
        Some(name) => {
            let p = AoQualityPreset::parse(name).ok_or_else(|| {
                format!("unknown ao_preset '{name}' (expected default, quality or high)")
            })?;
            Ok(match p {
                AoQualityPreset::Default => explicit.unwrap_or(p.samples()),
                _ => p.samples(),
            })
        }
    }
}

fn mcp_ao_denoise_mode(args: &Value) -> Result<AoDenoiseMode, String> {
    match args.get("ao_denoise_mode").and_then(Value::as_str) {
        None => Ok(AoDenoiseMode::default()),
        Some(name) => AoDenoiseMode::parse(name).ok_or_else(|| {
            format!("unknown ao_denoise_mode '{name}' (expected blur or bilateral)")
        }),
    }
}

/// Pick an edge given as `[triangle, slot]` or `"triangle:slot"`.
fn mcp_edge(args: &Value, key: &str) -> Result<(usize, usize), String> {
    match args.get(key) {
        Some(Value::String(s)) => {
            let (tri_text, slot_text) = s
                .split_once(':')
                .ok_or_else(|| format!("bad `{key}` '{s}' (expected \"TRI:SLOT\")"))?;
            let tri: usize = tri_text
                .trim()
                .parse()
                .map_err(|_| format!("bad `{key}` triangle '{tri_text}'"))?;
            let slot: usize = slot_text
                .trim()
                .parse()
                .map_err(|_| format!("bad `{key}` slot '{slot_text}'"))?;
            Ok((tri, slot))
        }
        Some(Value::Array(a)) if a.len() == 2 => {
            let tri = a[0]
                .as_u64()
                .ok_or_else(|| format!("`{key}` triangle must be an integer"))?
                as usize;
            let slot = a[1]
                .as_u64()
                .ok_or_else(|| format!("`{key}` slot must be an integer"))?
                as usize;
            Ok((tri, slot))
        }
        _ => Err(format!(
            "`{key}` is required: [triangle, slot] or \"triangle:slot\""
        )),
    }
}

fn mcp_margin_values(doc: &SculptDoc) -> Option<Vec<f32>> {
    let margins = doc.bake_margins();
    if margins.is_empty() {
        None
    } else {
        Some(margins.to_vec())
    }
}

fn mcp_cage_values(doc: &SculptDoc) -> Option<Vec<[f32; 3]>> {
    let cage = doc.cage_mesh();
    if cage.is_empty() {
        None
    } else {
        Some(cage.to_vec())
    }
}

fn mcp_current_cage(
    doc: &SculptDoc,
    low: &Mesh,
    envelope: f32,
    fallback_margin: f32,
) -> Vec<[f32; 3]> {
    if !doc.cage_mesh().is_empty() {
        doc.cage_mesh().to_vec()
    } else {
        let margins = mcp_margin_values(doc);
        gouge_mesh::auto_cage(low, envelope, margins.as_deref(), fallback_margin)
    }
}

/// Parse the `maps` argument (array of names or a comma list, or "all"). World space accepts
/// normal, ao and cavity; UV space also accepts curvature, thickness and color.
fn parse_maps_arg(value: Option<&Value>, uv: bool) -> Result<Vec<String>, String> {
    let defaults: &[&str] = if uv {
        &["normal", "ao", "cavity", "curvature", "thickness"]
    } else {
        &["normal", "ao", "cavity"]
    };
    let known: &[&str] = if uv {
        &[
            "normal",
            "ao",
            "cavity",
            "curvature",
            "thickness",
            "color",
            "ao_wide",
            "curvature_wide",
        ]
    } else {
        &["normal", "ao", "cavity"]
    };
    let mut names: Vec<String> = Vec::new();
    fn add(names: &mut Vec<String>, known: &[&str], uv: bool, raw: &str) -> Result<(), String> {
        let name = raw.trim();
        if name.is_empty() {
            return Ok(());
        }
        if name == "all" {
            for k in known {
                if !names.iter().any(|n| n == k) {
                    names.push((*k).to_owned());
                }
            }
            return Ok(());
        }
        if !known.contains(&name) {
            return Err(if uv {
                format!(
                    "unknown map '{name}' (expected normal, ao, cavity, curvature, thickness, color, ao_wide, curvature_wide or all)"
                )
            } else if matches!(
                name,
                "curvature" | "thickness" | "color" | "ao_wide" | "curvature_wide"
            ) {
                format!("map '{name}' is only available in UV-space baking (space: \"uv\")")
            } else {
                format!("unknown map '{name}' (expected normal, ao, cavity or all in world space)")
            });
        }
        if !names.iter().any(|n| n == name) {
            names.push(name.to_owned());
        }
        Ok(())
    }
    match value {
        None | Some(Value::Null) => {
            for k in defaults {
                names.push((*k).to_owned());
            }
        }
        Some(Value::Array(items)) => {
            for it in items {
                let s = it
                    .as_str()
                    .ok_or_else(|| "maps must be an array of names".to_owned())?;
                add(&mut names, known, uv, s)?;
            }
        }
        Some(Value::String(s)) => {
            for name in s.split(',') {
                add(&mut names, known, uv, name)?;
            }
        }
        Some(_) => return Err("maps must be an array of names".to_owned()),
    }
    Ok(names)
}

/// Parse `map_res`: an object of map -> resolution, or a "normal=2048,ao=1024" string.
fn parse_map_res_value(value: Option<&Value>, map_res: &mut [u32; 8]) -> Result<(), String> {
    match value {
        None | Some(Value::Null) => Ok(()),
        Some(Value::Object(obj)) => {
            for (name, v) in obj {
                let idx = UvBakeOptions::map_index(name).ok_or_else(|| {
                    format!(
                        "unknown map '{name}' in map_res (expected normal, ao, cavity, curvature, thickness, color, ao_wide or curvature_wide)"
                    )
                })?;
                let res = v
                    .as_u64()
                    .ok_or_else(|| format!("map_res.{name} must be a non-negative integer"))?
                    as u32;
                map_res[idx] = res;
            }
            Ok(())
        }
        Some(Value::String(s)) => {
            for part in s.split(',') {
                let part = part.trim();
                if part.is_empty() {
                    continue;
                }
                let (name, val) = part.split_once('=').ok_or_else(|| {
                    format!("bad map_res '{part}' (expected map=resolution, e.g. normal=2048)")
                })?;
                let idx = UvBakeOptions::map_index(name.trim()).ok_or_else(|| {
                    format!(
                        "unknown map '{}' in map_res (expected normal, ao, cavity, curvature, thickness, color, ao_wide or curvature_wide)",
                        name.trim()
                    )
                })?;
                let res: u32 = val
                    .trim()
                    .parse()
                    .map_err(|_| format!("bad resolution '{}' in map_res", val.trim()))?;
                map_res[idx] = res;
            }
            Ok(())
        }
        Some(_) => Err(
            "map_res must be an object of map -> resolution or a \"map=res,...\" string".to_owned(),
        ),
    }
}

fn push_cage_map(names: &mut Vec<String>, raw: &str) -> Result<(), String> {
    let name = raw.trim();
    if name.is_empty() {
        return Ok(());
    }
    if name == "all" {
        for k in CAGE_MAP_NAMES {
            if !names.iter().any(|n| n == k) {
                names.push(k.to_owned());
            }
        }
        return Ok(());
    }
    if !CAGE_MAP_NAMES.contains(&name) {
        if matches!(
            name,
            "cavity" | "thickness" | "color" | "ao_wide" | "curvature_wide"
        ) {
            return Err(format!(
                "map '{name}' is not available in cage baking (expected normal, ao, curvature or all)"
            ));
        }
        return Err(format!(
            "unknown map '{name}' (expected normal, ao, curvature or all in cage space)"
        ));
    }
    if !names.iter().any(|n| n == name) {
        names.push(name.to_owned());
    }
    Ok(())
}

fn parse_cage_map_res(value: Option<&Value>, map_res: &mut [u32; 3]) -> Result<(), String> {
    match value {
        None | Some(Value::Null) => Ok(()),
        Some(Value::Object(obj)) => {
            for (name, v) in obj {
                let idx = CageBakeOptions::map_index(name).ok_or_else(|| {
                    format!("unknown map '{name}' in map_res (expected normal, ao or curvature for cage baking)")
                })?;
                let res = v
                    .as_u64()
                    .ok_or_else(|| format!("map_res.{name} must be a non-negative integer"))?
                    as u32;
                map_res[idx] = res;
            }
            Ok(())
        }
        Some(Value::String(s)) => {
            for part in s.split(',') {
                let part = part.trim();
                if part.is_empty() {
                    continue;
                }
                let (name, val) = part.split_once('=').ok_or_else(|| {
                    format!("bad map_res '{part}' (expected map=resolution, e.g. normal=2048)")
                })?;
                let idx = CageBakeOptions::map_index(name.trim()).ok_or_else(|| {
                    format!(
                        "unknown map '{}' in map_res (expected normal, ao or curvature for cage baking)",
                        name.trim()
                    )
                })?;
                let res: u32 = val
                    .trim()
                    .parse()
                    .map_err(|_| format!("bad resolution '{}' in map_res", val.trim()))?;
                map_res[idx] = res;
            }
            Ok(())
        }
        Some(_) => Err(
            "map_res must be an object of map -> resolution or a \"map=res,...\" string".to_owned(),
        ),
    }
}

fn req_str(args: &Value, key: &str) -> Result<String, String> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| format!("`{key}` is required"))
}

fn stroke_points(args: &Value) -> Result<Vec<glam::Vec3>, String> {
    let arr = args
        .get("points")
        .and_then(Value::as_array)
        .ok_or_else(|| "`points` must be an array of [x, y, z] world points".to_owned())?;
    if arr.is_empty() {
        return Err("`points` must not be empty".to_owned());
    }
    let mut out = Vec::with_capacity(arr.len());
    for p in arr {
        let c = p
            .as_array()
            .filter(|c| c.len() == 3)
            .ok_or_else(|| "each point must be [x, y, z]".to_owned())?;
        let mut v = [0.0f32; 3];
        for i in 0..3 {
            v[i] = c[i]
                .as_f64()
                .ok_or_else(|| "point coordinates must be numbers".to_owned())?
                as f32;
        }
        out.push(glam::Vec3::from_array(v));
    }
    Ok(out)
}

fn stroke_curve(args: &Value) -> Result<FalloffCurve, String> {
    match args.get("falloff_curve") {
        None | Some(Value::Null) => Ok(FalloffCurve::default()),
        Some(Value::String(s)) => {
            let mut pts = Vec::new();
            for (i, part) in s.split(',').enumerate() {
                let (xs, ys) = part
                    .trim()
                    .split_once(':')
                    .ok_or_else(|| format!("falloff curve point {} must be written x:y", i + 1))?;
                let x: f32 = xs
                    .trim()
                    .parse()
                    .map_err(|_| format!("falloff curve point {} has an invalid x", i + 1))?;
                let y: f32 = ys
                    .trim()
                    .parse()
                    .map_err(|_| format!("falloff curve point {} has an invalid y", i + 1))?;
                pts.push((x, y));
            }
            FalloffCurve::from_points(&pts)
        }
        Some(Value::Array(items)) => {
            let mut pts = Vec::with_capacity(items.len());
            for (i, it) in items.iter().enumerate() {
                let pair = it
                    .as_array()
                    .filter(|a| a.len() == 2)
                    .ok_or_else(|| format!("falloff curve point {} must be [x, y]", i + 1))?;
                let x = pair[0]
                    .as_f64()
                    .ok_or_else(|| format!("falloff curve point {} x must be a number", i + 1))?
                    as f32;
                let y = pair[1]
                    .as_f64()
                    .ok_or_else(|| format!("falloff curve point {} y must be a number", i + 1))?
                    as f32;
                pts.push((x, y));
            }
            FalloffCurve::from_points(&pts)
        }
        Some(_) => Err(
            "`falloff_curve` must be an array of [x, y] pairs or a string \"x:y,...\"".to_owned(),
        ),
    }
}

fn stroke_params(args: &Value, doc_symmetry: Symmetry) -> Result<BrushParams, String> {
    let brush_name = args.get("brush").and_then(Value::as_str).unwrap_or("draw");
    let kind =
        BrushKind::parse(brush_name).ok_or_else(|| format!("unknown brush '{brush_name}'"))?;
    let falloff_name = args
        .get("falloff")
        .and_then(Value::as_str)
        .unwrap_or("smooth");
    let falloff =
        Falloff::parse(falloff_name).ok_or_else(|| format!("unknown falloff '{falloff_name}'"))?;
    if falloff == Falloff::Curve && args.get("falloff_curve").is_none_or(Value::is_null) {
        return Err(
            "falloff 'curve' needs `falloff_curve`: [[x, y], ...] (2 to 16 points)".to_owned(),
        );
    }
    let curve = stroke_curve(args)?;
    let clip_mode = match args.get("clip_mode").and_then(Value::as_str) {
        Some(name) => ClipMode::parse(name)
            .ok_or_else(|| format!("unknown clip mode '{name}' (plane or stroke)"))?,
        None => ClipMode::Plane,
    };
    Ok(BrushParams {
        kind,
        radius: args.get("radius").and_then(Value::as_f64).unwrap_or(0.1) as f32,
        strength: args.get("strength").and_then(Value::as_f64).unwrap_or(0.5) as f32,
        falloff,
        spacing: args.get("spacing").and_then(Value::as_f64).unwrap_or(0.25) as f32,
        symmetry_x: args
            .get("symmetry_x")
            .and_then(Value::as_bool)
            .unwrap_or(doc_symmetry.x),
        symmetry_y: args
            .get("symmetry_y")
            .and_then(Value::as_bool)
            .unwrap_or(doc_symmetry.y),
        symmetry_z: args
            .get("symmetry_z")
            .and_then(Value::as_bool)
            .unwrap_or(doc_symmetry.z),
        radial: args
            .get("radial")
            .and_then(Value::as_u64)
            .map(|v| (v as u32).clamp(1, 32))
            .unwrap_or(doc_symmetry.radial_count()),
        lazy: args
            .get("lazy")
            .and_then(Value::as_f64)
            .unwrap_or(0.0)
            .max(0.0) as f32,
        curve,
        clip_mode,
    })
}

/// Export options shared by the CLI and the MCP server.
#[derive(Clone, Debug, Default)]
pub struct ExportOptions {
    /// Write vertex normals in OBJ exports.
    pub normals: bool,
    /// Target triangle ratio for QEM decimation (0.01..1). `None` keeps the mesh as is.
    pub decimate: Option<f32>,
    /// Write quad-dominant faces (OBJ and PLY only; STL stays triangles).
    pub quads: bool,
    /// Per-corner UV coordinates (three per triangle) for OBJ exports of the undecimated
    /// triangle mesh. Ignored for PLY/STL and when `decimate` or `quads` is set.
    pub uvs: Option<Vec<[f32; 2]>>,
}

/// What an export wrote.
#[derive(Clone, Debug, Default)]
pub struct ExportOutcome {
    pub bytes: u64,
    pub triangles_before: usize,
    pub triangles_after: usize,
    pub vertices: usize,
    /// Number of faces written as quads (0 when quads are off or the format is STL).
    pub quads: usize,
    /// True when UV coordinates (`vt`) were written.
    pub uvs: bool,
}

/// Export a mesh with decimation and quad-dominant options.
pub fn export_with_options(
    path: &Path,
    mesh: &Mesh,
    format: &str,
    opts: &ExportOptions,
) -> Result<ExportOutcome, String> {
    if !matches!(format, "obj" | "ply" | "stl") {
        return Err(format!(
            "unsupported export format '{format}' (expected obj, ply or stl)"
        ));
    }
    if opts.quads && format == "stl" {
        return Err(
            "quad-dominant export is only available for OBJ and PLY (STL stays triangles)"
                .to_owned(),
        );
    }
    let triangles_before = mesh.triangle_count();
    let dec = match opts.decimate {
        Some(ratio) => {
            if !(ratio.is_finite() && ratio > 0.0) {
                return Err("decimate ratio must be a positive number".to_owned());
            }
            Some(gouge_mesh::decimate_mesh(mesh, ratio))
        }
        None => None,
    };
    let out_mesh: &Mesh = match &dec {
        Some((m, _)) => m,
        None => mesh,
    };
    let quads = if opts.quads {
        gouge_mesh::quad_faces(out_mesh, 30.0)
            .iter()
            .filter(|f| f.len() == 4)
            .count()
    } else {
        0
    };
    // UVs are per triangle corner of the undecimated triangle mesh; they are only written for
    // OBJ without quad pairing.
    let uvs: Option<&[[f32; 2]]> = if format == "obj" && !opts.quads && dec.is_none() {
        opts.uvs
            .as_deref()
            .filter(|u| u.len() == out_mesh.triangle_count() * 3)
    } else {
        None
    };
    let bytes = if opts.quads {
        match format {
            "obj" => gouge_mesh::write_obj_quads(path, out_mesh, opts.normals, true)?,
            "ply" => gouge_mesh::write_ply_quads(path, out_mesh, true)?,
            _ => unreachable!("format checked above"),
        }
    } else {
        match format {
            "obj" => gouge_mesh::write_obj_uv(path, out_mesh, opts.normals, uvs)?,
            "ply" => gouge_mesh::write_ply(path, out_mesh)?,
            "stl" => gouge_mesh::write_stl(path, out_mesh)?,
            _ => unreachable!("format checked above"),
        }
    };
    Ok(ExportOutcome {
        bytes,
        triangles_before,
        triangles_after: out_mesh.triangle_count(),
        vertices: out_mesh.vertex_count(),
        quads,
        uvs: uvs.is_some(),
    })
}

/// Export a mesh to `path` in the requested format with no decimation or quad pairing.
pub fn export_with_format(
    path: &Path,
    mesh: &Mesh,
    format: &str,
    normals: bool,
) -> Result<u64, String> {
    export_with_options(
        path,
        mesh,
        format,
        &ExportOptions {
            normals,
            ..ExportOptions::default()
        },
    )
    .map(|o| o.bytes)
}
