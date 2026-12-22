//! v1.6.0 MCP tests: clip-curve stroke mode, deformer bake keeping higher levels, shell
//! copies and the multi-ray thickness check with void cells.

use gouge_mcp::Server;
use serde_json::{json, Value};
use std::path::PathBuf;

fn tmp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("gouge-mcp-v16-{tag}-{}", std::process::id()));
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
        json!({"shape": "sphere", "res": res, "path": path, "name": "v16"}),
    );
}

const CLIP: [[f64; 3]; 4] = [
    [-0.28, 0.4, 0.0],
    [-0.1, 0.455, 0.0],
    [0.1, 0.455, 0.0],
    [0.28, 0.4, 0.0],
];

#[test]
fn v16_mcp_schemas_and_clip_stroke() {
    let dir = tmp_dir("clip");
    let path = dir.join("c.gouge");
    let p = path.to_str().unwrap();
    let mut s = Server::new();

    let tools = tool_list(&mut s);
    assert_eq!(tools.len(), 79, "tool count stays 79");
    let def = |name: &str| tools.iter().find(|t| t["name"] == name).unwrap().clone();
    assert!(
        def("apply_stroke")["inputSchema"]["properties"]
            .get("clip_mode")
            .is_some(),
        "apply_stroke schema missing clip_mode"
    );
    assert!(def("extract_shell")["inputSchema"]["properties"]
        .get("copy")
        .is_some());
    for key in ["rays", "cone_deg"] {
        assert!(
            def("thickness_check")["inputSchema"]["properties"]
                .get(key)
                .is_some(),
            "thickness_check schema missing {key}"
        );
    }

    new_doc(&mut s, p, 32);
    let plane = call_ok(
        &mut s,
        "apply_stroke",
        json!({"brush": "clip-curve", "points": CLIP, "radius": 0.2, "strength": 0.9}),
    );
    assert_eq!(plane["dabs"], 0, "{plane}");
    assert!(plane["blocks_changed"].as_u64().unwrap() > 0);

    let stroke = call_ok(
        &mut s,
        "apply_stroke",
        json!({"brush": "clip-curve", "clip_mode": "stroke", "points": CLIP, "radius": 0.18, "strength": 0.9}),
    );
    assert!(stroke["dabs"].as_u64().unwrap() > 2, "{stroke}");
    assert!(stroke["blocks_changed"].as_u64().unwrap() > 0);
    let err = call_err(
        &mut s,
        "apply_stroke",
        json!({"brush": "clip-curve", "clip_mode": "diagonal", "points": CLIP}),
    );
    assert!(err.contains("clip mode"), "{err}");

    // Dynamic topology refines for a fine clip stroke.
    call_ok(
        &mut s,
        "set_dynamic_topology",
        json!({"enabled": true, "min_radius_voxels": 4.0, "max_res": 96.0}),
    );
    let dynv = call_ok(
        &mut s,
        "apply_stroke",
        json!({"brush": "clip-curve", "clip_mode": "stroke", "points": CLIP, "radius": 0.1, "strength": 0.9}),
    );
    assert!(dynv["dyn_topo_steps"].as_u64().unwrap() >= 1, "{dynv}");
    assert!(dynv["dyn_topo_res"].as_f64().unwrap() >= 48.0, "{dynv}");
}

