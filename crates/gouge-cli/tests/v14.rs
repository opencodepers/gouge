//! v1.4.0 CLI tests: surface curves (add, list, edit handles, apply, remove), dynamic topology,
//! painted mask export/import through the UV layout, material preview render flags and the
//! matching batch steps.

use gouge_core::bake::decode_png_map;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_gouge");

fn tmp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("gouge-cli-v14-{tag}-{}", std::process::id()));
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

/// `(width, height, bit_depth, color_type)` from a PNG IHDR.
fn png_info(path: &Path) -> (u32, u32, u8, u8) {
    let bytes = std::fs::read(path).expect("read png");
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n", "PNG signature");
    let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    (w, h, bytes[24], bytes[25])
}

fn info(doc: &Path) -> Value {
    run_json(&["info", doc.to_str().unwrap(), "--json"])
}

fn curve_points() -> &'static str {
    "0,0.5,0;0.1,0.49,0.02;0.2,0.46,0.05"
}

#[test]
fn v14_curve_add_edit_apply_remove() {
    let dir = tmp_dir("curve");
    let doc = dir.join("s.gouge");
    let d = doc.to_str().unwrap();
    run_ok(&["new", d, "--shape", "sphere", "--res", "24"]);

    // Help lists the new commands and options.
    let help = run_ok(&["--help"]);
    for cmd in ["curve", "dyn-topo", "mask-export", "mask-import"] {
        assert!(help.contains(cmd), "--help must list {cmd}");
    }
    let chelp = run_ok(&["curve", "--help"]);
    for flag in [
        "--points",
        "--closed",
        "--edit",
        "--point",
        "--pos",
        "--in",
        "--out",
        "--add-point",
        "--remove-point",
        "--apply",
        "--remove",
        "--list",
    ] {
        assert!(chelp.contains(flag), "curve --help must list {flag}");
    }
    let bhelp = run_ok(&["brush", "--help"]);
    assert!(bhelp.contains("--dyn-topo"));
    let rhelp = run_ok(&["render", "--help"]);
    for flag in ["--preview", "--cavity", "--curvature"] {
        assert!(rhelp.contains(flag), "render --help must list {flag}");
    }

    // Adding a curve reports its summary and does not change the mesh.
    let tri_before = info(&doc)["triangles"].as_u64().unwrap();
    let added = run_json(&[
        "curve",
        d,
        "--points",
        curve_points(),
        "--name",
        "brow",
        "--radius",
        "0.12",
        "--strength",
        "0.6",
        "--json",
    ]);
    let c = &added["curve"];
    assert_eq!(c["index"], 0);
    assert_eq!(c["name"], "brow");
    assert_eq!(c["points"], 3);
    assert_eq!(c["closed"], false);
    assert_eq!(c["brush"], "draw");
    assert_eq!(c["samples"], 12);
    assert_eq!(c["sample_points"], 25);
    assert!((c["radius"].as_f64().unwrap() - 0.12).abs() < 1e-6);
    assert!(c["length"].as_f64().unwrap() > 0.1, "length {c}");
    assert_eq!(added["undo_depth"], 1);
    assert!(added["saved_bytes"].as_u64().unwrap() > 0);
    assert_eq!(
        info(&doc)["triangles"].as_u64().unwrap(),
        tri_before,
        "a curve alone does not change the surface"
    );

    // Text list and JSON list agree.
    let listed = run_ok(&["curve", d, "--list"]);
    assert!(listed.contains("curve 0: brow"), "{listed}");
    let list = run_json(&["curve", d, "--list", "--json"]);
    assert_eq!(list["count"], 1);
    assert_eq!(list["curves"][0]["name"], "brow");

    // Edit: move a point, drag its out handle, close the curve, change samples.
    let edited = run_json(&[
        "curve",
        d,
        "--edit",
        "0",
        "--point",
        "1",
        "--pos",
        "-0.1,0.5,0.0",
        "--out",
        "0.03,0.06,0",
        "--closed",
        "--samples",
        "8",
        "--json",
    ]);
    let c = &edited["curve"];
    assert_eq!(c["closed"], true);
    assert_eq!(c["samples"], 8);
    assert_eq!(c["sample_points"], 24);
    assert_eq!(c["points"], 3);
    assert!(
        c["length"].as_f64().unwrap() > added["curve"]["length"].as_f64().unwrap(),
        "closing the curve makes it longer"
    );

    // Insert and remove a control point, change brush settings.
    let edited = run_json(&[
        "curve",
        d,
        "--edit",
        "0",
        "--add-point",
        "1:0,0.52,0.01",
        "--json",
    ]);
    assert_eq!(edited["curve"]["points"], 4);
    let edited = run_json(&[
        "curve",
        d,
        "--edit",
        "0",
        "--remove-point",
        "1",
        "--brush",
        "inflate",
        "--strength",
        "-0.4",
        "--name",
        "ridge",
        "--samples",
        "12",
        "--json",
    ]);
    let c = &edited["curve"];
    assert_eq!(c["points"], 3);
    assert_eq!(c["name"], "ridge");
    assert_eq!(c["brush"], "inflate");
    assert!((c["strength"].as_f64().unwrap() + 0.4).abs() < 1e-6);
    // Each CLI call opens the document fresh, so the edit is one undo step in this process.
    assert_eq!(edited["undo_depth"], 1);

    // Sculpt along the existing curve: the stroke runs along the whole spline.
    let applied = run_json(&["curve", d, "--apply", "0", "--json"]);
    let s = &applied["stroke"];
    assert_eq!(s["brush"], "curve inflate");
    assert!(s["dabs"].as_u64().unwrap() >= 4, "dabs {s}");
    assert!(s["blocks_changed"].as_u64().unwrap() > 0);
    assert_eq!(s["dyn_topo_steps"], 0);
    assert!(s["dyn_topo_res"].is_null());
    assert_eq!(applied["curve"]["name"], "ridge");
    let tri_after = info(&doc)["triangles"].as_u64().unwrap();
    assert_ne!(
        tri_after, tri_before,
        "sculpting along the curve changes the mesh"
    );

    // Add a second curve and sculpt along it in one command with --apply.
    let added2 = run_json(&[
        "curve",
        d,
        "--points",
        "0,0.5,0;0.15,0.47,0.03",
        "--brush",
        "draw",
        "--radius",
        "0.1",
        "--strength",
        "0.5",
        "--apply",
        "--json",
    ]);
    assert_eq!(added2["curve"]["index"], 1);
    assert_eq!(added2["curve"]["name"], "curve 2");
    assert_eq!(added2["stroke"]["brush"], "curve draw");
    assert!(added2["stroke"]["blocks_changed"].as_u64().unwrap() > 0);
    assert!(added2["stroke"]["dabs"].as_u64().unwrap() >= 3);
    let list = run_json(&["curve", d, "--list", "--json"]);
    assert_eq!(list["count"], 2);

    // Remove the first curve; it is saved in the document.
    let removed = run_json(&["curve", d, "--remove", "0", "--json"]);
    assert_eq!(removed["removed"]["name"], "ridge");
    let list = run_json(&["curve", d, "--list", "--json"]);
    assert_eq!(list["count"], 1);
    assert_eq!(list["curves"][0]["name"], "curve 2");
    let listed = run_ok(&["curve", d, "--list"]);
    assert!(!listed.contains("ridge"), "removed curve is gone: {listed}");

    // Error cases.
    assert!(run_err(&["curve", d]).contains("--points"));
    assert!(run_err(&["curve", d, "--apply"]).contains("index"));
    assert!(run_err(&["curve", d, "--apply", "9"]).contains("does not exist"));
    assert!(run_err(&["curve", d, "--points", "1,2", "--json"]).contains("bad point"));
    assert!(
        run_err(&["curve", d, "--points", curve_points(), "--brush", "nope"])
            .contains("unknown brush")
    );
    assert!(run_err(&["curve", d, "--edit", "0", "--name", "  "]).contains("empty"));
    assert!(run_err(&["curve", d, "--edit", "5", "--name", "x"]).contains("does not exist"));
    assert!(run_err(&["curve", d, "--edit", "0", "--remove-point", "0"])
        .to_lowercase()
        .contains("at least 2"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v14_dynamic_topology_refines_in_place_and_keeps_layers() {
    let dir = tmp_dir("dyntopo");
    let doc = dir.join("s.gouge");
    let d = doc.to_str().unwrap();
    run_ok(&["new", d, "--shape", "sphere", "--res", "24"]);

    // Defaults: off.
    let shown = run_json(&["dyn-topo", d, "--json"]);
    assert_eq!(shown["enabled"], false);
    assert_eq!(shown["min_radius_voxels"], 4.0);
    assert_eq!(shown["max_res"], 1024.0);
    assert_eq!(shown["max_steps"], 3);
    assert_eq!(shown["res"], 24.0);
    assert_eq!(shown["level"], 0);
    assert!(shown["refined_res"].is_null());

    // A sculpt layer with recorded detail on the base level.
    run_ok(&["layer-add", d, "--name", "detail"]);
    let st = run_json(&[
        "brush",
        d,
        "--brush",
        "draw",
        "--points",
        "0,0.5,0",
        "--radius",
        "0.12",
        "--strength",
        "0.6",
        "--json",
    ]);
    assert!(st["strokes"][0]["blocks_changed"].as_u64().unwrap() > 0);
    let layers = run_json(&["layers", d, "--json"]);
    let blocks_before = layers["layers"][0]["blocks"].as_u64().unwrap();
    assert!(blocks_before > 0);
    assert_eq!(layers["layers"][0]["recording"], true);

    // Turn it on and set the ranges.
    let set = run_json(&[
        "dyn-topo",
        d,
        "--enable",
        "--min-radius-voxels",
        "5",
        "--max-res",
        "96",
        "--max-steps",
        "2",
        "--json",
    ]);
    assert_eq!(set["enabled"], true);
    assert_eq!(set["min_radius_voxels"], 5.0);
    assert_eq!(set["max_res"], 96.0);
    assert_eq!(set["max_steps"], 2);
    // Bad ranges fail cleanly.
    assert!(run_err(&["dyn-topo", d, "--min-radius-voxels", "0.2"]).contains("min_radius_voxels"));
    assert!(run_err(&["dyn-topo", d, "--max-res", "4"]).contains("max_res"));
    assert!(run_err(&["dyn-topo", d, "--max-steps", "9"]).contains("max_steps"));

    // A tiny draw stroke on the untouched front pole refines the active level in place:
    // 0.02 * 24 = 0.48 voxels, 0.02 * 48 = 0.96, 0.02 * 96 = 1.92, capped at 96 (2 steps).
    let out = run_json(&[
        "brush",
        d,
        "--brush",
        "draw",
        "--points",
        "0,0,0.5",
        "--radius",
        "0.02",
        "--strength",
        "0.8",
        "--json",
    ]);
    let s = &out["strokes"][0];
    assert_eq!(s["dyn_topo_steps"], 2, "stroke stats: {s}");
    assert_eq!(s["dyn_topo_res"], 96.0);
    assert!(
        s["blocks_changed"].as_u64().unwrap() > 0,
        "the stroke sculpts"
    );
    assert_eq!(out["resolution"], 96.0);
    assert!(out["triangles"].as_u64().unwrap() > 500);

    // The level stayed at index 0 and the sculpt layer survived (resampled, still recording).
    let levels = run_json(&["levels", d, "--json"]);
    assert_eq!(levels["count"], 1);
    assert_eq!(levels["levels"][0]["res"], 96.0);
    let layers = run_json(&["layers", d, "--json"]);
    assert_eq!(layers["layers"].as_array().unwrap().len(), 1);
    assert_eq!(layers["layers"][0]["name"], "detail");
    assert_eq!(layers["layers"][0]["level"], 0);
    assert_eq!(layers["layers"][0]["selected"], true);
    assert_eq!(layers["layers"][0]["recording"], true);
    assert!(layers["layers"][0]["blocks"].as_u64().unwrap() >= blocks_before);
    // The text output reports the refinement.
    let text = run_ok(&["dyn-topo", d]);
    assert!(text.contains("dynamic topology: on"), "{text}");
    assert!(text.contains("res 96"), "{text}");

    // Explicit refine doubles the resolution in place once.
    let refined = run_json(&["dyn-topo", d, "--refine", "--json"]);
    assert_eq!(refined["refined_res"], 192.0);
    assert_eq!(refined["res"], 192.0);
    assert_eq!(refined["level_count"], 1);
    let layers = run_json(&["layers", d, "--json"]);
    assert_eq!(layers["layers"][0]["name"], "detail");
    assert!(layers["layers"][0]["blocks"].as_u64().unwrap() > 0);

    // --dyn-topo on the brush command enables the setting and refines before the stroke.
    let doc2 = dir.join("s2.gouge");
    let d2 = doc2.to_str().unwrap();
    run_ok(&["new", d2, "--shape", "sphere", "--res", "24"]);
    let out = run_json(&[
        "brush",
        d2,
        "--brush",
        "draw",
        "--points",
        "0,0,0.5",
        "--radius",
        "0.02",
        "--strength",
        "0.8",
        "--dyn-topo",
        "--dyn-min-radius-voxels",
        "5",
        "--dyn-max-res",
        "48",
        "--json",
    ]);
    assert_eq!(out["strokes"][0]["dyn_topo_steps"], 1);
    assert_eq!(out["strokes"][0]["dyn_topo_res"], 48.0);
    assert_eq!(out["resolution"], 48.0);
    let shown = run_json(&["dyn-topo", d2, "--json"]);
    assert_eq!(
        shown["enabled"], true,
        "the setting is saved on the document"
    );
    // Mask brushes never refine.
    let out = run_json(&[
        "brush",
        d2,
        "--brush",
        "mask",
        "--points",
        "0,0,0.5",
        "--radius",
        "0.01",
        "--strength",
        "0.5",
        "--dyn-max-res",
        "192",
        "--json",
    ]);
    assert_eq!(out["strokes"][0]["dyn_topo_steps"], 0);
    assert_eq!(out["resolution"], 48.0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v14_mask_export_and_import_through_uv() {
    let dir = tmp_dir("mask");
    let doc = dir.join("s.gouge");
    let d = doc.to_str().unwrap();
    run_ok(&["new", d, "--shape", "sphere", "--res", "24"]);

    // Without a UV layout both commands refuse with a clear message.
    let err = run_err(&["mask-export", d, "--out", dir.join("m").to_str().unwrap()]);
    assert!(err.contains("no UV layout"), "{err}");
    let err = run_err(&[
        "mask-import",
        d,
        "--png",
        dir.join("none.png").to_str().unwrap(),
    ]);
    assert!(err.contains("no UV layout"), "{err}");

    run_ok(&["unwrap", d, "--atlas", "256"]);
    run_ok(&["mask-all", d]);

    // Export: 8-bit greyscale PNG with white masked texels.
    let export_dir = dir.join("m");
    let exported = run_json(&[
        "mask-export",
        d,
        "--out",
        export_dir.to_str().unwrap(),
        "--res",
        "64",
        "--json",
    ]);
    assert_eq!(exported["resolution"], 64);
    assert!(exported["bytes"].as_u64().unwrap() > 50);
    assert!(exported["masked_cells"].as_u64().unwrap() > 0);
    assert!(exported["mask_blocks"].as_u64().unwrap() > 0);
    assert!(exported["ms"].as_f64().unwrap() >= 0.0);
    let png_path = export_dir.join("mask.png");
    assert_eq!(
        exported["file"].as_str().unwrap(),
        png_path.to_str().unwrap()
    );
    assert_eq!(png_info(&png_path), (64, 64, 8, 0));
    let png_bytes = std::fs::read(&png_path).unwrap();
    let (w, h, gray, data) = decode_png_map(&png_bytes).unwrap();
    assert_eq!((w, h), (64, 64));
    assert!(gray);
    assert!(
        data.iter().any(|&v| v >= 250),
        "fully masked texels are white"
    );
    // Export is deterministic.
    let again = json!(run_json(&[
        "mask-export",
        d,
        "--out",
        export_dir.to_str().unwrap(),
        "--res",
        "64",
        "--json",
    ]));
    assert_eq!(again["bytes"], exported["bytes"]);

    // Import into a fresh document with the same UV layout.
    let doc2 = dir.join("s2.gouge");
    let d2 = doc2.to_str().unwrap();
    run_ok(&["new", d2, "--shape", "sphere", "--res", "24"]);
    run_ok(&["unwrap", d2, "--atlas", "256"]);
    assert!(info(&doc2)["volume"]["mask_blocks"].as_u64().unwrap() == 0);
    let imported = run_json(&[
        "mask-import",
        d2,
        "--png",
        png_path.to_str().unwrap(),
        "--json",
    ]);
    assert!(imported["cells"].as_u64().unwrap() > 100, "{imported}");
    assert!(imported["protected_cells"].as_u64().unwrap() > 0);
    assert!(imported["mask_blocks"].as_u64().unwrap() > 0);
    assert!(imported["undo_depth"].as_u64().unwrap() >= 1);
    // The mask is saved in the document.
    let reloaded = info(&doc2);
    assert!(reloaded["volume"]["mask_blocks"].as_u64().unwrap() > 0);

    // Exporting the imported mask gives a compatible image again.
    let dir2 = dir.join("m2");
    let exported2 = run_json(&[
        "mask-export",
        d2,
        "--out",
        dir2.to_str().unwrap(),
        "--res",
        "64",
        "--json",
    ]);
    assert!(exported2["masked_cells"].as_u64().unwrap() > 0);
    let data2 = decode_png_map(&std::fs::read(dir2.join("mask.png")).unwrap())
        .unwrap()
        .3;
    assert!(data.iter().filter(|&&v| v > 0).count() > 0);
    assert!(data2.iter().filter(|&&v| v > 0).count() > 0);

    // Errors: bad resolution, missing PNG, stale layout after a stroke.
    let err = run_err(&[
        "mask-export",
        d,
        "--out",
        export_dir.to_str().unwrap(),
        "--res",
        "8",
    ]);
    assert!(err.contains("16 and 4096"), "{err}");
    let err = run_err(&[
        "mask-import",
        d2,
        "--png",
        dir.join("missing.png").to_str().unwrap(),
    ]);
    assert!(err.contains("cannot read"), "{err}");
    // Clear the imported mask first: Draw is mask-aware, so a fully masked mesh would not move
    // and the layout would stay valid.
    run_ok(&["mask-clear", d2]);
    run_ok(&[
        "brush",
        d2,
        "--brush",
        "draw",
        "--points",
        "0,0.5,0",
        "--radius",
        "0.15",
        "--strength",
        "0.7",
    ]);
    let err = run_err(&["mask-export", d2, "--out", export_dir.to_str().unwrap()]);
    assert!(err.contains("does not match the mesh"), "{err}");
    assert!(err.contains("unwrap again"), "{err}");
    let err = run_err(&["mask-import", d2, "--png", png_path.to_str().unwrap()]);
    assert!(err.contains("does not match the mesh"), "{err}");
    // Text output.
    run_ok(&["unwrap", d2, "--atlas", "256"]);
    let text = run_ok(&[
        "mask-export",
        d,
        "--out",
        export_dir.to_str().unwrap(),
        "--res",
        "64",
    ]);
    assert!(text.contains("8-bit grey"), "{text}");
    assert!(text.contains("Wrote"), "{text}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v14_render_material_preview() {
    let dir = tmp_dir("render");
    let doc = dir.join("s.gouge");
    let d = doc.to_str().unwrap();
    run_ok(&["new", d, "--shape", "sphere", "--res", "24"]);
    // Carve a dent so the mesh has both concave and convex detail for cavity and curvature.
    run_ok(&[
        "brush",
        d,
        "--brush",
        "inflate",
        "--points",
        "0,0,0.5",
        "--radius",
        "0.16",
        "--strength=-0.95",
    ]);
    let plain = dir.join("plain.png");
    let preview = dir.join("preview.png");
    let flat = dir.join("preview-flat.png");
    let base = |out: &Path| {
        vec![
            "render".to_owned(),
            d.to_owned(),
            "--out".to_owned(),
            out.to_str().unwrap().to_owned(),
            "--width".to_owned(),
            "128".to_owned(),
            "--height".to_owned(),
            "128".to_owned(),
            "--supersample".to_owned(),
            "1".to_owned(),
            "--no-floor".to_owned(),
            "--yaw".to_owned(),
            "0.35".to_owned(),
            "--pitch".to_owned(),
            "0.12".to_owned(),
            "--json".to_owned(),
        ]
    };
    let call = |extra: &[&str], out: &Path| -> Value {
        let mut args = base(out);
        args.extend(extra.iter().map(|s| s.to_string()));
        let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
        run_json(&refs)
    };
    let plain_out = call(&[], &plain);
    assert_eq!(plain_out["preview"], false);
    assert_eq!(plain_out["cavity"], 0.7);
    assert_eq!(plain_out["curvature"], 0.6);
    assert!(plain_out["bytes"].as_u64().unwrap() > 0);

    let preview_out = call(
        &["--preview", "--cavity", "0.8", "--curvature", "0.9"],
        &preview,
    );
    assert_eq!(preview_out["preview"], true);
    assert_eq!(preview_out["cavity"], 0.8);
    assert_eq!(preview_out["curvature"], 0.9);
    let plain_bytes = std::fs::read(&plain).unwrap();
    let preview_bytes = std::fs::read(&preview).unwrap();
    assert_ne!(
        plain_bytes, preview_bytes,
        "preview shading differs from plain"
    );

    // The cavity and curvature strengths change the preview image.
    let no_mod = call(&["--preview", "--cavity", "0", "--curvature", "0"], &flat);
    assert_eq!(no_mod["preview"], true);
    let flat_bytes = std::fs::read(&flat).unwrap();
    assert_ne!(
        flat_bytes, preview_bytes,
        "cavity and curvature modulate the preview"
    );
    let no_curve = dir.join("preview-no-curv.png");
    call(
        &["--preview", "--cavity", "0.8", "--curvature", "0"],
        &no_curve,
    );
    assert_ne!(
        std::fs::read(&no_curve).unwrap(),
        preview_bytes,
        "curvature alone changes the preview"
    );
    let no_cavity = dir.join("preview-no-cav.png");
    call(
        &["--preview", "--cavity", "0", "--curvature", "0.9"],
        &no_cavity,
    );
    assert_ne!(
        std::fs::read(&no_cavity).unwrap(),
        preview_bytes,
        "cavity alone changes the preview"
    );
    // Preview output is deterministic.
    let again = dir.join("preview2.png");
    call(
        &["--preview", "--cavity", "0.8", "--curvature", "0.9"],
        &again,
    );
    assert_eq!(std::fs::read(&again).unwrap(), preview_bytes);

    // Out-of-range strengths fail cleanly.
    let err = run_err(&[
        "render",
        d,
        "--out",
        plain.to_str().unwrap(),
        "--preview",
        "--cavity",
        "1.5",
    ]);
    assert!(err.contains("cavity"), "{err}");
    let err = run_err(&[
        "render",
        d,
        "--out",
        plain.to_str().unwrap(),
        "--preview",
        "--curvature",
        "-0.2",
    ]);
    assert!(err.contains("curvature"), "{err}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v14_batch_curve_dyn_topo_mask_and_preview_steps() {
    let dir = tmp_dir("batch");
    let doc = dir.join("b.gouge");
    let out_dir = dir.join("mask");
    let view = dir.join("view.png");
    let script = json!({
        "steps": [
            {"cmd": "new", "shape": "sphere", "res": 24, "path": doc.to_str().unwrap()},
            {"cmd": "layer_add", "name": "detail"},
            {"cmd": "dyn_topo", "enabled": true, "min_radius_voxels": 3, "max_res": 48, "max_steps": 1},
            {"cmd": "curve", "op": "add", "points": [[0.0, 0.5, 0.0], [0.1, 0.49, 0.02], [0.2, 0.46, 0.05]], "name": "brow", "radius": 0.12, "strength": 0.6},
            {"cmd": "curve", "op": "edit", "index": 0, "point": 1, "pos": [0.05, 0.51, 0.0], "out_handle": [0.02, 0.05, 0.0], "closed": false, "name": "ridge"},
            {"cmd": "brush", "brush": "draw", "points": [[0.0, 0.0, 0.5]], "radius": 0.02, "strength": 0.8},
            {"cmd": "curve", "op": "apply", "index": 0},
            {"cmd": "unwrap", "atlas": 256},
            {"cmd": "curve", "op": "list"},
            {"cmd": "mask_all"},
            {"cmd": "mask_export", "out": out_dir.to_str().unwrap(), "res": 64},
            {"cmd": "mask_import", "png": out_dir.join("mask.png").to_str().unwrap()},
            {"cmd": "render", "out": view.to_str().unwrap(), "width": 96, "height": 96, "supersample": 1, "show_floor": false, "preview": true, "cavity": 0.8, "curvature": 0.9}
        ]
    });
    let script_path = dir.join("script.json");
    std::fs::write(&script_path, serde_json::to_string_pretty(&script).unwrap()).unwrap();
    let stdout = run_ok(&["batch", script_path.to_str().unwrap()]);
    assert!(stdout.contains("curve add 0 'brow'"), "{stdout}");
    assert!(stdout.contains("curve edit 0 'ridge'"), "{stdout}");
    assert!(stdout.contains("curve apply 0"), "{stdout}");
    assert!(
        stdout.contains("brush draw dabs=1 blocks_changed=")
            && stdout.contains("dyn_topo_steps=1 res=48"),
        "{stdout}"
    );
    assert!(stdout.contains("dyn_topo enabled=true"), "{stdout}");
    assert!(stdout.contains("mask_export"), "{stdout}");
    assert!(stdout.contains("mask_import"), "{stdout}");
    assert!(
        stdout.contains("material preview cavity=0.80 curvature=0.90"),
        "{stdout}"
    );

    // The batch saved the curve, the refined resolution, the mask and the render.
    let curves = run_json(&["curve", doc.to_str().unwrap(), "--list", "--json"]);
    assert_eq!(curves["count"], 1);
    assert_eq!(curves["curves"][0]["name"], "ridge");
    let shown = run_json(&["dyn-topo", doc.to_str().unwrap(), "--json"]);
    assert_eq!(shown["enabled"], true);
    assert_eq!(shown["res"], 48.0, "the tiny stroke refined 24 -> 48");
    let layers = run_json(&["layers", doc.to_str().unwrap(), "--json"]);
    assert_eq!(layers["layers"][0]["name"], "detail");
    assert!(layers["layers"][0]["blocks"].as_u64().unwrap() > 0);
    assert_eq!(png_info(&out_dir.join("mask.png")), (64, 64, 8, 0));
    assert!(info(&doc)["volume"]["mask_blocks"].as_u64().unwrap() > 0);
    let png = std::fs::read(&view).unwrap();
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    assert!(png.len() > 200);

    // Bad steps fail with the step number.
    let bad = json!({"steps": [{"cmd": "new", "shape": "sphere", "res": 16}, {"cmd": "curve", "op": "explode"}]});
    let bad_path = dir.join("bad.json");
    std::fs::write(&bad_path, bad.to_string()).unwrap();
    let err = run_err(&["batch", bad_path.to_str().unwrap()]);
    assert!(err.contains("step 2 (curve)"), "{err}");
    assert!(err.contains("unknown curve op"), "{err}");
    let _ = std::fs::remove_dir_all(&dir);
}
