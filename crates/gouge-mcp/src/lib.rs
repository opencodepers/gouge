//! Built-in Model Context Protocol server for Gouge over stdio.
//!
//! Speaks JSON-RPC 2.0 with one message per line (the MCP stdio transport). Tools mirror the
//! headless CLI: create/open/save documents, brush strokes, remesh, symmetry, undo/redo,
//! sculpt info, mesh export, OBJ import and viewport renders. See docs/MCP.md.

use gouge_core::brush::BrushKind;
use gouge_core::doc::{RemeshOptions, SculptDoc, StrokeSpec};
use gouge_core::{build_shape, load_doc, save_doc, BrushParams, Falloff, SHAPE_NAMES};
use gouge_mesh::Mesh;
use gouge_render::{Camera, Material, RenderSettings, Renderer, SceneMesh};
use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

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
        "set_symmetry",
        "undo",
        "redo",
        "history",
        "set_history_budget",
        "sculpt_info",
        "import_obj",
        "export_mesh",
        "render_viewport",
        "list_brushes",
    ]
}

/// MCP `tools/list` payload.
pub fn tool_definitions() -> Value {
    let brush_enum = BrushKind::ALL.iter().map(|b| b.name()).collect::<Vec<_>>();
    let falloff_enum = Falloff::ALL.iter().map(|f| f.name()).collect::<Vec<_>>();
    json!([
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
                    "symmetry_x": {"type": "boolean", "default": false}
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
                    "falloff": {"type": "string", "enum": falloff_enum, "default": "smooth"},
                    "spacing": {"type": "number", "default": 0.25, "description": "Dab spacing as a fraction of the radius."},
                    "symmetry_x": {"type": "boolean", "description": "Override the document X symmetry for this stroke."}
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
            "description": "Resample the volume to a new voxel size while keeping the shape. Pass `res` (voxels per world unit) or `voxel_size_mm` (millimetres; 1 world unit = 100 mm), plus optional Laplacian smoothing passes. Undoable; a remesh entry stores only the volume before the remesh.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "res": {"type": "number", "description": "New voxels per world unit."},
                    "voxel_size_mm": {"type": "number", "description": "Target voxel size in millimetres. Ignored when `res` is given unless they agree."},
                    "smooth": {"type": "integer", "default": 0, "minimum": 0, "maximum": 4, "description": "Light Laplacian smoothing passes after resampling (softens seams and detail)."}
                }
            }
        },
        {
            "name": "set_symmetry",
            "description": "Turn X mirror symmetry on or off for the active document.",
            "inputSchema": {
                "type": "object",
                "properties": {"x": {"type": "boolean"}},
                "required": ["x"]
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
            "description": "Extract the surface and export it as OBJ, PLY or STL. The format follows the file extension unless `format` is set.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": {"type": "string"},
                    "format": {"type": "string", "enum": ["obj", "ply", "stl"]},
                    "normals": {"type": "boolean", "default": true, "description": "Include vertex normals in OBJ exports."}
                },
                "required": ["path"]
            }
        },
        {
            "name": "render_viewport",
            "description": "Extract the surface and render it with the wgpu viewport renderer into a PNG.",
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
                    "show_floor": {"type": "boolean", "default": true}
                },
                "required": ["path"]
            }
        },
        {
            "name": "list_brushes",
            "description": "List the available brushes, falloff curves and starter shape names.",
            "inputSchema": {"type": "object", "properties": {}}
        }
    ])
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

    fn info_value(&self) -> Result<Value, String> {
        let doc = self.doc.as_ref().ok_or_else(|| {
            "No document is open. Call create_document or open_document first.".to_owned()
        })?;
        let mesh = gouge_mesh::extract_mesh(&doc.volume);
        let stats = doc.volume.stats();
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
            "symmetry_x": doc.symmetry_x,
            "undo_depth": doc.undo_depth(),
            "redo_depth": doc.redo_depth(),
            "threads": gouge_core::threads::count(),
            "volume": {
                "active_blocks": stats.active_blocks,
                "solid_blocks": stats.solid_blocks,
                "mask_blocks": stats.mask_blocks,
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
                    self.doc.as_ref().map(|d| d.symmetry_x).unwrap_or(false),
                )?;
                let points = stroke_points(args)?;
                let stats = self.doc()?.apply_stroke(&params, &points)?;
                self.autosave()?;
                let mut value = serde_json::to_value(&stats).map_err(|e| e.to_string())?;
                value["triangles"] =
                    json!(gouge_mesh::extract_mesh(&self.doc.as_ref().unwrap().volume)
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
                    "triangles": gouge_mesh::extract_mesh(&doc.volume).triangle_count(),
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
                };
                if opts.res.is_none() && opts.voxel_size_mm.is_none() {
                    return Err("Pass `res` (voxels per unit) or `voxel_size_mm`.".to_owned());
                }
                let stats = self.doc()?.remesh_with(&opts)?;
                self.autosave()?;
                let doc = self.doc.as_ref().unwrap();
                Ok(json!({
                    "remesh": stats,
                    "history_bytes": doc.history_bytes(),
                    "triangles": gouge_mesh::extract_mesh(&doc.volume).triangle_count()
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
                let x = args
                    .get("x")
                    .and_then(Value::as_bool)
                    .ok_or_else(|| "`x` (boolean) is required".to_owned())?;
                self.doc()?.symmetry_x = x;
                self.autosave()?;
                Ok(json!({"symmetry_x": x}))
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
                let doc = self.doc()?;
                let mesh = gouge_mesh::extract_mesh(&doc.volume);
                let bytes = export_with_format(Path::new(&path), &mesh, &format, normals)?;
                Ok(json!({
                    "exported": path,
                    "format": format,
                    "bytes": bytes,
                    "triangles": mesh.triangle_count(),
                    "vertices": mesh.vertex_count()
                }))
            }
            "render_viewport" => {
                let path = req_str(args, "path")?;
                let doc = self.doc()?;
                let mesh = gouge_mesh::extract_mesh(&doc.volume);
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
                    indices: &mesh.indices,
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
                    "adapter": renderer.adapter_description()
                }))
            }
            "list_brushes" => Ok(json!({
                "brushes": BrushKind::ALL.iter().map(|b| b.name()).collect::<Vec<_>>(),
                "falloffs": Falloff::ALL.iter().map(|f| f.name()).collect::<Vec<_>>(),
                "shapes": SHAPE_NAMES,
                "materials": Material::ALL.iter().map(|m| m.name()).collect::<Vec<_>>()
            })),
            other => Err(format!("Unknown tool '{other}'.")),
        }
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

