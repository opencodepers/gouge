//! v1.9.0 MCP tests: chart merge and edge stitch with island counts and the 448 limit,
//! painted per-vertex bake margins, editable cage mesh, bilateral AO denoise and presets,
//! compressed/tiled EXR, per-tile resolution, cross-tile packing and format v12 roundtrips.

use gouge_core::bake::CageMode;
use gouge_core::load_doc;
use gouge_mcp::Server;
use gouge_mesh::{ensure_tri_island, extract_doc_mesh};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

fn tmp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("gouge-mcp-v19-{tag}-{}", std::process::id()));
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

fn path_str(p: &Path) -> &str {
    p.to_str().expect("utf-8 path")
}

fn format_version(path: &Path) -> u16 {
    let bytes = std::fs::read(path).expect("read document");
    u16::from_le_bytes([bytes[6], bytes[7]])
}

fn new_doc(s: &mut Server, path: &str, shape: &str, res: u32) {
    call_ok(
        s,
        "create_document",
        json!({"shape": shape, "res": res, "path": path, "name": "v19"}),
    );
}

/// Two islands of the active UV set that share a 3D mesh edge.
fn merge_pair(doc: &gouge_core::SculptDoc) -> (usize, usize) {
    let mesh = extract_doc_mesh(doc, false);
    let mut uv = doc.uv_layout().expect("uv layout").clone();
    ensure_tri_island(&mesh, &mut uv);
    let mut first: HashMap<(u32, u32), usize> = HashMap::new();
    for t in 0..uv.triangles {
        let isl = uv.tri_island[t] as usize;
        let a = mesh.indices[t * 3];
        let b = mesh.indices[t * 3 + 1];
        let c = mesh.indices[t * 3 + 2];
        for (x, y) in [(a, b), (b, c), (c, a)] {
            let key = if x <= y { (x, y) } else { (y, x) };
            if let Some(&other) = first.get(&key) {
                if other != isl {
                    return (other, isl);
                }
            } else {
                first.insert(key, isl);
            }
        }
    }
    panic!("no two UV islands share a mesh edge");
}

/// Two picked edges on two different islands that are the same 3D mesh edge.
fn shared_edge_pair(doc: &gouge_core::SculptDoc) -> ([usize; 2], [usize; 2]) {
    let mesh = extract_doc_mesh(doc, false);
    let mut uv = doc.uv_layout().expect("uv layout").clone();
    ensure_tri_island(&mesh, &mut uv);
    let mut first: HashMap<(u32, u32), (usize, [usize; 2])> = HashMap::new();
    for t in 0..uv.triangles {
        let isl = uv.tri_island[t] as usize;
        for slot in 0..3 {
            let (i0, i1) = match slot {
                0 => (0usize, 1usize),
                1 => (1, 2),
                _ => (2, 0),
            };
            let p = uv.uvs[t * 3 + i0];
            let q = uv.uvs[t * 3 + i1];
            if (p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) < 1e-8 {
                continue;
            }
            let x = mesh.indices[t * 3 + i0];
            let y = mesh.indices[t * 3 + i1];
            let key = if x <= y { (x, y) } else { (y, x) };
            if let Some(&(other_isl, edge)) = first.get(&key) {
                if other_isl != isl {
                    return (edge, [t, slot]);
                }
            } else {
                first.insert(key, (isl, [t, slot]));
            }
        }
    }
    panic!("no shared mesh seam edge between two islands");
}

fn decode_exr(path: &Path) -> (u32, u32, u32, Vec<f32>) {
    let bytes = std::fs::read(path).expect("read exr");
    gouge_core::decode_exr_f32(&bytes).expect("decode exr")
}

