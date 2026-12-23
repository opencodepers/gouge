//! MCP protocol tests: JSON-RPC handshake, tool list, a full sculpt session, error paths and
//! determinism. These tests drive `Server::handle_line`, the exact function behind `gouge mcp`.

use gouge_mcp::Server;
use serde_json::{json, Value};
use std::path::PathBuf;

fn tmp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("gouge-mcp-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn request(server: &mut Server, method: &str, params: Value) -> Value {
    let line = json!({"jsonrpc": "2.0", "id": 7, "method": method, "params": params}).to_string();
    let out = server.handle_line(&line).expect("server must answer");
    let value: Value = serde_json::from_str(&out).expect("response is JSON");
    assert_eq!(value["jsonrpc"], "2.0");
    assert_eq!(value["id"], 7);
    value
}

fn call(server: &mut Server, tool: &str, args: Value) -> Value {
    let resp = request(
        server,
        "tools/call",
        json!({"name": tool, "arguments": args}),
    );
    assert!(
        resp.get("error").is_none(),
        "unexpected protocol error: {resp}"
    );
    resp["result"].clone()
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
fn initialize_handshake() {
    let mut server = Server::new();
    let resp = request(
        &mut server,
        "initialize",
        json!({
            "protocolVersion": "2025-03-26",
            "capabilities": {},
            "clientInfo": {"name": "gouge-tests", "version": "0.1.0"}
        }),
    );
    let result = &resp["result"];
    assert_eq!(result["protocolVersion"], "2025-03-26");
    assert_eq!(result["serverInfo"]["name"], "gouge");
    assert_eq!(result["serverInfo"]["version"], env!("CARGO_PKG_VERSION"));
    assert!(result["capabilities"]["tools"].is_object());
    assert!(result["instructions"]
        .as_str()
        .unwrap()
        .contains("create_document"));

    // Unknown requested versions fall back to the server's default.
    let resp = request(
        &mut server,
        "initialize",
        json!({"protocolVersion": "1999-01-01"}),
    );
    assert_eq!(resp["result"]["protocolVersion"], "2025-03-26");

    // Notifications get no response; ping answers with an empty result.
    let note = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
    assert!(server.handle_line(&note.to_string()).is_none());
    let pong = request(&mut server, "ping", json!({}));
    assert!(pong["result"].is_object());
}

#[test]
fn tools_list_covers_the_documented_tools() {
    let mut server = Server::new();
    let resp = request(&mut server, "tools/list", json!({}));
    let tools = resp["result"]["tools"].as_array().expect("tools array");
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    for required in [
        "create_document",
        "open_document",
        "save_document",
        "apply_stroke",
        "apply_stroke_spec",
        "remesh",
        "set_symmetry",
        "undo",
        "redo",
        "sculpt_info",
        "import_obj",
        "export_mesh",
        "render_viewport",
        "list_brushes",
        "history",
        "set_history_budget",
        "subdivide",
        "levels",
        "set_level",
        "delete_higher_levels",
    ] {
        assert!(names.contains(&required), "missing tool {required}");
    }
    assert_eq!(names.len(), tools.len(), "tool names must be unique");
    for tool in tools {
        assert!(tool["description"].as_str().is_some_and(|d| !d.is_empty()));
        assert_eq!(tool["inputSchema"]["type"], "object");
    }
}

#[test]
fn full_sculpt_session_over_json_rpc() {
    let dir = tmp_dir("session");
    let doc_path = dir.join("sculpt.gouge");
    let mut server = Server::new();

    // create_document saves to disk when `path` is given.
    let created = call_ok(
        &mut server,
        "create_document",
        json!({"shape": "sphere", "res": 24, "path": doc_path, "name": "Test"}),
    );
    assert_eq!(created["name"], "Test");
    assert_eq!(created["resolution"], 24.0);
    assert_eq!(created["symmetry_x"], false);
    assert_eq!(created["undo_depth"], 0);
    let t0 = created["triangles"].as_u64().expect("triangles");
    assert!(
        t0 > 1000,
        "sphere should have a real mesh, got {t0} triangles"
    );
    assert!(doc_path.exists(), "create_document must save the file");

    // A draw stroke adds a bump and one undo step.
    let stroke = call_ok(
        &mut server,
        "apply_stroke",
        json!({
            "brush": "draw",
            "points": [[0.30, 0.10, 0.25], [0.34, 0.10, 0.28]],
            "radius": 0.09,
            "strength": 0.8
        }),
    );
    assert_eq!(stroke["brush"], "draw");
    assert!(stroke["dabs"].as_u64().unwrap() > 0);
    assert!(stroke["blocks_changed"].as_u64().unwrap() > 0);
    assert_eq!(stroke["undo_depth"], 1);
    let t1 = stroke["triangles"].as_u64().unwrap();
    assert_ne!(t1, t0, "a stroke must change the extracted mesh");

    // A second stroke (inflate) adds another undo step.
    let stroke2 = call_ok(
        &mut server,
        "apply_stroke",
        json!({"brush": "inflate", "points": [[-0.2, -0.2, 0.35]], "radius": 0.1, "strength": 0.6}),
    );
    assert_eq!(stroke2["undo_depth"], 2);

    // Symmetry mirror doubles the effect of an off-centre stroke.
    let sym = call_ok(&mut server, "set_symmetry", json!({"x": true}));
    assert_eq!(sym["symmetry_x"], true);
    let mirrored = call_ok(
        &mut server,
        "apply_stroke",
        json!({"brush": "inflate", "points": [[0.28, 0.05, 0.3]], "radius": 0.07, "strength": 0.5}),
    );
    assert_eq!(
        mirrored["dabs"], 2,
        "symmetry applies the dab and its mirror"
    );

    let info = call_ok(&mut server, "sculpt_info", json!({}));
    assert_eq!(info["symmetry_x"], true);
    assert_eq!(info["undo_depth"], 3);
    assert!(info["volume"]["active_blocks"].as_u64().unwrap() > 0);
    assert!(info["volume"]["memory_bytes"].as_u64().unwrap() > 0);
    assert!(info["bounds"]["min"].is_array() && info["bounds"]["max"].is_array());
    let t_before_remesh = info["triangles"].as_u64().unwrap();

    // Remesh to a finer grid keeps the shape and is undoable.
    let remeshed = call_ok(&mut server, "remesh", json!({"res": 32}));
    assert_eq!(remeshed["remesh"]["old_res"], 24.0);
    assert_eq!(remeshed["remesh"]["new_res"], 32.0);
    let t_remesh = remeshed["triangles"].as_u64().unwrap();
    assert!(
        t_remesh > t_before_remesh,
        "finer grid should give more triangles"
    );
    let info_remesh = call_ok(&mut server, "sculpt_info", json!({}));
    assert_eq!(info_remesh["resolution"], 32.0);
    assert_eq!(info_remesh["undo_depth"], 4);

    // Undo restores the old mesh; redo brings the remesh back.
    let undone = call_ok(&mut server, "undo", json!({}));
    assert!(
        undone["undone"].as_str().unwrap().contains("remesh"),
        "{undone}"
    );
    assert_eq!(undone["undo_depth"], 3);
    assert_eq!(undone["can_redo"], true);
    let after_undo = call_ok(&mut server, "sculpt_info", json!({}));
    assert_eq!(after_undo["resolution"], 24.0);
    assert_eq!(after_undo["triangles"].as_u64().unwrap(), t_before_remesh);
    let redone = call_ok(&mut server, "redo", json!({}));
    assert_eq!(redone["undo_depth"], 4);
    assert_eq!(redone["can_redo"], false);
    let after_redo = call_ok(&mut server, "sculpt_info", json!({}));
    assert_eq!(after_redo["triangles"].as_u64().unwrap(), t_remesh);

    // Export in all three formats.
    for (ext, format) in [("obj", "obj"), ("ply", "ply"), ("stl", "stl")] {
        let out = dir.join(format!("mesh.{ext}"));
        let exported = call_ok(
            &mut server,
            "export_mesh",
            json!({"path": out, "format": format}),
        );
        assert_eq!(exported["format"], format);
        assert_eq!(exported["triangles"].as_u64().unwrap(), t_remesh);
        let bytes = std::fs::metadata(&out).expect("export file").len();
        assert_eq!(bytes, exported["bytes"].as_u64().unwrap());
        assert!(bytes > 1000);
    }
    let obj = std::fs::read_to_string(dir.join("mesh.obj")).unwrap();
    assert!(
        obj.starts_with("# Gouge") || obj.contains("v "),
        "OBJ header missing"
    );

    // Render a small PNG with the wgpu viewport renderer.
    let png = dir.join("view.png");
    let rendered = call_ok(
        &mut server,
        "render_viewport",
        json!({"path": png, "width": 96, "height": 96, "supersample": 1, "material": "stone"}),
    );
    assert_eq!(rendered["width"], 96);
    assert_eq!(rendered["height"], 96);
    assert_eq!(rendered["triangles"].as_u64().unwrap(), t_remesh);
    let bytes = std::fs::read(&png).expect("render file");
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!(bytes.len() as u64, rendered["bytes"].as_u64().unwrap());

    // Save, reopen, and get the same numbers back.
    let reopened_path = dir.join("reopened.gouge");
    let saved = call_ok(&mut server, "save_document", json!({"path": reopened_path}));
    assert!(saved["bytes"].as_u64().unwrap() > 0);
    let reopened = call_ok(&mut server, "open_document", json!({"path": reopened_path}));
    assert_eq!(reopened["resolution"], 32.0);
    assert_eq!(reopened["symmetry_x"], true);
    assert_eq!(reopened["triangles"].as_u64().unwrap(), t_remesh);

    // list_brushes exposes the engine facts.
    let brushes = call_ok(&mut server, "list_brushes", json!({}));
    let names: Vec<&str> = brushes["brushes"]
        .as_array()
        .expect("brushes")
        .iter()
        .map(|b| b.as_str().unwrap())
        .collect();
    for b in [
        "draw", "inflate", "smooth", "flatten", "pinch", "grab", "mask", "unmask",
    ] {
        assert!(names.contains(&b), "brush {b} missing from list_brushes");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stroke_spec_and_import_export_paths() {
    let dir = tmp_dir("spec");
    let mut server = Server::new();
    call_ok(
        &mut server,
        "create_document",
        json!({"shape": "cube", "res": 20, "symmetry_x": true}),
    );
    let spec = json!({
        "brush": "draw",
        "radius": 0.1,
        "strength": 0.7,
        "falloff": "smooth",
        "spacing": 0.2,
        "strokes": [
            {"points": [[0.5, 0.1, 0.0], [0.55, 0.2, 0.1]]},
            {"brush": "smooth", "radius": 0.08, "strength": 0.5, "points": [[0.5, 0.15, 0.05]]}
        ]
    });
    let applied = call_ok(&mut server, "apply_stroke_spec", json!({"spec": spec}));
    assert_eq!(applied["strokes"].as_array().unwrap().len(), 2);
    assert_eq!(applied["undo_depth"], 2);

    // Import the exported OBJ into a new document.
    let obj = dir.join("cube.obj");
    let exported = call_ok(&mut server, "export_mesh", json!({"path": obj}));
    let imported = call_ok(
        &mut server,
        "import_obj",
        json!({"path": obj, "res": 20, "out_path": dir.join("imported.gouge")}),
    );
    assert!(imported["triangles"].as_u64().unwrap() > 100);
    assert!(dir.join("imported.gouge").exists());
    let _ = exported;
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn protocol_and_tool_errors() {
    let mut server = Server::new();

    // Parse error.
    let out = server.handle_line("{not json").unwrap();
    let v: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["error"]["code"], -32700);
    assert_eq!(v["id"], Value::Null);

    // Unknown method.
    let v = request(&mut server, "does/not/exist", json!({}));
    assert_eq!(v["error"]["code"], -32601);
    assert!(v["error"]["message"]
        .as_str()
        .unwrap()
        .contains("does/not/exist"));

    // tools/call without a tool name.
    let v = request(&mut server, "tools/call", json!({"arguments": {}}));
    assert_eq!(v["error"]["code"], -32602);

    // Tool-level errors use isError, not JSON-RPC errors.
    let msg = call_err(&mut server, "sculpt_info", json!({}));
    assert!(msg.to_lowercase().contains("no document"), "{msg}");
    let msg = call_err(
        &mut server,
        "apply_stroke",
        json!({"points": [[0.5, 0.0, 0.0]]}),
    );
    assert!(msg.to_lowercase().contains("no document"), "{msg}");
    call_ok(
        &mut server,
        "create_document",
        json!({"shape": "sphere", "res": 20}),
    );
    let msg = call_err(
        &mut server,
        "apply_stroke",
        json!({"brush": "melt", "points": [[0.5, 0.0, 0.0]]}),
    );
    assert!(msg.contains("unknown brush"), "{msg}");
    let msg = call_err(&mut server, "apply_stroke", json!({"points": []}));
    assert!(msg.contains("points"), "{msg}");
    let msg = call_err(&mut server, "apply_stroke", json!({"points": [[0.5, 0.0]]}));
    assert!(msg.contains("[x, y, z]"), "{msg}");
    let msg = call_err(&mut server, "remesh", json!({}));
    assert!(msg.contains("res"), "{msg}");
    let msg = call_err(&mut server, "set_symmetry", json!({}));
    assert!(msg.contains("x"), "{msg}");
    let msg = call_err(
        &mut server,
        "open_document",
        json!({"path": "/definitely/not/here.gouge"}),
    );
    assert!(!msg.is_empty());
    let msg = call_err(&mut server, "create_document", json!({"shape": "teapot"}));
    assert!(msg.contains("shape"), "{msg}");
    let msg = call_err(&mut server, "export_mesh", json!({}));
    assert!(msg.contains("path"), "{msg}");
    let msg = call_err(&mut server, "export_mesh", json!({"path": "/tmp/x.fbx"}));
    assert!(msg.contains("format"), "{msg}");
    let msg = call_err(&mut server, "render_viewport", json!({}));
    assert!(msg.contains("path"), "{msg}");
    let msg = call_err(&mut server, "unknown_tool", json!({}));
    assert!(msg.to_lowercase().contains("unknown tool"), "{msg}");

    // Undo with nothing to undo reports null instead of failing.
    let undone = call_ok(&mut server, "undo", json!({}));
    assert_eq!(undone["undone"], Value::Null);
    assert_eq!(undone["can_undo"], false);
}

#[test]
fn same_script_gives_same_result() {
    let dir = tmp_dir("determinism");
    let strokes = [
        json!({"brush": "draw", "points": [[0.3, 0.1, 0.25], [0.36, 0.14, 0.2]], "radius": 0.08, "strength": 0.8}),
        json!({"brush": "inflate", "points": [[-0.25, -0.1, 0.3]], "radius": 0.09, "strength": 0.5}),
        json!({"brush": "smooth", "points": [[0.3, 0.1, 0.25]], "radius": 0.1, "strength": 0.6}),
    ];
    let mut results = Vec::new();
    for run in 0..2 {
        let mut server = Server::new();
        call_ok(
            &mut server,
            "create_document",
            json!({"shape": "blob", "res": 20}),
        );
        call_ok(&mut server, "set_symmetry", json!({"x": true}));
        for s in &strokes {
            call_ok(&mut server, "apply_stroke", s.clone());
        }
        let info = call_ok(&mut server, "sculpt_info", json!({}));
        let obj = dir.join(format!("run{run}.obj"));
        call_ok(&mut server, "export_mesh", json!({"path": obj}));
        results.push((
            info["triangles"].as_u64().unwrap(),
            std::fs::read(&obj).unwrap(),
        ));
    }
    assert_eq!(
        results[0].0, results[1].0,
        "triangle count must be deterministic"
    );
    assert_eq!(
        results[0].1, results[1].1,
        "exported OBJ bytes must be deterministic"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v02_remesh_options_and_history_tools() {
    let mut server = Server::new();
    call_ok(
        &mut server,
        "create_document",
        json!({"shape": "sphere", "res": 20}),
    );
    let stroke = call_ok(
        &mut server,
        "apply_stroke",
        json!({"brush": "draw", "points": [[0.25, 0.08, 0.3], [0.32, 0.1, 0.3]], "radius": 0.09, "strength": 0.8}),
    );
    assert_eq!(stroke["undo_depth"], 1);

    let h = call_ok(&mut server, "history", json!({}));
    assert_eq!(h["undo_depth"], 1);
    assert_eq!(h["next_undo"], "draw");
    let hb = h["history_bytes"].as_u64().unwrap();
    assert!(hb > 0, "stroke history must be counted");
    assert!(h["history_budget_bytes"].as_u64().unwrap() >= 65536);

    // Remesh by voxel size in millimetres, with one smoothing pass.
    let r = call_ok(
        &mut server,
        "remesh",
        json!({"voxel_size_mm": 4.0, "smooth": 1}),
    );
    assert_eq!(r["remesh"]["new_res"], 25.0);
    assert_eq!(r["remesh"]["smooth_passes"], 1);
    assert!((r["remesh"]["voxel_size_mm"].as_f64().unwrap() - 4.0).abs() < 1e-4);
    assert!(r["history_bytes"].as_u64().unwrap() > hb);

    let info = call_ok(&mut server, "sculpt_info", json!({}));
    assert_eq!(info["resolution"], 25.0);
    assert!((info["voxel_size_mm"].as_f64().unwrap() - 4.0).abs() < 1e-4);
    assert_eq!(info["mm_per_unit"], 100.0);
    assert!(info["threads"].as_u64().unwrap() >= 1);
    assert_eq!(info["undo_depth"], 2);

    // A small history budget drops old entries at once and always keeps the newest one.
    let b = call_ok(&mut server, "set_history_budget", json!({"bytes": 65536}));
    assert_eq!(b["history_budget_bytes"], 65536);
    assert_eq!(
        b["undo_depth"], 1,
        "old stroke entry is trimmed, remesh entry is kept"
    );
    assert!(b["history_bytes"].as_u64().unwrap() > 0);
    let info = call_ok(&mut server, "sculpt_info", json!({}));
    assert_eq!(info["history_budget_bytes"], 65536);

    // res and voxel_size_mm that disagree are an error; neither is an error too.
    let msg = call_err(
        &mut server,
        "remesh",
        json!({"res": 50, "voxel_size_mm": 1.0}),
    );
    assert!(msg.contains("disagree"), "{msg}");
    let msg = call_err(&mut server, "set_history_budget", json!({}));
    assert!(msg.contains("bytes"), "{msg}");

    // Undo the remesh; the resolution and voxel size come back. The trimmed stroke is gone.
    call_ok(&mut server, "undo", json!({}));
    let info = call_ok(&mut server, "sculpt_info", json!({}));
    assert_eq!(info["resolution"], 20.0);
    assert_eq!(info["undo_depth"], 0);
    assert_eq!(info["redo_depth"], 1);
    call_ok(&mut server, "redo", json!({}));
    let info = call_ok(&mut server, "sculpt_info", json!({}));
    assert_eq!(info["resolution"], 25.0);

    // Tools stay deterministic across runs with the same arguments.
    let mut s1 = Server::new();
    let mut s2 = Server::new();
    for s in [&mut s1, &mut s2] {
        call_ok(s, "create_document", json!({"shape": "sphere", "res": 20}));
        call_ok(
            s,
            "apply_stroke",
            json!({"brush": "draw", "points": [[0.25, 0.08, 0.3]], "radius": 0.09, "strength": 0.8}),
        );
        call_ok(s, "remesh", json!({"voxel_size_mm": 4.0}));
    }
    assert_eq!(
        call_ok(&mut s1, "sculpt_info", json!({}))["triangles"],
        call_ok(&mut s2, "sculpt_info", json!({}))["triangles"]
    );
}

#[test]
fn v03_multires_remesh_polish_and_export_options() {
    let dir = tmp_dir("v03");
    let mut server = Server::new();
    let created = call_ok(
        &mut server,
        "create_document",
        json!({"shape": "sphere", "res": 16, "path": dir.join("m.gouge").to_str().unwrap()}),
    );
    assert_eq!(created["active_level"], 0);
    assert_eq!(created["level_count"], 1);

    // Subdivide twice: levels 0, 1, 2 at 16, 32, 64 voxels/unit; the newest level is active.
    let s1 = call_ok(&mut server, "subdivide", json!({}));
    assert_eq!(s1["subdivide"]["new_level"], 1);
    assert_eq!(s1["subdivide"]["new_res"], 32.0);
    let s2 = call_ok(&mut server, "subdivide", json!({}));
    assert_eq!(s2["subdivide"]["new_res"], 64.0);
    assert_eq!(s2["levels"]["count"], 3);
    assert_eq!(s2["levels"]["active_level"], 2);
    let lv = call_ok(&mut server, "levels", json!({}));
    assert_eq!(lv["count"], 3);
    assert_eq!(lv["levels"][2]["active"], true);
    assert_eq!(lv["levels"][2]["res"], 64.0);

    // Sculpt detail at level 2, then step down to level 1 and sculpt a low form.
    let stroke = call_ok(
        &mut server,
        "apply_stroke",
        json!({"brush": "draw", "points": [[0.25, 0.08, 0.3], [0.32, 0.1, 0.3]], "radius": 0.06, "strength": 0.9}),
    );
    assert!(stroke["blocks_changed"].as_u64().unwrap() > 0);
    let down = call_ok(&mut server, "set_level", json!({"level": 1}));
    assert_eq!(down["levels"]["active_level"], 1);
    let stroke2 = call_ok(
        &mut server,
        "apply_stroke",
        json!({"brush": "inflate", "points": [[-0.2, -0.2, 0.35], [-0.1, -0.25, 0.4]], "radius": 0.15, "strength": 0.5}),
    );
    assert!(stroke2["blocks_changed"].as_u64().unwrap() > 0);
    let msg = call_err(&mut server, "set_level", json!({"level": 7}));
    assert!(msg.contains("level 7"), "{msg}");

    // Delete higher levels (level 2), check the file on disk has 2 levels, then undo.
    let del = call_ok(&mut server, "delete_higher_levels", json!({}));
    assert_eq!(del["levels"]["count"], 2);
    let mut fresh = Server::new();
    let opened = call_ok(
        &mut fresh,
        "open_document",
        json!({"path": dir.join("m.gouge").to_str().unwrap()}),
    );
    assert_eq!(opened["level_count"], 2);
    assert_eq!(opened["active_level"], 1);
    call_ok(&mut server, "undo", json!({}));
    let lv = call_ok(&mut server, "levels", json!({}));
    assert_eq!(lv["count"], 3);

    // Remesh on level 1 with all polish options keeps the higher level and is undoable.
    let r = call_ok(
        &mut server,
        "remesh",
        json!({"res": 24.0, "snap_grid": true, "project": true, "fill_holes": true, "hole_limit_blocks": 32}),
    );
    assert_eq!(r["remesh"]["new_res"], 24.0);
    assert_eq!(r["remesh"]["snapped_grid"], true);
    assert_eq!(r["remesh"]["projected"], true);
    assert_eq!(r["remesh"]["removed_higher_levels"], 0);
    assert_eq!(r["remesh"]["higher_levels_kept"], 1);
    assert_eq!(r["levels"]["count"], 3);
    call_ok(&mut server, "undo", json!({}));
    assert_eq!(call_ok(&mut server, "levels", json!({}))["count"], 3);

    // Export with decimation and quad-dominant faces (OBJ and PLY only).
    let obj = dir.join("dec.obj");
    let e = call_ok(
        &mut server,
        "export_mesh",
        json!({"path": obj.to_str().unwrap(), "decimate": 0.5, "quads": true}),
    );
    assert!(e["triangles"].as_u64().unwrap() < e["triangles_before"].as_u64().unwrap());
    assert!(e["quads"].as_u64().unwrap() > 0);
    let text = std::fs::read_to_string(&obj).unwrap();
    let quads = text
        .lines()
        .filter(|l| l.starts_with("f ") && l.split_whitespace().count() == 5)
        .count();
    let tris = text
        .lines()
        .filter(|l| l.starts_with("f ") && l.split_whitespace().count() == 4)
        .count();
    assert_eq!(quads as u64, e["quads"].as_u64().unwrap());
    assert!(
        tris > 0 && quads > 0,
        "quad-dominant OBJ keeps triangles: {quads} / {tris}"
    );
    let ply = dir.join("dec.ply");
    let e = call_ok(
        &mut server,
        "export_mesh",
        json!({"path": ply.to_str().unwrap(), "quads": true}),
    );
    assert!(e["quads"].as_u64().unwrap() > 0);
    let msg = call_err(
        &mut server,
        "export_mesh",
        json!({"path": dir.join("x.stl").to_str().unwrap(), "quads": true}),
    );
    assert!(msg.contains("OBJ and PLY"), "{msg}");
    let stl = dir.join("dec.stl");
    let e = call_ok(
        &mut server,
        "export_mesh",
        json!({"path": stl.to_str().unwrap(), "decimate": 0.5}),
    );
    assert!(e["triangles"].as_u64().unwrap() < e["triangles_before"].as_u64().unwrap());
    assert_eq!(e["quads"], 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v04_topology_tools_cover_retopo_polygroups_masks_and_subtools() {
    let dir = tmp_dir("v04");
    let mut s = Server::new();
    let defs = request(&mut s, "tools/list", json!({}));
    let names: Vec<String> = defs["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_owned())
        .collect();
    for tool in [
        "retopo",
        "paint_polygroup",
        "fill_polygroup",
        "polygroups",
        "clear_polygroups",
        "mask_by_polygroup",
        "grow_mask",
        "shrink_mask",
        "invert_mask",
        "clear_mask",
        "list_subtools",
        "add_subtool",
        "select_subtool",
        "rename_subtool",
        "set_subtool_visible",
        "duplicate_subtool",
        "remove_subtool",
        "merge_subtool",
        "split_subtool",
        "blockout",
        "list_blockout_presets",
    ] {
        assert!(
            names.contains(&tool.to_owned()),
            "tools/list must include {tool}"
        );
    }
    assert_eq!(names.len(), 104);

    call_ok(
        &mut s,
        "create_document",
        json!({"shape": "sphere", "res": 24}),
    );
    let painted = call_ok(
        &mut s,
        "paint_polygroup",
        json!({
            "points": [[0.40, 0.0, 0.0], [0.44, 0.0, 0.0]], "radius": 0.2, "group": 2
        }),
    );
    assert!(painted["cells"].as_u64().unwrap() > 0);
    let groups = call_ok(&mut s, "polygroups", json!({}));
    assert_eq!(groups["groups"].as_array().unwrap().len(), 1);
    let mask = call_ok(&mut s, "mask_by_polygroup", json!({"group": 2}));
    assert!(mask["mask_blocks"].as_u64().unwrap() > 0);
    let inv = call_ok(
        &mut s,
        "mask_by_polygroup",
        json!({"group": 2, "invert": true}),
    );
    assert!(inv["protected_cells"].as_u64().unwrap() > mask["protected_cells"].as_u64().unwrap());
    let grown = call_ok(&mut s, "grow_mask", json!({"steps": 1}));
    assert!(grown["protected_cells"].as_u64().unwrap() >= inv["protected_cells"].as_u64().unwrap());
    let shrunk = call_ok(&mut s, "shrink_mask", json!({"steps": 1}));
    assert!(
        shrunk["protected_cells"].as_u64().unwrap() <= grown["protected_cells"].as_u64().unwrap()
    );
    call_ok(&mut s, "invert_mask", json!({}));
    let cleared = call_ok(&mut s, "clear_mask", json!({}));
    assert_eq!(cleared["protected_cells"], 0);

    // Retopology stats and OBJ output.
    let obj = dir.join("retopo.obj");
    let r1 = call_ok(
        &mut s,
        "retopo",
        json!({"target_quads": 300, "out": obj.to_str().unwrap()}),
    );
    let r2 = call_ok(&mut s, "retopo", json!({"target_quads": 300}));
    assert_eq!(r1["quads"], r2["quads"]);
    assert_eq!(r1["triangles"], r2["triangles"]);
    assert!(r1["quad_percent"].as_f64().unwrap() >= 70.0);
    assert!(r1["mean_surface_distance"].as_f64().unwrap() < 0.02);
    assert_eq!(r1["boundary_edges"], 0);
    let obj_text = std::fs::read_to_string(&obj).unwrap();
    let quads = obj_text
        .lines()
        .filter(|l| l.starts_with("f ") && l.split_whitespace().count() == 5)
        .count();
    assert_eq!(quads as u64, r1["quads"].as_u64().unwrap());
    let guided = call_ok(
        &mut s,
        "retopo",
        json!({
            "target_quads": 300, "guides": [[[0.0, 0.0, 0.45], [0.2, 0.0, 0.4], [0.3, 0.0, 0.33]]]
        }),
    );
    assert_eq!(guided["guides"], 1);

    // Subtools: add, list, select, rename, hide, split, merge, duplicate, remove, export all.
    let added = call_ok(
        &mut s,
        "add_subtool",
        json!({"shape": "cube", "res": 20, "name": "block", "material": "stone"}),
    );
    assert_eq!(added["count"], 2);
    assert_eq!(added["active"], 1);
    let renamed = call_ok(
        &mut s,
        "rename_subtool",
        json!({"index": 1, "name": "block renamed"}),
    );
    assert_eq!(renamed["subtools"][1]["name"], "block renamed");
    let hidden = call_ok(
        &mut s,
        "set_subtool_visible",
        json!({"index": 1, "visible": false}),
    );
    assert_eq!(hidden["subtools"][1]["visible"], false);
    let selected = call_ok(&mut s, "select_subtool", json!({"index": 0}));
    assert_eq!(selected["active"], 0);
    let listed = call_ok(&mut s, "list_subtools", json!({}));
    assert_eq!(listed["count"], 2);
    let one_hidden = call_ok(
        &mut s,
        "export_mesh",
        json!({"path": dir.join("one.obj").to_str().unwrap(), "all": true}),
    );
    call_ok(
        &mut s,
        "set_subtool_visible",
        json!({"index": 1, "visible": true}),
    );
    let all_obj = dir.join("all.obj");
    let one = call_ok(
        &mut s,
        "export_mesh",
        json!({"path": dir.join("one.obj").to_str().unwrap()}),
    );
    assert_eq!(one["all_subtools"], false);
    let all = call_ok(
        &mut s,
        "export_mesh",
        json!({"path": all_obj.to_str().unwrap(), "all": true}),
    );
    assert_eq!(all["all_subtools"], true);
    assert_eq!(
        one_hidden["triangles"], one["triangles"],
        "hidden subtool left out"
    );
    assert!(all["triangles"].as_u64().unwrap() > one["triangles"].as_u64().unwrap());
    let dec = call_ok(
        &mut s,
        "export_mesh",
        json!({
            "path": dir.join("dec.obj").to_str().unwrap(), "all": true, "decimate": 0.5, "quads": true
        }),
    );
    assert!(dec["triangles"].as_u64().unwrap() < all["triangles"].as_u64().unwrap());
    assert!(dec["quads"].as_u64().unwrap() > 0);
    let split = call_ok(&mut s, "split_subtool", json!({"group": 2}));
    assert!(split["new_triangles"].as_u64().unwrap() > 0);
    assert_eq!(split["subtools"]["count"], 3);
    call_ok(&mut s, "select_subtool", json!({"index": 0}));
    let merged = call_ok(&mut s, "merge_subtool", json!({"index": 1}));
    assert_eq!(merged["removed_subtool"], true);
    assert_eq!(merged["subtools"]["count"], 2);
    let dup = call_ok(&mut s, "duplicate_subtool", json!({}));
    assert_eq!(dup["count"], 3);
    let removed = call_ok(&mut s, "remove_subtool", json!({"index": 2}));
    assert_eq!(removed["count"], 2);
    let info = call_ok(&mut s, "sculpt_info", json!({}));
    assert_eq!(info["subtools"]["count"], 2);
    assert!(info["active_subtool"].as_u64().unwrap() < 2);
    // Undo restores the removed subtool.
    call_ok(&mut s, "undo", json!({}));
    let info = call_ok(&mut s, "sculpt_info", json!({}));
    assert_eq!(info["subtools"]["count"], 3);
    let err = call_err(&mut s, "split_subtool", json!({"group": 200}));
    assert!(err.contains("polygroup 200"), "error: {err}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v05_paint_mask_insert_tools_and_round_trip() {
    let dir = tmp_dir("v05");
    let doc_path = dir.join("paint.gouge");
    let d = doc_path.to_str().unwrap();
    let mut s = Server::new();
    call_ok(
        &mut s,
        "create_document",
        json!({"shape": "sphere", "res": 24, "name": "paint", "path": d}),
    );
    // Symmetry on: painting the +X side also paints -X.
    call_ok(&mut s, "set_symmetry", json!({"x": true}));
    let painted = call_ok(
        &mut s,
        "paint_color",
        json!({"points": [[0.5, 0.0, 0.0]], "radius": 0.2, "color": "#e6331a", "strength": 1.0}),
    );
    assert!(painted["cells"].as_u64().unwrap() > 0, "{painted}");
    assert_eq!(painted["hex"], "#e6331a");
    let right = call_ok(&mut s, "pick_color", json!({"point": [0.5, 0.0, 0.0]}));
    assert_eq!(right["painted"], true);
    assert_eq!(right["hex"], "#e6331a");
    let left = call_ok(&mut s, "pick_color", json!({"point": [-0.5, 0.0, 0.0]}));
    assert_eq!(left["painted"], true, "mirrored paint: {left}");
    let pick_unpainted = call_ok(&mut s, "pick_color", json!({"point": [0.0, 0.5, 0.0]}));
    assert_eq!(pick_unpainted["painted"], false);

    // Fill by polygroup, whole-surface fill (array colour), clear.
    call_ok(
        &mut s,
        "paint_polygroup",
        json!({"points": [[0.5, 0.0, 0.0]], "radius": 0.2, "group": 2}),
    );
    let gf = call_ok(
        &mut s,
        "fill_group_color",
        json!({"group": 2, "color": [0.1, 0.8, 0.2]}),
    );
    assert!(gf["cells"].as_u64().unwrap() > 0);
    let gpick = call_ok(&mut s, "pick_color", json!({"point": [0.5, 0.0, 0.0]}));
    assert!(gpick["rgb"][1].as_f64().unwrap() > 0.7);
    let fill = call_ok(&mut s, "fill_color", json!({"color": "#e6331a"}));
    assert!(fill["cells"].as_u64().unwrap() > 500);
    let cleared = call_ok(&mut s, "clear_color", json!({}));
    assert!(cleared["blocks_changed"].as_u64().unwrap() > 0);
    assert_eq!(cleared["paint"]["painted"], false);
    call_ok(&mut s, "fill_color", json!({"color": "#e6331a"}));

    // Info reports paint.
    let info = call_ok(&mut s, "sculpt_info", json!({}));
    assert_eq!(info["paint"]["painted"], true);
    assert!(info["paint"]["painted_cells"].as_u64().unwrap() > 0);
    assert!(info["volume"]["color_blocks"].as_u64().unwrap() > 0);

    // Export carries vertex colour in PLY and OBJ; STL reports unsupported.
    let ply = dir.join("c.ply");
    let out = call_ok(
        &mut s,
        "export_mesh",
        json!({"path": ply.to_str().unwrap()}),
    );
    assert_eq!(out["color"], "vertex");
    let bytes = std::fs::read(&ply).unwrap();
    let header = String::from_utf8_lossy(&bytes[..400.min(bytes.len())]).into_owned();
    assert!(header.contains("property uchar red"), "{header}");
    let obj = dir.join("c.obj");
    let out = call_ok(
        &mut s,
        "export_mesh",
        json!({"path": obj.to_str().unwrap()}),
    );
    assert_eq!(out["color"], "vertex");
    let text = std::fs::read_to_string(&obj).unwrap();
    let coloured = text
        .lines()
        .filter(|l| l.starts_with("v ") && l.split_whitespace().count() == 7)
        .count();
    assert_eq!(coloured, out["vertices"].as_u64().unwrap() as usize);
    let stl = dir.join("c.stl");
    let out = call_ok(
        &mut s,
        "export_mesh",
        json!({"path": stl.to_str().unwrap()}),
    );
    assert_eq!(out["color"], "unsupported");

    // Render views.
    let png = dir.join("v.png");
    for (view, vertex) in [
        ("clay", false),
        ("painted", true),
        ("mask", true),
        ("polygroup", true),
    ] {
        let r = call_ok(
            &mut s,
            "render_viewport",
            json!({"path": png.to_str().unwrap(), "width": 48, "height": 48, "supersample": 1, "view": view}),
        );
        assert_eq!(r["view"], view);
        assert_eq!(r["vertex_color"], vertex, "view {view}: {r}");
    }
    let err = call_err(
        &mut s,
        "render_viewport",
        json!({"path": png.to_str().unwrap(), "width": 16, "height": 16, "view": "bogus"}),
    );
    assert!(
        err.contains("view mode") || err.contains("unknown"),
        "{err}"
    );

    // Save/load round trip keeps polypaint.
    let before = call_ok(&mut s, "sculpt_info", json!({}));
    let saved = call_ok(&mut s, "save_document", json!({"path": d}));
    assert!(saved["bytes"].as_u64().unwrap() > 1000, "{saved}");
    let opened = call_ok(&mut s, "open_document", json!({"path": d}));
    assert_eq!(opened["paint"], before["paint"]);
    let again = call_ok(&mut s, "pick_color", json!({"point": [0.0, 0.5, 0.0]}));
    assert_eq!(again["painted"], true);

    // Cavity mask and insert mesh on a torus.
    let torus_path = dir.join("torus.gouge");
    call_ok(
        &mut s,
        "create_document",
        json!({"shape": "torus", "res": 24, "name": "torus", "path": torus_path.to_str().unwrap()}),
    );
    let cav = call_ok(&mut s, "mask_by_cavity", json!({"threshold": 1.0}));
    assert!(cav["protected_cells"].as_u64().unwrap() > 0, "{cav}");
    assert!(cav["mask_blocks"].as_u64().unwrap() > 0);
    call_ok(&mut s, "clear_mask", json!({}));
    let before_ins = call_ok(&mut s, "sculpt_info", json!({}));
    let ins = call_ok(
        &mut s,
        "insert_mesh",
        json!({"shape": "cylinder", "position": [0.72, 0.0, 0.0], "size": 0.3, "rotation_deg": [0.0, 0.0, 30.0]}),
    );
    assert_eq!(ins["source"], "cylinder");
    assert!(ins["remesh"].is_object(), "{ins}");
    assert!(ins["triangles"].as_u64().unwrap() > before_ins["triangles"].as_u64().unwrap());
    let mir = call_ok(
        &mut s,
        "insert_mesh",
        json!({"shape": "sphere", "position": [0.7, 0.2, 0.0], "size": 0.25, "mirror_x": true, "remesh_join": false}),
    );
    assert_eq!(mir["mirrored"], true);
    assert!(mir["remesh"].is_null());
    // Saved OBJ file as insert source.
    let obj_src = dir.join("src.obj");
    std::fs::write(
        &obj_src,
        "v -0.2 -0.2 -0.2\nv 0.2 -0.2 -0.2\nv 0.0 0.3 -0.2\nv 0.0 0.0 0.3\nf 1 3 2\nf 1 2 4\nf 1 4 3\nf 2 3 4\n",
    )
    .unwrap();
    let file_ins = call_ok(
        &mut s,
        "insert_mesh",
        json!({"path": obj_src.to_str().unwrap(), "position": [0.0, 0.6, 0.0], "size": 0.3, "remesh_join": false}),
    );
    assert_eq!(file_ins["source"], "src.obj");
    let bad = call_err(&mut s, "insert_mesh", json!({}));
    assert!(bad.contains("shape") || bad.contains("path"), "{bad}");
    let bad_col = call_err(&mut s, "fill_color", json!({"color": "not-a-colour"}));
    assert!(bad_col.contains("colour"), "{bad_col}");

    let _ = std::fs::remove_dir_all(&dir);
}

fn blockout_fixture(name: &str) -> PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/blockout")
        .join(name)
}

#[test]
fn v06_mcp_blockout_presets_flow_refine_and_errors() {
    let mut server = Server::new();
    let presets = call_ok(&mut server, "list_blockout_presets", json!({}));
    let list = presets["presets"].as_array().expect("presets array");
    assert_eq!(list.len(), 10);
    assert!(list
        .iter()
        .any(|p| p["name"] == "mushroom-house" && p["prompt"] == "mushroom house"));
    assert!(list.iter().any(|p| p["prompt"] == "dragon skull"));
    assert_eq!(presets["offline_default"], true);
    assert_eq!(presets["providers"], json!(["stability"]));
    assert_eq!(presets["provider_key_env"], "GOUGE_STABILITY_KEY");

    // Prompt blockout with no open document creates one, with the same numbers as the CLI/core.
    let r = call_ok(
        &mut server,
        "blockout",
        json!({"prompt": "mushroom house", "seed": 7, "res": 48, "smooth": 1}),
    );
    let (_, info) = gouge_core::prompt_blockout("mushroom house", 7, 48.0, 1).unwrap();
    assert_eq!(r["method"], "prompt");
    assert_eq!(r["preset"], "mushroom-house");
    assert_eq!(r["seed"], 7);
    assert_eq!(r["added_subtool"], false);
    assert_eq!(
        r["active_blocks"].as_u64().unwrap() as usize,
        info.active_blocks
    );
    assert_eq!(
        r["solid_blocks"].as_u64().unwrap() as usize,
        info.solid_blocks
    );
    assert_eq!(r["cells"].as_u64().unwrap() as usize, info.cells());
    assert_eq!(
        r["blocks"].as_u64().unwrap() as usize,
        info.active_blocks + info.solid_blocks
    );
    assert!(r["triangles"].as_u64().unwrap() > 100);
    for k in 0..3 {
        let got = r["bounds_min"][k].as_f64().unwrap() as f32;
        let want = info.bounds_min.unwrap()[k];
        assert!((got - want).abs() < 1e-4, "bounds_min[{k}] {got} vs {want}");
        let got = r["bounds_max"][k].as_f64().unwrap() as f32;
        let want = info.bounds_max.unwrap()[k];
        assert!((got - want).abs() < 1e-4, "bounds_max[{k}] {got} vs {want}");
    }
    let sculpt = call_ok(&mut server, "sculpt_info", json!({}));
    assert!(sculpt["triangles"].as_u64().unwrap() > 100);
    assert_eq!(sculpt["subtools"]["count"], 1);

    // Refine the blockout with the existing tools: remesh, brush stroke and polypaint.
    let rem = call_ok(&mut server, "remesh", json!({"res": 48}));
    assert_eq!(rem["remesh"]["new_res"], 48.0);
    let stroke = call_ok(
        &mut server,
        "apply_stroke",
        json!({
            "brush": "draw",
            "points": [[0.0, 0.5, 0.0], [0.05, 0.48, 0.0]],
            "radius": 0.15,
            "strength": 0.5
        }),
    );
    assert!(
        stroke["blocks_changed"].as_u64().unwrap() > 0,
        "stroke: {stroke}"
    );
    let paint = call_ok(
        &mut server,
        "paint_color",
        json!({"points": [[0.0, 0.5, 0.0]], "radius": 0.15, "color": "#e6331a"}),
    );
    let col = paint["color"].as_array().expect("color array");
    assert!(
        (col[0].as_f64().unwrap() - 0.902).abs() < 0.01,
        "paint: {paint}"
    );

    // A second blockout adds a new active subtool as one undo step.
    let r2 = call_ok(
        &mut server,
        "blockout",
        json!({"prompt": "dragon skull", "res": 48, "smooth": 0}),
    );
    assert_eq!(r2["preset"], "dragon-skull");
    assert_eq!(r2["added_subtool"], true);
    assert_eq!(r2["active_subtool"], 1);
    assert!(r2["undo_depth"].as_u64().unwrap() >= 1);
    let st = call_ok(&mut server, "sculpt_info", json!({}));
    assert_eq!(st["subtools"]["count"], 2);
    let undone = call_ok(&mut server, "undo", json!({}));
    assert!(
        undone["undone"]
            .as_str()
            .unwrap_or("")
            .contains("add subtool"),
        "undo: {undone}"
    );
    let st = call_ok(&mut server, "sculpt_info", json!({}));
    assert_eq!(st["subtools"]["count"], 1);

    // Image blockout, mirrored, added as a subtool.
    let img = blockout_fixture("mushroom.png");
    let ri = call_ok(
        &mut server,
        "blockout",
        json!({"image": img.to_str().unwrap(), "res": 40, "mirror_x": true, "depth_scale": 0.4}),
    );
    assert_eq!(ri["method"], "image");
    assert_eq!(ri["mirrored"], true);
    assert_eq!(ri["image_width"], 64);
    assert_eq!(ri["image_height"], 64);
    assert!((ri["depth_scale"].as_f64().unwrap() - 0.4).abs() < 1e-6);
    assert_eq!(ri["added_subtool"], true);
    assert!(ri["bounds_size"][2].as_f64().unwrap() <= 0.42);
    let st = call_ok(&mut server, "sculpt_info", json!({}));
    assert_eq!(st["subtools"]["count"], 2);
    assert_eq!(st["subtools"]["subtools"][1]["name"], "image blockout");

    // Errors: missing image, wrong format, bad args, unknown provider.
    let e = call_err(
        &mut server,
        "blockout",
        json!({"image": "/no/such/file.png"}),
    );
    assert!(e.contains("cannot read image"), "error: {e}");
    let bad = std::env::temp_dir().join(format!("gouge-mcp-bad-{}.png", std::process::id()));
    std::fs::write(&bad, b"junk").unwrap();
    let e = call_err(
        &mut server,
        "blockout",
        json!({"image": bad.to_str().unwrap()}),
    );
    assert!(e.contains("PNG") || e.contains(".png"), "error: {e}");
    let _ = std::fs::remove_file(&bad);
    let e = call_err(
        &mut server,
        "blockout",
        json!({"prompt": "cat", "image": img.to_str().unwrap()}),
    );
    assert!(e.contains("exactly one"), "error: {e}");
    let e = call_err(&mut server, "blockout", json!({}));
    assert!(e.contains("pass `prompt`"), "error: {e}");
    let e = call_err(
        &mut server,
        "blockout",
        json!({"prompt": "cat", "smooth": 9}),
    );
    assert!(e.contains("`smooth`"), "error: {e}");
    let e = call_err(
        &mut server,
        "blockout",
        json!({"prompt": "cat", "provider": "nope"}),
    );
    assert!(e.contains("unknown provider"), "error: {e}");
    if std::env::var_os("GOUGE_STABILITY_KEY").is_none() {
        let e = call_err(
            &mut server,
            "blockout",
            json!({"prompt": "cat", "provider": "stability"}),
        );
        assert!(e.contains("no API key"), "error: {e}");
        assert!(e.contains("GOUGE_STABILITY_KEY"), "error: {e}");
    }
}

#[test]
fn v10_layer_tools_remesh_split_and_retopo_loops() {
    let dir = tmp_dir("v10");
    let mut server = Server::new();
    let doc = dir.join("l.gouge");
    call_ok(
        &mut server,
        "create_document",
        json!({"name": "layers", "shape": "sphere", "res": 20, "path": doc.to_str().unwrap()}),
    );
    let l = call_ok(&mut server, "layers", json!({}));
    assert!(l["layers"].as_array().unwrap().is_empty());
    let l = call_ok(&mut server, "add_layer", json!({"name": "bump"}));
    assert_eq!(l["layers"][0]["name"], "bump");
    assert_eq!(l["layers"][0]["recording"], true);
    assert_eq!(l["layers"][0]["blocks"], 0);
    let l = call_ok(&mut server, "add_layer", json!({}));
    assert_eq!(l["layers"][1]["name"], "layer 2");
    // Select layer 0 and record a stroke into it.
    let l = call_ok(&mut server, "select_layer", json!({"layer": 0}));
    assert_eq!(l["active_layer"], 0);
    call_ok(
        &mut server,
        "apply_stroke",
        json!({"brush": "draw", "points": [[0.40, 0.0, 0.0], [0.44, 0.02, 0.02]], "radius": 0.12, "strength": 0.6}),
    );
    let l = call_ok(&mut server, "layers", json!({}));
    assert!(l["layers"][0]["blocks"].as_u64().unwrap() > 0);
    assert_eq!(l["layers"][1]["blocks"], 0);
    let l = call_ok(
        &mut server,
        "set_layer_strength",
        json!({"layer": 0, "strength": 0.5}),
    );
    assert_eq!(l["layers"][0]["strength"], 0.5);
    assert!(l["undo_depth"].as_u64().unwrap() >= 3);
    let err = call_err(
        &mut server,
        "set_layer_strength",
        json!({"layer": 0, "strength": 3.0}),
    );
    assert!(err.contains("between -1.0 and 1.0"), "{err}");
    let err = call_err(&mut server, "select_layer", json!({"layer": 9}));
    assert!(err.contains("layer 9"), "{err}");
    let l = call_ok(
        &mut server,
        "set_layer_muted",
        json!({"layer": 0, "muted": true}),
    );
    assert_eq!(l["layers"][0]["muted"], true);
    assert_eq!(l["layers"][0]["recording"], false);
    let l = call_ok(
        &mut server,
        "set_layer_muted",
        json!({"layer": 0, "muted": false}),
    );
    assert_eq!(l["layers"][0]["recording"], true);
    let l = call_ok(&mut server, "select_layer", json!({"layer": null}));
    assert!(l["active_layer"].is_null());
    let l = call_ok(&mut server, "bake_layer", json!({"layer": 0}));
    assert_eq!(l["layers"].as_array().unwrap().len(), 1);
    call_ok(&mut server, "undo", json!({}));
    let l = call_ok(&mut server, "layers", json!({}));
    assert_eq!(l["layers"].as_array().unwrap().len(), 2);
    let l = call_ok(&mut server, "remove_layer", json!({"layer": 1}));
    assert_eq!(l["layers"].as_array().unwrap().len(), 1);
    call_ok(&mut server, "undo", json!({}));
    let bytes = std::fs::read(&doc).unwrap();
    assert_eq!(
        u16::from_le_bytes([bytes[6], bytes[7]]),
        12,
        "file is format v12"
    );
    // Reopen from disk: layers, selection and strengths come back.
    let reopened = call_ok(
        &mut server,
        "open_document",
        json!({"path": doc.to_str().unwrap()}),
    );
    assert_eq!(reopened["layer_count"], 2);
    let l = call_ok(&mut server, "layers", json!({}));
    assert_eq!(l["layers"][0]["name"], "bump");
    assert_eq!(l["layers"][0]["strength"], 0.5);

    // Polygroup split keeps levels and attributes.
    call_ok(
        &mut server,
        "paint_polygroup",
        json!({"points": [[0.40, 0.0, 0.0], [0.44, 0.0, 0.0]], "radius": 0.25, "group": 2}),
    );
    call_ok(
        &mut server,
        "paint_color",
        json!({"points": [[0.40, 0.0, 0.0]], "radius": 0.25, "color": [0.9, 0.1, 0.1]}),
    );
    call_ok(&mut server, "mask_by_polygroup", json!({"group": 2}));
    call_ok(&mut server, "subdivide", json!({}));
    call_ok(&mut server, "set_level", json!({"level": 0}));
    let split = call_ok(&mut server, "split_subtool", json!({"group": 2}));
    assert_eq!(split["levels"], 2);
    assert!(split["masks_kept"].as_u64().unwrap() > 0);
    assert!(split["groups_kept"].as_u64().unwrap() > 0);
    assert!(split["colors_kept"].as_u64().unwrap() > 0);
    assert_eq!(split["subtools"]["count"], 2);
    assert_eq!(call_ok(&mut server, "levels", json!({}))["count"], 2);
    let g = call_ok(&mut server, "polygroups", json!({}));
    assert!(!g["groups"].as_array().unwrap().is_empty());

    // Remesh keeps higher levels and attributes.
    call_ok(&mut server, "select_subtool", json!({"index": 0}));
    let r = call_ok(&mut server, "remesh", json!({"res": 24.0}));
    assert_eq!(r["remesh"]["removed_higher_levels"], 0);
    assert_eq!(r["remesh"]["higher_levels_kept"], 1);
    assert!(r["remesh"]["masks_kept"].as_u64().unwrap() > 0);
    assert!(r["remesh"]["groups_kept"].as_u64().unwrap() > 0);
    assert!(r["remesh"]["colors_kept"].as_u64().unwrap() > 0);
    assert_eq!(r["levels"]["count"], 2);

    // Retopology: loops on by default, loops off gives the baseline percentage.
    let doc2 = dir.join("t.gouge");
    call_ok(
        &mut server,
        "create_document",
        json!({"name": "topo", "shape": "sphere", "res": 28, "path": doc2.to_str().unwrap()}),
    );
    let r1 = call_ok(&mut server, "retopo", json!({"target_quads": 300}));
    assert_eq!(r1["edge_loops"], true);
    assert!(r1["loops"].as_u64().unwrap() > 0, "{r1}");
    assert!(r1["loop_quad_percent"].as_f64().unwrap() > 10.0);
    assert!(r1["quad_percent"].as_f64().unwrap() >= 70.0);
    assert!(r1["mean_surface_distance_before"].is_number());
    let r2 = call_ok(
        &mut server,
        "retopo",
        json!({"target_quads": 300, "loops": false}),
    );
    assert_eq!(r2["edge_loops"], false);
    assert_eq!(r2["loops"], 0);
    assert_eq!(r2["quad_percent"], r2["quad_percent_baseline"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v11_symmetry_lazy_and_format_v6() {
    let dir = tmp_dir("v11");
    let path = dir.join("sym.gouge");
    let p = path.to_str().unwrap();
    let mut server = Server::new();

    // create_document takes the Y/Z mirror flags and the radial count.
    let created = call_ok(
        &mut server,
        "create_document",
        json!({"shape": "sphere", "res": 24, "path": p, "symmetry_y": true, "radial": 4}),
    );
    assert_eq!(created["format_version"], 12);
    assert_eq!(created["symmetry_x"], false);
    assert_eq!(created["symmetry_y"], true);
    assert_eq!(created["symmetry_z"], false);
    assert_eq!(created["radial"], 4);

    // One off-axis point with Y mirror and radial 4 gives eight dabs; overrides turn them off
    // for one stroke, and lazy is accepted on the stroke.
    let st = call_ok(
        &mut server,
        "apply_stroke",
        json!({"brush": "inflate", "points": [[0.40, 0.10, 0.25]], "radius": 0.08, "strength": 0.5}),
    );
    assert_eq!(st["dabs"], 8, "{st}");
    let st2 = call_ok(
        &mut server,
        "apply_stroke",
        json!({"brush": "inflate", "points": [[0.40, 0.10, 0.25]], "radius": 0.08, "strength": 0.5, "symmetry_y": false, "radial": 1, "lazy": 0.1}),
    );
    assert_eq!(st2["dabs"], 1, "{st2}");

    // set_symmetry takes any subset and returns the full settings; bad input is rejected.
    let sym = call_ok(&mut server, "set_symmetry", json!({"radial": 6, "z": true}));
    assert_eq!(sym["symmetry_x"], false);
    assert_eq!(sym["symmetry_y"], true);
    assert_eq!(sym["symmetry_z"], true);
    assert_eq!(sym["radial"], 6);
    let err = call_err(&mut server, "set_symmetry", json!({}));
    assert!(err.contains("at least one"), "{err}");
    let err = call_err(&mut server, "set_symmetry", json!({"radial": 0}));
    assert!(err.contains("radial"), "{err}");
    let err = call_err(&mut server, "set_symmetry", json!({"radial": 99}));
    assert!(err.contains("radial"), "{err}");

    // The saved file reopens with the same symmetry.
    let info = call_ok(&mut server, "sculpt_info", json!({}));
    assert_eq!(info["radial"], 6);
    assert_eq!(info["symmetry_y"], true);
    assert_eq!(info["symmetry_z"], true);
    let mut reopened = Server::new();
    call_ok(&mut reopened, "open_document", json!({"path": p}));
    let again = call_ok(&mut reopened, "sculpt_info", json!({}));
    assert_eq!(again["symmetry_y"], true);
    assert_eq!(again["symmetry_z"], true);
    assert_eq!(again["radial"], 6);
    assert_eq!(again["format_version"], 12);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v11_subtool_material_tool_and_merged_render() {
    let dir = tmp_dir("v11mat");
    let path = dir.join("mat.gouge");
    let png = dir.join("out.png");
    let p = path.to_str().unwrap();
    let mut server = Server::new();
    call_ok(
        &mut server,
        "create_document",
        json!({"shape": "sphere", "res": 20, "path": p}),
    );
    let added = call_ok(
        &mut server,
        "add_subtool",
        json!({"shape": "sphere", "res": 20, "name": "orb", "material": "stone", "offset": [0.8, 0.0, 0.0]}),
    );
    assert_eq!(added["subtools"][1]["material"], "stone");

    let info = call_ok(
        &mut server,
        "set_subtool_material",
        json!({"index": 1, "material": "graphite"}),
    );
    assert_eq!(info["subtools"][1]["material"], "graphite");
    let err = call_err(
        &mut server,
        "set_subtool_material",
        json!({"index": 1, "material": "lava"}),
    );
    assert!(err.contains("unknown material"), "{err}");
    let err = call_err(
        &mut server,
        "set_subtool_material",
        json!({"index": 9, "material": "clay"}),
    );
    assert!(err.contains("does not exist"), "{err}");

    let r = call_ok(
        &mut server,
        "render_viewport",
        json!({"path": png.to_str().unwrap(), "width": 160, "height": 160, "supersample": 1}),
    );
    assert_eq!(r["subtool_materials"], true);
    assert_eq!(r["vertex_color"], false);
    assert!(png.exists());

    let _ = std::fs::remove_dir_all(&dir);
}
