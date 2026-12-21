//! v1.2.0 CLI tests: new brushes, falloff curve flags, mask all / blur, delete lower levels,
//! map baking and the matching batch steps.

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_gouge");

fn tmp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("gouge-cli-v12-{tag}-{}", std::process::id()));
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

fn png_size(path: &Path) -> (u32, u32) {
    let bytes = std::fs::read(path).expect("read png");
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n", "PNG signature");
    let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    (w, h)
}

#[test]
fn v12_cli_brushes_curve_masks_levels_and_batch() {
    let dir = tmp_dir("cmds");
    let doc = dir.join("s.gouge");
    let d = doc.to_str().unwrap();
    run_ok(&["new", d, "--shape", "sphere", "--res", "24"]);

    // The help lists the new commands and brushes.
    let help = run_ok(&["--help"]);
    for cmd in ["delete-lower", "mask-blur", "mask-all", "bake"] {
        assert!(help.contains(cmd), "--help must list {cmd}");
    }
    let brush_help = run_ok(&["brush", "--help"]);
    for b in ["clay", "trim", "polish", "curve"] {
        assert!(brush_help.contains(b), "brush --help must mention {b}");
    }

    // New brushes work from the CLI and report changed blocks.
    for brush in ["clay", "trim", "polish"] {
        let v = run_json(&[
            "brush",
            d,
            "--brush",
            brush,
            "--points",
            "0,0.5,0",
            "--radius",
            "0.2",
            "--strength",
            "0.8",
            "--json",
        ]);
        let changed = v["strokes"][0]["blocks_changed"].as_u64().unwrap();
        assert!(changed > 0, "{brush}: {v}");
    }
    // Falloff curve flags.
    let v = run_json(&[
        "brush",
        d,
        "--brush",
        "inflate",
        "--points",
        "0.5,0,0",
        "--radius",
        "0.2",
        "--falloff",
        "curve",
        "--falloff-curve",
        "0:1,0.5:0.4,1:0",
        "--json",
    ]);
    assert!(
        v["strokes"][0]["blocks_changed"].as_u64().unwrap() > 0,
        "{v}"
    );
    let err = run_err(&["brush", d, "--points", "0.5,0,0", "--falloff", "curve"]);
    assert!(err.contains("--falloff-curve"), "{err}");
    let err = run_err(&[
        "brush",
        d,
        "--points",
        "0.5,0,0",
        "--falloff",
        "curve",
        "--falloff-curve",
        "0.3:1,1:0",
    ]);
    assert!(err.contains("x = 0"), "{err}");
    // A stroke spec file carries the curve points too.
    let spec_path = dir.join("spec.json");
    std::fs::write(
        &spec_path,
        json!({
            "brush": "inflate",
            "radius": 0.15,
            "strength": 0.7,
            "falloff": "curve",
            "falloff_curve": [[0.0, 1.0], [0.4, 0.5], [1.0, 0.0]],
            "strokes": [{"points": [[0.0, -0.5, 0.0]]}]
        })
        .to_string(),
    )
    .unwrap();
    let v = run_json(&[
        "brush",
        d,
        "--stroke",
        spec_path.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(v["strokes"].as_array().unwrap().len(), 1);

    // Mask commands.
    run_ok(&[
        "brush",
        d,
        "--brush",
        "mask",
        "--points",
        "0,0.5,0",
        "--radius",
        "0.15",
        "--strength",
        "1",
    ]);
    let blurred = run_json(&["mask-blur", d, "--steps", "2", "--json"]);
    assert_eq!(blurred["action"], "blur mask");
    assert!(blurred["mask_blocks"].as_u64().unwrap() > 0, "{blurred}");
    let all = run_json(&["mask-all", d, "--json"]);
    assert!(all["protected_cells"].as_u64().unwrap() > 100, "{all}");
    run_ok(&["mask-clear", d]);
    let info = run_json(&["info", d, "--json"]);
    assert_eq!(info["volume"]["mask_blocks"], 0);

    // Multires: subdivide twice, step to level 1, delete lower levels.
    run_ok(&["subdivide", d]);
    run_ok(&["subdivide", d]);
    run_ok(&["set-level", d, "--level", "1"]);
    let before = run_json(&["levels", d, "--json"]);
    let bounds = run_json(&["levels", d, "--json"]);
    assert_eq!(bounds["count"], 3);
    let lowered = run_json(&["delete-lower", d, "--json"]);
    assert_eq!(lowered["levels"]["count"], 2);
    assert_eq!(lowered["levels"]["active_level"], 0);
    assert_eq!(
        lowered["levels"]["levels"][0]["res"],
        before["levels"][1]["res"]
    );
    let levels = run_json(&["levels", d, "--json"]);
    assert_eq!(levels["count"], 2);
    assert_eq!(levels["active_level"], 0);
    let err = run_err(&["delete-lower", d]);
    assert!(err.contains("no lower levels"), "{err}");

    // Batch script: curve stroke, mask all + blur, bake, and delete_lower step.
    let batch = dir.join("batch.json");
    let maps = dir.join("batch-maps");
    std::fs::write(
        &batch,
        json!({
            "steps": [
                {"cmd": "open", "path": d},
                {"cmd": "brush", "brush": "clay", "points": [[0.0, 0.5, 0.0]], "radius": 0.15, "strength": 0.6},
                {"cmd": "brush", "brush": "inflate", "points": [[0.0, 0.5, 0.0]], "falloff": "curve", "falloff_curve": "0:1,0.5:0.5,1:0"},
                {"cmd": "mask_all"},
                {"cmd": "mask_blur", "steps": 1},
                {"cmd": "mask_clear"},
                {"cmd": "mask_all"},
                {"cmd": "mask_blur", "steps": 1},
                {"cmd": "mask_clear"},
                {"cmd": "bake", "out": maps.to_str().unwrap(), "res": 24, "maps": "normal,cavity"},
                {"cmd": "save", "path": d}
            ]
        })
        .to_string(),
    )
    .unwrap();
    let out = run_ok(&["batch", batch.to_str().unwrap()]);
    assert!(out.contains("mask_all protected_cells="), "{out}");
    assert!(out.contains("mask_blur steps=1"), "{out}");
    assert!(out.contains("bake 2 map(s) 24x24"), "{out}");
    assert!(maps.join("normal.png").exists());
    assert!(maps.join("cavity.png").exists());
    assert!(!maps.join("ao.png").exists());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v12_cli_bake_writes_png_maps() {
    let dir = tmp_dir("bake");
    let doc = dir.join("b.gouge");
    let d = doc.to_str().unwrap();
    run_ok(&["new", d, "--shape", "sphere", "--res", "32"]);
    let out_dir = dir.join("front");
    let v = run_json(&[
        "bake",
        d,
        "--out",
        out_dir.to_str().unwrap(),
        "--res",
        "48",
        "--view",
        "front",
        "--maps",
        "normal,ao,cavity",
        "--json",
    ]);
    assert_eq!(v["resolution"], 48);
    assert_eq!(v["view"], "front");
    assert!(v["threads"].as_u64().unwrap() >= 1);
    let files = v["files"].as_array().unwrap();
    assert_eq!(files.len(), 3);
    let expected = ["normal.png", "ao.png", "cavity.png"];
    for (i, f) in files.iter().enumerate() {
        assert_eq!(f["file"], expected[i]);
        assert_eq!(f["width"], 48);
        assert_eq!(f["height"], 48);
        let path = out_dir.join(expected[i]);
        assert_eq!(png_size(&path), (48, 48), "{}", expected[i]);
        assert_eq!(
            std::fs::metadata(&path).unwrap().len(),
            f["bytes"].as_u64().unwrap()
        );
        assert!(f["bytes"].as_u64().unwrap() > 100);
    }
    assert!(v["hits"].as_u64().unwrap() > 500, "{v}");
    let cov = v["coverage"].as_f64().unwrap();
    assert!((0.2..0.9).contains(&cov), "coverage {cov}");
    assert!(v["bake_ms"].as_f64().unwrap() >= 0.0);

    // Text output names the files and sizes.
    let text = run_ok(&[
        "bake",
        d,
        "--out",
        out_dir.to_str().unwrap(),
        "--res",
        "24",
        "--maps",
        "ao",
    ]);
    assert!(text.contains("ao.png"), "{text}");
    assert!(text.contains("24x24"), "{text}");
    assert!(out_dir.join("ao.png").exists());

    // Determinism: the same bake twice gives byte-identical PNGs.
    let a = dir.join("a");
    let b = dir.join("b");
    for out in [&a, &b] {
        run_ok(&[
            "bake",
            d,
            "--out",
            out.to_str().unwrap(),
            "--res",
            "32",
            "--maps",
            "normal,ao,cavity",
        ]);
    }
    for name in ["normal.png", "ao.png", "cavity.png"] {
        assert_eq!(
            std::fs::read(a.join(name)).unwrap(),
            std::fs::read(b.join(name)).unwrap(),
            "{name} is deterministic"
        );
    }

    // Errors for bad options.
    let err = run_err(&[
        "bake",
        d,
        "--out",
        out_dir.to_str().unwrap(),
        "--view",
        "iso",
    ]);
    assert!(err.contains("unknown view"), "{err}");
    let err = run_err(&[
        "bake",
        d,
        "--out",
        out_dir.to_str().unwrap(),
        "--maps",
        "lava",
    ]);
    assert!(err.contains("unknown map"), "{err}");
    let err = run_err(&["bake", d, "--out", out_dir.to_str().unwrap(), "--res", "8"]);
    assert!(err.contains("resolution"), "{err}");

    let _ = std::fs::remove_dir_all(&dir);
}