fn error_response(id: Value, code: i64, message: &str) -> String {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}).to_string()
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

fn stroke_params(args: &Value, doc_symmetry: bool) -> Result<BrushParams, String> {
    let brush_name = args.get("brush").and_then(Value::as_str).unwrap_or("draw");
    let kind =
        BrushKind::parse(brush_name).ok_or_else(|| format!("unknown brush '{brush_name}'"))?;
    let falloff_name = args
        .get("falloff")
        .and_then(Value::as_str)
        .unwrap_or("smooth");
    let falloff =
        Falloff::parse(falloff_name).ok_or_else(|| format!("unknown falloff '{falloff_name}'"))?;
    Ok(BrushParams {
        kind,
        radius: args.get("radius").and_then(Value::as_f64).unwrap_or(0.1) as f32,
        strength: args.get("strength").and_then(Value::as_f64).unwrap_or(0.5) as f32,
        falloff,
        spacing: args.get("spacing").and_then(Value::as_f64).unwrap_or(0.25) as f32,
        symmetry_x: args
            .get("symmetry_x")
            .and_then(Value::as_bool)
            .unwrap_or(doc_symmetry),
    })
}

/// Export a mesh to `path` in the requested format.
pub fn export_with_format(
    path: &Path,
    mesh: &Mesh,
    format: &str,
    normals: bool,
) -> Result<u64, String> {
    match format {
        "obj" => gouge_mesh::write_obj(path, mesh, normals),
        "ply" => gouge_mesh::write_ply(path, mesh),
        "stl" => gouge_mesh::write_stl(path, mesh),
        other => Err(format!(
            "unsupported export format '{other}' (expected obj, ply or stl)"
        )),
    }
}
