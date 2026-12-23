//! v1.9.0 CLI tests: chart merge and edge stitch with island counts, painted per-vertex bake
//! margins, editable cage mesh, bilateral AO denoise and cone AO presets, compressed/tiled
//! EXR, per-tile resolution, cross-tile packing and format v12 save/load.

use gouge_core::bake::CageMode;
use gouge_core::load_doc;
use gouge_mesh::{ensure_tri_island, extract_doc_mesh};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_gouge");

fn tmp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("gouge-cli-v19-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn run_ok(args: &[&str]) -> String {
    let out: Output = Command::new(BIN).args(args).output().expect("spawn gouge");
    assert!(
        out.status.success(),
        "gouge {args:?} failed ({}):\nstdout: {}\nstderr: {}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn run_json(args: &[&str]) -> Value {
    let stdout = run_ok(args);
    serde_json::from_str(&stdout)
        .unwrap_or_else(|e| panic!("bad JSON from {args:?}: {e}\n{stdout}"))
}

fn run_err(args: &[&str]) -> String {
    let out = Command::new(BIN).args(args).output().expect("spawn gouge");
    assert!(
        !out.status.success(),
        "gouge {args:?} should fail, stdout: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

fn format_version(path: &std::path::Path) -> u16 {
    let bytes = std::fs::read(path).expect("read document");
    u16::from_le_bytes([bytes[6], bytes[7]])
}

fn path_str(p: &std::path::Path) -> &str {
    p.to_str().expect("utf-8 path")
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

/// Two picked edges on two different islands that are the same 3D mesh edge (a seam cut).
fn two_island_edges(doc: &gouge_core::SculptDoc) -> ((usize, usize), (usize, usize)) {
    let mesh = extract_doc_mesh(doc, false);
    let mut uv = doc.uv_layout().expect("uv layout").clone();
    ensure_tri_island(&mesh, &mut uv);
    let mut first: HashMap<(u32, u32), (usize, (usize, usize))> = HashMap::new();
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
                    return (edge, (t, slot));
                }
            } else {
                first.insert(key, (isl, (t, slot)));
            }
        }
    }
    panic!("no shared mesh seam edge between two islands");
}

fn decode_exr(path: &std::path::Path) -> (u32, u32, u32, Vec<f32>) {
    let bytes = std::fs::read(path).expect("read exr");
    gouge_core::decode_exr_f32(&bytes).expect("decode exr")
}

#[test]
fn v19_help_lists_new_commands_and_options() {
    for cmd in ["uv-merge", "uv-stitch", "margin", "cage"] {
        let help = run_ok(&[cmd, "--help"]);
        assert!(help.contains("Usage:"), "{cmd}: {help}");
    }
    let uv = run_ok(&["uv", "--help"]);
    assert!(uv.contains("--cross-tile"), "{uv}");
    let bake = run_ok(&["bake", "--help"]);
    for key in [
        "--ao-preset",
        "--ao-denoise-mode",
        "--exr-compression",
        "--exr-tiles",
        "--tile-res",
    ] {
        assert!(bake.contains(key), "bake --help missing {key}: {bake}");
    }
    let cage = run_ok(&["cage", "--help"]);
    for key in ["--push", "--smooth", "--inflate", "--deflate", "--reset"] {
        assert!(cage.contains(key), "cage --help missing {key}: {cage}");
    }
    let mode = CageMode::parse("mesh").expect("mesh mode");
    assert_eq!(mode.name(), "mesh");
    assert_eq!(mode.label(), "Cage mesh");
}

