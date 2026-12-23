//! v1.5.0 CLI tests: hard-surface brushes on a real mesh, deformers, shell extraction,
//! thickness and cavity check, and the matching batch steps.

use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_gouge");

fn tmp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("gouge-cli-v15-{tag}-{}", std::process::id()));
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

#[test]
fn v15_hard_surface_brushes_cli() {
    let dir = tmp_dir("brushes");
    let doc = dir.join("b.gouge");
    let d = doc.to_str().unwrap();
    run_ok(&["new", d, "--shape", "sphere", "--res", "32"]);

    // Help lists the new commands and brush names.
    let help = run_ok(&["--help"]);
    for cmd in ["deform", "extract-shell", "thickness-check"] {
        assert!(help.contains(cmd), "--help must list {cmd}");
    }
    let bhelp = run_ok(&["brush", "--help"]);
    for brush in [
        "hpolish",
        "planar",
        "trim-outer",
        "trim-inner",
        "clip-curve",
        "flatten-plane",
    ] {
        assert!(bhelp.contains(brush), "brush --help must list {brush}");
    }

    let strokes = [
        ("hpolish", "0,0.5,0;0.1,0.49,0;0.2,0.46,0", "0.18", "1.0"),
        ("planar", "0,0.5,0;0.1,0.49,0;0.2,0.46,0", "0.18", "1.0"),
        ("trim-outer", "0,0.5,0;0.1,0.49,0;0.2,0.46,0", "0.18", "1.0"),
        ("trim-inner", "0,0.5,0;0.1,0.49,0;0.2,0.46,0", "0.18", "1.0"),
        (
            "flatten-plane",
            "0,0.5,0;0.1,0.49,0;0.2,0.46,0",
            "0.18",
            "1.0",
        ),
        (
            "clip-curve",
            "0.05,0.48,0;0.15,0.46,0;0.25,0.4,0",
            "0.18",
            "1.0",
        ),
    ];
    for (i, (brush, points, radius, strength)) in strokes.iter().enumerate() {
        // Fresh sphere with a raised bump: every hard-surface brush has geometry to act on.
        let doc = dir.join(format!("b{i}.gouge"));
        let d = doc.to_str().unwrap();
        run_ok(&["new", d, "--shape", "sphere", "--res", "48"]);
        run_ok(&[
            "brush",
            d,
            "--brush",
            "draw",
            "--points",
            "0,0.5,0;0.1,0.49,0",
            "--radius",
            "0.18",
            "--strength",
            "0.9",
        ]);
        let before = info(d);
        assert_eq!(before["format_version"], 12);
        let tris = before["triangles"].as_u64().unwrap();
        let verts = before["vertices"].as_u64().unwrap();
        assert!(tris > 100 && verts > 100);
        let out = run_json(&[
            "brush",
            d,
            "--brush",
            brush,
            "--points",
            points,
            "--radius",
            radius,
            "--strength",
            strength,
            "--json",
        ]);
        let s = &out["strokes"][0];
        assert_eq!(s["brush"].as_str(), Some(*brush), "{brush} brush name");
        assert!(
            s["blocks_changed"].as_u64().unwrap() > 0,
            "{brush} must change blocks: {out}"
        );
        if *brush != "clip-curve" {
            assert!(s["dabs"].as_u64().unwrap() > 0, "{brush} dabs: {out}");
        }
        assert!(
            out["undo_depth"].as_u64().unwrap() >= 1,
            "{brush} undo step"
        );
        let now = info(d);
        assert_eq!(now["format_version"], 12);
        let t2 = now["triangles"].as_u64().unwrap();
        let v2 = now["vertices"].as_u64().unwrap();
        assert!(
            t2 != tris || v2 != verts,
            "{brush} must change the extracted mesh ({tris}/{verts} -> {t2}/{v2})"
        );
    }

    // Errors for bad brush options.
    assert!(run_err(&["brush", d, "--brush", "warp", "--points", "0,0.5,0"]).contains("warp"));
}

