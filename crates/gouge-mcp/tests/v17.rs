//! v1.7.0 MCP tests: lasso and soft selection, manual seams, UV sets, multi-scale and
//! selective bakes, high-to-low cage baking, cage/seam viewport overlays and turntable export.

use gouge_mcp::Server;
use serde_json::{json, Value};
use std::path::PathBuf;

fn tmp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("gouge-mcp-v17-{tag}-{}", std::process::id()));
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
        json!({"shape": "sphere", "res": res, "path": path, "name": "v17"}),
    );
}

/// Closed lasso loop on the front of a unit sphere.
fn lasso_loop() -> Vec<[f64; 3]> {
    (0..12)
        .map(|i| {
            let a = std::f64::consts::TAU * i as f64 / 12.0;
            [a.cos() * 0.45, a.sin() * 0.45, 0.8]
        })
        .collect()
}

fn file_names(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn v17_mcp_schemas_and_new_tools() {
    let mut s = Server::new();
    let tools = tool_list(&mut s);
    assert_eq!(tools.len(), 104, "tool count is 104");
    let def = |name: &str| {
        tools
            .iter()
            .find(|t| t["name"] == name)
            .unwrap_or_else(|| panic!("tool {name} missing"))
            .clone()
    };
    for name in [
        "lasso_select",
        "selection_info",
        "paint_seams",
        "clear_seams",
        "seams_info",
        "uv_sets",
        "activate_uv_set",
        "remove_uv_set",
        "render_turntable",
    ] {
        assert_eq!(
            def(name)["inputSchema"]["type"],
            "object",
            "{name} schema must be an object"
        );
    }
    let unwrap = &def("unwrap_uv")["inputSchema"]["properties"];
    for key in ["seams", "set", "add_set"] {
        assert!(unwrap.get(key).is_some(), "unwrap_uv missing {key}");
    }
    let bake = &def("bake_maps")["inputSchema"]["properties"];
    for key in [
        "select",
        "ao_wide",
        "curvature_wide",
        "ao_wide_radius",
        "curvature_wide_radius",
        "uv_set",
        "envelope",
        "high_level",
        "high_mesh",
    ] {
        assert!(bake.get(key).is_some(), "bake_maps missing {key}");
    }
    let spaces: Vec<&str> = bake["space"]["enum"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert_eq!(spaces, vec!["world", "uv", "cage"]);
    let maps: Vec<&str> = bake["maps"]["items"]["enum"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    for m in ["ao_wide", "curvature_wide"] {
        assert!(maps.contains(&m), "bake_maps schema missing map {m}");
    }
    let rv = &def("render_viewport")["inputSchema"]["properties"];
    assert!(rv.get("seams").is_some() && rv.get("cage").is_some());
    assert!(rv["view"]["enum"]
        .as_array()
        .unwrap()
        .iter()
        .any(|v| v == "select"));
    let tt = &def("render_turntable")["inputSchema"]["properties"];
    for key in ["out", "frames", "axis", "res", "width", "height", "fps"] {
        assert!(tt.get(key).is_some(), "render_turntable missing {key}");
    }
}

#[test]
fn v17_mcp_lasso_selection_seams_and_uv_sets() {
    let dir = tmp_dir("select");
    let path = dir.join("s.gouge");
    let p = path.to_str().unwrap();
    let mut s = Server::new();
    new_doc(&mut s, p, 24);

    // Lasso replace, add, subtract, clear, select all.
    let none = call_ok(&mut s, "selection_info", json!({}));
    assert_eq!(none["has_selection"], false, "{none}");
    assert_eq!(none["selection"]["selected_cells"], 0);
    let r = call_ok(
        &mut s,
        "lasso_select",
        json!({"points": lasso_loop(), "mode": "replace"}),
    );
    assert!(r["lasso"]["inside_cells"].as_u64().unwrap() > 50, "{r}");
    assert!(
        r["selection"]["selected_cells"].as_u64().unwrap() > 50,
        "{r}"
    );
    assert_eq!(
        r["selection"]["selected_cells"],
        r["selection"]["full_cells"]
    );
    let replace_cells = r["selection"]["selected_cells"].as_u64().unwrap();

    // Soft feather leaves partial cells.
    let soft = call_ok(
        &mut s,
        "lasso_select",
        json!({"points": lasso_loop(), "mode": "replace", "feather": 0.2}),
    );
    assert!(
        soft["selection"]["selected_cells"].as_u64().unwrap()
            > soft["selection"]["full_cells"].as_u64().unwrap(),
        "{soft}"
    );
    let add = call_ok(
        &mut s,
        "lasso_select",
        json!({"points": lasso_loop(), "mode": "add", "feather": 0.0}),
    );
    assert_eq!(add["selection"]["full_cells"], replace_cells, "{add}");
    let sub = call_ok(
        &mut s,
        "lasso_select",
        json!({"points": lasso_loop(), "mode": "subtract"}),
    );
    assert_eq!(sub["selection"]["selected_cells"], 0, "{sub}");

    let all = call_ok(&mut s, "lasso_select", json!({"all": true}));
    assert_eq!(
        all["selection"]["selected_cells"], all["selection"]["band_cells"],
        "{all}"
    );
    let cleared = call_ok(&mut s, "lasso_select", json!({"clear": true}));
    assert_eq!(cleared["selection"]["selected_cells"], 0);

    // Selection to mask and back.
    let sel = call_ok(&mut s, "lasso_select", json!({"points": lasso_loop()}));
    let n = sel["selection"]["selected_cells"].as_u64().unwrap();
    let to_mask = call_ok(&mut s, "lasso_select", json!({"to_mask": true}));
    assert!(
        to_mask["mask"]["protected_cells"].as_u64().unwrap() >= n,
        "{to_mask}"
    );
    call_ok(&mut s, "lasso_select", json!({"clear": true}));
    let from_mask = call_ok(&mut s, "lasso_select", json!({"from_mask": true}));
    assert_eq!(from_mask["selection"]["selected_cells"], n, "{from_mask}");

    // Arguments are checked.
    let err = call_err(&mut s, "lasso_select", json!({}));
    assert!(err.contains("points"), "{err}");
    let err = call_err(&mut s, "lasso_select", json!({"all": true, "clear": true}));
    assert!(err.contains("at most one"), "{err}");
    let err = call_err(
        &mut s,
        "lasso_select",
        json!({"points": [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]]}),
    );
    assert!(err.contains("collinear"), "{err}");
    let err = call_err(
        &mut s,
        "lasso_select",
        json!({"points": "0,0,0;0,1,0;1,1,0", "mode": "diagonal"}),
    );
    assert!(err.contains("select mode"), "{err}");

    // Painted seams: a ring around the equator.
    let ring: Vec<[f64; 3]> = (0..=24)
        .map(|i| {
            let a = std::f64::consts::TAU * i as f64 / 24.0;
            [a.cos() * 0.5, 0.0, a.sin() * 0.5]
        })
        .collect();
    let empty = call_ok(&mut s, "seams_info", json!({}));
    assert_eq!(empty["seams"]["segments"], 0, "{empty}");
    let painted = call_ok(
        &mut s,
        "paint_seams",
        json!({"points": ring, "radius": 0.08}),
    );
    let segments = painted["seams"]["segments"].as_u64().unwrap();
    assert!(segments > 10, "{painted}");
    let info = call_ok(&mut s, "seams_info", json!({}));
    assert_eq!(info["seams"]["segments"].as_u64().unwrap(), segments);
    assert_eq!(info["segments"].as_array().unwrap().len() as u64, segments);
    assert!(info["seams"]["total_length"].as_f64().unwrap() > 0.0);
    // String points are accepted too.
    let again = call_ok(
        &mut s,
        "paint_seams",
        json!({"points": "0.5,0.0,0.0;0.45,0.02,0.0", "radius": 0.05}),
    );
    assert_eq!(
        again["seams"]["added"], 0,
        "duplicate edges are skipped: {again}"
    );

    // Unwrap uses painted seams by default; add_set appends a second set.
    let uv1 = call_ok(&mut s, "unwrap_uv", json!({"atlas": 256, "add_set": true}));
    assert_eq!(uv1["uv_set"], 0, "{uv1}");
    assert_eq!(uv1["uv_set_count"], 1, "{uv1}");
    assert_eq!(uv1["painted_seams"].as_u64().unwrap(), segments, "{uv1}");
    assert!(uv1["has_uv"].as_bool().unwrap());
    let uv2 = call_ok(&mut s, "unwrap_uv", json!({"atlas": 256, "add_set": true}));
    assert_eq!(uv2["uv_set"], 1, "{uv2}");
    assert_eq!(uv2["uv_set_count"], 2, "{uv2}");
    let sets = call_ok(&mut s, "uv_sets", json!({}));
    assert_eq!(sets["count"], 2, "{sets}");
    assert_eq!(sets["active"], 1, "{sets}");
    assert!(sets["sets"][1]["active"].as_bool().unwrap());
    assert!(sets["sets"][0]["islands"].as_u64().unwrap() >= 2, "{sets}");

    let uv_no_seams = call_ok(
        &mut s,
        "unwrap_uv",
        json!({"atlas": 256, "seams": false, "set": 2}),
    );
    assert_eq!(uv_no_seams["uv_set"], 2, "{uv_no_seams}");
    assert_eq!(uv_no_seams["uv_set_count"], 3, "{uv_no_seams}");
    assert_eq!(uv_no_seams["painted_seams"], 0, "{uv_no_seams}");

    let act = call_ok(&mut s, "activate_uv_set", json!({"index": 0}));
    assert_eq!(act["previous"], 2, "{act}");
    assert_eq!(act["uv_sets"]["active"], 0, "{act}");
    let u0 = call_ok(&mut s, "uv_info", json!({}));
    assert_eq!(u0["has_uv"], true);
    assert_eq!(u0["uv_set"], 0, "{u0}");
    assert_eq!(u0["uv_set_count"], 3, "{u0}");
    assert_eq!(u0["sets"]["sets"].as_array().unwrap().len(), 3, "{u0}");
    assert_eq!(u0["sets"]["active"], 0, "{u0}");
    let u2 = call_ok(&mut s, "uv_info", json!({"set": 2}));
    assert_eq!(u2["uv_set"], 2, "{u2}");
    assert_eq!(
        u2["island_count"].as_u64().unwrap(),
        uv_no_seams["island_count"].as_u64().unwrap()
    );
    let missing = call_ok(&mut s, "uv_info", json!({"set": 9}));
    assert_eq!(missing["has_uv"], false, "{missing}");
    let err = call_err(&mut s, "activate_uv_set", json!({"index": 9}));
    assert!(err.contains("out of range"), "{err}");
    let removed = call_ok(&mut s, "remove_uv_set", json!({"index": 2}));
    assert_eq!(removed["removed"], 2, "{removed}");
    assert_eq!(removed["uv_sets"]["count"], 2, "{removed}");

    // Clear seams and unwrap again.
    let cleared_seams = call_ok(&mut s, "clear_seams", json!({}));
    assert_eq!(cleared_seams["seams"]["segments"], 0, "{cleared_seams}");
    let info = call_ok(&mut s, "seams_info", json!({}));
    assert_eq!(info["seams"]["segments"], 0);
    // Undo restores the seams.
    call_ok(&mut s, "undo", json!({}));
    let restored = call_ok(&mut s, "seams_info", json!({}));
    assert_eq!(restored["seams"]["segments"].as_u64().unwrap(), segments);

    // Reload from disk: sets, seams and selection survive format v10.
    let mut s2 = Server::new();
    call_ok(&mut s2, "open_document", json!({"path": p}));
    let sets = call_ok(&mut s2, "uv_sets", json!({}));
    assert_eq!(sets["count"], 2, "{sets}");
    let seams = call_ok(&mut s2, "seams_info", json!({}));
    assert_eq!(seams["seams"]["segments"].as_u64().unwrap(), segments);
    let sel_info = call_ok(&mut s2, "selection_info", json!({}));
    assert!(sel_info["selection"]["selected_cells"].as_u64().unwrap() > 0);
}

#[test]
fn v17_mcp_multiscale_selective_cage_bake_and_renders() {
    let dir = tmp_dir("bake");

    // --- UV bake: multi-scale maps and selective mode.
    let p1 = dir.join("uv.gouge");
    let mut s = Server::new();
    // The head shape has concave creases, so AO is occluded there and the selective bake
    // visibly changes texels.
    call_ok(
        &mut s,
        "create_document",
        json!({"shape": "head", "res": 24, "path": p1.to_str().unwrap(), "name": "v17"}),
    );
    call_ok(&mut s, "unwrap_uv", json!({"atlas": 256}));
    let out = dir.join("uvmaps");
    let baked = call_ok(
        &mut s,
        "bake_maps",
        json!({
            "out": out.to_str().unwrap(),
            "space": "uv",
            "res": 48,
            "maps": ["ao", "curvature", "ao_wide", "curvature_wide"],
            "select": true,
            "map_res": {"ao_wide": 48}
        }),
    );
    assert_eq!(baked["space"], "uv", "{baked}");
    assert_eq!(baked["select_only"], true, "{baked}");
    assert_eq!(baked["ao_wide"], true, "{baked}");
    assert_eq!(baked["curvature_wide"], true, "{baked}");
    assert_eq!(baked["uv_set"], 0, "{baked}");
    assert_eq!(
        file_names(&out),
        vec![
            "ao.png",
            "ao_wide.png",
            "curvature.png",
            "curvature_wide.png"
        ],
        "{baked}"
    );
    // No selection: selective AO stays neutral (open, 255) on covered texels.
    let ao = gouge_core::bake::decode_png_map(&std::fs::read(out.join("ao.png")).unwrap())
        .unwrap()
        .3;
    assert!(ao.iter().any(|&v| v == 255 || v == 0));
    assert!(
        ao.iter().all(|&v| v == 0 || v >= 254),
        "unselected AO is neutral"
    );

    // Select everything: selective bake matches the full bake on the same seed.
    call_ok(&mut s, "lasso_select", json!({"all": true}));
    let out2 = dir.join("uvmaps_sel");
    let baked2 = call_ok(
        &mut s,
        "bake_maps",
        json!({
            "out": out2.to_str().unwrap(),
            "space": "uv",
            "res": 48,
            "maps": ["ao", "curvature"],
            "select": true
        }),
    );
    assert_eq!(baked2["select_only"], true, "{baked2}");
    let ao2 = gouge_core::bake::decode_png_map(&std::fs::read(out2.join("ao.png")).unwrap())
        .unwrap()
        .3;
    assert!(
        ao2.iter().any(|&v| v > 0 && v < 254),
        "selected AO is baked: {ao2:?}"
    );
    let err = call_err(
        &mut s,
        "bake_maps",
        json!({"out": dir.join("bad").to_str().unwrap(), "space": "uv", "res": 48, "maps": ["nope"]}),
    );
    assert!(err.contains("unknown map"), "{err}");

    // --- Cage bake from a subdivided document.
    let p2 = dir.join("cage.gouge");
    let mut s2 = Server::new();
    new_doc(&mut s2, p2.to_str().unwrap(), 24);
    call_ok(&mut s2, "subdivide", json!({}));
    call_ok(&mut s2, "set_level", json!({"level": 0}));
    call_ok(&mut s2, "unwrap_uv", json!({"atlas": 256}));
    let cage_out = dir.join("cage");
    let cage = call_ok(
        &mut s2,
        "bake_maps",
        json!({
            "out": cage_out.to_str().unwrap(),
            "space": "cage",
            "res": 48,
            "envelope": 0.06,
            "maps": ["normal", "ao", "curvature"]
        }),
    );
    assert_eq!(cage["space"], "cage", "{cage}");
    assert_eq!(cage["envelope"], 0.06, "{cage}");
    assert_eq!(cage["high"], "level 1", "{cage}");
    assert_eq!(
        file_names(&cage_out),
        vec!["ao.png", "curvature.png", "normal.png"],
        "{cage}"
    );
    assert!(cage["coverage"].as_f64().unwrap() > 0.1, "{cage}");

    // High level out of range, and a single-level document without a high source.
    let err = call_err(
        &mut s2,
        "bake_maps",
        json!({"out": cage_out.to_str().unwrap(), "space": "cage", "res": 48, "high_level": 5}),
    );
    assert!(err.contains("high_level"), "{err}");
    let p3 = dir.join("single.gouge");
    let mut s3 = Server::new();
    new_doc(&mut s3, p3.to_str().unwrap(), 24);
    call_ok(&mut s3, "unwrap_uv", json!({"atlas": 256}));
    let err = call_err(
        &mut s3,
        "bake_maps",
        json!({"out": dir.join("c3").to_str().unwrap(), "space": "cage", "res": 48}),
    );
    assert!(err.contains("subdivide") || err.contains("high"), "{err}");

    // Cage from a separate high OBJ mesh: normal only; AO/curvature are refused.
    let high_mesh = gouge_mesh::extract_mesh(&gouge_core::build_shape("sphere", 48.0).unwrap());
    let high_path = dir.join("high.obj");
    gouge_mesh::write_obj(&high_path, &high_mesh, true).unwrap();
    let mesh_out = dir.join("cage_mesh");
    let cage_mesh = call_ok(
        &mut s3,
        "bake_maps",
        json!({
            "out": mesh_out.to_str().unwrap(),
            "space": "cage",
            "res": 48,
            "envelope": 0.06,
            "high_mesh": high_path.to_str().unwrap(),
            "maps": ["normal"]
        }),
    );
    assert_eq!(cage_mesh["space"], "cage", "{cage_mesh}");
    assert!(
        cage_mesh["high"].as_str().unwrap().contains("mesh"),
        "{cage_mesh}"
    );
    assert_eq!(file_names(&mesh_out), vec!["normal.png"]);
    let err = call_err(
        &mut s3,
        "bake_maps",
        json!({
            "out": mesh_out.to_str().unwrap(),
            "space": "cage",
            "res": 48,
            "high_mesh": high_path.to_str().unwrap(),
            "maps": ["all"]
        }),
    );
    assert!(err.contains("normal map only"), "{err}");
    let err = call_err(
        &mut s3,
        "bake_maps",
        json!({"out": cage_out.to_str().unwrap(), "space": "cage", "res": 48, "envelope": 9.0}),
    );
    assert!(err.contains("envelope"), "{err}");

    // --- Viewport overlays: seams, cage preview and selection view.
    call_ok(
        &mut s3,
        "paint_seams",
        json!({
            "points": "0.5,0.0,0.0;0.4,0.3,0.0;0.0,0.5,0.0;0.0,0.3,0.4;0.3,0.2,0.4;0.0,0.0,0.5",
            "radius": 0.12
        }),
    );
    call_ok(&mut s3, "lasso_select", json!({"all": true}));
    let overlay_png = dir.join("overlay.png");
    let rv = call_ok(
        &mut s3,
        "render_viewport",
        json!({
            "path": overlay_png.to_str().unwrap(),
            "width": 128,
            "height": 128,
            "view": "select",
            "seams": true,
            "cage": 0.05,
            "supersample": 1
        }),
    );
    assert_eq!(rv["view"], "select", "{rv}");
    assert_eq!(rv["seams"], true, "{rv}");
    assert!((rv["cage"].as_f64().unwrap() - 0.05).abs() < 1e-6, "{rv}");
    assert!(rv["vertex_color"].as_bool().unwrap(), "{rv}");
    assert!(std::fs::metadata(&overlay_png).unwrap().len() > 1000);

    // --- Turntable export: PNG sequence and GIF.
    let tt_out = dir.join("turn");
    let tt = call_ok(
        &mut s3,
        "render_turntable",
        json!({
            "out": tt_out.to_str().unwrap(),
            "frames": 4,
            "axis": "y",
            "res": 96,
            "fps": 10,
            "view": "select"
        }),
    );
    assert_eq!(tt["frames"], 4, "{tt}");
    assert_eq!(tt["axis"], "y", "{tt}");
    assert_eq!(tt["width"], 96, "{tt}");
    assert_eq!(tt["height"], 96, "{tt}");
    assert_eq!(tt["fps"], 10.0, "{tt}");
    assert_eq!(tt["delay_cs"], 10, "{tt}");
    assert_eq!(tt["png_count"], 4, "{tt}");
    assert_eq!(
        file_names(&tt_out),
        vec![
            "turntable.gif",
            "turntable.webp",
            "turntable_000.png",
            "turntable_001.png",
            "turntable_002.png",
            "turntable_003.png"
        ]
    );
    let gif = std::fs::read(tt_out.join("turntable.gif")).unwrap();
    assert_eq!(&gif[..6], b"GIF89a");
    assert_eq!(*gif.last().unwrap(), 0x3B);
    assert_eq!(gif.len() as u64, tt["gif_bytes"].as_u64().unwrap());
    assert!(gif.windows(11).any(|w| w == b"NETSCAPE2.0"));
    for i in 0..4 {
        let png = std::fs::read(tt_out.join(format!("turntable_{i:03}.png"))).unwrap();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    }
    // Width/height overrides and axis validation.
    let tt2 = call_ok(
        &mut s3,
        "render_turntable",
        json!({
            "out": dir.join("turn2").to_str().unwrap(),
            "frames": 2,
            "axis": "x",
            "res": 64,
            "width": 80,
            "height": 64,
            "fps": 5
        }),
    );
    assert_eq!(tt2["width"], 80, "{tt2}");
    assert_eq!(tt2["height"], 64, "{tt2}");
    assert_eq!(tt2["axis"], "x", "{tt2}");
    let err = call_err(
        &mut s3,
        "render_turntable",
        json!({"out": tt_out.to_str().unwrap(), "frames": 2, "axis": "diagonal", "res": 64}),
    );
    assert!(err.contains("axis"), "{err}");
    let err = call_err(
        &mut s3,
        "render_turntable",
        json!({"out": tt_out.to_str().unwrap(), "frames": 0, "res": 64}),
    );
    assert!(err.contains("frames"), "{err}");
    let err = call_err(
        &mut s3,
        "render_turntable",
        json!({"out": tt_out.to_str().unwrap(), "frames": 2, "res": 16}),
    );
    assert!(err.contains("width and height"), "{err}");
}
