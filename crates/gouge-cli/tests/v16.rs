//! v1.6.0 CLI tests: clip-curve stroke mode and dynamic topology, deformer bake keeping
//! higher levels, shell copies, multi-ray thickness check and the batch steps.

use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_gouge");

fn tmp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("gouge-cli-v16-{tag}-{}", std::process::id()));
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

fn info(doc: &str) -> Value {
    run_json(&["info", doc, "--json"])
}

fn levels(doc: &str) -> Value {
    run_json(&["levels", doc, "--json"])
}

const CLIP_POINTS: &str = "-0.28,0.4,0;-0.1,0.455,0;0.1,0.455,0;0.28,0.4,0";

#[test]
fn v16_clip_curve_stroke_cli_dyn_topo_and_batch() {
    let dir = tmp_dir("clip");
    let help = run_ok(&["brush", "--help"]);
    assert!(help.contains("--clip-mode"), "brush --help lists clip-mode");
    let shell_help = run_ok(&["extract-shell", "--help"]);
    assert!(shell_help.contains("--no-copy"));
    let thick_help = run_ok(&["thickness-check", "--help"]);
    assert!(thick_help.contains("--rays") && thick_help.contains("--cone-deg"));

    let doc = dir.join("c.gouge");
    let d = doc.to_str().unwrap();
    run_ok(&["new", d, "--shape", "sphere", "--res", "32"]);

    let clip_arg = format!("--points={CLIP_POINTS}");
    // Default plane cut reports no dabs.
    let plane = run_json(&[
        "brush",
        d,
        "--brush",
        "clip-curve",
        &clip_arg,
        "--radius",
        "0.2",
        "--strength",
        "0.9",
        "--json",
    ]);
    assert_eq!(plane["strokes"][0]["dabs"], 0, "{plane}");
    assert!(plane["strokes"][0]["blocks_changed"].as_u64().unwrap() > 0);

    // Stroke mode uses dabs along the path.
    let stroke = run_json(&[
        "brush",
        d,
        "--brush",
        "clip-curve",
        "--clip-mode",
        "stroke",
        &clip_arg,
        "--radius",
        "0.18",
        "--strength",
        "0.9",
        "--json",
    ]);
    assert!(
        stroke["strokes"][0]["dabs"].as_u64().unwrap() > 2,
        "{stroke}"
    );
    assert!(stroke["strokes"][0]["blocks_changed"].as_u64().unwrap() > 0);
    assert!(run_err(&[
        "brush",
        d,
        "--brush",
        "clip-curve",
        "--clip-mode",
        "diagonal",
        &clip_arg,
    ])
    .contains("clip mode"));

    // Dynamic topology refines the level for a fine clip stroke.
    let dt = dir.join("dt.gouge");
    let dtd = dt.to_str().unwrap();
    run_ok(&["new", dtd, "--shape", "sphere", "--res", "24"]);
    let dynv = run_json(&[
        "brush",
        dtd,
        "--brush",
        "clip-curve",
        "--clip-mode",
        "stroke",
        &clip_arg,
        "--radius",
        "0.1",
        "--strength",
        "0.9",
        "--dyn-topo",
        "--dyn-min-radius-voxels",
        "4",
        "--dyn-max-res",
        "96",
        "--json",
    ]);
    assert!(
        dynv["strokes"][0]["dyn_topo_steps"].as_u64().unwrap() >= 1,
        "{dynv}"
    );
    assert!(dynv["resolution"].as_f64().unwrap() >= 48.0, "{dynv}");
    assert_eq!(
        dynv["strokes"][0]["dyn_topo_res"].as_f64(),
        Some(dynv["resolution"].as_f64().unwrap())
    );

    // Batch: clip stroke, bake keeping levels, shell copy, multi-ray thickness check.
    let bdoc = dir.join("batch.gouge");
    let script = json!({
        "steps": [
            {"cmd": "new", "shape": "sphere", "res": 12, "path": bdoc.to_str().unwrap()},
            {"cmd": "subdivide"},
            {"cmd": "subdivide"},
            {"cmd": "set_level", "level": 0},
            {"cmd": "layer_add", "name": "morph"},
            {"cmd": "brush", "brush": "draw", "points": [[-0.05, 0.5, 0.0], [0.08, 0.495, 0.0]], "radius": 0.16, "strength": 0.6},
            {"cmd": "brush", "brush": "clip-curve", "clip_mode": "stroke", "points": [[-0.2, 0.42, 0.0], [-0.08, 0.48, 0.0], [0.08, 0.48, 0.0], [0.2, 0.42, 0.0]], "radius": 0.15, "strength": 0.9},
            {"cmd": "deform", "action": "add", "kind": "taper", "axis": "y", "strength": 0.5},
            {"cmd": "deform", "action": "bake"},
            {"cmd": "mask_all"},
            {"cmd": "extract_shell", "thickness": 0.06, "smooth": 1, "source": "mask"},
            {"cmd": "thickness_check", "min_thickness": 0.3, "rays": 7, "cone_deg": 45, "mark": true}
        ]
    });
    let script_path = dir.join("script.json");
    std::fs::write(&script_path, serde_json::to_string_pretty(&script).unwrap()).unwrap();
    let out = run_ok(&["batch", script_path.to_str().unwrap()]);
    assert!(out.contains("brush clip-curve"), "{out}");
    assert!(
        out.contains("deform bake baked=1 levels_baked=3 higher_levels_kept=2"),
        "{out}"
    );
    assert!(out.contains("mask_all"), "{out}");
    assert!(out.contains("extract_shell subtool=1"), "{out}");
    assert!(out.contains("copy=true"), "{out}");
    assert!(out.contains("masks_copied="), "{out}");
    assert!(out.contains("layers_copied=1"), "{out}");
    assert!(out.contains("thickness_check"), "{out}");
    assert!(out.contains("rays=7 cone_deg=45"), "{out}");
    let fin = info(bdoc.to_str().unwrap());
    assert_eq!(fin["format_version"], 11);
    assert_eq!(fin["subtools"]["count"], 2);
    assert_eq!(fin["deformers"].as_array().unwrap().len(), 0);
    // The active subtool is the extracted shell, which has one level; the bake kept three
    // levels on the source subtool (checked in the batch log above).
    assert_eq!(fin["level_count"], 1);
}