#[test]
fn v15_deform_shell_and_thickness_cli() {
    let dir = tmp_dir("tools");
    let doc = dir.join("t.gouge");
    let d = doc.to_str().unwrap();
    run_ok(&["new", d, "--shape", "sphere", "--res", "32"]);

    // Mask a region on the top of the sphere.
    run_ok(&[
        "brush",
        d,
        "--brush",
        "mask",
        "--points",
        "0,0.47,0;0.1,0.45,0;0.2,0.4,0",
        "--radius",
        "0.18",
        "--strength",
        "0.9",
    ]);

    // Deformers: add, edit, add, remove, list, bake.
    let added = run_json(&[
        "deform",
        d,
        "--kind",
        "twist",
        "--axis",
        "y",
        "--strength",
        "0.6",
        "--json",
    ]);
    assert_eq!(added["action"], "add");
    assert_eq!(added["deformers"].as_array().unwrap().len(), 1);
    assert_eq!(added["deformers"][0]["kind"], "twist");
    assert_eq!(added["deformers"][0]["axis"], "y");
    assert!((added["deformers"][0]["strength"].as_f64().unwrap() - 0.6).abs() < 1e-5);
    assert_eq!(added["undo_depth"], 1);

    let edited = run_json(&[
        "deform",
        d,
        "--set",
        "0",
        "--kind",
        "bend",
        "--axis",
        "x",
        "--strength",
        "0.4",
        "--json",
    ]);
    assert_eq!(edited["deformers"][0]["kind"], "bend");
    assert_eq!(edited["deformers"][0]["axis"], "x");
    let added2 = run_json(&[
        "deform",
        d,
        "--kind",
        "squash",
        "--axis",
        "z",
        "--strength",
        "-0.5",
        "--json",
    ]);
    assert_eq!(added2["deformers"].as_array().unwrap().len(), 2);
    let listed = run_json(&["deform", d, "--list", "--json"]);
    assert_eq!(listed["deformers"].as_array().unwrap().len(), 2);
    let removed = run_json(&["deform", d, "--remove", "1", "--json"]);
    assert_eq!(removed["deformers"].as_array().unwrap().len(), 1);
    let shown = info(d);
    assert_eq!(shown["deformers"].as_array().unwrap().len(), 1);
    assert_eq!(shown["deformers"][0]["kind"], "bend");

    // Shell extraction from the masked region: a new subtool with bounds and triangles.
    let tris_before = shown["triangles"].as_u64().unwrap();
    let shell = run_json(&[
        "extract-shell",
        d,
        "--thickness",
        "0.08",
        "--smooth",
        "2",
        "--source",
        "mask",
        "--no-copy",
        "--json",
    ]);
    assert_eq!(shell["source"], "mask");
    assert_eq!(shell["subtool"], 1);
    assert!((shell["thickness_mm"].as_f64().unwrap() - 8.0).abs() < 1e-3);
    assert!(shell["region_cells"].as_u64().unwrap() > 50, "{shell}");
    assert!(shell["active_blocks"].as_u64().unwrap() > 0);
    assert!(shell["triangles"].as_u64().unwrap() > 0);
    assert!(shell["bounds"].is_array());
    let after = info(d);
    assert_eq!(after["subtools"]["count"], 2);
    assert_eq!(after["subtools"]["active"], 1);
    assert_ne!(after["triangles"].as_u64().unwrap(), tris_before);

    // Thickness and cavity check on the thin shell: reports thin cells and regions.
    let check = run_json(&[
        "thickness-check",
        d,
        "--min-thickness",
        "0.3",
        "--cavity-threshold",
        "1.0",
        "--max-regions",
        "4",
        "--json",
    ]);
    assert!(check["cells_checked"].as_u64().unwrap() > 50, "{check}");
    assert!(check["thin_cells"].as_u64().unwrap() > 0, "{check}");
    assert!(check["thin_percent"].as_f64().unwrap() > 0.0);
    assert!(check["region_count"].as_u64().unwrap() >= 1);
    assert!(!check["thin_regions"].as_array().unwrap().is_empty());
    assert!(check["thin_regions"].as_array().unwrap().len() <= 4);
    assert!(check["min_measured"].as_f64().unwrap() < 0.3);

    // Marking the thin cells paints the protection mask.
    let mask_before = info(d)["volume"]["mask_blocks"].as_u64().unwrap_or(0);
    let marked = run_json(&[
        "thickness-check",
        d,
        "--min-thickness",
        "0.3",
        "--mark",
        "--json",
    ]);
    assert!(marked["masked_cells"].as_u64().unwrap() > 0, "{marked}");
    let mask_after = info(d)["volume"]["mask_blocks"].as_u64().unwrap_or(0);
    assert!(
        mask_after > mask_before,
        "mark paints the mask: {mask_before} -> {mask_after}"
    );

    // Bake the remaining deformer into the base subtool? The active subtool is the shell; switch
    // back by checking the base via a batch-style bake on a fresh doc.
    let doc2 = dir.join("d2.gouge");
    let d2 = doc2.to_str().unwrap();
    run_ok(&["new", d2, "--shape", "sphere", "--res", "24"]);
    run_ok(&[
        "deform",
        d2,
        "--kind",
        "taper",
        "--axis",
        "y",
        "--strength",
        "0.5",
    ]);
    let baked = run_json(&["deform", d2, "--bake", "--json"]);
    assert_eq!(baked["action"], "bake");
    assert_eq!(baked["baked"].as_u64(), Some(1));
    assert!(baked["active_blocks"].as_u64().unwrap() > 0);
    assert_eq!(info(d2)["deformers"].as_array().unwrap().len(), 0);

    // Errors: bad kind, bad thickness, missing mask, no deformers to bake.
    assert!(run_err(&["deform", d2, "--kind", "warp"]).contains("warp"));
    assert!(run_err(&["deform", d2, "--bake"]).contains("no deformers"));
    assert!(run_err(&["extract-shell", d2, "--thickness", "0"]).contains("thickness"));
    assert!(run_err(&["thickness-check", d2, "--min-thickness", "2"]).contains("thickness"));
    assert!(run_err(&["extract-shell", d2]).contains("mask"));
}