#[test]
fn v19_mcp_schemas_and_tool_count() {
    let mut s = Server::new();
    let line = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {}}).to_string();
    let out = s.handle_line(&line).unwrap();
    let v: Value = serde_json::from_str(&out).unwrap();
    let tools = v["result"]["tools"].as_array().unwrap().clone();
    assert_eq!(tools.len(), 104, "tool count is 104");
    assert_eq!(gouge_mcp::VERSION, "1.10.0");
    assert_eq!(gouge_mcp::tool_names().len(), 104);
    let def = |name: &str| {
        tools
            .iter()
            .find(|t| t["name"] == name)
            .unwrap_or_else(|| panic!("tool {name} missing"))
            .clone()
    };
    for name in [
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
    ] {
        let d = def(name);
        assert!(d["description"].as_str().unwrap().len() > 20, "{name}");
        assert!(d["inputSchema"]["type"] == "object", "{name}");
    }
    let bake = &def("bake_maps")["inputSchema"]["properties"];
    for key in [
        "ao_preset",
        "ao_denoise_mode",
        "exr_compression",
        "exr_tiles",
        "tile_res",
        "cage_mode",
        "margin",
    ] {
        assert!(bake.get(key).is_some(), "bake_maps missing {key}");
    }
    assert_eq!(bake["ao_samples"]["default"], 32, "{bake}");
    assert_eq!(
        bake["ao_denoise_mode"]["enum"],
        json!(["blur", "bilateral"])
    );
    assert_eq!(bake["ao_denoise_mode"]["default"], "bilateral");
    assert_eq!(
        bake["exr_compression"]["enum"],
        json!(["none", "zip", "zips"])
    );
    assert_eq!(bake["cage_mode"]["enum"], json!(["ray", "offset", "mesh"]));
    let pack = &def("pack_uv")["inputSchema"]["properties"];
    assert!(pack.get("cross_tile").is_some());
    assert_eq!(CageMode::parse("mesh"), Some(CageMode::Mesh));
}

