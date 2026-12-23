//! v1.3.0 MCP tests: unwrap_uv, uv_info, move_layer, UV-space bake_maps (EXR / 16-bit PNG,
//! per-map resolutions, tangent/object normals, curvature/thickness/colour) and UV-aware
//! OBJ export.

use gouge_mcp::Server;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

fn tmp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("gouge-mcp-v13-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn call(server: &mut Server, tool: &str, args: Value) -> Value {
    let line = json!({"jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": {"name": tool, "arguments": args}}).to_string();
    let out = server.handle_line(&line).expect("server must answer");
    let value: Value = serde_json::from_str(&out).expect("response is JSON");
    assert!(value.get("error").is_none(), "protocol error: {value}");
    value["result"].clone()
}

fn call_ok(server: &mut Server, tool: &str, args: Value) -> Value {
    let result = call(server, tool, args);
    assert_eq!(result["isError"], false, "{tool} failed: {result}");
    let text = result["content"][0]["text"].as_str().expect("text content");
    serde_json::from_str(text).expect("tool text is JSON")
}

fn call_err(server: &mut Server, tool: &str, args: Value) -> String {
    let result = call(server, tool, args);
    assert_eq!(result["isError"], true, "{tool} should fail: {result}");
    result["content"][0]["text"]
        .as_str()
        .unwrap_or("")
        .to_owned()
}

fn png_info(path: &Path) -> (u32, u32, u8, u8) {
    let bytes = std::fs::read(path).expect("read png");
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n", "PNG signature");
    let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    (w, h, bytes[24], bytes[25])
}