#[test]
fn v19_margin_paint_erase_clear_and_roundtrip_cli() {
    let dir = tmp_dir("margin");
    let doc = dir.join("m.gouge");
    let d = path_str(&doc);
    run_ok(&["new", d, "--shape", "sphere", "--res", "24"]);
    assert_eq!(format_version(&doc), 12, "format is v12");

    let info = run_json(&["margin", d, "--json"]);
    assert_eq!(info["action"], "info", "{info}");
    assert_eq!(info["painted"], 0, "{info}");

    // Paint around the top of the sphere.
    let painted = run_json(&[
        "margin",
        d,
        "--points",
        "0,0.5,0;0.1,0.48,0",
        "--radius",
        "0.35",
        "--value",
        "0.12",
        "--fallback",
        "0.0",
        "--json",
    ]);
    assert_eq!(painted["action"], "paint", "{painted}");
    let touched = painted["touched"].as_u64().unwrap();
    assert!(touched > 0, "{painted}");
    assert_eq!(painted["painted"].as_u64().unwrap(), touched, "{painted}");
    assert_eq!(painted["saved"], true, "{painted}");
    assert_eq!(format_version(&doc), 12);

    let info = run_json(&["margin", d, "--fallback", "-0.02", "--json"]);
    assert_eq!(info["action"], "info", "{info}");
    assert!(info["painted"].as_u64().unwrap() > 0, "{info}");
    assert!((info["fallback"].as_f64().unwrap() + 0.02).abs() < 1e-6);
    assert!(info["min"].as_f64().unwrap() >= 0.0, "{info}");
    assert!(info["max"].as_f64().unwrap() <= 0.5, "{info}");

    // The painted values survive save/load at format v12.
    let loaded = load_doc(&doc).expect("load v12");
    let margins = loaded.bake_margins().to_vec();
    assert!(!margins.is_empty());
    let finite: Vec<f32> = margins.iter().copied().filter(|m| !m.is_nan()).collect();
    assert_eq!(finite.len(), touched as usize, "painted values persisted");
    let max_m = finite.iter().cloned().fold(0.0f32, f32::max);
    assert!(
        finite.iter().all(|m| *m > 0.0 && *m <= 0.12 + 1e-4),
        "painted margins inside the brush value range: {finite:?}"
    );
    assert!(max_m > 0.05, "brush centre reaches near the value: {max_m}");

    // Erase part of the paint, then clear everything.
    let erased = run_json(&[
        "margin", d, "--points", "0,0.5,0", "--radius", "0.2", "--erase", "--json",
    ]);
    assert_eq!(erased["action"], "erase", "{erased}");
    assert!(erased["erased"].as_u64().unwrap() >= 1, "{erased}");
    let after_erase = run_json(&["margin", d, "--json"]);
    assert!(
        after_erase["painted"].as_u64().unwrap() < painted["painted"].as_u64().unwrap(),
        "{after_erase}"
    );
    let cleared = run_json(&["margin", d, "--clear", "--json"]);
    assert_eq!(cleared["action"], "clear", "{cleared}");
    assert_eq!(cleared["painted"], 0, "{cleared}");
    assert!(cleared["erased"].as_u64().unwrap() >= 1, "{cleared}");

    // Errors: bad value and missing points.
    let err = run_err(&["margin", d, "--points", "0,0.5,0", "--value", "1.5"]);
    assert!(err.contains("outside"), "{err}");
    let err = run_err(&["margin", d, "--fallback", "2.0"]);
    assert!(err.contains("fallback"), "{err}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v19_merge_stitch_and_island_limit_cli() {
    let dir = tmp_dir("merge");
    let doc = dir.join("u.gouge");
    let d = path_str(&doc);
    run_ok(&["new", d, "--shape", "sphere", "--res", "24"]);
    run_ok(&["unwrap", d]);
    let list = run_json(&["uv", d, "--islands", "--json"]);
    let before = list["count"].as_u64().unwrap();
    assert!(before >= 2, "sphere unwrap gives several islands: {list}");
    assert_eq!(list["island_limit"], 448, "{list}");
    assert_eq!(list["island_limit_exceeded"], false, "{list}");
    assert!(list["islands"][0]["tiles"].is_array(), "{list}");
    let unwrap_info = run_json(&["uv", d, "--json"]);
    assert_eq!(unwrap_info["island_limit"], 448, "{unwrap_info}");

    // Merge two islands that share a mesh seam edge.
    let loaded = load_doc(&doc).expect("load");
    let (a, b) = merge_pair(&loaded);
    let merged = run_json(&[
        "uv-merge",
        d,
        "--island-a",
        &a.to_string(),
        "--island-b",
        &b.to_string(),
        "--json",
    ]);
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
    let after = run_json(&["uv", d, "--islands", "--json"]);
    assert_eq!(after["count"].as_u64().unwrap(), before - 1, "{after}");
    let reloaded = load_doc(&doc).expect("reload");
    assert_eq!(
        reloaded.uv_layout().unwrap().islands.len() as u64,
        before - 1
    );
    // Errors: same island or out of range.
    let err = run_err(&["uv-merge", d, "--island-a", "0", "--island-b", "0"]);
    assert!(err.contains("itself"), "{err}");
    let err = run_err(&["uv-merge", d, "--island-a", "0", "--island-b", "999"]);
    assert!(err.contains("out of range"), "{err}");

    // Hand stitching across the two islands into one chart.
    let doc2 = dir.join("s.gouge");
    let d2 = path_str(&doc2);
    run_ok(&["new", d2, "--shape", "sphere", "--res", "24"]);
    run_ok(&["unwrap", d2]);
    let count2 = run_json(&["uv", d2, "--islands", "--json"])["count"]
        .as_u64()
        .unwrap();
    let loaded2 = load_doc(&doc2).expect("load");
    let (ea, eb) = two_island_edges(&loaded2);
    let spec_a = format!("{}:{}", ea.0, ea.1);
    let spec_b = format!("{}:{}", eb.0, eb.1);
    let stitched = run_json(&[
        "uv-stitch",
        d2,
        "--edge-a",
        &spec_a,
        "--edge-b",
        &spec_b,
        "--json",
    ]);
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
    assert_eq!(stitched["saved"], true, "{stitched}");
    let err = run_err(&[
        "uv-stitch",
        d2,
        "--edge-a",
        "bad",
        "--edge-b",
        spec_b.as_str(),
    ]);
    assert!(err.contains("TRI:SLOT"), "{err}");

    // Saved state reopens.
    let reloaded2 = load_doc(&doc2).expect("reload stitch");
    assert_eq!(
        reloaded2.uv_layout().unwrap().islands.len() as u64,
        count2 - 1
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v19_cage_mesh_ops_margins_and_bake_cli() {
    let dir = tmp_dir("cage");
    let doc = dir.join("c.gouge");
    let d = path_str(&doc);
    run_ok(&["new", d, "--shape", "sphere", "--res", "20"]);
    run_ok(&["subdivide", d]);
    run_ok(&["set-level", d, "--level", "0"]);
    run_ok(&["unwrap", d]);

    let info = run_json(&["cage", d, "--info", "--json"]);
    assert_eq!(info["action"], "info", "{info}");
    assert_eq!(info["enabled"], false, "{info}");

    // A cage bake in mesh mode without a stored cage mesh is an error.
    let out = dir.join("bake");
    let err = run_err(&[
        "bake",
        d,
        "--out",
        path_str(&out),
        "--space",
        "cage",
        "--cage-mode",
        "mesh",
        "--maps",
        "normal",
        "--res",
        "24",
    ]);
    assert!(err.contains("cage mesh"), "{err}");

    // Paint margins near the top: the cage bake reports they are used.
    run_ok(&[
        "margin", d, "--points", "0,0.5,0", "--radius", "0.4", "--value", "0.05", "--json",
    ]);
    let offset = run_json(&[
        "bake",
        d,
        "--out",
        path_str(&dir.join("offset")),
        "--space",
        "cage",
        "--cage-mode",
        "offset",
        "--maps",
        "normal",
        "--res",
        "24",
        "--margin",
        "0.0",
        "--json",
    ]);
    assert_eq!(offset["margin_source"], "painted", "{offset}");
    assert!(offset["painted_margins"].as_u64().unwrap() > 0, "{offset}");
    assert_eq!(offset["cage_mesh_source"], "auto", "{offset}");
    assert_eq!(offset["map_coverage"][0]["map"], "normal", "{offset}");

    // Inflating creates an edited cage mesh from the auto shell and moves every vertex.
    let loaded = load_doc(&doc).expect("load");
    let mesh = extract_doc_mesh(&loaded, false);
    let auto = gouge_mesh::auto_cage(&mesh, 0.05, Some(loaded.bake_margins()), 0.0);
    let inflated = run_json(&["cage", d, "--inflate", "--delta", "0.03", "--json"]);
    assert_eq!(inflated["action"], "inflate", "{inflated}");
    assert_eq!(inflated["enabled"], true, "{inflated}");
    assert_eq!(
        inflated["vertices"].as_u64().unwrap() as usize,
        mesh.positions.len(),
        "{inflated}"
    );
    let loaded = load_doc(&doc).expect("reload");
    let cage = loaded.cage_mesh().to_vec();
    assert_eq!(cage.len(), mesh.positions.len());
    let moved = cage
        .iter()
        .zip(auto.iter())
        .filter(|(a, b)| (a[0] - b[0]).abs() + (a[1] - b[1]).abs() + (a[2] - b[2]).abs() > 1e-4)
        .count();
    assert!(moved > 0, "inflate moves the auto cage");

    // Push around the top, smooth, deflate.
    let pushed = run_json(&[
        "cage", d, "--push", "--points", "0,0.5,0", "--radius", "0.4", "--delta", "0.02", "--json",
    ]);
    assert_eq!(pushed["action"], "push", "{pushed}");
    assert!(pushed["moved"].as_u64().unwrap() > 0, "{pushed}");
    let smoothed = run_json(&["cage", d, "--smooth", "--iterations", "2", "--json"]);
    assert_eq!(smoothed["action"], "smooth", "{smoothed}");
    let deflated = run_json(&["cage", d, "--deflate", "--delta", "0.01", "--json"]);
    assert_eq!(deflated["action"], "deflate", "{deflated}");
    assert_eq!(format_version(&doc), 12);

    // Bind pose after the edit: cage bake in mesh mode uses the edited cage.
    let mesh_out = run_json(&[
        "bake",
        d,
        "--out",
        path_str(&dir.join("mesh")),
        "--space",
        "cage",
        "--cage-mode",
        "mesh",
        "--maps",
        "normal,ao",
        "--res",
        "24",
        "--json",
    ]);
    assert_eq!(mesh_out["cage_mode"], "mesh", "{mesh_out}");
    assert_eq!(mesh_out["cage_mesh_source"], "edited", "{mesh_out}");
    assert_eq!(mesh_out["margin_source"], "painted", "{mesh_out}");
    let coverage: Vec<&str> = mesh_out["map_coverage"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["map"].as_str().unwrap())
        .collect();
    assert_eq!(coverage, vec!["normal", "ao"], "{mesh_out}");
    for c in mesh_out["map_coverage"].as_array().unwrap() {
        assert!(c["pixels"].as_u64().unwrap() == 24 * 24, "{c}");
        assert!(c["covered"].as_u64().unwrap() > 0, "{c}");
    }

    // Ray mode still works and per-map coverage is reported too.
    let ray = run_json(&[
        "bake",
        d,
        "--out",
        path_str(&dir.join("ray")),
        "--space",
        "cage",
        "--cage-mode",
        "ray",
        "--maps",
        "normal,curvature",
        "--res",
        "24",
        "--json",
    ]);
    assert_eq!(ray["cage_mode"], "ray", "{ray}");
    assert_eq!(ray["map_coverage"].as_array().unwrap().len(), 2, "{ray}");

    // Reset clears the edited cage and reopens as automatic.
    let reset = run_json(&["cage", d, "--reset", "--json"]);
    assert_eq!(reset["action"], "reset", "{reset}");
    assert_eq!(reset["enabled"], false, "{reset}");
    let loaded = load_doc(&doc).expect("reload reset");
    assert!(loaded.cage_mesh().is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v19_ao_presets_denoise_exr_tiles_and_tile_res_cli() {
    let dir = tmp_dir("bake");
    let doc = dir.join("b.gouge");
    let d = path_str(&doc);
    run_ok(&["new", d, "--shape", "sphere", "--res", "20"]);
    run_ok(&["unwrap", d, "--angle", "66"]);

    // Default cone AO samples are 32; quality asks for 64 and high for 128.
    let out_default = dir.join("ao-default");
    let def = run_json(&[
        "bake",
        d,
        "--out",
        path_str(&out_default),
        "--space",
        "uv",
        "--res",
        "24",
        "--maps",
        "ao",
        "--ao-cone",
        "--json",
    ]);
    assert_eq!(def["ao_samples"], 32, "{def}");
    assert_eq!(def["ao_preset"], "default", "{def}");
    assert_eq!(def["ao_denoise_mode"], "bilateral", "{def}");
    let quality = run_json(&[
        "bake",
        d,
        "--out",
        path_str(&dir.join("ao-quality")),
        "--space",
        "uv",
        "--res",
        "24",
        "--maps",
        "ao",
        "--ao-cone",
        "--ao-preset",
        "quality",
        "--json",
    ]);
    assert_eq!(quality["ao_samples"], 64, "{quality}");
    let high = run_json(&[
        "bake",
        d,
        "--out",
        path_str(&dir.join("ao-high")),
        "--space",
        "uv",
        "--res",
        "24",
        "--maps",
        "ao",
        "--ao-cone",
        "--ao-preset",
        "high",
        "--json",
    ]);
    assert_eq!(high["ao_samples"], 128, "{high}");
    let custom = run_json(&[
        "bake",
        d,
        "--out",
        path_str(&dir.join("ao-custom")),
        "--space",
        "uv",
        "--res",
        "24",
        "--maps",
        "ao",
        "--ao-cone",
        "--ao-samples",
        "48",
        "--json",
    ]);
    assert_eq!(custom["ao_samples"], 48, "{custom}");

    // Blur and bilateral denoise both run and write different pixels. A torus has real AO
    // variation around its hole, so the two filters differ.
    let doc_t = dir.join("torus.gouge");
    let dt = path_str(&doc_t);
    run_ok(&["new", dt, "--shape", "torus", "--res", "20"]);
    run_ok(&["unwrap", dt]);
    let blur = run_json(&[
        "bake",
        dt,
        "--out",
        path_str(&dir.join("ao-blur")),
        "--space",
        "uv",
        "--res",
        "32",
        "--maps",
        "ao",
        "--ao-cone",
        "--ao-samples",
        "4",
        "--ao-denoise",
        "1",
        "--ao-denoise-mode",
        "blur",
        "--format",
        "exr32",
        "--json",
    ]);
    let bil = run_json(&[
        "bake",
        dt,
        "--out",
        path_str(&dir.join("ao-bil")),
        "--space",
        "uv",
        "--res",
        "32",
        "--maps",
        "ao",
        "--ao-cone",
        "--ao-samples",
        "4",
        "--ao-denoise",
        "1",
        "--ao-denoise-mode",
        "bilateral",
        "--format",
        "exr32",
        "--json",
    ]);
    assert_eq!(blur["ao_denoise_mode"], "blur", "{blur}");
    assert_eq!(bil["ao_denoise_mode"], "bilateral", "{bil}");
    let (_, _, _, dblur) = decode_exr(&dir.join("ao-blur/ao.exr"));
    let (_, _, _, dbil) = decode_exr(&dir.join("ao-bil/ao.exr"));
    let diff = dblur
        .iter()
        .zip(dbil.iter())
        .filter(|(a, b)| a.is_finite() && b.is_finite() && (**a - **b).abs() > 1e-5)
        .count();
    assert!(
        diff > 0,
        "blur and bilateral denoise differ at float precision"
    );

    // Compressed, tiled EXR decodes as a real float EXR.
    let exr_out = dir.join("exr");
    let exr = run_json(&[
        "bake",
        d,
        "--out",
        path_str(&exr_out),
        "--space",
        "uv",
        "--res",
        "32",
        "--maps",
        "ao",
        "--ao-cone",
        "--format",
        "exr32",
        "--exr-compression",
        "zip",
        "--exr-tiles",
        "16",
        "--json",
    ]);
    assert_eq!(exr["exr_compression"], "zip", "{exr}");
    assert_eq!(exr["exr_tiles"], 16, "{exr}");
    let zip_path = exr_out.join("ao.exr");
    let (w, h, ch, data) = decode_exr(&zip_path);
    assert_eq!((w, h, ch), (32, 32, 1));
    assert_eq!(data.len(), 32 * 32);
    assert!(data.iter().all(|v| v.is_finite()));
    let zip_bytes = std::fs::metadata(&zip_path).unwrap().len();

    let zips_out = dir.join("exr-zips");
    let zips = run_json(&[
        "bake",
        d,
        "--out",
        path_str(&zips_out),
        "--space",
        "uv",
        "--res",
        "32",
        "--maps",
        "ao",
        "--ao-cone",
        "--format",
        "exr32",
        "--exr-compression",
        "zips",
        "--json",
    ]);
    assert_eq!(zips["exr_compression"], "zips", "{zips}");
    let zips_path = zips_out.join("ao.exr");
    let (w2, h2, ch2, _d2) = decode_exr(&zips_path);
    assert_eq!((w2, h2, ch2), (32, 32, 1));
    let none_out = dir.join("exr-none");
    run_json(&[
        "bake",
        d,
        "--out",
        path_str(&none_out),
        "--space",
        "uv",
        "--res",
        "32",
        "--maps",
        "ao",
        "--ao-cone",
        "--format",
        "exr32",
        "--json",
    ]);
    let none_bytes = std::fs::metadata(none_out.join("ao.exr")).unwrap().len();
    assert!(
        zip_bytes < none_bytes,
        "zip EXR {zip_bytes} B is smaller than uncompressed {none_bytes} B"
    );
    let err = run_err(&[
        "bake",
        d,
        "--out",
        path_str(&dir.join("bad-exr")),
        "--space",
        "uv",
        "--res",
        "32",
        "--maps",
        "ao",
        "--format",
        "exr32",
        "--exr-compression",
        "lz4",
    ]);
    assert!(err.contains("compression"), "{err}");

    // Two UDIM tiles with per-tile resolution: 1002 is baked at 16 px, 1001 at 32 px.
    let list = run_json(&["uv", d, "--islands", "--json"]);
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
    run_ok(&["uv", d, "--tile", &big.to_string(), "--udim", "1002"]);
    let tr = run_json(&[
        "bake",
        d,
        "--out",
        path_str(&dir.join("tile-res")),
        "--space",
        "uv",
        "--res",
        "32",
        "--maps",
        "normal",
        "--tile-res",
        "1002=16",
        "--json",
    ]);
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
    let err = run_err(&[
        "bake",
        d,
        "--out",
        path_str(&dir.join("bad-tile-res")),
        "--space",
        "uv",
        "--res",
        "32",
        "--maps",
        "normal",
        "--tile-res",
        "1002=8",
    ]);
    assert!(err.contains("outside"), "{err}");

    // Cross-tile pack: every island stays inside the used 2 x 1 tile grid.
    let packed = run_json(&["uv", d, "--pack", "--cross-tile", "--json"]);
    assert_eq!(packed["action"], "pack", "{packed}");
    assert_eq!(packed["cross_tile"], true, "{packed}");
    let after = run_json(&["uv", d, "--islands", "--json"]);
    let mut any_spanning = false;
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
            "island inside 2x1 grid: {isl}"
        );
        if u0 < 1.0 && u1 > 1.0 {
            any_spanning = true;
        }
        assert_eq!(
            isl["spans_tiles"].as_bool().unwrap(),
            isl["tiles"].as_array().unwrap().len() > 1,
            "{isl}"
        );
    }
    let _spanning = any_spanning;
    let default_pack = run_json(&["uv", d, "--pack", "--json"]);
    assert_eq!(default_pack["cross_tile"], false, "{default_pack}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v19_batch_margin_cage_merge_and_bake_options_cli() {
    let dir = tmp_dir("batch");
    let doc = dir.join("batch.gouge");
    let script = json!({
        "steps": [
            {"cmd": "new", "path": path_str(&doc), "shape": "sphere", "res": 20},
            {"cmd": "subdivide"},
            {"cmd": "set_level", "level": 0},
            {"cmd": "unwrap", "set": 0, "angle": 66},
            {"cmd": "margin", "action": "paint", "points": [[0.0, 0.5, 0.0]], "radius": 0.25, "value": 0.04, "fallback": 0.0},
            {"cmd": "margin", "action": "info"},
            {"cmd": "cage", "action": "inflate", "delta": 0.02},
            {"cmd": "cage", "action": "smooth", "iterations": 1},
            {"cmd": "cage", "action": "push", "points": [[0.0, 0.5, 0.0]], "radius": 0.25, "delta": 0.01},
            {"cmd": "cage", "action": "info"},
            {"cmd": "uv", "action": "pack", "cross_tile": true},
            {"cmd": "bake", "space": "uv", "out": path_str(&dir.join("uv")), "res": 24, "maps": ["ao"], "ao_cone": true, "ao_preset": "quality", "ao_denoise_mode": "bilateral", "format": "exr32", "exr_compression": "zip", "exr_tiles": 16, "tile_res": {"1001": 24}},
            {"cmd": "bake", "space": "cage", "out": path_str(&dir.join("cage")), "res": 24, "maps": ["normal", "ao"], "cage_mode": "mesh", "margin": 0.0, "ao_cone": true, "ao_preset": "default", "ao_denoise_mode": "blur"}
        ]
    });
    let script_path = dir.join("batch.json");
    std::fs::write(&script_path, serde_json::to_string_pretty(&script).unwrap()).unwrap();
    let out = run_ok(&["batch", path_str(&script_path)]);
    assert!(out.contains("margin paint"), "{out}");
    assert!(out.contains("margin info painted="), "{out}");
    assert!(out.contains("cage inflate"), "{out}");
    assert!(out.contains("cage smooth"), "{out}");
    assert!(out.contains("cage push"), "{out}");
    assert!(out.contains("cage info enabled=true"), "{out}");
    assert!(out.contains("uv pack"), "{out}");
    assert!(out.contains("space=uv"), "{out}");
    assert!(out.contains("space=cage"), "{out}");
    assert_eq!(format_version(&doc), 12);
    let loaded = load_doc(&doc).expect("load batch doc");
    assert!(loaded.bake_margins().iter().any(|m| !m.is_nan()));
    assert_eq!(
        loaded.cage_mesh().len(),
        extract_doc_mesh(&loaded, false).positions.len()
    );
    // The batch bake outputs exist and the EXR is decodable.
    let (w, h, _, _) = decode_exr(&dir.join("uv/ao.exr"));
    assert_eq!((w, h), (24, 24));
    assert!(dir.join("cage/normal.png").exists());
    assert!(dir.join("cage/ao.png").exists());

    // Batch stitch with edges chosen from two islands: run unwrap, then stitch via a second
    // script using the picked-edge specs from the saved document.
    let doc2 = dir.join("stitch.gouge");
    let script2 = json!({
        "steps": [
            {"cmd": "new", "path": path_str(&doc2), "shape": "sphere", "res": 24},
            {"cmd": "unwrap"}
        ]
    });
    let sp2 = dir.join("unwrap.json");
    std::fs::write(&sp2, serde_json::to_string_pretty(&script2).unwrap()).unwrap();
    run_ok(&["batch", path_str(&sp2)]);
    let loaded = load_doc(&doc2).expect("load stitch doc");
    let (ea, eb) = two_island_edges(&loaded);
    let script3 = json!({
        "steps": [
            {"cmd": "open", "path": path_str(&doc2)},
            {"cmd": "uv", "action": "stitch", "edge_a": format!("{}:{}", ea.0, ea.1), "edge_b": [eb.0, eb.1]}
        ]
    });
    let sp3 = dir.join("stitch.json");
    std::fs::write(&sp3, serde_json::to_string_pretty(&script3).unwrap()).unwrap();
    let out = run_ok(&["batch", path_str(&sp3)]);
    assert!(out.contains("uv stitch"), "{out}");
    let _ = std::fs::remove_dir_all(&dir);
}
