//! v1.8.0 MCP tests: hand UV editing (edge picking, island transforms, packing, UDIM tiles),
//! offset-shell cage bake with bake margin, cone-traced AO with denoise, 32-bit float EXR,
//! camera-orbit turntable, per-frame GIF palettes and animated WebP.

use gouge_mcp::Server;
use serde_json::{json, Value};
use std::path::PathBuf;

fn tmp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("gouge-mcp-v18-{tag}-{}", std::process::id()));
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

fn file_names(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn new_doc(s: &mut Server, path: &str, res: u32) {
    call_ok(
        s,
        "create_document",
        json!({"shape": "sphere", "res": res, "path": path, "name": "v18"}),
    );
}

#[test]
fn v18_mcp_schemas_and_tool_count() {
    let mut s = Server::new();
    let line = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {}}).to_string();
    let out = s.handle_line(&line).unwrap();
    let v: Value = serde_json::from_str(&out).unwrap();
    let tools = v["result"]["tools"].as_array().unwrap().clone();
    assert_eq!(tools.len(), 104, "tool count is 104");
    assert_eq!(gouge_mcp::VERSION, "1.10.0");
    let def = |name: &str| {
        tools
            .iter()
            .find(|t| t["name"] == name)
            .unwrap_or_else(|| panic!("tool {name} missing"))
            .clone()
    };
    for name in [
        "pick_seam_edge",
        "list_uv_islands",
        "edit_island",
        "pack_uv",
        "set_island_tile",
        "activate_uv_tile",
    ] {
        assert_eq!(
            def(name)["inputSchema"]["type"],
            "object",
            "{name} schema must be an object"
        );
    }
    let bake = &def("bake_maps")["inputSchema"]["properties"];
    for key in [
        "cage_mode",
        "margin",
        "cage_rays",
        "cage_cone",
        "ao_cone",
        "ao_samples",
        "ao_cone_deg",
        "ao_denoise",
    ] {
        assert!(bake.get(key).is_some(), "bake_maps missing {key}");
    }
    let formats: Vec<&str> = bake["format"]["enum"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert!(formats.contains(&"exr32"), "{formats:?}");
    let modes: Vec<&str> = bake["cage_mode"]["enum"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert_eq!(modes, vec!["ray", "offset", "mesh"]);
    let unwrap = &def("unwrap_uv")["inputSchema"]["properties"];
    assert!(unwrap.get("rotate_to_fit").is_some());
    let tt = &def("render_turntable")["inputSchema"]["properties"];
    for key in ["path", "end_deg", "elevation_deg", "radius", "gif_palette"] {
        assert!(tt.get(key).is_some(), "render_turntable missing {key}");
    }
    let names: Vec<&str> = gouge_mcp::tool_names();
    assert_eq!(names.len(), 104);
}

#[test]
fn v18_mcp_uv_editing_tiles_and_edge_pick() {
    let dir = tmp_dir("uv");
    let path = dir.join("u.gouge");
    let p = path.to_str().unwrap();
    let mut s = Server::new();
    new_doc(&mut s, p, 24);
    let uw = call_ok(&mut s, "unwrap_uv", json!({"atlas": 256}));
    assert_eq!(uw["has_uv"], true, "{uw}");
    assert!(uw["islands"].as_array().unwrap().len() > 1);

    // Edge pick by ray and by view.
    let picked = call_ok(
        &mut s,
        "pick_seam_edge",
        json!({"origin": [0.0, 0.0, 2.0], "direction": [0.0, 0.0, -1.0]}),
    );
    assert_eq!(picked["added"], 1, "{picked}");
    assert_eq!(picked["segments"], 1, "{picked}");
    let edge = &picked["pick"]["edge"];
    assert_eq!(edge.as_array().unwrap().len(), 2, "{picked}");
    assert!(picked["pick"]["length"].as_f64().unwrap() > 0.0, "{picked}");
    let only = call_ok(
        &mut s,
        "pick_seam_edge",
        json!({"view": "front", "u": 0.5, "v": 0.5, "add": false}),
    );
    assert_eq!(only["added"], 0, "{only}");
    assert_eq!(only["segments"], 1, "{only}");
    let miss = call_err(
        &mut s,
        "pick_seam_edge",
        json!({"origin": [9.0, 9.0, 9.0], "direction": [0.0, 0.0, 1.0]}),
    );
    assert!(miss.contains("did not hit"), "{miss}");

    // Island list, then move, rotate and scale with snapping.
    let list = call_ok(&mut s, "list_uv_islands", json!({}));
    let n_islands = list["count"].as_u64().unwrap();
    assert_eq!(list["udim"], false, "{list}");
    assert_eq!(list["tiles"], json!([1001]), "{list}");
    assert_eq!(list["islands"][0]["tile"], 0);
    assert_eq!(list["islands"][0]["udim"], 1001);
    let moved = call_ok(
        &mut s,
        "edit_island",
        json!({"island": 0, "edit": "move", "du": 0.02, "dv": 0.03, "snap": 0.05}),
    );
    assert_eq!(moved["edit"], "move", "{moved}");
    assert_eq!(moved["snapped"], true, "{moved}");
    let after = moved["bbox_after"].as_array().unwrap();
    assert!(
        (after[0].as_f64().unwrap() / 0.05).fract().abs() < 1e-4,
        "bbox min snaps to the grid: {moved}"
    );
    assert!(moved["undo_depth"].as_u64().unwrap() >= 2, "{moved}");
    let rotated = call_ok(
        &mut s,
        "edit_island",
        json!({"island": 0, "edit": "rotate", "deg": 45.0}),
    );
    let b0 = rotated["bbox_before"].as_array().unwrap();
    let b1 = rotated["bbox_after"].as_array().unwrap();
    let size = |b: &[Value]| {
        (b[2].as_f64().unwrap() - b[0].as_f64().unwrap())
            + (b[3].as_f64().unwrap() - b[1].as_f64().unwrap())
    };
    assert!(
        (size(b0) - size(b1)).abs() > 1e-6,
        "rotation changes the bbox: {rotated}"
    );
    let scaled = call_ok(
        &mut s,
        "edit_island",
        json!({"island": 0, "edit": "scale", "factor": 0.5}),
    );
    let s0 = size(scaled["bbox_before"].as_array().unwrap());
    let s1 = size(scaled["bbox_after"].as_array().unwrap());
    assert!(s1 < s0, "scaling down shrinks the bbox: {scaled}");
    let err = call_err(
        &mut s,
        "edit_island",
        json!({"island": n_islands + 5, "edit": "move", "du": 0.1}),
    );
    assert!(err.contains("island"), "{err}");
    let err = call_err(
        &mut s,
        "edit_island",
        json!({"island": 0, "edit": "wobble"}),
    );
    assert!(err.contains("unknown island edit"), "{err}");

    // Packing reports the fill ratio.
    let packed = call_ok(
        &mut s,
        "pack_uv",
        json!({"margin_px": 4.0, "rotate_to_fit": true}),
    );
    let fill = packed["fill_ratio"].as_f64().unwrap();
    assert!(fill > 0.02 && fill <= 1.0, "fill ratio in range: {packed}");
    assert_eq!(packed["rotate_to_fit"], true, "{packed}");
    assert_eq!(packed["tiles"], json!([0]), "{packed}");

    // UDIM: move the first island to tile 1002, select the tile, list again.
    let err = call_err(&mut s, "set_island_tile", json!({"island": 0, "udim": 999}));
    assert!(err.contains("1001"), "{err}");
    let tiled = call_ok(
        &mut s,
        "set_island_tile",
        json!({"island": 0, "udim": 1002}),
    );
    assert_eq!(tiled["tile"], 1, "{tiled}");
    assert_eq!(tiled["tiles"], json!([1001, 1002]), "{tiled}");
    let active = call_ok(&mut s, "activate_uv_tile", json!({"udim": 1002}));
    assert_eq!(active["previous_udim"], 1001, "{active}");
    assert_eq!(active["active_tile"], 1, "{active}");
    let err = call_err(&mut s, "activate_uv_tile", json!({"udim": 1101}));
    assert!(err.contains("1001"), "{err}");
    let list2 = call_ok(&mut s, "list_uv_islands", json!({}));
    assert_eq!(list2["udim"], true, "{list2}");
    assert_eq!(list2["active_udim"], 1002, "{list2}");
    assert_eq!(list2["tiles"], json!([1001, 1002]), "{list2}");
    let info = call_ok(&mut s, "uv_info", json!({}));
    assert_eq!(info["is_udim"], true, "{info}");
    assert_eq!(info["active_udim"], 1002, "{info}");
    assert_eq!(info["tiles"], json!([1001, 1002]), "{info}");
    // Survives save and reload: the tile and active tile are in format v11.
    drop(s);
    let mut s2 = Server::new();
    call_ok(&mut s2, "open_document", json!({"path": p}));
    let info2 = call_ok(&mut s2, "uv_info", json!({}));
    assert_eq!(info2["tiles"], json!([1001, 1002]), "{info2}");
    assert_eq!(info2["active_udim"], 1002, "{info2}");

    // --- Baking honours tiles: one file per map and tile, with per-map coverage.
    let out = dir.join("tiles");
    let baked = call_ok(
        &mut s2,
        "bake_maps",
        json!({
            "out": out.to_str().unwrap(),
            "space": "uv",
            "res": 48,
            "maps": ["normal", "ao"]
        }),
    );
    assert_eq!(baked["space"], "uv", "{baked}");
    assert_eq!(
        file_names(&out),
        vec![
            "ao_1001.png",
            "ao_1002.png",
            "normal_1001.png",
            "normal_1002.png"
        ],
        "{baked}"
    );
    let cov = baked["map_coverage"].as_array().unwrap();
    assert_eq!(cov.len(), 4, "{baked}");
    assert!(cov.iter().any(|c| c["tile"] == 0 && c["map"] == "ao"));
    assert!(cov.iter().any(|c| c["tile"] == 1 && c["map"] == "ao"));
    assert!(cov
        .iter()
        .any(|c| c["map"] == "normal" && c["coverage"].as_f64().unwrap() > 0.0));
}

#[test]
fn v18_mcp_cone_ao_exr32_offset_cage_and_orbit_turntable() {
    let dir = tmp_dir("bake");
    let path = dir.join("b.gouge");
    let p = path.to_str().unwrap();
    let mut s = Server::new();
    new_doc(&mut s, p, 24);
    let _ = call_ok(&mut s, "unwrap_uv", json!({"atlas": 256}));
    let _ = call_ok(&mut s, "subdivide", json!({}));
    let _ = call_ok(&mut s, "set_level", json!({"level": 0}));

    // --- Cone-traced AO with denoise into a 32-bit float EXR.
    let ao_out = dir.join("ao");
    let ao = call_ok(
        &mut s,
        "bake_maps",
        json!({
            "out": ao_out.to_str().unwrap(),
            "space": "uv",
            "res": 32,
            "maps": ["ao"],
            "ao_cone": true,
            "ao_samples": 16,
            "ao_cone_deg": 45.0,
            "ao_denoise": 2,
            "format": "exr32"
        }),
    );
    assert_eq!(ao["format"], "exr32", "{ao}");
    assert_eq!(ao["ao_cone"], true, "{ao}");
    assert_eq!(ao["ao_samples"], 16, "{ao}");
    assert_eq!(ao["ao_denoise"], 2, "{ao}");
    assert_eq!(file_names(&ao_out), vec!["ao.exr"], "{ao}");
    let exr = std::fs::read(ao_out.join("ao.exr")).unwrap();
    assert_eq!(&exr[..4], &[0x76, 0x2F, 0x31, 0x01], "OpenEXR magic");
    let (w, h, ch, _) = gouge_core::imageio::decode_exr_f32(&exr).expect("EXR32 decodes as float");
    assert_eq!((w, h, ch), (32, 32, 1));
    assert_eq!(ao["map_coverage"].as_array().unwrap().len(), 1, "{ao}");

    // --- Offset-shell cage bake with a per-vertex bake margin, cone AO and EXR32.
    let cage_out = dir.join("cage");
    let cage = call_ok(
        &mut s,
        "bake_maps",
        json!({
            "out": cage_out.to_str().unwrap(),
            "space": "cage",
            "res": 32,
            "envelope": 0.06,
            "cage_mode": "offset",
            "margin": 0.02,
            "cage_rays": 3,
            "cage_cone": 15.0,
            "ao_cone": true,
            "ao_samples": 16,
            "ao_denoise": 1,
            "format": "exr32",
            "maps": ["normal", "ao", "curvature"]
        }),
    );
    assert_eq!(cage["space"], "cage", "{cage}");
    assert_eq!(cage["cage_mode"], "offset", "{cage}");
    assert!(
        (cage["margin"].as_f64().unwrap() - 0.02).abs() < 1e-5,
        "{cage}"
    );
    assert_eq!(cage["cage_rays"], 3, "{cage}");
    assert!(
        (cage["cage_cone"].as_f64().unwrap() - 15.0).abs() < 1e-6,
        "{cage}"
    );
    assert_eq!(cage["format"], "exr32", "{cage}");
    assert_eq!(
        file_names(&cage_out),
        vec!["ao.exr", "curvature.exr", "normal.exr"],
        "{cage}"
    );
    let cov = cage["map_coverage"].as_array().unwrap();
    assert_eq!(cov.len(), 3, "{cage}");
    for c in cov {
        assert_eq!(c["pixels"], 32 * 32, "{cage}");
    }
    assert!(cage["coverage"].as_f64().unwrap() > 0.1, "{cage}");
    let normal_exr = std::fs::read(cage_out.join("normal.exr")).unwrap();
    let (_, _, nch, _) =
        gouge_core::imageio::decode_exr_f32(&normal_exr).expect("normal EXR32 is float RGB");
    assert_eq!(nch, 3);
    let curve_exr = std::fs::read(cage_out.join("curvature.exr")).unwrap();
    let (_, _, cch, _) =
        gouge_core::imageio::decode_exr_f32(&curve_exr).expect("curvature EXR32 is float Y");
    assert_eq!(cch, 1);
    let err = call_err(
        &mut s,
        "bake_maps",
        json!({"out": cage_out.to_str().unwrap(), "space": "cage", "res": 32, "cage_mode": "bogus"}),
    );
    assert!(err.contains("cage_mode"), "{err}");
    let err = call_err(
        &mut s,
        "bake_maps",
        json!({"out": cage_out.to_str().unwrap(), "space": "cage", "res": 32, "margin": 2.0}),
    );
    assert!(err.contains("margin"), "{err}");

    // --- Camera-orbit turntable with a per-frame GIF palette and animated WebP.
    let tt_out = dir.join("turn");
    let tt = call_ok(
        &mut s,
        "render_turntable",
        json!({
            "out": tt_out.to_str().unwrap(),
            "path": "orbit",
            "frames": 3,
            "start_deg": 0.0,
            "end_deg": 90.0,
            "elevation_deg": 20.0,
            "res": 64,
            "fps": 10,
            "gif_palette": "frame"
        }),
    );
    assert_eq!(tt["path"], "orbit", "{tt}");
    assert_eq!(tt["end_deg"], 90.0, "{tt}");
    assert_eq!(tt["elevation_deg"], 20.0, "{tt}");
    assert!(tt["radius"].as_f64().unwrap() > 0.0, "{tt}");
    assert_eq!(tt["gif_palette"], "frame", "{tt}");
    assert_eq!(tt["delay_ms"], 100, "{tt}");
    assert_eq!(tt["png_count"], 3, "{tt}");
    assert!(tt["webp_bytes"].as_u64().unwrap() > 100, "{tt}");
    assert_eq!(
        file_names(&tt_out),
        vec![
            "turntable.gif",
            "turntable.webp",
            "turntable_000.png",
            "turntable_001.png",
            "turntable_002.png"
        ],
        "{tt}"
    );
    let gif = std::fs::read(tt_out.join("turntable.gif")).unwrap();
    assert_eq!(&gif[..6], b"GIF89a");
    assert_eq!(
        gif[10] & 0x80,
        0,
        "per-frame palettes: no global colour table"
    );
    let webp = std::fs::read(tt_out.join("turntable.webp")).unwrap();
    assert_eq!(&webp[..4], b"RIFF");
    assert_eq!(&webp[8..12], b"WEBP");
    assert_eq!(webp.len() as u64, tt["webp_bytes"].as_u64().unwrap());
    assert!(webp.windows(4).any(|w| w == b"ANMF"));
    let err = call_err(
        &mut s,
        "render_turntable",
        json!({"out": tt_out.to_str().unwrap(), "path": "orbit", "frames": 2, "res": 64, "elevation_deg": 95.0}),
    );
    assert!(err.contains("elevation_deg"), "{err}");
    let err = call_err(
        &mut s,
        "render_turntable",
        json!({"out": tt_out.to_str().unwrap(), "path": "orbit", "frames": 2, "res": 64, "radius": 0.0}),
    );
    assert!(err.contains("radius"), "{err}");
}
