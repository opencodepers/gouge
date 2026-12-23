//! v1.4.0 MCP tests: surface curve tools, dynamic topology tools, mask map export/import through
//! the UV layout and material preview arguments on render_viewport.

use gouge_mcp::Server;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

fn tmp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("gouge-mcp-v14-{tag}-{}", std::process::id()));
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

fn tool_list(server: &mut Server) -> Vec<Value> {
    let line = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {}}).to_string();
    let out = server.handle_line(&line).unwrap();
    let v: Value = serde_json::from_str(&out).unwrap();
    v["result"]["tools"].as_array().unwrap().clone()
}

fn png_info(path: &Path) -> (u32, u32, u8, u8) {
    let bytes = std::fs::read(path).expect("read png");
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n", "PNG signature");
    let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    (w, h, bytes[24], bytes[25])
}

#[test]
fn v14_curve_tools() {
    let dir = tmp_dir("curve");
    let path = dir.join("c.gouge");
    let p = path.to_str().unwrap();
    let mut s = Server::new();

    // Tool list and schemas.
    let tools = tool_list(&mut s);
    let names: Vec<String> = tools
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(names.len(), 104, "tool count");
    for tool in [
        "add_curve",
        "edit_curve",
        "apply_curve",
        "list_curves",
        "remove_curve",
        "set_dynamic_topology",
        "refine_topology",
        "export_mask_map",
        "import_mask_map",
    ] {
        assert!(names.contains(&tool.to_owned()), "missing {tool}");
    }
    let def = |name: &str| tools.iter().find(|t| t["name"] == name).unwrap().clone();
    for key in [
        "points", "closed", "brush", "radius", "strength", "samples", "name", "apply",
    ] {
        assert!(
            def("add_curve")["inputSchema"]["properties"]
                .get(key)
                .is_some(),
            "add_curve schema missing {key}"
        );
    }
    for key in [
        "index",
        "point",
        "pos",
        "in_handle",
        "out_handle",
        "add_point",
        "remove_point",
        "closed",
        "name",
        "brush",
        "samples",
    ] {
        assert!(
            def("edit_curve")["inputSchema"]["properties"]
                .get(key)
                .is_some(),
            "edit_curve schema missing {key}"
        );
    }
    for key in ["enabled", "min_radius_voxels", "max_res", "max_steps"] {
        assert!(
            def("set_dynamic_topology")["inputSchema"]["properties"]
                .get(key)
                .is_some(),
            "set_dynamic_topology schema missing {key}"
        );
    }
    for key in ["out", "res"] {
        assert!(def("export_mask_map")["inputSchema"]["properties"]
            .get(key)
            .is_some());
    }
    for key in ["preview", "cavity", "curvature"] {
        assert!(
            def("render_viewport")["inputSchema"]["properties"]
                .get(key)
                .is_some(),
            "render_viewport schema missing {key}"
        );
    }

    // Create a document, add a curve, list it.
    call_ok(
        &mut s,
        "create_document",
        json!({"shape": "sphere", "res": 24, "path": p}),
    );
    let added = call_ok(
        &mut s,
        "add_curve",
        json!({
            "points": [[0.0, 0.5, 0.0], [0.1, 0.49, 0.02], [0.2, 0.46, 0.05]],
            "name": "brow",
            "radius": 0.12,
            "strength": 0.6
        }),
    );
    assert_eq!(added["index"], 0);
    assert_eq!(added["name"], "brow");
    assert_eq!(added["points"], 3);
    assert_eq!(added["closed"], false);
    assert_eq!(added["brush"], "draw");
    assert_eq!(added["sample_points"], 25);
    assert!(added["length"].as_f64().unwrap() > 0.1);
    assert_eq!(added["undo_depth"], 1);
    assert!(added.get("stroke").is_none());

    let list = call_ok(&mut s, "list_curves", json!({}));
    assert_eq!(list["count"], 1);
    assert_eq!(list["curves"][0]["name"], "brow");

    // Edit: move point 1, drag its out handle, close the curve, set samples.
    let edited = call_ok(
        &mut s,
        "edit_curve",
        json!({
            "index": 0,
            "point": 1,
            "pos": [-0.1, 0.5, 0.0],
            "out_handle": [0.03, 0.06, 0.0],
            "closed": true,
            "samples": 8
        }),
    );
    assert_eq!(edited["closed"], true);
    assert_eq!(edited["samples"], 8);
    assert_eq!(edited["sample_points"], 24);
    assert!(edited["length"].as_f64().unwrap() > added["length"].as_f64().unwrap());

    // Insert and remove a control point; change settings.
    let edited = call_ok(
        &mut s,
        "edit_curve",
        json!({"index": 0, "add_point": [1, [0.0, 0.52, 0.01]]}),
    );
    assert_eq!(edited["points"], 4);
    let edited = call_ok(
        &mut s,
        "edit_curve",
        json!({
            "index": 0,
            "remove_point": 1,
            "brush": "inflate",
            "strength": -0.4,
            "name": "ridge",
            "samples": 12
        }),
    );
    assert_eq!(edited["points"], 3);
    assert_eq!(edited["name"], "ridge");
    assert_eq!(edited["brush"], "inflate");
    // add + three edits
    assert_eq!(edited["undo_depth"], 4);

    // Sculpt along the curve.
    let applied = call_ok(&mut s, "apply_curve", json!({"index": 0}));
    assert_eq!(applied["curve"]["name"], "ridge");
    assert_eq!(applied["stroke"]["brush"], "curve inflate");
    assert!(applied["stroke"]["dabs"].as_u64().unwrap() >= 4);
    assert!(applied["stroke"]["blocks_changed"].as_u64().unwrap() > 0);
    assert_eq!(applied["stroke"]["dyn_topo_steps"], 0);
    assert!(applied["stroke"]["dyn_topo_res"].is_null());
    assert_eq!(applied["undo_depth"], 5);
    // Undo takes the stroke back off the field but keeps the curve.
    let undone = call_ok(&mut s, "undo", json!({}));
    assert!(undone.is_object());
    let list = call_ok(&mut s, "list_curves", json!({}));
    assert_eq!(list["count"], 1);

    // Add and apply in one call; accepts the text form too.
    let added2 = call_ok(
        &mut s,
        "add_curve",
        json!({"points": "0,0.5,0;0.15,0.47,0.03", "brush": "draw", "radius": 0.1, "strength": 0.5, "apply": true}),
    );
    assert_eq!(added2["index"], 1);
    assert_eq!(added2["name"], "curve 2");
    assert_eq!(added2["stroke"]["brush"], "curve draw");
    assert!(added2["stroke"]["blocks_changed"].as_u64().unwrap() > 0);
    let list = call_ok(&mut s, "list_curves", json!({}));
    assert_eq!(list["count"], 2);

    // Remove curve 0.
    let removed = call_ok(&mut s, "remove_curve", json!({"index": 0}));
    assert_eq!(removed["removed"]["name"], "ridge");
    let list = call_ok(&mut s, "list_curves", json!({}));
    assert_eq!(list["count"], 1);
    assert_eq!(list["curves"][0]["name"], "curve 2");

    // The curves are saved in the document on disk.
    let mut s2 = Server::new();
    call_ok(&mut s2, "open_document", json!({"path": p}));
    let list = call_ok(&mut s2, "list_curves", json!({}));
    assert_eq!(list["count"], 1);
    assert_eq!(list["curves"][0]["name"], "curve 2");

    // Errors.
    assert!(
        call_err(&mut s, "add_curve", json!({"points": [[0.0, 0.0, 0.0]]}))
            .contains("control points")
    );
    assert!(call_err(
        &mut s,
        "add_curve",
        json!({"points": [[0.0, 0.5, 0.0], [0.1, 0.5, 0.0]], "brush": "nope"})
    )
    .contains("unknown brush"));
    assert!(call_err(&mut s, "edit_curve", json!({"index": 0, "name": "  "})).contains("empty"));
    assert!(
        call_err(&mut s, "edit_curve", json!({"index": 4, "closed": true}))
            .contains("does not exist")
    );
    assert!(call_err(
        &mut s,
        "edit_curve",
        json!({"index": 0, "point": 9, "pos": [0, 0, 0]})
    )
    .contains("no point"));
    assert!(call_err(&mut s, "apply_curve", json!({"index": 9})).contains("does not exist"));
    assert!(call_err(&mut s, "remove_curve", json!({"index": 9})).contains("does not exist"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v14_dynamic_topology_tools() {
    let dir = tmp_dir("dyntopo");
    let path = dir.join("d.gouge");
    let p = path.to_str().unwrap();
    let mut s = Server::new();
    call_ok(
        &mut s,
        "create_document",
        json!({"shape": "sphere", "res": 24, "path": p}),
    );

    // Defaults in sculpt_info.
    let info = call_ok(&mut s, "sculpt_info", json!({}));
    assert_eq!(info["dynamic_topology"]["enabled"], false);
    assert_eq!(info["dynamic_topology"]["min_radius_voxels"], 4.0);
    assert_eq!(info["dynamic_topology"]["max_res"], 1024.0);
    assert_eq!(info["dynamic_topology"]["max_steps"], 3);
    assert_eq!(info["curve_count"], 0);

    // A sculpt layer with recorded detail on the base level.
    call_ok(&mut s, "add_layer", json!({"name": "detail"}));
    let st = call_ok(
        &mut s,
        "apply_stroke",
        json!({"brush": "draw", "points": [[0.0, 0.5, 0.0]], "radius": 0.12, "strength": 0.6}),
    );
    assert!(st["blocks_changed"].as_u64().unwrap() > 0);
    let layers = call_ok(&mut s, "layers", json!({}));
    let blocks_before = layers["layers"][0]["blocks"].as_u64().unwrap();
    assert!(blocks_before > 0);
    assert_eq!(layers["layers"][0]["recording"], true);

    // Turn dynamic topology on with tighter ranges.
    let set = call_ok(
        &mut s,
        "set_dynamic_topology",
        json!({"enabled": true, "min_radius_voxels": 5, "max_res": 96, "max_steps": 2}),
    );
    assert_eq!(set["enabled"], true);
    assert_eq!(set["min_radius_voxels"], 5.0);
    assert_eq!(set["max_res"], 96.0);
    assert_eq!(set["max_steps"], 2);
    assert_eq!(set["res"], 24.0);
    assert_eq!(set["level"], 0);
    // Bad ranges fail cleanly.
    assert!(call_err(
        &mut s,
        "set_dynamic_topology",
        json!({"min_radius_voxels": 0.2})
    )
    .contains("min_radius_voxels"));
    assert!(call_err(&mut s, "set_dynamic_topology", json!({"max_res": 4})).contains("max_res"));
    assert!(
        call_err(&mut s, "set_dynamic_topology", json!({"max_steps": 9})).contains("max_steps")
    );

    // Tiny stroke on the untouched front pole: 24 -> 48 -> 96 (capped), 2 steps in place.
    let st = call_ok(
        &mut s,
        "apply_stroke",
        json!({"brush": "draw", "points": [[0.0, 0.0, 0.5]], "radius": 0.02, "strength": 0.8}),
    );
    assert_eq!(st["dyn_topo_steps"], 2, "stroke {st}");
    assert_eq!(st["dyn_topo_res"], 96.0);
    assert!(st["blocks_changed"].as_u64().unwrap() > 0);
    let info = call_ok(&mut s, "sculpt_info", json!({}));
    assert_eq!(info["resolution"], 96.0);
    assert_eq!(info["level_count"], 1);
    // The layer survived (resampled, still selected and recording).
    let layers = call_ok(&mut s, "layers", json!({}));
    assert_eq!(layers["layers"].as_array().unwrap().len(), 1);
    assert_eq!(layers["layers"][0]["name"], "detail");
    assert_eq!(layers["layers"][0]["level"], 0);
    assert_eq!(layers["layers"][0]["selected"], true);
    assert_eq!(layers["layers"][0]["recording"], true);
    assert!(layers["layers"][0]["blocks"].as_u64().unwrap() >= blocks_before);
    let depth = info["undo_depth"].as_u64().unwrap();

    // Explicit refine doubles once more in place.
    let refined = call_ok(&mut s, "refine_topology", json!({}));
    assert_eq!(refined["previous_res"], 96.0);
    assert_eq!(refined["res"], 192.0);
    assert_eq!(refined["refined"], true);
    assert_eq!(refined["undo_depth"], depth + 1);
    let info = call_ok(&mut s, "sculpt_info", json!({}));
    assert_eq!(info["resolution"], 192.0);
    let layers = call_ok(&mut s, "layers", json!({}));
    assert_eq!(layers["layers"][0]["name"], "detail");
    assert_eq!(layers["layers"][0]["selected"], true);
    assert!(layers["layers"][0]["blocks"].as_u64().unwrap() > 0);

    // Undo the refine: back to res 96 with the layer in place.
    call_ok(&mut s, "undo", json!({}));
    let info = call_ok(&mut s, "sculpt_info", json!({}));
    assert_eq!(info["resolution"], 96.0);
    // Mask strokes never refine: switch to a fine mask brush with a generous max_res.
    call_ok(
        &mut s,
        "set_dynamic_topology",
        json!({"max_res": 768, "min_radius_voxels": 20}),
    );
    let st = call_ok(
        &mut s,
        "apply_stroke",
        json!({"brush": "mask", "points": [[0.0, 0.0, 0.5]], "radius": 0.005, "strength": 0.5}),
    );
    assert_eq!(st["dyn_topo_steps"], 0);
    let info = call_ok(&mut s, "sculpt_info", json!({}));
    assert_eq!(info["resolution"], 96.0);

    // The settings are saved in the document on disk.
    let mut s2 = Server::new();
    call_ok(&mut s2, "open_document", json!({"path": p}));
    let info = call_ok(&mut s2, "sculpt_info", json!({}));
    assert_eq!(info["dynamic_topology"]["enabled"], true);
    assert_eq!(info["dynamic_topology"]["max_res"], 768.0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v14_mask_tools_and_render_preview() {
    let dir = tmp_dir("mask");
    let path = dir.join("m.gouge");
    let p = path.to_str().unwrap();
    let mut s = Server::new();
    call_ok(
        &mut s,
        "create_document",
        json!({"shape": "sphere", "res": 24, "path": p}),
    );

    // No UV layout yet: both mask tools refuse.
    let err = call_err(
        &mut s,
        "export_mask_map",
        json!({"out": dir.join("m").to_str().unwrap()}),
    );
    assert!(err.contains("No UV layout"), "{err}");
    let err = call_err(
        &mut s,
        "import_mask_map",
        json!({"png": dir.join("none.png").to_str().unwrap()}),
    );
    assert!(err.contains("No UV layout"), "{err}");

    call_ok(&mut s, "unwrap_uv", json!({"atlas": 256}));
    let masked = call_ok(&mut s, "mask_all", json!({}));
    assert!(masked["protected_cells"].as_u64().unwrap() > 0);

    let out_dir = dir.join("m");
    let exported = call_ok(
        &mut s,
        "export_mask_map",
        json!({"out": out_dir.to_str().unwrap(), "res": 64}),
    );
    assert_eq!(exported["resolution"], 64);
    assert!(exported["bytes"].as_u64().unwrap() > 50);
    assert!(exported["masked_cells"].as_u64().unwrap() > 0);
    assert!(exported["mask_blocks"].as_u64().unwrap() > 0);
    let png_path = out_dir.join("mask.png");
    assert_eq!(
        exported["file"].as_str().unwrap(),
        png_path.to_str().unwrap()
    );
    assert_eq!(png_info(&png_path), (64, 64, 8, 0));
    // Deterministic export.
    let again = call_ok(
        &mut s,
        "export_mask_map",
        json!({"out": out_dir.to_str().unwrap(), "res": 64}),
    );
    assert_eq!(again["bytes"], exported["bytes"]);
    assert!(call_err(
        &mut s,
        "export_mask_map",
        json!({"out": out_dir.to_str().unwrap(), "res": 8})
    )
    .contains("16 and 4096"));

    // Import into a second document with the same UV layout.
    let path2 = dir.join("m2.gouge");
    let p2 = path2.to_str().unwrap();
    let mut s2 = Server::new();
    call_ok(
        &mut s2,
        "create_document",
        json!({"shape": "sphere", "res": 24, "path": p2}),
    );
    call_ok(&mut s2, "unwrap_uv", json!({"atlas": 256}));
    let info = call_ok(&mut s2, "sculpt_info", json!({}));
    assert_eq!(info["volume"]["mask_blocks"], 0);
    let imported = call_ok(
        &mut s2,
        "import_mask_map",
        json!({"png": png_path.to_str().unwrap()}),
    );
    assert!(imported["cells"].as_u64().unwrap() > 100, "{imported}");
    assert!(imported["protected_cells"].as_u64().unwrap() > 0);
    assert!(imported["mask_blocks"].as_u64().unwrap() > 0);
    // unwrap_uv is one undo step, the mask import is the second.
    assert_eq!(imported["undo_depth"], 2);
    let info = call_ok(&mut s2, "sculpt_info", json!({}));
    assert!(info["volume"]["mask_blocks"].as_u64().unwrap() > 0);
    // The import is one undo step.
    call_ok(&mut s2, "undo", json!({}));
    let info = call_ok(&mut s2, "sculpt_info", json!({}));
    assert_eq!(info["volume"]["mask_blocks"], 0);
    call_ok(&mut s2, "redo", json!({}));
    // The mask survives a reload from disk.
    let mut s3 = Server::new();
    call_ok(&mut s3, "open_document", json!({"path": p2}));
    let info = call_ok(&mut s3, "sculpt_info", json!({}));
    assert!(info["volume"]["mask_blocks"].as_u64().unwrap() > 0);

    // A curvy stroke makes the layout stale. Clear the imported mask first: Draw is
    // mask-aware, so a fully masked mesh would not move and the layout would stay valid.
    call_ok(&mut s3, "clear_mask", json!({}));
    call_ok(
        &mut s3,
        "apply_stroke",
        json!({"brush": "draw", "points": [[0.0, 0.5, 0.0]], "radius": 0.15, "strength": 0.7}),
    );
    let err = call_err(
        &mut s3,
        "export_mask_map",
        json!({"out": out_dir.to_str().unwrap()}),
    );
    assert!(err.contains("unwrap again"), "{err}");
    let err = call_err(
        &mut s3,
        "import_mask_map",
        json!({"png": png_path.to_str().unwrap()}),
    );
    assert!(err.contains("unwrap again"), "{err}");
    let err = call_err(
        &mut s3,
        "import_mask_map",
        json!({"png": dir.join("missing.png").to_str().unwrap()}),
    );
    assert!(err.contains("cannot read"), "{err}");

    // Material preview on render_viewport.
    let view_dir = dir.join("views");
    std::fs::create_dir_all(&view_dir).unwrap();
    let doc_path = dir.join("preview.gouge");
    let dp = doc_path.to_str().unwrap();
    let mut sr = Server::new();
    call_ok(
        &mut sr,
        "create_document",
        json!({"shape": "sphere", "res": 24, "path": dp}),
    );
    call_ok(
        &mut sr,
        "apply_stroke",
        json!({"brush": "inflate", "points": [[0.0, 0.0, 0.5]], "radius": 0.16, "strength": -0.95}),
    );
    let base = |name: &str| -> Value {
        json!({"path": view_dir.join(name).to_str().unwrap(), "width": 128, "height": 128, "supersample": 1, "show_floor": false, "yaw": 0.35, "pitch": 0.12})
    };
    let plain = call_ok(&mut sr, "render_viewport", base("plain.png"));
    assert_eq!(plain["preview"], false);
    assert_eq!(plain["cavity"], 0.7);
    assert_eq!(plain["curvature"], 0.6);
    let mut a = base("preview.png");
    a["preview"] = json!(true);
    a["cavity"] = json!(0.8);
    a["curvature"] = json!(0.9);
    let preview = call_ok(&mut sr, "render_viewport", a);
    assert_eq!(preview["preview"], true);
    assert_eq!(preview["cavity"], 0.8);
    assert_eq!(preview["curvature"], 0.9);
    let plain_bytes = std::fs::read(view_dir.join("plain.png")).unwrap();
    let preview_bytes = std::fs::read(view_dir.join("preview.png")).unwrap();
    assert_ne!(plain_bytes, preview_bytes, "preview differs from plain");
    // Cavity and curvature strengths modulate the preview.
    let mut b = base("flat.png");
    b["preview"] = json!(true);
    b["cavity"] = json!(0.0);
    b["curvature"] = json!(0.0);
    call_ok(&mut sr, "render_viewport", b);
    assert_ne!(
        std::fs::read(view_dir.join("flat.png")).unwrap(),
        preview_bytes,
        "cavity and curvature modulate the preview"
    );
    let mut c = base("no-cavity.png");
    c["preview"] = json!(true);
    c["cavity"] = json!(0.0);
    c["curvature"] = json!(0.9);
    call_ok(&mut sr, "render_viewport", c);
    assert_ne!(
        std::fs::read(view_dir.join("no-cavity.png")).unwrap(),
        preview_bytes
    );
    // Deterministic.
    let mut d = base("preview2.png");
    d["preview"] = json!(true);
    d["cavity"] = json!(0.8);
    d["curvature"] = json!(0.9);
    call_ok(&mut sr, "render_viewport", d);
    assert_eq!(
        std::fs::read(view_dir.join("preview2.png")).unwrap(),
        preview_bytes
    );
    // Out-of-range strengths are rejected.
    let mut bad = base("bad.png");
    bad["preview"] = json!(true);
    bad["cavity"] = json!(1.5);
    assert!(call_err(&mut sr, "render_viewport", bad).contains("cavity"));
    let mut bad = base("bad.png");
    bad["preview"] = json!(true);
    bad["curvature"] = json!(-0.3);
    assert!(call_err(&mut sr, "render_viewport", bad).contains("curvature"));
    let _ = std::fs::remove_dir_all(&dir);
}