fn file_names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .expect("read dir")
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn v13_uv_tools_layer_move_and_export() {
    let dir = tmp_dir("uv");
    let path = dir.join("v13.gouge");
    let p = path.to_str().unwrap();
    let mut server = Server::new();

    // Tool list and schemas.
    let tools = {
        let line =
            json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {}}).to_string();
        let out = server.handle_line(&line).unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();
        v["result"]["tools"].as_array().unwrap().clone()
    };
    let names: Vec<String> = tools
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(names.len(), 104, "tool count");
    for tool in ["unwrap_uv", "uv_info", "move_layer"] {
        assert!(names.contains(&tool.to_owned()), "missing {tool}");
    }
    let def = |name: &str| tools.iter().find(|t| t["name"] == name).unwrap().clone();
    let uv_schema = &def("unwrap_uv")["inputSchema"]["properties"];
    for key in ["angle", "atlas", "padding", "iterations", "clear"] {
        assert!(
            uv_schema.get(key).is_some(),
            "unwrap_uv schema missing {key}"
        );
    }
    let bake_schema = &def("bake_maps")["inputSchema"]["properties"];
    for key in [
        "space",
        "format",
        "normal_space",
        "map_res",
        "padding",
        "thickness_steps",
        "thickness_max_voxels",
    ] {
        assert!(
            bake_schema.get(key).is_some(),
            "bake_maps schema missing {key}"
        );
    }
    let bake_maps_enum: Vec<&str> = bake_schema["maps"]["items"]["enum"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    for m in [
        "normal",
        "ao",
        "cavity",
        "curvature",
        "thickness",
        "color",
        "all",
    ] {
        assert!(bake_maps_enum.contains(&m), "bake maps enum missing {m}");
    }
    assert!(def("export_mesh")["inputSchema"]["properties"]
        .get("uvs")
        .is_some());
    assert!(def("move_layer")["inputSchema"]["properties"]
        .get("from")
        .is_some());

    // Create a small sphere. No UVs yet.
    let created = call_ok(
        &mut server,
        "create_document",
        json!({"shape": "sphere", "res": 16, "path": p}),
    );
    assert_eq!(created["format_version"], 12);
    assert_eq!(call_ok(&mut server, "uv_info", json!({}))["has_uv"], false);
    let err = call_err(
        &mut server,
        "bake_maps",
        json!({"out": dir.join("none").to_str().unwrap(), "space": "uv", "res": 24}),
    );
    assert!(err.contains("unwrap_uv"), "{err}");

    // unwrap_uv stores the layout, uv_info reports it, and it survives a reopen.
    let u = call_ok(&mut server, "unwrap_uv", json!({"atlas": 512, "angle": 60}));
    assert_eq!(u["has_uv"], true);
    assert_eq!(u["atlas_size"], 512);
    assert_eq!(u["angle_deg"], 60.0);
    assert!(u["island_count"].as_u64().unwrap() >= 1);
    assert_eq!(
        u["islands"].as_array().unwrap().len() as u64,
        u["island_count"].as_u64().unwrap()
    );
    let d = u["angle_distortion"].as_f64().unwrap();
    assert!(d.is_finite() && (0.0..1.0).contains(&d), "distortion {d}");
    assert!(u["texel_density"].as_f64().unwrap() > 0.0);
    assert!(u["coverage"].as_f64().unwrap() > 0.0);
    assert!(u["uvs"].is_null(), "uvs are not dumped in JSON");
    let info = call_ok(&mut server, "uv_info", json!({}));
    assert_eq!(info["has_uv"], true);
    assert_eq!(info["island_count"], u["island_count"]);
    assert_eq!(info["triangles"], u["triangles"]);
    let mut reopened = Server::new();
    call_ok(&mut reopened, "open_document", json!({"path": p}));
    let info2 = call_ok(&mut reopened, "uv_info", json!({}));
    assert_eq!(info2["has_uv"], true);
    assert_eq!(info2["triangles"], u["triangles"]);

    // Unwrap is undoable/redoable in the same session.
    call_ok(&mut server, "undo", json!({}));
    assert_eq!(call_ok(&mut server, "uv_info", json!({}))["has_uv"], false);
    call_ok(&mut server, "redo", json!({}));
    assert_eq!(call_ok(&mut server, "uv_info", json!({}))["has_uv"], true);

    // Bad unwrap arguments fail cleanly.
    let err = call_err(&mut server, "unwrap_uv", json!({"angle": 5}));
    assert!(err.contains("angle"), "{err}");

    // export_mesh writes OBJ vt lines and faces with UV indices.
    let obj = dir.join("mesh.obj");
    let e = call_ok(
        &mut server,
        "export_mesh",
        json!({"path": obj.to_str().unwrap()}),
    );
    assert_eq!(e["uvs"], true);
    assert!(e.get("warning").is_none());
    let text = std::fs::read_to_string(&obj).unwrap();
    let tris = e["triangles"].as_u64().unwrap() as usize;
    let vt = text.lines().filter(|l| l.starts_with("vt ")).count();
    assert_eq!(vt, tris * 3);
    let face = text.lines().find(|l| l.starts_with("f ")).unwrap();
    assert_eq!(face.matches('/').count(), 6, "f v/vt/vn expected: {face}");
    // uvs: false opts out.
    let obj2 = dir.join("plain.obj");
    let e2 = call_ok(
        &mut server,
        "export_mesh",
        json!({"path": obj2.to_str().unwrap(), "uvs": false}),
    );
    assert_eq!(e2["uvs"], false);
    let plain = std::fs::read_to_string(&obj2).unwrap();
    assert_eq!(plain.lines().filter(|l| l.starts_with("vt ")).count(), 0);
    assert!(plain
        .lines()
        .any(|l| l.starts_with("f ") && l.contains("//")));
    // PLY carries no UVs.
    let ply = dir.join("mesh.ply");
    let pe = call_ok(
        &mut server,
        "export_mesh",
        json!({"path": ply.to_str().unwrap()}),
    );
    assert_eq!(pe["uvs"], false);
    // Quads skip UVs with a warning.
    let quad = dir.join("quad.obj");
    let qe = call_ok(
        &mut server,
        "export_mesh",
        json!({"path": quad.to_str().unwrap(), "quads": true}),
    );
    assert_eq!(qe["uvs"], false);
    assert!(qe["warning"].as_str().unwrap().contains("quad"));

    // Layers: add, reorder, saved, undoable.
    call_ok(&mut server, "add_layer", json!({"name": "detail"}));
    call_ok(&mut server, "add_layer", json!({"name": "wrinkles"}));
    let mv = call_ok(&mut server, "move_layer", json!({"from": 1, "to": 0}));
    let order: Vec<&str> = mv["layers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["name"].as_str().unwrap())
        .collect();
    assert_eq!(order, vec!["wrinkles", "detail"]);
    assert_eq!(mv["active_layer"], 0);
    assert_eq!(mv["layers"][0]["selected"], true);
    assert!(mv["undo_depth"].as_u64().unwrap() >= 4);
    // The move is undoable and redoable in the same session.
    call_ok(&mut server, "undo", json!({}));
    let undone = call_ok(&mut server, "layers", json!({}));
    let order: Vec<&str> = undone["layers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["name"].as_str().unwrap())
        .collect();
    assert_eq!(order, vec!["detail", "wrinkles"], "move_layer is undoable");
    call_ok(&mut server, "redo", json!({}));
    let mut s3 = Server::new();
    call_ok(&mut s3, "open_document", json!({"path": p}));
    let layers = call_ok(&mut s3, "layers", json!({}));
    let order: Vec<&str> = layers["layers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["name"].as_str().unwrap())
        .collect();
    assert_eq!(order, vec!["wrinkles", "detail"], "order saved in project");
    let err = call_err(&mut server, "move_layer", json!({"from": 9, "to": 0}));
    assert!(err.contains("does not exist"), "{err}");
    let err = call_err(&mut server, "move_layer", json!({"from": 0}));
    assert!(err.contains("`to`"), "{err}");

    // Unwrap clear, and stale layout after a level change.
    call_ok(&mut server, "subdivide", json!({}));
    let err = call_err(
        &mut server,
        "bake_maps",
        json!({"out": dir.join("stale").to_str().unwrap(), "space": "uv", "res": 24}),
    );
    assert!(err.contains("unwrap_uv again"), "{err}");
    let stale = call_ok(
        &mut server,
        "export_mesh",
        json!({"path": dir.join("stale.obj").to_str().unwrap()}),
    );
    assert_eq!(stale["uvs"], false);
    assert!(stale["warning"].as_str().unwrap().contains("out of date"));
    let cleared = call_ok(&mut server, "unwrap_uv", json!({"clear": true}));
    assert_eq!(cleared["cleared"], true);
    assert_eq!(cleared["has_uv"], false);
    assert_eq!(call_ok(&mut server, "uv_info", json!({}))["has_uv"], false);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v13_uv_bake_maps_formats_and_resolutions() {
    let dir = tmp_dir("bake");
    let path = dir.join("v13.gouge");
    let p = path.to_str().unwrap();
    let mut server = Server::new();
    call_ok(
        &mut server,
        "create_document",
        json!({"shape": "sphere", "res": 16, "path": p}),
    );
    call_ok(&mut server, "unwrap_uv", json!({"atlas": 512}));

    // EXR with per-map resolution and tangent-space normals.
    let exr_dir = dir.join("exr");
    let b = call_ok(
        &mut server,
        "bake_maps",
        json!({
            "out": exr_dir.to_str().unwrap(),
            "space": "uv",
            "res": 24,
            "maps": ["normal", "color"],
            "format": "exr",
            "map_res": {"normal": 32}
        }),
    );
    assert_eq!(b["space"], "uv");
    assert_eq!(b["format"], "exr");
    assert_eq!(b["normal_space"], "tangent");
    assert!(b["islands"].as_u64().unwrap() >= 1);
    assert_eq!(file_names(&exr_dir), vec!["color.exr", "normal.exr"]);
    let files = b["files"].as_array().unwrap();
    let normal = files.iter().find(|f| f["map"] == "normal").unwrap();
    let color = files.iter().find(|f| f["map"] == "color").unwrap();
    assert_eq!(normal["file"], "normal.exr");
    assert_eq!(normal["width"], 32);
    assert_eq!(normal["format"], "exr");
    assert_eq!(color["width"], 24);
    assert_eq!(color["height"], 24);
    let bytes = std::fs::read(exr_dir.join("normal.exr")).unwrap();
    assert_eq!(&bytes[..4], &[0x76, 0x2F, 0x31, 0x01], "EXR magic");
    assert_eq!(
        u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]),
        2
    );

    // Object-space normals give a different EXR than tangent space.
    let obj_dir = dir.join("objnorm");
    call_ok(
        &mut server,
        "bake_maps",
        json!({
            "out": obj_dir.to_str().unwrap(),
            "space": "uv",
            "res": 24,
            "maps": "normal",
            "format": "exr",
            "normal_space": "object",
            "map_res": {"normal": 32}
        }),
    );
    let obj_bytes = std::fs::read(obj_dir.join("normal.exr")).unwrap();
    assert_ne!(obj_bytes, bytes, "tangent and object normals must differ");

    // 16-bit PNG with curvature and thickness from the UV default map set.
    let png16 = dir.join("png16");
    let b2 = call_ok(
        &mut server,
        "bake_maps",
        json!({
            "out": png16.to_str().unwrap(),
            "space": "uv",
            "res": 24,
            "maps": ["curvature", "thickness"],
            "format": "png16",
            "map_res": {"curvature": 32}
        }),
    );
    assert_eq!(b2["format"], "png16");
    assert_eq!(
        file_names(&png16),
        vec!["curvature_16.png", "thickness_16.png"]
    );
    assert_eq!(png_info(&png16.join("curvature_16.png")), (32, 32, 16, 0));
    assert_eq!(png_info(&png16.join("thickness_16.png")), (24, 24, 16, 0));

    // 8-bit PNG and "all" maps.
    let png8 = dir.join("png8");
    let b3 = call_ok(
        &mut server,
        "bake_maps",
        json!({
            "out": png8.to_str().unwrap(),
            "space": "uv",
            "res": 24,
            "maps": "all"
        }),
    );
    assert_eq!(b3["format"], "png8");
    assert_eq!(
        file_names(&png8),
        vec![
            "ao.png",
            "ao_wide.png",
            "cavity.png",
            "color.png",
            "curvature.png",
            "curvature_wide.png",
            "normal.png",
            "thickness.png"
        ]
    );
    assert_eq!(png_info(&png8.join("normal.png")), (24, 24, 8, 2));
    assert_eq!(png_info(&png8.join("curvature.png")), (24, 24, 8, 0));

    // World-space bake is unchanged and still the default.
    let world = dir.join("world");
    let w = call_ok(
        &mut server,
        "bake_maps",
        json!({"out": world.to_str().unwrap(), "res": 24}),
    );
    assert_eq!(w["space"], "world");
    assert_eq!(w["format"], "png8");
    assert_eq!(w["normal_space"], "object");
    assert_eq!(
        file_names(&world),
        vec!["ao.png", "cavity.png", "normal.png"]
    );
    assert_eq!(png_info(&world.join("normal.png")), (24, 24, 8, 2));
    assert!(w["hits"].as_u64().unwrap() > 0);

    // Mixed options are rejected with clear messages.
    let err = call_err(
        &mut server,
        "bake_maps",
        json!({"out": world.to_str().unwrap(), "res": 24, "maps": ["thickness"]}),
    );
    assert!(err.contains("UV-space"), "{err}");
    let err = call_err(
        &mut server,
        "bake_maps",
        json!({"out": world.to_str().unwrap(), "res": 24, "format": "exr"}),
    );
    assert!(err.contains("uv"), "{err}");
    let err = call_err(
        &mut server,
        "bake_maps",
        json!({"out": dir.join("bad").to_str().unwrap(), "space": "uv", "res": 24, "map_res": {"thickness": 8}}),
    );
    assert!(err.contains("resolution"), "{err}");
    let err = call_err(
        &mut server,
        "bake_maps",
        json!({"out": dir.join("bad").to_str().unwrap(), "res": 24, "space": "sideways"}),
    );
    assert!(err.contains("unknown bake space"), "{err}");

    let _ = std::fs::remove_dir_all(&dir);
}