#[test]
fn v19_mcp_merge_stitch_margin_and_island_limit() {
    let dir = tmp_dir("uv");
    let doc = dir.join("u.gouge");
    let mut s = Server::new();
    new_doc(&mut s, path_str(&doc), "sphere", 24);
    call_ok(&mut s, "unwrap_uv", json!({}));
    let list = call_ok(&mut s, "list_uv_islands", json!({}));
    let before = list["count"].as_u64().unwrap();
    assert!(before >= 2, "{list}");
    assert_eq!(list["island_limit"], 448, "{list}");
    assert_eq!(list["island_limit_exceeded"], false, "{list}");
    let info = call_ok(&mut s, "uv_info", json!({}));
    assert_eq!(info["island_limit"], 448, "{info}");
    assert_eq!(info["island_limit_exceeded"], false, "{info}");
    assert!(info["islands"][0]["tiles"].is_array(), "{info}");

    // Merge two islands that share a mesh seam edge; undo and redo.
    let loaded = load_doc(&doc).expect("load");
    let (a, b) = merge_pair(&loaded);
    let merged = call_ok(
        &mut s,
        "merge_uv_islands",
        json!({"island_a": a, "island_b": b}),
    );
    assert_eq!(merged["action"], "merge", "{merged}");
    assert_eq!(
        merged["islands_before"].as_u64().unwrap(),
        before,
        "{merged}"
    );
    assert_eq!(
        merged["islands_after"].as_u64().unwrap(),
        before - 1,
        "{merged}"
    );
    assert!(merged["triangles_merged"].as_u64().unwrap() > 0, "{merged}");
    assert_eq!(merged["mesh_edge"], true, "{merged}");
    assert_eq!(merged["island_limit"], 448, "{merged}");
    assert_eq!(format_version(&doc), 12);
    let after = call_ok(&mut s, "list_uv_islands", json!({}));
    assert_eq!(after["count"].as_u64().unwrap(), before - 1, "{after}");
    call_ok(&mut s, "undo", json!({}));
    let undone = call_ok(&mut s, "list_uv_islands", json!({}));
    assert_eq!(undone["count"].as_u64().unwrap(), before, "{undone}");
    call_ok(&mut s, "redo", json!({}));
    let redone = call_ok(&mut s, "list_uv_islands", json!({}));
    assert_eq!(redone["count"].as_u64().unwrap(), before - 1, "{redone}");
    let err = call_err(
        &mut s,
        "merge_uv_islands",
        json!({"island_a": 0, "island_b": 0}),
    );
    assert!(err.contains("itself"), "{err}");
    let err = call_err(
        &mut s,
        "merge_uv_islands",
        json!({"island_a": 0, "island_b": 999}),
    );
    assert!(err.contains("out of range"), "{err}");

    // Hand stitching on a fresh document.
    let doc2 = dir.join("s.gouge");
    new_doc(&mut s, path_str(&doc2), "sphere", 24);
    call_ok(&mut s, "unwrap_uv", json!({}));
    let count2 = call_ok(&mut s, "list_uv_islands", json!({}))["count"]
        .as_u64()
        .unwrap();
    let loaded2 = load_doc(&doc2).expect("load");
    let (ea, eb) = shared_edge_pair(&loaded2);
    let stitched = call_ok(
        &mut s,
        "stitch_uv_edges",
        json!({"edge_a": ea, "edge_b": eb}),
    );
    assert_eq!(stitched["action"], "stitch", "{stitched}");
    assert_eq!(
        stitched["islands_before"].as_u64().unwrap(),
        count2,
        "{stitched}"
    );
    assert_eq!(
        stitched["islands_after"].as_u64().unwrap(),
        count2 - 1,
        "{stitched}"
    );
    assert!(
        stitched["triangles_merged"].as_u64().unwrap() >= 2,
        "{stitched}"
    );
    assert_eq!(stitched["mesh_edge"], true, "{stitched}");
    assert!(stitched["uv_scale"].as_f64().unwrap() > 0.0, "{stitched}");
    // String edge form works too; stitching one island to itself fails.
    let same = call_ok(&mut s, "list_uv_islands", json!({}));
    let first_edge = format!("{}:{}", ea[0], ea[1]);
    let err = call_err(
        &mut s,
        "stitch_uv_edges",
        json!({"edge_a": first_edge, "edge_b": first_edge}),
    );
    assert!(err.contains("different islands"), "{err}");
    assert_eq!(same["count"].as_u64().unwrap(), count2 - 1, "{same}");
    let reloaded = load_doc(&doc2).expect("reload stitch");
    assert_eq!(
        reloaded.uv_layout().unwrap().islands.len() as u64,
        count2 - 1
    );

    // Painted per-vertex bake margins: paint, persisted in v12, info, erase, clear.
    let doc3 = dir.join("m.gouge");
    new_doc(&mut s, path_str(&doc3), "sphere", 24);
    let painted = call_ok(
        &mut s,
        "paint_margin",
        json!({"points": [[0.0, 0.5, 0.0]], "radius": 0.3, "value": 0.1, "fallback": 0.0}),
    );
    assert_eq!(painted["action"], "paint", "{painted}");
    let touched = painted["touched"].as_u64().unwrap();
    assert!(touched > 0, "{painted}");
    assert_eq!(painted["painted"].as_u64().unwrap(), touched, "{painted}");
    assert_eq!(format_version(&doc3), 12);
    let loaded3 = load_doc(&doc3).expect("load margins");
    let finite: Vec<f32> = loaded3
        .bake_margins()
        .iter()
        .copied()
        .filter(|m| !m.is_nan())
        .collect();
    assert_eq!(finite.len() as u64, touched, "painted values saved");
    assert!(
        finite.iter().all(|m| *m > 0.0 && *m <= 0.1 + 1e-4),
        "{finite:?}"
    );
    let minfo = call_ok(&mut s, "margin_info", json!({"fallback": 0.01}));
    assert_eq!(minfo["painted"].as_u64().unwrap(), touched, "{minfo}");
    assert!(minfo["painted"].as_u64().unwrap() > 0, "{minfo}");
    assert!(minfo["max"].as_f64().unwrap() > 0.05, "{minfo}");
    let erased = call_ok(
        &mut s,
        "paint_margin",
        json!({"points": [[0.0, 0.5, 0.0]], "radius": 0.15, "erase": true}),
    );
    assert_eq!(erased["action"], "erase", "{erased}");
    assert!(erased["erased"].as_u64().unwrap() >= 1, "{erased}");
    let cleared = call_ok(&mut s, "clear_margin", json!({}));
    assert_eq!(cleared["action"], "clear", "{cleared}");
    assert_eq!(cleared["painted"], 0, "{cleared}");
    let err = call_err(
        &mut s,
        "paint_margin",
        json!({"points": [[0.0, 0.5, 0.0]], "value": 1.5}),
    );
    assert!(err.contains("outside"), "{err}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v19_mcp_editable_cage_and_cage_bake() {
    let dir = tmp_dir("cage");
    let doc = dir.join("c.gouge");
    let mut s = Server::new();
    new_doc(&mut s, path_str(&doc), "sphere", 20);
    call_ok(&mut s, "subdivide", json!({}));
    call_ok(&mut s, "set_level", json!({"level": 0}));
    call_ok(&mut s, "unwrap_uv", json!({}));

    let info = call_ok(&mut s, "cage_info", json!({}));
    assert_eq!(info["enabled"], false, "{info}");
    // Mesh mode without a stored cage mesh fails clearly.
    let out = dir.join("bake-mesh");
    let err = call_err(
        &mut s,
        "bake_maps",
        json!({"out": path_str(&out), "space": "cage", "cage_mode": "mesh", "maps": ["normal"], "res": 24}),
    );
    assert!(err.contains("cage mesh"), "{err}");

    // Paint margins, then bake offset with the painted margins and fallback margin.
    call_ok(
        &mut s,
        "paint_margin",
        json!({"points": [[0.0, 0.5, 0.0]], "radius": 0.3, "value": 0.04, "fallback": 0.0}),
    );
    let offset = call_ok(
        &mut s,
        "bake_maps",
        json!({"out": path_str(&dir.join("offset")), "space": "cage", "cage_mode": "offset", "maps": ["normal"], "res": 24, "margin": 0.0}),
    );
    assert_eq!(offset["margin_source"], "painted", "{offset}");
    assert!(offset["painted_margins"].as_u64().unwrap() > 0, "{offset}");
    assert_eq!(offset["cage_mesh_source"], "auto", "{offset}");
    assert_eq!(offset["map_coverage"][0]["map"], "normal", "{offset}");

    // Inflate creates the edited cage from the auto shell; push, smooth, deflate edit it.
    let loaded = load_doc(&doc).expect("load");
    let mesh = extract_doc_mesh(&loaded, false);
    let auto = gouge_mesh::auto_cage(&mesh, 0.05, Some(loaded.bake_margins()), 0.0);
    let inflated = call_ok(&mut s, "cage_inflate", json!({"delta": 0.03}));
    assert_eq!(inflated["action"], "inflate", "{inflated}");
    assert_eq!(inflated["enabled"], true, "{inflated}");
    assert_eq!(
        inflated["vertices"].as_u64().unwrap() as usize,
        mesh.positions.len(),
        "{inflated}"
    );
    let loaded = load_doc(&doc).expect("reload cage");
    let cage = loaded.cage_mesh().to_vec();
    assert_eq!(cage.len(), mesh.positions.len());
    let moved = cage
        .iter()
        .zip(auto.iter())
        .filter(|(a, b)| (a[0] - b[0]).abs() + (a[1] - b[1]).abs() + (a[2] - b[2]).abs() > 1e-4)
        .count();
    assert!(moved > 0, "inflate moves the auto cage");
    let pushed = call_ok(
        &mut s,
        "cage_push",
        json!({"points": [[0.0, 0.5, 0.0]], "radius": 0.25, "delta": 0.02}),
    );
    assert_eq!(pushed["action"], "push", "{pushed}");
    assert!(pushed["moved"].as_u64().unwrap() > 0, "{pushed}");
    let smoothed = call_ok(
        &mut s,
        "cage_smooth",
        json!({"iterations": 2, "factor": 0.5}),
    );
    assert_eq!(smoothed["action"], "smooth", "{smoothed}");
    let deflated = call_ok(&mut s, "cage_inflate", json!({"delta": -0.01}));
    assert_eq!(deflated["action"], "inflate", "{deflated}");
    assert_eq!(format_version(&doc), 12);
    let info = call_ok(&mut s, "cage_info", json!({}));
    assert_eq!(info["enabled"], true, "{info}");
    assert_eq!(
        info["vertices"].as_u64().unwrap() as usize,
        mesh.positions.len(),
        "{info}"
    );

    // Cage bake in mesh mode uses the edited cage; per-map coverage is reported.
    let mesh_out = call_ok(
        &mut s,
        "bake_maps",
        json!({"out": path_str(&dir.join("mesh")), "space": "cage", "cage_mode": "mesh", "maps": ["normal", "ao"], "res": 24}),
    );
    assert_eq!(mesh_out["cage_mode"], "mesh", "{mesh_out}");
    assert_eq!(mesh_out["cage_mesh_source"], "edited", "{mesh_out}");
    assert_eq!(mesh_out["margin_source"], "painted", "{mesh_out}");
    let maps: Vec<&str> = mesh_out["map_coverage"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["map"].as_str().unwrap())
        .collect();
    assert_eq!(maps, vec!["normal", "ao"], "{mesh_out}");
    for c in mesh_out["map_coverage"].as_array().unwrap() {
        assert_eq!(c["pixels"].as_u64().unwrap(), 24 * 24, "{c}");
        assert!(c["covered"].as_u64().unwrap() > 0, "{c}");
    }
    // Ray mode also reports coverage per map.
    let ray = call_ok(
        &mut s,
        "bake_maps",
        json!({"out": path_str(&dir.join("ray")), "space": "cage", "cage_mode": "ray", "maps": ["normal", "curvature"], "res": 24}),
    );
    assert_eq!(ray["cage_mode"], "ray", "{ray}");
    assert_eq!(ray["map_coverage"].as_array().unwrap().len(), 2, "{ray}");

    // Reset clears the edited cage.
    let reset = call_ok(&mut s, "cage_reset", json!({}));
    assert_eq!(reset["action"], "reset", "{reset}");
    assert_eq!(reset["enabled"], false, "{reset}");
    let loaded = load_doc(&doc).expect("reload reset");
    assert!(loaded.cage_mesh().is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v19_mcp_bake_presets_denoise_exr_and_tiles() {
    let dir = tmp_dir("bake");
    let doc = dir.join("b.gouge");
    let mut s = Server::new();
    new_doc(&mut s, path_str(&doc), "sphere", 20);
    call_ok(&mut s, "unwrap_uv", json!({}));

    // Cone AO presets: default 32 samples, quality 64, high 128.
    let def = call_ok(
        &mut s,
        "bake_maps",
        json!({"out": path_str(&dir.join("ao-default")), "space": "uv", "res": 24, "maps": ["ao"], "ao_cone": true}),
    );
    assert_eq!(def["ao_samples"], 32, "{def}");
    assert_eq!(def["ao_preset"], "default", "{def}");
    assert_eq!(def["ao_denoise_mode"], "bilateral", "{def}");
    let quality = call_ok(
        &mut s,
        "bake_maps",
        json!({"out": path_str(&dir.join("ao-quality")), "space": "uv", "res": 24, "maps": ["ao"], "ao_cone": true, "ao_preset": "quality"}),
    );
    assert_eq!(quality["ao_samples"], 64, "{quality}");
    let high = call_ok(
        &mut s,
        "bake_maps",
        json!({"out": path_str(&dir.join("ao-high")), "space": "uv", "res": 24, "maps": ["ao"], "ao_cone": true, "ao_preset": "high"}),
    );
    assert_eq!(high["ao_samples"], 128, "{high}");
    let custom = call_ok(
        &mut s,
        "bake_maps",
        json!({"out": path_str(&dir.join("ao-custom")), "space": "uv", "res": 24, "maps": ["ao"], "ao_cone": true, "ao_samples": 48}),
    );
    assert_eq!(custom["ao_samples"], 48, "{custom}");
    let err = call_err(
        &mut s,
        "bake_maps",
        json!({"out": path_str(&dir.join("ao-bad")), "space": "uv", "res": 24, "maps": ["ao"], "ao_cone": true, "ao_preset": "ultra"}),
    );
    assert!(err.contains("ao_preset"), "{err}");

    // Blur and bilateral denoise differ at float precision on a torus with real AO variation.
    let doc_t = dir.join("t.gouge");
    new_doc(&mut s, path_str(&doc_t), "torus", 20);
    call_ok(&mut s, "unwrap_uv", json!({}));
    let blur = call_ok(
        &mut s,
        "bake_maps",
        json!({"out": path_str(&dir.join("ao-blur")), "space": "uv", "res": 32, "maps": ["ao"], "ao_cone": true, "ao_samples": 4, "ao_denoise": 1, "ao_denoise_mode": "blur", "format": "exr32"}),
    );
    let bil = call_ok(
        &mut s,
        "bake_maps",
        json!({"out": path_str(&dir.join("ao-bil")), "space": "uv", "res": 32, "maps": ["ao"], "ao_cone": true, "ao_samples": 4, "ao_denoise": 1, "ao_denoise_mode": "bilateral", "format": "exr32"}),
    );
    assert_eq!(blur["ao_denoise_mode"], "blur", "{blur}");
    assert_eq!(bil["ao_denoise_mode"], "bilateral", "{bil}");
    let (_, _, _, dblur) = decode_exr(&dir.join("ao-blur/ao.exr"));
    let (_, _, _, dbil) = decode_exr(&dir.join("ao-bil/ao.exr"));
    let diff = dblur
        .iter()
        .zip(dbil.iter())
        .filter(|(a, b)| a.is_finite() && b.is_finite() && (**a - **b).abs() > 1e-5)
        .count();
    assert!(diff > 0, "blur and bilateral denoise differ");

    // Compressed, tiled EXR decodes as a real float EXR and is smaller than uncompressed.
    let exr = call_ok(
        &mut s,
        "bake_maps",
        json!({"out": path_str(&dir.join("exr")), "space": "uv", "res": 32, "maps": ["ao"], "ao_cone": true, "format": "exr32", "exr_compression": "zip", "exr_tiles": 16}),
    );
    assert_eq!(exr["exr_compression"], "zip", "{exr}");
    assert_eq!(exr["exr_tiles"], 16, "{exr}");
    let zip_path = dir.join("exr/ao.exr");
    let (w, h, ch, data) = decode_exr(&zip_path);
    assert_eq!((w, h, ch), (32, 32, 1));
    assert_eq!(data.len(), 32 * 32);
    assert!(data.iter().all(|v| v.is_finite()));
    let zips = call_ok(
        &mut s,
        "bake_maps",
        json!({"out": path_str(&dir.join("exr-zips")), "space": "uv", "res": 32, "maps": ["ao"], "ao_cone": true, "format": "exr32", "exr_compression": "zips"}),
    );
    assert_eq!(zips["exr_compression"], "zips", "{zips}");
    let (w2, h2, ch2, _) = decode_exr(&dir.join("exr-zips/ao.exr"));
    assert_eq!((w2, h2, ch2), (32, 32, 1));
    call_ok(
        &mut s,
        "bake_maps",
        json!({"out": path_str(&dir.join("exr-none")), "space": "uv", "res": 32, "maps": ["ao"], "ao_cone": true, "format": "exr32"}),
    );
    let zip_bytes = std::fs::metadata(&zip_path).unwrap().len();
    let none_bytes = std::fs::metadata(dir.join("exr-none/ao.exr"))
        .unwrap()
        .len();
    assert!(
        zip_bytes < none_bytes,
        "zip EXR {zip_bytes} B smaller than uncompressed {none_bytes} B"
    );
    let err = call_err(
        &mut s,
        "bake_maps",
        json!({"out": path_str(&dir.join("bad-exr")), "space": "uv", "res": 32, "maps": ["ao"], "format": "exr32", "exr_compression": "lz4"}),
    );
    assert!(err.contains("compression"), "{err}");

    // Two UDIM tiles with per-tile resolution: 1002 at 16 px, 1001 at 32 px.
    let list = call_ok(&mut s, "list_uv_islands", json!({}));
    let big = list["islands"]
        .as_array()
        .unwrap()
        .iter()
        .max_by(|a, b| {
            a["uv_area"]
                .as_f64()
                .unwrap()
                .partial_cmp(&b["uv_area"].as_f64().unwrap())
                .unwrap()
        })
        .unwrap()["index"]
        .as_u64()
        .unwrap();
    call_ok(
        &mut s,
        "set_island_tile",
        json!({"island": big, "udim": 1002}),
    );
    let tr = call_ok(
        &mut s,
        "bake_maps",
        json!({"out": path_str(&dir.join("tile-res")), "space": "uv", "res": 32, "maps": ["normal"], "tile_res": {"1002": 16}}),
    );
    assert_eq!(tr["tiles"], json!([1001, 1002]), "{tr}");
    let widths: HashMap<String, u64> = tr["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            (
                f["file"].as_str().unwrap().to_owned(),
                f["width"].as_u64().unwrap(),
            )
        })
        .collect();
    assert_eq!(widths.get("normal_1001.png"), Some(&32), "{tr}");
    assert_eq!(widths.get("normal_1002.png"), Some(&16), "{tr}");
    let cov_1002 = tr["map_coverage"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["tile"] == 1)
        .expect("tile 1002 coverage");
    assert_eq!(cov_1002["pixels"], 16 * 16, "{cov_1002}");
    let err = call_err(
        &mut s,
        "bake_maps",
        json!({"out": path_str(&dir.join("bad-tr")), "space": "uv", "res": 32, "maps": ["normal"], "tile_res": {"1002": 8}}),
    );
    assert!(err.contains("outside"), "{err}");

    // Cross-tile pack keeps islands inside the used 2 x 1 tile grid.
    let packed = call_ok(
        &mut s,
        "pack_uv",
        json!({"cross_tile": true, "margin_px": 2}),
    );
    assert_eq!(packed["cross_tile"], true, "{packed}");
    let after = call_ok(&mut s, "list_uv_islands", json!({}));
    for isl in after["islands"].as_array().unwrap() {
        let b = isl["bbox"].as_array().unwrap();
        let (u0, v0, u1, v1) = (
            b[0].as_f64().unwrap(),
            b[1].as_f64().unwrap(),
            b[2].as_f64().unwrap(),
            b[3].as_f64().unwrap(),
        );
        assert!(u0 >= -1e-4 && v0 >= -1e-4, "island inside grid: {isl}");
        assert!(
            u1 <= 2.0 + 1e-4 && v1 <= 1.0 + 1e-4,
            "island inside the 2x1 grid: {isl}"
        );
    }
    let default_pack = call_ok(&mut s, "pack_uv", json!({}));
    assert_eq!(default_pack["cross_tile"], false, "{default_pack}");

    let _ = std::fs::remove_dir_all(&dir);
}
