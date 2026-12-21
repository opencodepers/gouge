//! v1.3.0 CLI tests: UV unwrap, UV layout export (OBJ `vt`), UV-space baking (16-bit PNG and
//! EXR, per-map resolution, tangent/object normals, curvature/thickness/colour), sculpt layer
//! reorder and the matching batch steps.

use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_gouge");

fn tmp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("gouge-cli-v13-{tag}-{}", std::process::id()));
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

fn file_names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .expect("read dir")
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn count_lines_starting(text: &str, prefix: &str) -> usize {
    text.lines().filter(|l| l.starts_with(prefix)).count()
}

#[test]
fn v13_unwrap_uv_view_and_obj_export() {
    let dir = tmp_dir("unwrap");
    let doc = dir.join("s.gouge");
    let d = doc.to_str().unwrap();
    run_ok(&["new", d, "--shape", "sphere", "--res", "16"]);

    // The help lists the new commands and options.
    let help = run_ok(&["--help"]);
    for cmd in ["unwrap", "uv", "layer-move"] {
        assert!(help.contains(cmd), "--help must list {cmd}");
    }
    let uhelp = run_ok(&["unwrap", "--help"]);
    for flag in ["--angle", "--atlas", "--padding", "--iterations", "--clear"] {
        assert!(uhelp.contains(flag), "unwrap --help must list {flag}");
    }

    // Before unwrapping there is no UV layout.
    let before = run_json(&["uv", d, "--json"]);
    assert_eq!(before["has_uv"], false);
    assert_eq!(run_ok(&["uv", d]).trim(), "no UV layout");

    // Unwrap stores the layout in the project and reports real measurements.
    let stats = run_json(&["unwrap", d, "--atlas", "512", "--json"]);
    assert_eq!(stats["has_uv"], true);
    assert_eq!(stats["saved"], true);
    assert_eq!(stats["atlas_size"], 512);
    assert!(stats["triangles"].as_u64().unwrap() > 100);
    let islands = stats["island_count"].as_u64().unwrap();
    assert!(islands >= 1, "at least one island: {stats}");
    let distortion = stats["angle_distortion"].as_f64().unwrap();
    assert!(
        distortion.is_finite() && (0.0..0.5).contains(&distortion),
        "mean angle distortion should be small: {distortion}"
    );
    assert!(stats["max_angle_distortion"].as_f64().unwrap() >= distortion);
    assert!(stats["texel_density"].as_f64().unwrap() > 0.0);
    assert!(stats["texel_density_min"].as_f64().unwrap() > 0.0);
    assert!(
        stats["texel_density_max"].as_f64().unwrap()
            >= stats["texel_density_min"].as_f64().unwrap()
    );
    let coverage = stats["coverage"].as_f64().unwrap();
    assert!((0.0..=1.0).contains(&coverage));
    assert_eq!(stats["islands"].as_array().unwrap().len() as u64, islands);
    assert!(stats["uvs"].is_null(), "uvs are not dumped in JSON");

    // Reopening keeps the layout.
    let again = run_json(&["uv", d, "--json"]);
    assert_eq!(again["has_uv"], true);
    assert_eq!(again["island_count"], stats["island_count"]);
    assert_eq!(again["triangles"], stats["triangles"]);
    assert_eq!(again["atlas_size"], 512);
    let text = run_ok(&["uv", d]);
    assert!(text.contains("island(s)"), "{text}");
    assert!(text.contains("angle distortion"), "{text}");
    assert!(text.contains("texel density"), "{text}");

    // OBJ export carries the UVs as vt lines and v/vt/vn faces.
    let obj = dir.join("mesh.obj");
    let o = obj.to_str().unwrap();
    let exp = run_json(&["export", d, o, "--json"]);
    assert_eq!(exp["uvs"], true);
    assert!(exp["uv_note"].is_null());
    let obj_text = std::fs::read_to_string(&obj).unwrap();
    let tris = exp["triangles"].as_u64().unwrap() as usize;
    assert_eq!(count_lines_starting(&obj_text, "vt "), tris * 3);
    let face = obj_text
        .lines()
        .find(|l| l.starts_with("f "))
        .expect("faces");
    assert_eq!(face.matches('/').count(), 6, "face must be v/vt/vn: {face}");
    assert!(obj_text.lines().any(|l| l.starts_with("vn ")));

    // --no-uvs omits the vt block and the face UV indices.
    let obj2 = dir.join("plain.obj");
    let exp2 = run_json(&["export", d, obj2.to_str().unwrap(), "--no-uvs", "--json"]);
    assert_eq!(exp2["uvs"], false);
    let plain = std::fs::read_to_string(&obj2).unwrap();
    assert_eq!(count_lines_starting(&plain, "vt "), 0);
    assert!(plain
        .lines()
        .any(|l| l.starts_with("f ") && l.contains("//")));

    // No-normals plus UVs gives f v/vt faces.
    let obj3 = dir.join("nonorm.obj");
    run_ok(&["export", d, obj3.to_str().unwrap(), "--no-normals"]);
    let no_norm = std::fs::read_to_string(&obj3).unwrap();
    let face = no_norm
        .lines()
        .find(|l| l.starts_with("f "))
        .expect("faces");
    assert_eq!(face.matches('/').count(), 3, "face must be v/vt: {face}");

    // PLY stays without UVs.
    let ply = dir.join("mesh.ply");
    let pexp = run_json(&["export", d, ply.to_str().unwrap(), "--json"]);
    assert_eq!(pexp["uvs"], false);

    // Quads skip UVs and say so.
    let quad = dir.join("quad.obj");
    let qexp = run_json(&["export", d, quad.to_str().unwrap(), "--quads", "--json"]);
    assert_eq!(qexp["uvs"], false);
    assert!(qexp["uv_note"].as_str().unwrap().contains("quad"));

    // A subdivide changes the mesh, so the old layout is out of date: export warns and omits UVs.
    run_ok(&["subdivide", d]);
    let stale = dir.join("stale.obj");
    let sexp = run_json(&["export", d, stale.to_str().unwrap(), "--json"]);
    assert_eq!(sexp["uvs"], false);
    assert!(
        sexp["uv_note"].as_str().unwrap().contains("out of date"),
        "{sexp}"
    );
    let stale_text = std::fs::read_to_string(&stale).unwrap();
    assert_eq!(count_lines_starting(&stale_text, "vt "), 0);

    // Bad options fail cleanly; --clear removes the layout.
    let bad = run_err(&["unwrap", d, "--angle", "5"]);
    assert!(bad.contains("angle"), "{bad}");
    let cleared = run_json(&["unwrap", d, "--clear", "--json"]);
    assert_eq!(cleared["cleared"], true);
    assert_eq!(run_json(&["uv", d, "--json"])["has_uv"], false);
    // Unwrap at the new active level works again.
    let fresh = run_json(&["unwrap", d, "--json"]);
    assert_eq!(fresh["has_uv"], true);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v13_uv_bake_formats_resolutions_and_world_bake() {
    let dir = tmp_dir("bake");
    let doc = dir.join("s.gouge");
    let d = doc.to_str().unwrap();
    run_ok(&["new", d, "--shape", "sphere", "--res", "16"]);

    // UV bake needs a layout first.
    let maps = dir.join("maps");
    let err = run_err(&[
        "bake",
        d,
        "--out",
        maps.to_str().unwrap(),
        "--space",
        "uv",
        "--res",
        "32",
    ]);
    assert!(err.contains("no UV layout"), "{err}");
    assert!(err.contains("gouge unwrap"), "{err}");

    run_ok(&["unwrap", d]);

    // 16-bit PNG bake with per-map resolution and tangent normals.
    let j = run_json(&[
        "bake",
        d,
        "--out",
        maps.to_str().unwrap(),
        "--space",
        "uv",
        "--res",
        "32",
        "--format",
        "png16",
        "--maps",
        "normal,curvature,thickness,color",
        "--map-res",
        "normal=64,ao=16",
        "--json",
    ]);
    assert_eq!(j["space"], "uv");
    assert_eq!(j["format"], "png16");
    assert_eq!(j["normal_space"], "tangent");
    assert!(j["islands"].as_u64().unwrap() >= 1);
    let files: std::collections::BTreeMap<String, &Value> = j["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| (f["map"].as_str().unwrap().to_owned(), f))
        .collect();
    assert_eq!(files.len(), 4, "four maps: {j}");
    assert_eq!(files["normal"]["file"], "normal_16.png");
    assert_eq!(files["normal"]["format"], "png16");
    assert_eq!(files["normal"]["width"], 64);
    assert_eq!(files["normal"]["height"], 64);
    for name in ["curvature", "thickness", "color"] {
        assert_eq!(files[name]["file"], format!("{name}_16.png"));
        assert_eq!(files[name]["width"], 32, "{name} uses the default res");
    }
    let normal_png = maps.join("normal_16.png");
    let (w, h, depth, color_type) = png_info(&normal_png);
    assert_eq!((w, h, depth, color_type), (64, 64, 16, 2), "RGB16 normal");
    let (w, h, depth, color_type) = png_info(&maps.join("curvature_16.png"));
    assert_eq!((w, h, depth, color_type), (32, 32, 16, 0), "grey16 scalar");
    assert_eq!(png_info(&maps.join("color_16.png")).2, 16);
    assert_eq!(png_info(&maps.join("color_16.png")).3, 2);
    assert!(files["normal"]["bytes"].as_u64().unwrap() > 100);

    // EXR bake with object-space normals and its own per-map resolution.
    let exr_dir = dir.join("exr");
    let j2 = run_json(&[
        "bake",
        d,
        "--out",
        exr_dir.to_str().unwrap(),
        "--space",
        "uv",
        "--res",
        "24",
        "--format",
        "exr",
        "--normal-space",
        "object",
        "--maps",
        "normal,ao",
        "--map-res",
        "normal=32",
        "--json",
    ]);
    assert_eq!(j2["format"], "exr");
    assert_eq!(j2["normal_space"], "object");
    assert_eq!(file_names(&exr_dir), vec!["ao.exr", "normal.exr"]);
    for f in j2["files"].as_array().unwrap() {
        assert_eq!(f["format"], "exr");
        assert!(f["file"].as_str().unwrap().ends_with(".exr"));
    }
    let nf = j2["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["map"] == "normal")
        .unwrap();
    assert_eq!(nf["width"], 32);
    let exr = std::fs::read(exr_dir.join("normal.exr")).unwrap();
    assert_eq!(&exr[..4], &[0x76, 0x2F, 0x31, 0x01], "EXR magic");
    assert_eq!(u32::from_le_bytes([exr[4], exr[5], exr[6], exr[7]]), 2);

    // Tangent and object normal maps differ.
    let tang_dir = dir.join("tangent");
    run_ok(&[
        "bake",
        d,
        "--out",
        tang_dir.to_str().unwrap(),
        "--space",
        "uv",
        "--res",
        "24",
        "--format",
        "exr",
        "--maps",
        "normal",
        "--json",
    ]);
    let tang = std::fs::read(tang_dir.join("normal.exr")).unwrap();
    assert_ne!(tang, exr, "tangent and object normals must differ");

    // 8-bit PNG into the UV layout.
    let png8 = dir.join("png8");
    let j3 = run_json(&[
        "bake",
        d,
        "--out",
        png8.to_str().unwrap(),
        "--space",
        "uv",
        "--res",
        "24",
        "--maps",
        "normal,ao",
        "--json",
    ]);
    assert_eq!(j3["format"], "png8");
    assert_eq!(file_names(&png8), vec!["ao.png", "normal.png"]);
    assert_eq!(png_info(&png8.join("normal.png")), (24, 24, 8, 2));
    assert_eq!(png_info(&png8.join("ao.png")), (24, 24, 8, 0));

    // The world-space bake is unchanged and still the default.
    let world = dir.join("world");
    let w = run_json(&[
        "bake",
        d,
        "--out",
        world.to_str().unwrap(),
        "--res",
        "24",
        "--maps",
        "normal,cavity",
        "--json",
    ]);
    assert_eq!(w["space"], "world");
    assert_eq!(w["format"], "png8");
    assert_eq!(file_names(&world), vec!["cavity.png", "normal.png"]);
    assert!(w["hits"].as_u64().unwrap() > 0);
    assert_eq!(png_info(&world.join("normal.png")), (24, 24, 8, 2));
    let wd = run_json(&[
        "bake",
        d,
        "--out",
        world.to_str().unwrap(),
        "--res",
        "24",
        "--json",
    ]);
    assert_eq!(
        wd["files"].as_array().unwrap().len(),
        3,
        "world default maps"
    );

    // Clear error messages for mixed options.
    let e = run_err(&[
        "bake",
        d,
        "--out",
        maps.to_str().unwrap(),
        "--res",
        "24",
        "--maps",
        "thickness",
    ]);
    assert!(e.contains("UV-space"), "{e}");
    let e = run_err(&[
        "bake",
        d,
        "--out",
        maps.to_str().unwrap(),
        "--res",
        "24",
        "--format",
        "exr",
    ]);
    assert!(e.contains("--space uv"), "{e}");
    let e = run_err(&[
        "bake",
        d,
        "--out",
        maps.to_str().unwrap(),
        "--space",
        "uv",
        "--map-res",
        "thickness=10",
    ]);
    assert!(e.contains("resolution"), "{e}");
    let e = run_err(&[
        "bake",
        d,
        "--out",
        maps.to_str().unwrap(),
        "--space",
        "diagonal",
    ]);
    assert!(e.contains("unknown bake space"), "{e}");

    // A stale layout blocks UV baking with a clear message.
    run_ok(&["subdivide", d]);
    let e = run_err(&[
        "bake",
        d,
        "--out",
        maps.to_str().unwrap(),
        "--space",
        "uv",
        "--res",
        "24",
    ]);
    assert!(e.contains("out of date"), "{e}");
    assert!(e.contains("unwrap"), "{e}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v13_layer_move_and_batch_steps() {
    let dir = tmp_dir("layers");
    let doc = dir.join("s.gouge");
    let d = doc.to_str().unwrap();
    run_ok(&["new", d, "--shape", "sphere", "--res", "16"]);
    for name in ["base detail", "wrinkles", "scales"] {
        run_ok(&["layer-add", d, "--name", name]);
    }
    let l = run_json(&["layers", d, "--json"]);
    let names = |v: &Value| -> Vec<String> {
        v["layers"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| l["name"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(names(&l), vec!["base detail", "wrinkles", "scales"]);
    assert_eq!(l["active_layer"], 2);

    // Move the selected last layer to the front: the selection follows the layer.
    let moved = run_json(&["layer-move", d, "--from", "2", "--to", "0", "--json"]);
    assert_eq!(names(&moved), vec!["scales", "base detail", "wrinkles"]);
    assert_eq!(moved["active_layer"], 0);
    assert_eq!(moved["layers"][0]["selected"], true);
    assert_eq!(moved["layers"][0]["name"], "scales");

    // The order is saved in the project.
    let reopened = run_json(&["layers", d, "--json"]);
    assert_eq!(names(&reopened), vec!["scales", "base detail", "wrinkles"]);
    let text = run_ok(&["layer-move", d, "--from", "0", "--to", "1"]);
    assert!(text.contains("moved layer 0 to position 1"), "{text}");
    assert_eq!(
        names(&run_json(&["layers", d, "--json"])),
        vec!["base detail", "scales", "wrinkles"]
    );

    // Bad indices fail.
    let e = run_err(&["layer-move", d, "--from", "9", "--to", "0"]);
    assert!(e.contains("does not exist"), "{e}");
    let e = run_err(&["layer-move", d, "--from", "0", "--to", "9"]);
    assert!(e.contains("outside"), "{e}");

    // Batch script: layer_move, unwrap, UV bake with per-map res, OBJ export with UVs.
    let script = dir.join("batch.json");
    let bmaps = dir.join("bmaps");
    let bobj = dir.join("b.obj");
    let bdoc = dir.join("b.gouge");
    std::fs::write(
        &script,
        serde_json::to_string(&json!({
            "steps": [
                {"cmd": "new", "shape": "sphere", "res": 16, "path": bdoc.to_str().unwrap()},
                {"cmd": "layer_add", "name": "one"},
                {"cmd": "layer_add", "name": "two"},
                {"cmd": "layer_move", "from": 1, "to": 0},
                {"cmd": "unwrap", "atlas": 512},
                {"cmd": "bake", "space": "uv", "out": bmaps.to_str().unwrap(), "res": 24,
                 "maps": "normal,curvature,color", "format": "exr", "map_res": {"normal": 32},
                 "normal_space": "object"},
                {"cmd": "bake", "out": dir.join("w").to_str().unwrap(), "res": 24, "maps": "normal"},
                {"cmd": "export", "out": bobj.to_str().unwrap()}
            ]
        }))
        .unwrap(),
    )
    .unwrap();
    let out = run_ok(&["batch", script.to_str().unwrap()]);
    assert!(
        out.contains("layer_move layers=2 selected=Some(0)"),
        "{out}"
    );
    assert!(out.contains("unwrap islands="), "{out}");
    assert!(
        out.contains("space=uv format=exr normal_space=object"),
        "{out}"
    );
    assert!(out.contains("space=world"), "{out}");
    assert!(out.contains("with uvs"), "{out}");

    let reopened = run_json(&["layers", bdoc.to_str().unwrap(), "--json"]);
    assert_eq!(
        reopened["layers"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| l["name"].as_str().unwrap())
            .collect::<Vec<_>>(),
        vec!["two", "one"]
    );
    assert_eq!(
        file_names(&bmaps),
        vec!["color.exr", "curvature.exr", "normal.exr"]
    );
    let nf = std::fs::metadata(bmaps.join("normal.exr")).unwrap().len() as u64;
    let cf = std::fs::metadata(bmaps.join("color.exr")).unwrap();
    assert!(nf > 0 && cf.len() > 0);
    assert_eq!(
        file_names(&dir.join("w")),
        vec!["normal.png"],
        "world batch bake"
    );
    let btext = std::fs::read_to_string(&bobj).unwrap();
    assert!(count_lines_starting(&btext, "vt ") > 0);
    assert!(btext
        .lines()
        .any(|l| l.starts_with("f ") && l.matches('/').count() == 6));

    // Batch error: UV bake without unwrap.
    let bad = dir.join("bad.json");
    std::fs::write(
        &bad,
        serde_json::to_string(&json!({"steps": [
            {"cmd": "new", "shape": "sphere", "res": 16},
            {"cmd": "bake", "space": "uv", "out": bmaps.to_str().unwrap(), "res": 24}
        ]}))
        .unwrap(),
    )
    .unwrap();
    let e = run_err(&["batch", bad.to_str().unwrap()]);
    assert!(e.contains("unwrap"), "{e}");

    let _ = std::fs::remove_dir_all(&dir);
}