#[test]
fn v16_bake_shell_copy_and_thickness_cli() {
    let dir = tmp_dir("features");

    // Bake keeps both higher levels and resamples the layer.
    let doc = dir.join("bake.gouge");
    let d = doc.to_str().unwrap();
    run_ok(&["new", d, "--shape", "sphere", "--res", "12"]);
    run_ok(&["subdivide", d]);
    run_ok(&["subdivide", d]);
    run_ok(&["set-level", d, "--level", "0"]);
    run_ok(&["layer-add", d, "--name", "morph"]);
    run_ok(&[
        "brush",
        d,
        "--brush",
        "draw",
        "--points=-0.05,0.5,0;0.08,0.495,0",
        "--radius",
        "0.16",
        "--strength",
        "0.6",
    ]);
    let layers_before = run_json(&["layers", d, "--json"]);
    assert!(layers_before["layers"][0]["blocks"].as_u64().unwrap() > 0);
    run_ok(&[
        "deform",
        d,
        "--kind",
        "taper",
        "--axis",
        "y",
        "--strength",
        "0.6",
    ]);
    let baked = run_json(&["deform", d, "--bake", "--json"]);
    assert_eq!(baked["action"], "bake");
    assert_eq!(baked["baked"], 1);
    assert_eq!(baked["levels_baked"], 3, "{baked}");
    assert_eq!(baked["higher_levels_kept"], 2, "{baked}");
    assert!(baked["layers_resampled"].as_u64().unwrap() >= 1);
    let lv = levels(d);
    assert_eq!(lv["count"], 3, "{lv}");
    assert_eq!(lv["active_level"], 0);
    assert_eq!(lv["levels"][2]["res"], 48.0, "{lv}");
    let layers_after = run_json(&["layers", d, "--json"]);
    assert_eq!(layers_after["layers"].as_array().unwrap().len(), 1);
    assert!(
        layers_after["layers"][0]["blocks"].as_u64().unwrap() > 0,
        "{layers_after}"
    );
    assert_eq!(info(d)["deformers"].as_array().unwrap().len(), 0);

    // Shell copy default carries the mask; --no-copy leaves the shell bare.
    let sdoc = dir.join("shell.gouge");
    let sd = sdoc.to_str().unwrap();
    run_ok(&["new", sd, "--shape", "sphere", "--res", "32"]);
    run_ok(&["mask-all", sd]);
    let copied = run_json(&[
        "extract-shell",
        sd,
        "--thickness",
        "0.06",
        "--smooth",
        "1",
        "--json",
    ]);
    assert_eq!(copied["copy"], true, "{copied}");
    assert!(copied["masks_copied"].as_u64().unwrap() > 0, "{copied}");
    assert_eq!(copied["color_cells"], 0, "{copied}");
    assert_eq!(copied["groups_copied"], 0, "{copied}");
    assert_eq!(copied["layers_copied"], 0, "{copied}");
    let sinfo = info(sd);
    assert_eq!(sinfo["subtools"]["count"], 2);
    assert!(
        sinfo["volume"]["mask_blocks"].as_u64().unwrap() > 0,
        "{sinfo}"
    );

    let ndoc = dir.join("nocopy.gouge");
    let nd = ndoc.to_str().unwrap();
    run_ok(&["new", nd, "--shape", "sphere", "--res", "32"]);
    run_ok(&["mask-all", nd]);
    let bare = run_json(&[
        "extract-shell",
        nd,
        "--thickness",
        "0.06",
        "--no-copy",
        "--json",
    ]);
    assert_eq!(bare["copy"], false, "{bare}");
    assert_eq!(bare["masks_copied"], 0);
    assert_eq!(bare["layers_copied"], 0);
    let ninfo = info(nd);
    assert_eq!(ninfo["subtools"]["count"], 2);
    assert_eq!(ninfo["volume"]["mask_blocks"], 0, "{ninfo}");
    assert_eq!(ninfo["volume"]["color_blocks"], 0, "{ninfo}");

    // Thin shell: multi-ray check reports rays, cone and void cells.
    let check = run_json(&[
        "thickness-check",
        sd,
        "--min-thickness",
        "0.3",
        "--rays",
        "7",
        "--cone-deg",
        "45",
        "--json",
    ]);
    assert_eq!(check["rays"], 7, "{check}");
    assert_eq!(check["cone_deg"], 45.0, "{check}");
    assert!(check["thin_cells"].as_u64().unwrap() > 0, "{check}");
    assert!(check["void_cells"].is_u64(), "{check}");
    let text = run_ok(&[
        "thickness-check",
        sd,
        "--min-thickness",
        "0.3",
        "--rays",
        "3",
        "--cone-deg",
        "20",
    ]);
    assert!(text.contains("3 ray(s) on a 20 degree cone"), "{text}");
    assert!(text.contains("void cells:"), "{text}");

    assert!(run_err(&["thickness-check", sd, "--rays", "0"]).contains("rays"));
    assert!(run_err(&["thickness-check", sd, "--rays", "10"]).contains("rays"));
    assert!(run_err(&["thickness-check", sd, "--cone-deg", "61"]).contains("cone"));
}
