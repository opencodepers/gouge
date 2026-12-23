//! v1.8.0 CLI tests: hand UV editing (island move/rotate/scale with snapping, pack controls,
//! UDIM tiles, per-edge seam picking), offset-shell cage baking with a per-vertex margin,
//! cone-traced AO with denoise, 32-bit float EXR output, camera-orbit turntables with
//! per-frame GIF palettes and animated WebP.

use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_gouge");

fn tmp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("gouge-cli-v18-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn run(args: &[&str]) -> Output {
    Command::new(BIN).args(args).output().expect("spawn gouge")
}

fn run_ok(args: &[&str]) -> String {
    let out = run(args);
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
    let out = run(args);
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

/// Index of the island with the largest UV area in an `uv --islands` result.
fn largest_island(islands: &Value) -> usize {
    islands["islands"]
        .as_array()
        .unwrap()
        .iter()
        .max_by(|a, b| {
            a["uv_area"]
                .as_f64()
                .unwrap_or(0.0)
                .partial_cmp(&b["uv_area"].as_f64().unwrap_or(0.0))
                .unwrap()
        })
        .unwrap()["index"]
        .as_u64()
        .unwrap() as usize
}

#[test]
fn v18_help_lists_new_options_cli() {
    let uv = run_ok(&["uv", "--help"]);
    for flag in [
        "--islands",
        "--move",
        "--rotate",
        "--scale",
        "--snap",
        "--pack",
        "--margin-px",
        "--no-rotate",
        "--tile",
        "--udim",
        "--activate-tile",
    ] {
        assert!(uv.contains(flag), "uv --help misses {flag}:\n{uv}");
    }
    let seam = run_ok(&["seam", "--help"]);
    for flag in ["--pick", "--origin", "--direction", "--view", "--u", "--v"] {
        assert!(seam.contains(flag), "seam --help misses {flag}:\n{seam}");
    }
    let unwrap = run_ok(&["unwrap", "--help"]);
    assert!(unwrap.contains("--no-rotate"), "{unwrap}");
    let bake = run_ok(&["bake", "--help"]);
    for flag in [
        "--cage-mode",
        "--margin",
        "--cage-rays",
        "--cage-cone",
        "--ao-cone",
        "--ao-samples",
        "--ao-cone-deg",
        "--ao-denoise",
        "exr32",
    ] {
        assert!(bake.contains(flag), "bake --help misses {flag}:\n{bake}");
    }
    let tt = run_ok(&["turntable", "--help"]);
    for flag in [
        "--path",
        "--end",
        "--elevation",
        "--radius",
        "--gif-palette",
        "webp",
    ] {
        assert!(tt.contains(flag), "turntable --help misses {flag}:\n{tt}");
    }
}

#[test]
fn v18_uv_islands_edits_pack_and_udim_cli() {
    let dir = tmp_dir("uv");
    let doc = dir.join("d.gouge");
    let d = doc.to_str().unwrap();
    run_ok(&["new", d, "--shape", "sphere", "--res", "24"]);

    // Without a layout, listing and editing refuse with a clear message.
    let err = run_err(&["uv", d, "--islands"]);
    assert!(err.contains("no UV layout"), "{err}");
    let err = run_err(&["uv", d, "--pack"]);
    assert!(err.contains("no UV layout"), "{err}");

    // Unwrap defaults to rotate-to-fit; --no-rotate turns it off.
    let plain = run_json(&["unwrap", d, "--json"]);
    assert_eq!(plain["rotate_to_fit"], true, "{plain}");
    let norot = run_json(&["unwrap", d, "--no-rotate", "--json"]);
    assert_eq!(norot["rotate_to_fit"], false, "{norot}");
    assert!(norot["island_count"].as_u64().unwrap() > 0, "{norot}");

    // Islands list: every island carries a UDIM tile, all in 1001 before tiling.
    let list = run_json(&["uv", d, "--islands", "--json"]);
    assert_eq!(list["action"], "islands", "{list}");
    let count = list["count"].as_u64().unwrap();
    assert!(count > 0);
    assert_eq!(list["islands"].as_array().unwrap().len() as u64, count);
    assert_eq!(list["tiles"], json!([1001]), "{list}");
    assert_eq!(list["active_udim"], 1001, "{list}");
    assert_eq!(list["is_udim"], false, "{list}");
    for isl in list["islands"].as_array().unwrap() {
        assert_eq!(isl["tile"], 0);
        assert_eq!(isl["udim"], 1001);
        assert!(isl["triangles"].as_u64().unwrap() > 0);
        assert_eq!(isl["bbox"].as_array().unwrap().len(), 4);
    }
    // Plain view reports the tile fields too.
    let view = run_json(&["uv", d, "--json"]);
    assert_eq!(view["has_uv"], true, "{view}");
    assert_eq!(view["tiles"], json!([1001]), "{view}");
    assert_eq!(view["active_udim"], 1001, "{view}");
    assert_eq!(view["is_udim"], false, "{view}");

    // Move with snapping lands the island bbox minimum on the 0.05 grid and persists.
    let before = run_json(&["uv", d, "--islands", "--json"]);
    let moved = run_json(&[
        "uv", d, "--move", "0", "--du", "-0.07", "--dv", "-0.03", "--snap", "0.05", "--json",
    ]);
    assert_eq!(moved["action"], "move", "{moved}");
    assert_eq!(moved["island"], 0);
    assert_eq!(moved["snapped"], true, "{moved}");
    let after = run_json(&["uv", d, "--islands", "--json"]);
    let b0 = before["islands"][0]["bbox"].as_array().unwrap();
    let a0 = after["islands"][0]["bbox"].as_array().unwrap();
    for v in [a0[0].as_f64().unwrap(), a0[1].as_f64().unwrap()] {
        let grid = (v / 0.05).round() * 0.05;
        assert!(
            (v - grid).abs() < 1e-3,
            "bbox min {v} is not on the 0.05 grid"
        );
    }
    assert_ne!(
        (
            b0[0].as_f64().unwrap(),
            b0[1].as_f64().unwrap(),
            b0[2].as_f64().unwrap()
        ),
        (
            a0[0].as_f64().unwrap(),
            a0[1].as_f64().unwrap(),
            a0[2].as_f64().unwrap()
        ),
        "the island moved"
    );
    assert!(moved["undo_depth"].as_u64().unwrap() >= 1, "{moved}");

    // Rotate keeps the UV area; scale by 0.5 quarters it.
    let big = largest_island(&after);
    let area_before = after["islands"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["index"].as_u64().unwrap() as usize == big)
        .unwrap()["uv_area"]
        .as_f64()
        .unwrap();
    let rot = run_json(&[
        "uv",
        d,
        "--rotate",
        &big.to_string(),
        "--deg",
        "30",
        "--json",
    ]);
    assert_eq!(rot["action"], "rotate", "{rot}");
    assert_eq!(rot["snapped"], false, "{rot}");
    let rotated = run_json(&["uv", d, "--islands", "--json"]);
    let area_after_rotate = rotated["islands"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["index"].as_u64().unwrap() as usize == big)
        .unwrap()["uv_area"]
        .as_f64()
        .unwrap();
    assert!(
        (area_after_rotate - area_before).abs() < 0.01 * area_before.max(1e-6),
        "rotation keeps the area: {area_before} -> {area_after_rotate}"
    );
    let scaled = run_json(&[
        "uv",
        d,
        "--scale",
        &big.to_string(),
        "--factor",
        "0.5",
        "--json",
    ]);
    assert_eq!(scaled["action"], "scale", "{scaled}");
    let after_scale = run_json(&["uv", d, "--islands", "--json"]);
    let area_scaled = after_scale["islands"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["index"].as_u64().unwrap() as usize == big)
        .unwrap()["uv_area"]
        .as_f64()
        .unwrap();
    assert!(
        (area_scaled - area_after_rotate * 0.25).abs() < 0.02 * area_after_rotate.max(1e-6),
        "scale 0.5 quarters the area: {area_after_rotate} -> {area_scaled}"
    );

    // Pack reports the fill ratio and honours margin and rotate-to-fit.
    let packed = run_json(&["uv", d, "--pack", "--margin-px", "2", "--json"]);
    assert_eq!(packed["action"], "pack", "{packed}");
    let fill = packed["fill_ratio"].as_f64().unwrap();
    assert!(fill > 0.0 && fill <= 1.0, "fill ratio {fill}: {packed}");
    assert_eq!(packed["tiles"], json!([1001]), "{packed}");
    assert_eq!(packed["rotate_to_fit"], true, "{packed}");
    assert_eq!(packed["margin_px"], 2.0, "{packed}");
    assert!(packed["islands"].as_u64().unwrap() > 0);
    let packed_nr = run_json(&[
        "uv",
        d,
        "--pack",
        "--no-rotate",
        "--margin-px",
        "1.5",
        "--json",
    ]);
    assert_eq!(packed_nr["rotate_to_fit"], false, "{packed_nr}");
    assert!(
        packed_nr["fill_ratio"].as_f64().unwrap() > 0.0,
        "{packed_nr}"
    );

    // UDIM tiles: assign an island to 1002, list tiles, activate 1002.
    let tiled = run_json(&["uv", d, "--tile", "0", "--udim", "1002", "--json"]);
    assert_eq!(tiled["action"], "tile", "{tiled}");
    assert_eq!(tiled["island"], 0);
    assert_eq!(tiled["udim"], 1002, "{tiled}");
    assert_eq!(tiled["tiles"], json!([1001, 1002]), "{tiled}");
    let sets = run_json(&["uv", d, "--list", "--json"]);
    assert_eq!(sets["uv_sets"]["sets"][0]["tiles"], json!([1001, 1002]));
    let act = run_json(&["uv", d, "--activate-tile", "1002", "--json"]);
    assert_eq!(act["action"], "activate_tile", "{act}");
    assert_eq!(act["previous_udim"], 1001, "{act}");
    assert_eq!(act["active_udim"], 1002, "{act}");
    let view2 = run_json(&["uv", d, "--json"]);
    assert_eq!(view2["active_udim"], 1002, "{view2}");
    assert_eq!(view2["is_udim"], true, "{view2}");
    let list2 = run_json(&["uv", d, "--islands", "--json"]);
    assert_eq!(list2["islands"][0]["tile"], 1);
    assert_eq!(list2["islands"][0]["udim"], 1002);

    // Errors: out-of-range UDIM, two edits at once, bad snap, bad island.
    let err = run_err(&["uv", d, "--tile", "0", "--udim", "999"]);
    assert!(err.contains("outside 1001"), "{err}");
    let err = run_err(&["uv", d, "--activate-tile", "1101"]);
    assert!(err.contains("outside 1001"), "{err}");
    let err = run_err(&["uv", d, "--move", "0", "--du", "0.1", "--rotate", "0"]);
    assert!(err.contains("only one UV edit"), "{err}");
    let err = run_err(&["uv", d, "--move", "9999", "--du", "0.1"]);
    assert!(err.contains("island"), "{err}");
    let err = run_err(&["uv", d, "--scale", "0", "--factor", "0"]);
    assert!(err.contains("factor"), "{err}");
}

#[test]
fn v18_seam_edge_pick_cli() {
    let dir = tmp_dir("seam");
    let doc = dir.join("d.gouge");
    let d = doc.to_str().unwrap();
    run_ok(&["new", d, "--shape", "sphere", "--res", "24"]);

    // Ray pick from the front: one edge is added.
    let pick = run_json(&[
        "seam",
        d,
        "--pick",
        "--origin",
        "0,0,2",
        "--direction",
        "0,0,-1",
        "--json",
    ]);
    assert_eq!(pick["action"], "pick", "{pick}");
    assert_eq!(pick["added"], 1, "{pick}");
    assert_eq!(pick["segments"], 1, "{pick}");
    assert!(pick["pick"]["length"].as_f64().unwrap() > 0.0, "{pick}");
    assert_eq!(pick["pick"]["points"].as_array().unwrap().len(), 2);
    assert!(pick["pick"]["midpoint"].as_array().unwrap().len() == 3);
    // Picking the same edge again is deduplicated.
    let again = run_json(&[
        "seam",
        d,
        "--pick",
        "--origin",
        "0,0,2",
        "--direction",
        "0,0,-1",
        "--json",
    ]);
    assert_eq!(again["added"], 0, "{again}");
    assert_eq!(again["segments"], 1, "{again}");

    // View pick on a fresh document: the centre of the front view adds one edge.
    let doc2 = dir.join("view.gouge");
    let v2 = doc2.to_str().unwrap();
    run_ok(&["new", v2, "--shape", "sphere", "--res", "24"]);
    let view = run_json(&[
        "seam", v2, "--view", "front", "--u", "0.5", "--v", "0.5", "--json",
    ]);
    assert_eq!(view["action"], "pick", "{view}");
    assert_eq!(view["added"], 1, "{view}");
    assert_eq!(view["segments"], 1, "{view}");
    assert!(view["pick"]["length"].as_f64().unwrap() > 0.0, "{view}");
    // Text output also reports the pick; the top view centre hits another edge.
    let text = run_ok(&["seam", v2, "--view", "top", "--u", "0.42", "--v", "0.42"]);
    assert!(text.contains("picked seam edge"), "{text}");
    let listed = run_json(&["seam", v2, "--list", "--json"]);
    assert!(listed["segments"].as_u64().unwrap() >= 1, "{listed}");

    // Errors: unknown view, missing ray parts, a ray that misses.
    let err = run_err(&["seam", d, "--view", "sideways"]);
    assert!(err.contains("unknown view"), "{err}");
    let err = run_err(&["seam", d, "--pick", "--origin", "0,0,2"]);
    assert!(err.contains("--direction"), "{err}");
    let err = run_err(&[
        "seam",
        d,
        "--pick",
        "--origin",
        "0,0,2",
        "--direction",
        "0,0,1",
    ]);
    assert!(err.contains("no mesh edge"), "{err}");
    let err = run_err(&["seam", d, "--view", "front", "--u", "1.5"]);
    assert!(err.contains("--u and --v"), "{err}");
    let err = run_err(&["seam", d, "--pick", "--view", "front"]);
    assert!(err.contains("exactly one"), "{err}");
}

#[test]
fn v18_uv_bake_tiles_and_exr32_cone_cli() {
    let dir = tmp_dir("bake-uv");
    // Two UDIM tiles: put the largest island in tile 1002 so both tiles have real coverage.
    let doc = dir.join("tiled.gouge");
    let d = doc.to_str().unwrap();
    run_ok(&["new", d, "--shape", "sphere", "--res", "24"]);
    run_ok(&["unwrap", d]);
    let list = run_json(&["uv", d, "--islands", "--json"]);
    let big = largest_island(&list);
    run_ok(&["uv", d, "--tile", &big.to_string(), "--udim", "1002"]);
    let out = dir.join("tiled-out");
    let res = run_json(&[
        "bake",
        d,
        "--out",
        out.to_str().unwrap(),
        "--space",
        "uv",
        "--res",
        "32",
        "--maps",
        "normal,ao",
        "--json",
    ]);
    assert_eq!(res["space"], "uv", "{res}");
    assert_eq!(res["is_udim"], true, "{res}");
    assert_eq!(res["tiles"], json!([1001, 1002]), "{res}");
    assert_eq!(res["files"].as_array().unwrap().len(), 4, "{res}");
    for name in [
        "normal_1001.png",
        "normal_1002.png",
        "ao_1001.png",
        "ao_1002.png",
    ] {
        let p = out.join(name);
        assert!(p.exists(), "{} missing", p.display());
        let bytes = std::fs::read(&p).unwrap();
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
    }
    let cov = res["map_coverage"].as_array().unwrap();
    assert_eq!(cov.len(), 4, "{res}");
    assert!(
        cov.iter().any(|c| c["map"] == "normal" && c["tile"] == 0),
        "{res}"
    );
    assert!(
        cov.iter().any(|c| c["map"] == "normal" && c["tile"] == 1),
        "{res}"
    );
    for c in cov {
        assert_eq!(c["pixels"], 1024, "{c}");
        let ratio = c["coverage"].as_f64().unwrap();
        assert!((0.0..=1.0).contains(&ratio), "{c}");
    }
    // At least tile 1001 (and the largest island's tile) hold covered texels.
    let covered_total: u64 = cov
        .iter()
        .filter(|c| c["map"] == "normal")
        .map(|c| c["covered"].as_u64().unwrap())
        .sum();
    assert!(covered_total > 50, "{res}");
    assert!(
        cov.iter()
            .any(|c| c["map"] == "ao" && c["tile"] == 1 && c["covered"].as_u64().unwrap() > 0),
        "{res}"
    );
    // Text output prints the map coverage block with UDIM labels.
    let text = run_ok(&[
        "bake",
        d,
        "--out",
        out.to_str().unwrap(),
        "--space",
        "uv",
        "--res",
        "16",
        "--maps",
        "ao",
    ]);
    assert!(text.contains("map coverage:"), "{text}");
    assert!(text.contains("UDIM 1001"), "{text}");
    assert!(text.contains("UDIM 1002"), "{text}");

    // Single-tile cone-traced AO with denoise written as 32-bit float EXR.
    let sdoc = dir.join("single.gouge");
    let s = sdoc.to_str().unwrap();
    run_ok(&["new", s, "--shape", "sphere", "--res", "24"]);
    run_ok(&["unwrap", s]);
    let exr_out = dir.join("exr");
    let exr = run_json(&[
        "bake",
        s,
        "--out",
        exr_out.to_str().unwrap(),
        "--space",
        "uv",
        "--res",
        "32",
        "--maps",
        "ao",
        "--format",
        "exr32",
        "--ao-cone",
        "--ao-samples",
        "16",
        "--ao-cone-deg",
        "50",
        "--ao-denoise",
        "1",
        "--json",
    ]);
    assert_eq!(exr["space"], "uv", "{exr}");
    assert_eq!(exr["format"], "exr32", "{exr}");
    assert_eq!(exr["ao_cone"], true, "{exr}");
    assert_eq!(exr["ao_samples"], 16, "{exr}");
    assert_eq!(exr["ao_cone_deg"], 50.0, "{exr}");
    assert_eq!(exr["ao_denoise"], 1, "{exr}");
    assert_eq!(exr["files"][0]["file"], "ao.exr", "{exr}");
    assert_eq!(exr["map_coverage"].as_array().unwrap().len(), 1, "{exr}");
    let ao = std::fs::read(exr_out.join("ao.exr")).unwrap();
    assert_eq!(&ao[..4], &[0x76, 0x2F, 0x31, 0x01], "OpenEXR magic");
    assert!(ao.len() > 200, "{} bytes", ao.len());
    // Without --ao-cone the JSON reports the default horizon AO.
    let plain = run_json(&[
        "bake",
        s,
        "--out",
        exr_out.to_str().unwrap(),
        "--space",
        "uv",
        "--res",
        "16",
        "--maps",
        "ao",
        "--format",
        "png",
        "--json",
    ]);
    assert_eq!(plain["ao_cone"], false, "{plain}");
    assert!(
        plain["map_coverage"][0]["coverage"].as_f64().unwrap() > 0.0,
        "{plain}"
    );
    // Validation errors surface.
    let err = run_err(&[
        "bake",
        s,
        "--out",
        exr_out.to_str().unwrap(),
        "--space",
        "uv",
        "--maps",
        "ao",
        "--ao-samples",
        "0",
    ]);
    assert!(err.contains("ao_samples"), "{err}");
    let err = run_err(&[
        "bake",
        s,
        "--out",
        exr_out.to_str().unwrap(),
        "--space",
        "uv",
        "--maps",
        "ao",
        "--ao-cone-deg",
        "95",
    ]);
    assert!(err.contains("ao_cone_deg"), "{err}");
}

#[test]
fn v18_cage_offset_and_exr32_cli() {
    let dir = tmp_dir("bake-cage");
    let doc = dir.join("d.gouge");
    let d = doc.to_str().unwrap();
    run_ok(&["new", d, "--shape", "sphere", "--res", "24"]);
    run_ok(&["subdivide", d]);
    run_ok(&["set-level", d, "--level", "0"]);
    run_ok(&["unwrap", d]);

    // Offset-shell cage projection with a positive margin, cone AO and 32-bit float EXR.
    let off_out = dir.join("offset");
    let off = run_json(&[
        "bake",
        d,
        "--out",
        off_out.to_str().unwrap(),
        "--space",
        "cage",
        "--cage-mode",
        "offset",
        "--margin",
        "0.02",
        "--cage-rays",
        "5",
        "--cage-cone",
        "20",
        "--envelope",
        "0.05",
        "--maps",
        "normal,ao,curvature",
        "--format",
        "exr32",
        "--res",
        "32",
        "--ao-cone",
        "--ao-samples",
        "8",
        "--ao-denoise",
        "1",
        "--json",
    ]);
    assert_eq!(off["space"], "cage", "{off}");
    assert_eq!(off["cage_mode"], "offset", "{off}");
    assert!(
        (off["margin"].as_f64().unwrap() - 0.02).abs() < 1e-6,
        "{off}"
    );
    assert_eq!(off["cage_rays"], 5, "{off}");
    assert_eq!(off["cage_cone"], 20.0, "{off}");
    assert_eq!(off["ao_cone"], true, "{off}");
    assert_eq!(off["format"], "exr32", "{off}");
    assert_eq!(off["files"].as_array().unwrap().len(), 3, "{off}");
    for name in ["normal.exr", "ao.exr", "curvature.exr"] {
        let p = off_out.join(name);
        assert!(p.exists(), "{} missing", p.display());
        let bytes = std::fs::read(&p).unwrap();
        assert_eq!(&bytes[..4], &[0x76, 0x2F, 0x31, 0x01], "{name} EXR magic");
    }
    let cov = off["map_coverage"].as_array().unwrap();
    assert_eq!(cov.len(), 3, "{off}");
    for m in ["normal", "ao", "curvature"] {
        let entry = cov
            .iter()
            .find(|c| c["map"] == m)
            .unwrap_or_else(|| panic!("{m}"));
        assert_eq!(entry["tile"], 0, "{entry}");
        assert_eq!(entry["pixels"], 1024, "{entry}");
        assert!(entry["coverage"].as_f64().unwrap() > 0.0, "{entry}");
        assert!(entry["covered"].as_u64().unwrap() > 0, "{entry}");
    }

    // Negative margin also works.
    let neg_out = dir.join("neg");
    let neg = run_json(&[
        "bake",
        d,
        "--out",
        neg_out.to_str().unwrap(),
        "--space",
        "cage",
        "--cage-mode",
        "offset",
        "--margin",
        "-0.02",
        "--res",
        "16",
        "--maps",
        "normal",
        "--json",
    ]);
    assert_eq!(neg["cage_mode"], "offset", "{neg}");
    assert!(
        (neg["margin"].as_f64().unwrap() + 0.02).abs() < 1e-6,
        "{neg}"
    );
    assert!(
        neg["map_coverage"][0]["coverage"].as_f64().unwrap() > 0.0,
        "{neg}"
    );

    // The default stays the v1.7.0 single ray, reported as such.
    let ray_out = dir.join("ray");
    let ray = run_json(&[
        "bake",
        d,
        "--out",
        ray_out.to_str().unwrap(),
        "--space",
        "cage",
        "--res",
        "16",
        "--maps",
        "normal",
        "--json",
    ]);
    assert_eq!(ray["cage_mode"], "ray", "{ray}");
    assert_eq!(ray["margin"], 0.0, "{ray}");
    let ray_cov = ray["map_coverage"][0]["coverage"].as_f64().unwrap();
    assert!(ray_cov > 0.0, "{ray}");
    let text = run_ok(&[
        "bake",
        d,
        "--out",
        ray_out.to_str().unwrap(),
        "--space",
        "cage",
        "--cage-mode",
        "offset",
        "--margin",
        "-0.01",
        "--res",
        "16",
        "--maps",
        "normal",
    ]);
    assert!(text.contains("mode offset"), "{text}");
    assert!(text.contains("map coverage:"), "{text}");

    // Errors: unknown mode and out-of-range margin.
    let err = run_err(&[
        "bake",
        d,
        "--out",
        ray_out.to_str().unwrap(),
        "--space",
        "cage",
        "--cage-mode",
        "bogus",
    ]);
    assert!(err.contains("unknown cage mode"), "{err}");
    let err = run_err(&[
        "bake",
        d,
        "--out",
        ray_out.to_str().unwrap(),
        "--space",
        "cage",
        "--margin",
        "3",
    ]);
    assert!(err.contains("margin"), "{err}");
    let err = run_err(&[
        "bake",
        d,
        "--out",
        ray_out.to_str().unwrap(),
        "--space",
        "cage",
        "--cage-rays",
        "0",
    ]);
    assert!(err.contains("cage rays"), "{err}");
}

#[test]
fn v18_turntable_orbit_webp_gif_palette_cli() {
    let dir = tmp_dir("turntable");
    let doc = dir.join("d.gouge");
    let d = doc.to_str().unwrap();
    run_ok(&["new", d, "--shape", "sphere", "--res", "24"]);

    // Orbit path with per-frame GIF palettes and animated WebP.
    let out_dir = dir.join("orbit");
    let tt = run_json(&[
        "turntable",
        d,
        "--out",
        out_dir.to_str().unwrap(),
        "--frames",
        "4",
        "--res",
        "64",
        "--fps",
        "12",
        "--path",
        "orbit",
        "--start",
        "0",
        "--end",
        "180",
        "--elevation",
        "20",
        "--radius",
        "3.0",
        "--gif-palette",
        "frame",
        "--json",
    ]);
    assert_eq!(tt["path"], "orbit", "{tt}");
    assert_eq!(tt["frames"], 4, "{tt}");
    assert_eq!(tt["end_deg"], 180.0, "{tt}");
    assert_eq!(tt["elevation_deg"], 20.0, "{tt}");
    assert_eq!(tt["radius"], 3.0, "{tt}");
    assert_eq!(tt["gif_palette"], "frame", "{tt}");
    assert_eq!(tt["delay_cs"], 8, "{tt}");
    assert_eq!(tt["delay_ms"], 83, "{tt}");
    assert_eq!(tt["png_count"], 4, "{tt}");
    assert!(tt["webp_bytes"].as_u64().unwrap() > 0, "{tt}");
    assert_eq!(tt["width"], 64);
    assert_eq!(tt["height"], 64);
    for i in 0..4 {
        let p = out_dir.join(format!("turntable_{i:03}.png"));
        assert!(p.exists(), "{} missing", p.display());
        let bytes = std::fs::read(&p).unwrap();
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
    }
    let f0 = std::fs::read(out_dir.join("turntable_000.png")).unwrap();
    let f2 = std::fs::read(out_dir.join("turntable_002.png")).unwrap();
    assert_ne!(f0, f2, "orbit frames differ as the camera moves");
    // Per-frame GIF palette: no global colour table, local table flag on each frame.
    let gif = std::fs::read(out_dir.join("turntable.gif")).unwrap();
    assert_eq!(&gif[..6], b"GIF89a");
    assert_eq!(gif[10] & 0x80, 0, "no global colour table");
    assert_eq!(*gif.last().unwrap(), 0x3B);
    assert_eq!(gif.len() as u64, tt["gif_bytes"].as_u64().unwrap());
    assert!(gif.windows(11).any(|w| w == b"NETSCAPE2.0"));
    // Animated WebP container: RIFF/WEBP with VP8X, ANIM, four ANMF frames and VP8L.
    let webp = std::fs::read(out_dir.join("turntable.webp")).unwrap();
    assert_eq!(&webp[..4], b"RIFF");
    assert_eq!(&webp[8..12], b"WEBP");
    assert_eq!(&webp[12..16], b"VP8X");
    assert!(webp.windows(4).any(|w| w == b"ANIM"));
    assert!(webp.windows(4).any(|w| w == b"VP8L"));
    let anmf = webp.windows(4).filter(|w| *w == b"ANMF").count();
    assert_eq!(anmf, 4, "one ANMF chunk per frame");
    assert_eq!(webp.len() as u64, tt["webp_bytes"].as_u64().unwrap());
    // Text output lists the WebP and the orbit settings.
    let text = run_ok(&[
        "turntable",
        d,
        "--out",
        out_dir.to_str().unwrap(),
        "--frames",
        "2",
        "--res",
        "64",
        "--path",
        "orbit",
        "--elevation",
        "10",
        "--radius",
        "2.5",
        "--gif-palette",
        "frame",
    ]);
    assert!(text.contains("WebP:"), "{text}");
    assert!(text.contains("orbit:"), "{text}");
    assert!(text.contains("frame palette"), "{text}");

    // Default spin keeps the old path and a global GIF palette, and still writes WebP.
    let spin_dir = dir.join("spin");
    let spin = run_json(&[
        "turntable",
        d,
        "--out",
        spin_dir.to_str().unwrap(),
        "--frames",
        "2",
        "--res",
        "64",
        "--json",
    ]);
    assert_eq!(spin["path"], "spin", "{spin}");
    assert_eq!(spin["gif_palette"], "global", "{spin}");
    assert!(spin["end_deg"].is_null(), "{spin}");
    let spin_gif = std::fs::read(spin_dir.join("turntable.gif")).unwrap();
    assert_eq!(spin_gif[10] & 0x80, 0x80, "global colour table present");
    assert!(spin_dir.join("turntable.webp").exists());

    // Errors.
    let err = run_err(&[
        "turntable",
        d,
        "--out",
        spin_dir.to_str().unwrap(),
        "--path",
        "bogus",
    ]);
    assert!(err.contains("unknown turntable path"), "{err}");
    let err = run_err(&[
        "turntable",
        d,
        "--out",
        spin_dir.to_str().unwrap(),
        "--path",
        "orbit",
        "--elevation",
        "95",
    ]);
    assert!(err.contains("elevation"), "{err}");
    let err = run_err(&[
        "turntable",
        d,
        "--out",
        spin_dir.to_str().unwrap(),
        "--path",
        "orbit",
        "--radius",
        "-1",
    ]);
    assert!(err.contains("radius"), "{err}");
    let err = run_err(&[
        "turntable",
        d,
        "--out",
        spin_dir.to_str().unwrap(),
        "--gif-palette",
        "bogus",
    ]);
    assert!(err.contains("GIF palette"), "{err}");
}

#[test]
fn v18_batch_uv_pack_pick_offset_orbit_cli() {
    let dir = tmp_dir("batch");
    let bdoc = dir.join("batch.gouge");
    let script = json!({
        "steps": [
            {"cmd": "new", "shape": "sphere", "res": 24, "path": bdoc.to_str().unwrap()},
            {"cmd": "subdivide"},
            {"cmd": "set_level", "level": 0},
            {"cmd": "unwrap", "no_rotate": true},
            {"cmd": "uv", "action": "islands"},
            {"cmd": "uv", "action": "edit", "island": 0, "edit": "move", "du": -0.02, "dv": -0.01, "snap": 0.05},
            {"cmd": "uv", "action": "pack", "margin_px": 1.0, "rotate_to_fit": true},
            {"cmd": "uv", "action": "tile", "island": 0, "udim": 1002},
            {"cmd": "uv", "action": "activate_tile", "udim": 1002},
            {"cmd": "uv", "action": "show"},
            {"cmd": "seam", "pick": {"origin": [0.0, 0.0, 2.0], "direction": [0.0, 0.0, -1.0]}},
            {"cmd": "seam", "view": "top", "u": 0.42, "v": 0.42},
            {"cmd": "seam", "list": true},
            {"cmd": "bake", "space": "uv", "out": "tile", "res": 16, "maps": ["ao"], "format": "exr32", "ao_cone": true, "ao_samples": 8, "ao_denoise": 1},
            {"cmd": "bake", "space": "cage", "out": "cage", "res": 16, "maps": ["normal"], "format": "exr32", "cage_mode": "offset", "margin": 0.02, "cage_rays": 3, "cage_cone": 15},
            {"cmd": "export", "out": "out.obj"},
            {"cmd": "turntable", "out": "turn", "frames": 2, "res": 64, "path": "orbit", "end_deg": 120, "elevation_deg": 10, "gif_palette": "frame"}
        ]
    });
    let script_path = dir.join("script.json");
    std::fs::write(&script_path, serde_json::to_string_pretty(&script).unwrap()).unwrap();
    let out = run_ok(&["batch", script_path.to_str().unwrap()]);
    assert!(out.contains("unwrap islands="), "{out}");
    assert!(out.contains("uv islands islands="), "{out}");
    assert!(out.contains("uv edit action=move island=0"), "{out}");
    assert!(out.contains("snapped=true"), "{out}");
    assert!(out.contains("uv pack islands="), "{out}");
    assert!(out.contains("fill_ratio="), "{out}");
    assert!(out.contains("rotate_to_fit=true"), "{out}");
    assert!(out.contains("uv tile island=0 udim=1002"), "{out}");
    assert!(
        out.contains("uv activate_tile previous=1001 active_udim=1002"),
        "{out}"
    );
    assert!(out.contains("uv show islands="), "{out}");
    assert!(out.contains("seam pick triangle="), "{out}");
    assert!(out.contains("seam list segments=2"), "{out}");
    assert!(out.contains("space=uv format=exr32"), "{out}");
    assert!(out.contains("map_coverage ao UDIM 1001"), "{out}");
    assert!(out.contains("map_coverage ao UDIM 1002"), "{out}");
    assert!(out.contains("space=cage"), "{out}");
    assert!(out.contains("cage_mode=offset"), "{out}");
    assert!(out.contains("margin=+0.020"), "{out}");
    assert!(out.contains("turntable frames=2 path=orbit"), "{out}");
    assert!(out.contains("gif_palette=frame"), "{out}");

    // Two-tile outputs: both UDIM tiles for the UV AO bake and the cage normal bake.
    for f in [
        "tile/ao_1001.exr",
        "tile/ao_1002.exr",
        "cage/normal_1001.exr",
        "cage/normal_1002.exr",
    ] {
        let p = dir.join(f);
        assert!(p.exists(), "{f} missing");
        let bytes = std::fs::read(&p).unwrap();
        assert_eq!(&bytes[..4], &[0x76, 0x2F, 0x31, 0x01], "{f} EXR magic");
    }
    // Orbit turntable wrote PNG frames, a per-frame GIF and a WebP.
    assert!(dir.join("turn/turntable_000.png").exists());
    assert!(dir.join("turn/turntable_001.png").exists());
    let gif = std::fs::read(dir.join("turn/turntable.gif")).unwrap();
    assert_eq!(&gif[..6], b"GIF89a");
    assert_eq!(
        gif[10] & 0x80,
        0,
        "per-frame palettes: no global colour table"
    );
    let webp = std::fs::read(dir.join("turn/turntable.webp")).unwrap();
    assert_eq!(&webp[..4], b"RIFF");
    assert_eq!(&webp[8..12], b"WEBP");
    // OBJ export honours UDIM: the island in tile 1002 has a UV offset above 1.
    let obj = std::fs::read_to_string(dir.join("out.obj")).unwrap();
    let mut max_coord: f32 = 0.0;
    let mut vt_count = 0usize;
    for line in obj.lines() {
        if let Some(rest) = line.strip_prefix("vt ") {
            vt_count += 1;
            let u: f32 = rest.split_whitespace().next().unwrap().parse().unwrap();
            let v: f32 = rest.split_whitespace().nth(1).unwrap().parse().unwrap();
            max_coord = max_coord.max(u).max(v);
        }
    }
    assert!(vt_count > 0, "OBJ has vt lines");
    assert!(
        max_coord > 1.0,
        "tile 1002 UVs are offset into the UDIM grid: {max_coord}"
    );
    let info = run_json(&["info", bdoc.to_str().unwrap(), "--json"]);
    assert_eq!(info["format_version"], 12, "{info}");
}