#[test]
fn v16_mcp_bake_shell_copy_and_thickness() {
    let dir = tmp_dir("features");

    // Bake keeps two higher levels and the recorded layer.
    let path = dir.join("b.gouge");
    let p = path.to_str().unwrap();
    let mut s = Server::new();
    new_doc(&mut s, p, 12);
    call_ok(&mut s, "subdivide", json!({}));
    call_ok(&mut s, "subdivide", json!({}));
    call_ok(&mut s, "set_level", json!({"level": 0}));
    call_ok(&mut s, "add_layer", json!({"name": "morph"}));
    call_ok(
        &mut s,
        "apply_stroke",
        json!({"brush": "draw", "points": [[-0.05, 0.5, 0.0], [0.08, 0.495, 0.0]], "radius": 0.16, "strength": 0.6}),
    );
    assert!(
        call_ok(&mut s, "layers", json!({}))["layers"][0]["blocks"]
            .as_u64()
            .unwrap()
            > 0
    );
    call_ok(
        &mut s,
        "add_deformer",
        json!({"kind": "taper", "axis": "y", "strength": 0.6}),
    );
    let baked = call_ok(&mut s, "bake_deformers", json!({}));
    assert_eq!(baked["deformers_baked"], 1, "{baked}");
    assert_eq!(baked["levels_baked"], 3, "{baked}");
    assert_eq!(baked["higher_levels_kept"], 2, "{baked}");
    assert!(baked["layers_resampled"].as_u64().unwrap() >= 1);
    let lv = call_ok(&mut s, "levels", json!({}));
    assert_eq!(lv["count"], 3, "{lv}");
    assert_eq!(lv["active_level"], 0);
    let layers = call_ok(&mut s, "layers", json!({}));
    assert_eq!(layers["layers"].as_array().unwrap().len(), 1);
    assert!(layers["layers"][0]["blocks"].as_u64().unwrap() > 0);
    let info = call_ok(&mut s, "sculpt_info", json!({}));
    assert_eq!(info["deformers"].as_array().unwrap().len(), 0);

    // Shell copy carries mask, colour, polygroups and the layer to a new subtool.
    let path2 = dir.join("s.gouge");
    let p2 = path2.to_str().unwrap();
    let mut s2 = Server::new();
    new_doc(&mut s2, p2, 32);
    call_ok(
        &mut s2,
        "paint_color",
        json!({"points": [[0.45, 0.1, 0.0]], "radius": 0.15, "color": [0.9, 0.2, 0.1], "strength": 1.0}),
    );
    call_ok(
        &mut s2,
        "paint_polygroup",
        json!({"points": [[0.45, 0.1, 0.0]], "radius": 0.15, "group": 2}),
    );
    call_ok(&mut s2, "add_layer", json!({"name": "morph"}));
    call_ok(
        &mut s2,
        "apply_stroke",
        json!({"brush": "draw", "points": [[-0.05, 0.5, 0.0], [0.08, 0.495, 0.0]], "radius": 0.15, "strength": 0.6}),
    );
    call_ok(&mut s2, "mask_all", json!({}));
    let shell = call_ok(
        &mut s2,
        "extract_shell",
        json!({"thickness": 0.06, "smooth": 1, "source": "mask"}),
    );
    assert_eq!(shell["copy"], true, "{shell}");
    assert!(shell["masks_copied"].as_u64().unwrap() > 0, "{shell}");
    assert!(shell["color_cells"].as_u64().unwrap() > 0, "{shell}");
    assert!(shell["groups_copied"].as_u64().unwrap() > 0, "{shell}");
    assert_eq!(shell["layers_copied"], 1, "{shell}");
    let slayers = call_ok(&mut s2, "layers", json!({}));
    assert_eq!(slayers["layers"].as_array().unwrap().len(), 1, "{slayers}");
    assert_eq!(slayers["layers"][0]["level"], 0);
    assert!(slayers["layers"][0]["blocks"].as_u64().unwrap() > 0);

    // Multi-ray thickness check on the thin shell.
    let check = call_ok(
        &mut s2,
        "thickness_check",
        json!({"min_thickness": 0.3, "rays": 7, "cone_deg": 45, "mark": false}),
    );
    assert_eq!(check["rays"], 7, "{check}");
    assert_eq!(check["cone_deg"], 45.0, "{check}");
    assert!(check["thin_cells"].as_u64().unwrap() > 0, "{check}");
    assert!(check["void_cells"].is_u64(), "{check}");
    assert!(call_err(&mut s2, "thickness_check", json!({"rays": 0})).contains("rays"));
    assert!(call_err(&mut s2, "thickness_check", json!({"cone_deg": 70})).contains("cone"));

    // copy: false leaves a bare shell.
    let path3 = dir.join("n.gouge");
    let p3 = path3.to_str().unwrap();
    let mut s3 = Server::new();
    new_doc(&mut s3, p3, 32);
    call_ok(&mut s3, "mask_all", json!({}));
    let bare = call_ok(
        &mut s3,
        "extract_shell",
        json!({"thickness": 0.06, "copy": false}),
    );
    assert_eq!(bare["copy"], false, "{bare}");
    assert_eq!(bare["masks_copied"], 0);
    assert_eq!(bare["layers_copied"], 0);
    let info = call_ok(&mut s3, "sculpt_info", json!({}));
    assert_eq!(info["volume"]["mask_blocks"], 0, "{info}");
    assert_eq!(info["layer_count"], 0, "{info}");
    assert_eq!(
        info["layers"]["layers"].as_array().unwrap().len(),
        0,
        "{info}"
    );
}
