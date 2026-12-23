//! v1.2.0 MCP tests: falloff curve strokes, the Clay / Trim / Polish brushes, delete lower
//! levels, mask all / blur mask and map baking tools.

use gouge_mcp::Server;
use serde_json::{json, Value};
use std::path::PathBuf;

fn tmp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("gouge-mcp-v12-{tag}-{}", std::process::id()));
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

#[test]
fn v12_curve_brushes_masks_levels_and_bake_tools() {
    let dir = tmp_dir("all");
    let path = dir.join("v12.gouge");
    let p = path.to_str().unwrap();
    let maps = dir.join("maps");
    let mut server = Server::new();

    // tools/list includes the four new tools, and the brush list has 11 brushes and 5 falloffs.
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
    for tool in ["delete_lower_levels", "blur_mask", "mask_all", "bake_maps"] {
        assert!(names.contains(&tool.to_owned()), "missing {tool}");
    }
    assert_eq!(names.len(), 104);
    let brush_list = call_ok(&mut server, "list_brushes", json!({}));
    let brushes: Vec<&str> = brush_list["brushes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b.as_str().unwrap())
        .collect();
    assert_eq!(brushes.len(), 17);
    for b in ["clay", "trim", "polish"] {
        assert!(brushes.contains(&b), "brush {b}");
    }
    let falloffs: Vec<&str> = brush_list["falloffs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f.as_str().unwrap())
        .collect();
    assert_eq!(falloffs, vec!["smooth", "linear", "dome", "sharp", "curve"]);

    call_ok(
        &mut server,
        "create_document",
        json!({"shape": "sphere", "res": 32, "path": p}),
    );

    // apply_stroke takes a falloff curve as points or as an "x:y,..." string.
    let st = call_ok(
        &mut server,
        "apply_stroke",
        json!({
            "brush": "inflate",
            "points": [[0.0, 0.5, 0.0]],
            "radius": 0.2,
            "strength": 0.8,
            "falloff": "curve",
            "falloff_curve": [[0.0, 1.0], [0.5, 0.5], [1.0, 0.0]]
        }),
    );
    assert!(st["blocks_changed"].as_u64().unwrap() > 0, "{st}");
    let st2 = call_ok(
        &mut server,
        "apply_stroke",
        json!({
            "brush": "clay",
            "points": [[0.5, 0.0, 0.0]],
            "radius": 0.15,
            "strength": 0.8,
            "falloff": "curve",
            "falloff_curve": "0:1,0.3:0.6,1:0"
        }),
    );
    assert!(st2["blocks_changed"].as_u64().unwrap() > 0);
    for brush in ["trim", "polish"] {
        let s = call_ok(
            &mut server,
            "apply_stroke",
            json!({"brush": brush, "points": [[0.0, 0.5, 0.0]], "radius": 0.2, "strength": 0.8}),
        );
        assert!(s["blocks_changed"].as_u64().unwrap() > 0, "{brush}: {s}");
    }
    let err = call_err(
        &mut server,
        "apply_stroke",
        json!({"brush": "inflate", "points": [[0.0, 0.5, 0.0]], "falloff": "curve"}),
    );
    assert!(err.contains("falloff_curve"), "{err}");
    let err = call_err(
        &mut server,
        "apply_stroke",
        json!({"brush": "inflate", "points": [[0.0, 0.5, 0.0]], "falloff": "curve", "falloff_curve": [[0.2, 1.0], [1.0, 0.0]]}),
    );
    assert!(err.contains("x = 0"), "{err}");

    // Mask tools: paint a mask stroke, blur it, mask all, invert and clear.
    call_ok(
        &mut server,
        "apply_stroke",
        json!({"brush": "mask", "points": [[0.0, 0.5, 0.0]], "radius": 0.15, "strength": 1.0}),
    );
    let blurred = call_ok(&mut server, "blur_mask", json!({"steps": 2}));
    assert_eq!(blurred["action"], "blur mask");
    assert!(blurred["mask_blocks"].as_u64().unwrap() > 0, "{blurred}");
    let all = call_ok(&mut server, "mask_all", json!({}));
    assert!(all["protected_cells"].as_u64().unwrap() > 100, "{all}");
    call_ok(&mut server, "clear_mask", json!({}));
    assert_eq!(
        call_ok(&mut server, "sculpt_info", json!({}))["volume"]["mask_blocks"],
        0
    );

    // delete_lower_levels: subdivide twice, sculpt, make the middle level the new base.
    call_ok(&mut server, "subdivide", json!({}));
    call_ok(&mut server, "subdivide", json!({}));
    call_ok(&mut server, "set_level", json!({"level": 1}));
    let before = call_ok(&mut server, "levels", json!({}));
    assert_eq!(before["count"], 3);
    let lowered = call_ok(&mut server, "delete_lower_levels", json!({}));
    assert_eq!(lowered["levels"]["count"], 2);
    assert_eq!(lowered["levels"]["active_level"], 0);
    assert_eq!(
        lowered["levels"]["levels"][0]["res"],
        before["levels"][1]["res"]
    );
    assert_eq!(
        lowered["levels"]["levels"][1]["res"],
        before["levels"][2]["res"]
    );
    assert!(lowered["triangles"].as_u64().unwrap() > 100);
    let undo = call_ok(&mut server, "undo", json!({}));
    assert!(undo["undone"].as_str().unwrap().contains("lower"), "{undo}");
    assert_eq!(call_ok(&mut server, "levels", json!({}))["count"], 3);
    call_ok(&mut server, "set_level", json!({"level": 0}));
    let err = call_err(&mut server, "delete_lower_levels", json!({}));
    assert!(err.contains("no lower levels"), "{err}");

    // bake_maps writes the selected PNG maps and reports sizes and hits.
    let baked = call_ok(
        &mut server,
        "bake_maps",
        json!({"out": maps.to_str().unwrap(), "res": 32, "maps": ["normal", "ao"]}),
    );
    assert_eq!(baked["resolution"], 32);
    assert_eq!(baked["view"], "front");
    let files = baked["files"].as_array().unwrap();
    assert_eq!(files.len(), 2);
    assert_eq!(files[0]["file"], "normal.png");
    assert_eq!(files[1]["file"], "ao.png");
    for f in files {
        let path = f["path"].as_str().unwrap();
        let meta = std::fs::metadata(path).expect("baked file exists");
        assert_eq!(meta.len(), f["bytes"].as_u64().unwrap());
        assert!(meta.len() > 50);
        assert_eq!(f["width"], 32);
        assert_eq!(f["height"], 32);
    }
    assert!(baked["hits"].as_u64().unwrap() > 50, "{baked}");
    assert!(baked["coverage"].as_f64().unwrap() > 0.1);
    assert!(baked["bake_ms"].as_f64().unwrap() >= 0.0);
    // Default maps bake all three; an explicit view and string map list work.
    let side = dir.join("side");
    let all3 = call_ok(
        &mut server,
        "bake_maps",
        json!({"out": side.to_str().unwrap(), "res": 24, "view": "right", "maps": "cavity,normal,ao"}),
    );
    assert_eq!(all3["files"].as_array().unwrap().len(), 3);
    assert_eq!(all3["view"], "right");
    let err = call_err(
        &mut server,
        "bake_maps",
        json!({"out": side.to_str().unwrap(), "view": "iso"}),
    );
    assert!(err.contains("unknown view"), "{err}");
    let err = call_err(
        &mut server,
        "bake_maps",
        json!({"out": side.to_str().unwrap(), "maps": ["lava"]}),
    );
    assert!(err.contains("unknown map"), "{err}");
    let err = call_err(&mut server, "bake_maps", json!({"res": 128}));
    assert!(err.contains("out"), "{err}");

    let _ = std::fs::remove_dir_all(&dir);
}
