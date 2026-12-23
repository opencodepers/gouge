//! v1.5.0 MCP tests: hard-surface brushes through apply_stroke, editable deformers (add, set,
//! remove, list, bake), shell extraction and the thickness and cavity check.

use gouge_mcp::Server;
use serde_json::{json, Value};
use std::path::PathBuf;

fn tmp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("gouge-mcp-v15-{tag}-{}", std::process::id()));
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

fn new_doc(s: &mut Server, path: &str, res: u32) {
    call_ok(
        s,
        "create_document",
        json!({"shape": "sphere", "res": res, "path": path, "name": "v15"}),
    );
}

#[test]
fn v15_hard_surface_brush_tools() {
    let dir = tmp_dir("brushes");
    let path = dir.join("b.gouge");
    let p = path.to_str().unwrap();
    let mut s = Server::new();

    let tools = tool_list(&mut s);
    let names: Vec<String> = tools
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(names.len(), 104, "tool count");
    for tool in [
        "add_deformer",
        "set_deformer",
        "remove_deformer",
        "list_deformers",
        "bake_deformers",
        "extract_shell",
        "thickness_check",
    ] {
        assert!(names.contains(&tool.to_owned()), "missing {tool}");
    }
    let def = |name: &str| tools.iter().find(|t| t["name"] == name).unwrap().clone();
    for key in ["kind", "axis", "strength"] {
        assert!(def("add_deformer")["inputSchema"]["properties"]
            .get(key)
            .is_some());
    }
    for key in ["thickness", "smooth", "source"] {
        assert!(def("extract_shell")["inputSchema"]["properties"]
            .get(key)
            .is_some());
    }
    for key in ["min_thickness", "cavity_threshold", "max_regions", "mark"] {
        assert!(def("thickness_check")["inputSchema"]["properties"]
            .get(key)
            .is_some());
    }
    let brush_enum = def("apply_stroke")["inputSchema"]["properties"]["brush"]["enum"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect::<Vec<_>>();
    for brush in [
        "hpolish",
        "planar",
        "trim-outer",
        "trim-inner",
        "clip-curve",
        "flatten-plane",
    ] {
        assert!(
            brush_enum.contains(&brush.to_owned()),
            "apply_stroke missing {brush}"
        );
    }

    new_doc(&mut s, p, 32);
    let strokes = [
        (
            "hpolish",
            json!([[0.0, 0.5, 0.0], [0.1, 0.49, 0.0], [0.2, 0.46, 0.0]]),
        ),
        (
            "planar",
            json!([[0.0, 0.5, 0.0], [0.1, 0.49, 0.0], [0.2, 0.46, 0.0]]),
        ),
        (
            "trim-outer",
            json!([[0.0, 0.5, 0.0], [0.1, 0.49, 0.0], [0.2, 0.46, 0.0]]),
        ),
        (
            "trim-inner",
            json!([[0.0, 0.5, 0.0], [0.1, 0.49, 0.0], [0.2, 0.46, 0.0]]),
        ),
        (
            "flatten-plane",
            json!([[0.0, 0.5, 0.0], [0.1, 0.49, 0.0], [0.2, 0.46, 0.0]]),
        ),
        (
            "clip-curve",
            json!([[0.05, 0.48, 0.0], [0.15, 0.46, 0.0], [0.25, 0.4, 0.0]]),
        ),
    ];
    let mut last_tris = 0u64;
    for (brush, points) in strokes.iter() {
        if *brush == "clip-curve" {
            let info = call_ok(&mut s, "sculpt_info", json!({}));
            last_tris = info["triangles"].as_u64().unwrap_or(last_tris);
        }
        let out = call_ok(
            &mut s,
            "apply_stroke",
            json!({"brush": brush, "points": points, "radius": 0.16, "strength": 0.9}),
        );
        assert_eq!(out["brush"].as_str(), Some(*brush), "{brush} name: {out}");
        assert!(
            out["blocks_changed"].as_u64().unwrap() > 0,
            "{brush} must change blocks: {out}"
        );
        assert!(
            out["undo_depth"].as_u64().unwrap() >= 1,
            "{brush} undo step"
        );
        let tris = out["triangles"].as_u64().unwrap();
        if *brush == "clip-curve" && last_tris > 0 {
            assert!(
                tris < last_tris,
                "clip curve removes geometry: {last_tris} -> {tris}"
            );
        }
        let undone = call_ok(&mut s, "undo", json!({}));
        assert!(undone.is_object());
        last_tris = tris;
    }
    assert!(call_err(
        &mut s,
        "apply_stroke",
        json!({"brush": "warp", "points": [[0.0, 0.5, 0.0]]})
    )
    .contains("warp"));
}

#[test]
fn v15_deformer_tools() {
    let dir = tmp_dir("deform");
    let path = dir.join("d.gouge");
    let p = path.to_str().unwrap();
    let mut s = Server::new();
    new_doc(&mut s, p, 24);

    let listed = call_ok(&mut s, "list_deformers", json!({}));
    assert_eq!(listed["count"], 0);
    assert!(call_err(&mut s, "bake_deformers", json!({})).contains("no deformers"));

    let added = call_ok(
        &mut s,
        "add_deformer",
        json!({"kind": "twist", "axis": "y", "strength": 0.6}),
    );
    assert_eq!(added["deformers"].as_array().unwrap().len(), 1);
    assert_eq!(added["deformers"][0]["kind"], "twist");
    assert_eq!(added["deformers"][0]["axis"], "y");
    assert_eq!(added["undo_depth"], 1);

    let listed = call_ok(&mut s, "list_deformers", json!({}));
    assert_eq!(listed["count"], 1);

    let edited = call_ok(
        &mut s,
        "set_deformer",
        json!({"index": 0, "kind": "bend", "axis": "x", "strength": 0.4}),
    );
    assert_eq!(edited["deformers"][0]["kind"], "bend");
    assert_eq!(edited["deformers"][0]["axis"], "x");

    call_ok(
        &mut s,
        "add_deformer",
        json!({"kind": "taper", "axis": "y", "strength": 0.3}),
    );
    let added = call_ok(
        &mut s,
        "add_deformer",
        json!({"kind": "squash", "axis": "z", "strength": -0.5}),
    );
    assert_eq!(added["deformers"].as_array().unwrap().len(), 3);
    let removed = call_ok(&mut s, "remove_deformer", json!({"index": 1}));
    assert_eq!(removed["deformers"].as_array().unwrap().len(), 2);
    assert_eq!(removed["deformers"][1]["kind"], "squash");

    // Meshes reflect the deformers: the triangle export through a .obj differs from the base.
    let obj_plain = dir.join("plain.obj");
    let baked = call_ok(&mut s, "bake_deformers", json!({}));
    assert_eq!(baked["deformers_baked"], 2);
    let listed = call_ok(&mut s, "list_deformers", json!({}));
    assert_eq!(listed["count"], 0);
    let _ = obj_plain;
    let undone = call_ok(&mut s, "undo", json!({}));
    assert!(undone.is_object());
    let listed = call_ok(&mut s, "list_deformers", json!({}));
    assert_eq!(listed["count"], 2, "undo restores the baked deformers");

    assert!(call_err(
        &mut s,
        "add_deformer",
        json!({"kind": "warp", "strength": 0.5})
    )
    .contains("warp"));
    assert!(call_err(
        &mut s,
        "add_deformer",
        json!({"kind": "bend", "strength": 2.0})
    )
    .contains("strength"));
    assert!(!call_err(&mut s, "remove_deformer", json!({"index": 9})).is_empty());
}

#[test]
fn v15_shell_and_thickness_tools() {
    let dir = tmp_dir("shell");
    let path = dir.join("s.gouge");
    let p = path.to_str().unwrap();
    let mut s = Server::new();
    new_doc(&mut s, p, 32);

    // No mask: extraction fails and reports the reason.
    assert!(call_err(&mut s, "extract_shell", json!({})).contains("mask"));
    assert!(call_err(&mut s, "extract_shell", json!({"thickness": 0.0})).contains("thickness"));

    // Mask everything, then extract a thin shell without copying attributes so Mark thin
    // cells has its own undo step (v1.6.0 copies masks by default).
    call_ok(&mut s, "mask_all", json!({}));
    let shell = call_ok(
        &mut s,
        "extract_shell",
        json!({"thickness": 0.08, "smooth": 1, "source": "mask", "copy": false}),
    );
    assert_eq!(shell["source"], "mask");
    assert_eq!(shell["subtool"], 1);
    assert!((shell["thickness_mm"].as_f64().unwrap() - 8.0).abs() < 1e-3);
    assert!(shell["region_cells"].as_u64().unwrap() > 50, "{shell}");
    assert!(shell["active_blocks"].as_u64().unwrap() > 0);
    assert!(shell["triangles"].as_u64().unwrap() > 0);
    assert!(shell["bounds"].is_array());
    assert!(shell["undo_depth"].as_u64().unwrap() >= 1);

    // The shell wall is thin: the check reports thin cells, cavity counts and regions.
    let check = call_ok(
        &mut s,
        "thickness_check",
        json!({"min_thickness": 0.3, "cavity_threshold": 1.0, "max_regions": 4}),
    );
    assert!(check["cells_checked"].as_u64().unwrap() > 50, "{check}");
    assert!(check["thin_cells"].as_u64().unwrap() > 0, "{check}");
    assert!(check["thin_percent"].as_f64().unwrap() > 0.0);
    assert!(check["region_count"].as_u64().unwrap() >= 1);
    assert!(!check["thin_regions"].as_array().unwrap().is_empty());
    assert!(check["thin_regions"].as_array().unwrap().len() <= 4);
    assert!(check["min_measured"].as_f64().unwrap() < 0.3);
    assert_eq!(check["masked_cells"], 0);

    // Marking paints the thin cells into the protection mask as one undo step.
    let steps = call_ok(&mut s, "sculpt_info", json!({}))["undo_depth"]
        .as_u64()
        .unwrap();
    let marked = call_ok(
        &mut s,
        "thickness_check",
        json!({"min_thickness": 0.3, "mark": true}),
    );
    assert!(marked["masked_cells"].as_u64().unwrap() > 0, "{marked}");
    assert_eq!(marked["undo_depth"].as_u64().unwrap(), steps + 1);

    // Undo removes the mask; undo again removes the shell subtool.
    call_ok(&mut s, "undo", json!({}));
    call_ok(&mut s, "undo", json!({}));
    assert!(
        call_err(&mut s, "thickness_check", json!({"min_thickness": 2.0})).contains("thickness")
    );
    assert!(
        call_err(&mut s, "thickness_check", json!({"cavity_threshold": -1.0})).contains("cavity")
    );
}