#[test]
fn v15_batch_steps() {
    let dir = tmp_dir("batch");
    let doc = dir.join("b.gouge");
    let script = json!({
        "steps": [
            {"cmd": "new", "shape": "sphere", "res": 24, "path": doc.to_str().unwrap()},
            {"cmd": "brush", "brush": "hpolish", "points": [[0.0, 0.5, 0.0], [0.1, 0.49, 0.0], [0.2, 0.46, 0.0]], "radius": 0.16, "strength": 0.9},
            {"cmd": "brush", "brush": "clip-curve", "points": [[0.05, 0.48, 0.0], [0.15, 0.46, 0.0], [0.25, 0.4, 0.0]], "radius": 0.2, "strength": 0.9},
            {"cmd": "deform", "action": "add", "kind": "bend", "axis": "x", "strength": 0.5},
            {"cmd": "deform", "action": "set", "index": 0, "kind": "twist", "axis": "y", "strength": 0.4},
            {"cmd": "deform", "action": "bake"},
            {"cmd": "mask_all"},
            {"cmd": "extract_shell", "thickness": 0.1, "smooth": 1, "source": "mask"},
            {"cmd": "thickness_check", "min_thickness": 0.3, "cavity_threshold": 1.0, "max_regions": 4, "mark": true}
        ]
    });
    let script_path = dir.join("script.json");
    std::fs::write(&script_path, serde_json::to_string_pretty(&script).unwrap()).unwrap();
    let stdout = run_ok(&["batch", script_path.to_str().unwrap()]);
    assert!(stdout.contains("brush hpolish dabs="), "{stdout}");
    assert!(stdout.contains("brush clip-curve"), "{stdout}");
    assert!(stdout.contains("deform add count=1"), "{stdout}");
    assert!(stdout.contains("deform set count=1"), "{stdout}");
    assert!(stdout.contains("extract_shell subtool=1"), "{stdout}");
    assert!(stdout.contains("thickness_check"), "{stdout}");
    assert!(stdout.contains("deform bake"), "{stdout}");

    let fin = info(doc.to_str().unwrap());
    assert_eq!(fin["format_version"], 12);
    assert_eq!(fin["subtools"]["count"], 2);
    assert_eq!(fin["deformers"].as_array().unwrap().len(), 0);
    assert!(fin["volume"]["mask_blocks"].as_u64().unwrap() > 0);
}
