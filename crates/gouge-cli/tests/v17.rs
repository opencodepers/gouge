//! v1.7.0 CLI tests: lasso selection and mask copies, painted seams and UV sets, cage
//! high-to-low baking, multi-scale and selective bakes, turntable export, overlays and the
//! batch steps.

use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_gouge");

fn tmp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("gouge-cli-v17-{tag}-{}", std::process::id()));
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

/// Closed loop around the front of the unit sphere.
const LOOP: &str = "0.45,0,0.8;0.318,0.318,0.8;0,0.45,0.8;-0.318,0.318,0.8;-0.45,0,0.8;-0.318,-0.318,0.8;0,-0.45,0.8;0.318,-0.318,0.8";
/// Ring around the equator (a closed circle of world points on the surface).
const RING: &str = "0.5,0,0;0.354,0,0.354;0,0,0.5;-0.354,0,0.354;-0.5,0,0;-0.354,0,-0.354;0,0,-0.5;0.354,0,-0.354;0.5,0,0";

#[test]
fn v17_select_seams_and_uv_sets_cli() {
    let dir = tmp_dir("uv");
    // Help lists the new commands and flags.
    let select_help = run_ok(&["select", "--help"]);
    assert!(select_help.contains("--points") && select_help.contains("--to-mask"));
    let seam_help = run_ok(&["seam", "--help"]);
    assert!(seam_help.contains("--points") && seam_help.contains("--radius"));
    let bake_help = run_ok(&["bake", "--help"]);
    assert!(bake_help.contains("--envelope") && bake_help.contains("--uv-set"));
    assert!(bake_help.contains("--select") && bake_help.contains("--ao-wide"));
    let tt_help = run_ok(&["turntable", "--help"]);
    assert!(tt_help.contains("--frames") && tt_help.contains("--axis"));

    let doc = dir.join("d.gouge");
    let d = doc.to_str().unwrap();
    run_ok(&["new", d, "--shape", "sphere", "--res", "24"]);

    // Lasso select: replace, add, feather, subtract, clear, select all.
    let loop_arg = format!("--points={LOOP}");
    let sel = run_json(&["select", d, &loop_arg, "--feather", "0", "--json"]);
    assert_eq!(sel["action"], "lasso", "{sel}");
    assert_eq!(sel["result"]["mode"], "replace", "{sel}");
    let cells = sel["selection"]["selected_cells"].as_u64().unwrap();
    assert!(cells > 20, "{sel}");
    assert_eq!(sel["saved"], true, "{sel}");
    assert_eq!(
        sel["selection"]["selected_cells"],
        sel["selection"]["full_cells"]
    );
    let add = run_json(&["select", d, &loop_arg, "--mode", "add", "--json"]);
    assert!(add["result"]["selected_cells"].as_u64().unwrap() >= cells);
    let soft = run_json(&["select", d, &loop_arg, "--feather", "0.25", "--json"]);
    assert!(
        soft["selection"]["selected_cells"].as_u64().unwrap()
            > soft["selection"]["full_cells"].as_u64().unwrap(),
        "feather leaves partial weights: {soft}"
    );
    let sub = run_json(&["select", d, &loop_arg, "--mode", "subtract", "--json"]);
    assert!(
        sub["result"]["selected_cells"].as_u64().unwrap() < cells,
        "{sub}"
    );
    let cleared = run_json(&["select", d, "--clear", "--json"]);
    assert_eq!(cleared["selection"]["selected_cells"], 0);
    let all = run_json(&["select", d, "--all", "--json"]);
    assert!(all["selection"]["selected_cells"].as_u64().unwrap() > 100);
    let to_mask = run_json(&["select", d, "--to-mask", "--json"]);
    assert!(to_mask["result"]["protected_cells"].as_u64().unwrap() > 100);
    run_ok(&["select", d, "--clear"]);
    let from_mask = run_json(&["select", d, "--from-mask", "--json"]);
    assert_eq!(
        from_mask["selection"]["selected_cells"],
        to_mask["result"]["protected_cells"]
    );
    let err = run_err(&["select", d]);
    assert!(err.contains("exactly one"), "{err}");
    let err = run_err(&["select", d, "--points=0,0,0;1,0,0;2,0,0"]);
    assert!(err.contains("collinear") || err.contains("three"), "{err}");

    // Seam paint along the equator, list, clear, repaint.
    let ring_arg = format!("--points={RING}");
    let seam = run_json(&["seam", d, &ring_arg, "--radius", "0.1", "--json"]);
    assert_eq!(seam["action"], "paint", "{seam}");
    assert!(seam["added"].as_u64().unwrap() > 10, "{seam}");
    assert_eq!(seam["segments"], seam["added"]);
    let list = run_json(&["seam", d, "--list", "--json"]);
    assert_eq!(list["action"], "list");
    assert_eq!(list["segments"], seam["segments"]);
    let cleared = run_json(&["seam", d, "--clear", "--json"]);
    assert_eq!(cleared["segments"], 0);
    assert_eq!(cleared["removed"], seam["segments"]);
    let repaint = run_json(&["seam", d, &ring_arg, "--radius", "0.1", "--json"]);
    assert!(repaint["segments"].as_u64().unwrap() > 10);

    // Unwrap uses painted seams; --no-seams ignores them.
    let auto = run_json(&["unwrap", d, "--no-seams", "--json"]);
    assert_eq!(auto["painted_seams"], 0, "{auto}");
    let with_seams = run_json(&["unwrap", d, "--json"]);
    assert!(
        with_seams["painted_seams"].as_u64().unwrap() > 10,
        "{with_seams}"
    );
    assert_eq!(with_seams["uv_set"], 0);
    assert_eq!(with_seams["uv_set_count"], 1);
    assert_eq!(with_seams["has_uv"], true);
    assert!(
        with_seams["island_count"].as_u64().unwrap() >= 2,
        "{with_seams}"
    );

    // Add a second set, write into set 0, list, activate and remove.
    let added = run_json(&["unwrap", d, "--add-set", "--json"]);
    assert_eq!(added["uv_set"], 1, "{added}");
    assert_eq!(added["uv_set_count"], 2);
    let into0 = run_json(&["unwrap", d, "--set", "0", "--json"]);
    assert_eq!(into0["uv_set"], 0);
    assert_eq!(into0["uv_set_count"], 2);
    // Writing into set 0 makes it the active set again.
    let sets = run_json(&["uv", d, "--list", "--json"]);
    assert_eq!(sets["uv_sets"]["count"], 2, "{sets}");
    assert_eq!(sets["uv_sets"]["active"], 0);
    assert_eq!(sets["uv_sets"]["sets"][0]["active"], true);
    assert_eq!(sets["uv_sets"]["sets"][1]["active"], false);
    let shown = run_json(&["uv", d, "--set", "0", "--json"]);
    assert_eq!(shown["uv_set"], 0);
    assert_eq!(shown["has_uv"], true);
    let act = run_json(&["uv", d, "--activate", "1", "--json"]);
    assert_eq!(act["action"], "activate");
    assert_eq!(act["active"], 1);
    assert_eq!(act["previous"], 0);
    let active = run_json(&["uv", d, "--json"]);
    assert_eq!(active["uv_set"], 1);
    let removed = run_json(&["uv", d, "--remove", "1", "--json"]);
    assert_eq!(removed["action"], "remove");
    assert_eq!(removed["uv_set_count"], 1);
    let err = run_err(&["uv", d, "--set", "5", "--json"]);
    assert!(err.contains("UV set 5"), "{err}");
    let err = run_err(&["unwrap", d, "--set", "1", "--add-set"]);
    assert!(err.contains("not both"), "{err}");
}

#[test]
fn v17_cage_bake_multiscale_and_selective_cli() {
    let dir = tmp_dir("bake");
    let doc = dir.join("d.gouge");
    let d = doc.to_str().unwrap();
    run_ok(&["new", d, "--shape", "sphere", "--res", "24"]);

    // A single-level document cannot cage bake without a high mesh.
    run_ok(&["unwrap", d]);
    let err = run_err(&[
        "bake",
        d,
        "--out",
        dir.join("x").to_str().unwrap(),
        "--space",
        "cage",
    ]);
    assert!(
        err.contains("higher multires level") || err.contains("--high-mesh"),
        "{err}"
    );

    // Add a higher level; the cage bake defaults to the highest level. Subdivide makes the
    // new level active, so step back to the base level whose UV layout is current.
    run_ok(&["subdivide", d]);
    run_ok(&["set-level", d, "--level", "0"]);
    let cage_out = dir.join("cage");
    let cage = run_json(&[
        "bake",
        d,
        "--out",
        cage_out.to_str().unwrap(),
        "--space",
        "cage",
        "--res",
        "32",
        "--envelope",
        "0.06",
        "--json",
    ]);
    assert_eq!(cage["space"], "cage", "{cage}");
    assert!(
        (cage["envelope"].as_f64().unwrap() - 0.06).abs() < 1e-6,
        "{cage}"
    );
    assert!(cage["high"].as_str().unwrap().contains("level 1"), "{cage}");
    assert_eq!(cage["files"].as_array().unwrap().len(), 3, "{cage}");
    let maps: Vec<&str> = cage["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["map"].as_str().unwrap())
        .collect();
    assert_eq!(maps, ["normal", "ao", "curvature"]);
    for name in ["normal.png", "ao.png", "curvature.png"] {
        assert!(cage_out.join(name).exists(), "{name} missing");
        assert!(std::fs::metadata(cage_out.join(name)).unwrap().len() > 100);
    }
    assert!(cage["coverage"].as_f64().unwrap() > 0.1, "{cage}");

    // A separate high mesh supports the normal map only; AO is refused.
    let obj = dir.join("high.obj");
    run_ok(&["export", d, obj.to_str().unwrap()]);
    let mesh_out = dir.join("cage_mesh");
    let mesh_cage = run_json(&[
        "bake",
        d,
        "--out",
        mesh_out.to_str().unwrap(),
        "--space",
        "cage",
        "--high-mesh",
        obj.to_str().unwrap(),
        "--maps",
        "normal",
        "--res",
        "24",
        "--json",
    ]);
    assert_eq!(mesh_cage["high"], "mesh", "{mesh_cage}");
    assert_eq!(mesh_cage["files"].as_array().unwrap().len(), 1);
    assert_eq!(mesh_cage["files"][0]["map"], "normal");
    assert_eq!(mesh_cage["files"][0]["width"], 24);
    assert!(mesh_out.join("normal.png").exists());
    let err = run_err(&[
        "bake",
        d,
        "--out",
        mesh_out.to_str().unwrap(),
        "--space",
        "cage",
        "--high-mesh",
        obj.to_str().unwrap(),
        "--maps",
        "normal,ao",
    ]);
    assert!(err.contains("normal map only"), "{err}");
    let err = run_err(&[
        "bake",
        d,
        "--out",
        mesh_out.to_str().unwrap(),
        "--space",
        "cage",
        "--envelope",
        "5",
    ]);
    assert!(err.contains("envelope"), "{err}");

    // UV bake: multi-scale maps, selective mode, per-map resolution and UV set choice.
    run_ok(&["select", d, "--all"]);
    let uv_out = dir.join("uv");
    let uv = run_json(&[
        "bake",
        d,
        "--out",
        uv_out.to_str().unwrap(),
        "--space",
        "uv",
        "--res",
        "32",
        "--maps",
        "normal,ao,curvature,ao_wide,curvature_wide",
        "--select",
        "--map-res",
        "ao_wide=24",
        "--json",
    ]);
    assert_eq!(uv["space"], "uv", "{uv}");
    assert_eq!(uv["select_only"], true);
    assert_eq!(uv["ao_wide"], true);
    assert_eq!(uv["curvature_wide"], true);
    assert_eq!(uv["uv_set"], 0);
    let names: Vec<&str> = uv["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["map"].as_str().unwrap())
        .collect();
    for m in ["normal", "ao", "curvature", "ao_wide", "curvature_wide"] {
        assert!(names.contains(&m), "{names:?}");
        assert!(uv_out.join(format!("{m}.png")).exists(), "{m}.png missing");
    }
    let wide = uv["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["map"] == "ao_wide")
        .unwrap();
    assert_eq!(wide["width"], 24, "{wide}");

    // The flag forms also add the wide maps; "all" produces eight files.
    let wide_out = dir.join("wide");
    let wide_res = run_json(&[
        "bake",
        d,
        "--out",
        wide_out.to_str().unwrap(),
        "--space",
        "uv",
        "--res",
        "16",
        "--maps",
        "ao",
        "--ao-wide",
        "--curvature-wide",
        "--json",
    ]);
    assert_eq!(wide_res["files"].as_array().unwrap().len(), 3, "{wide_res}");
    assert!(wide_out.join("ao_wide.png").exists());
    assert!(wide_out.join("curvature_wide.png").exists());
    let all_out = dir.join("all");
    let all = run_json(&[
        "bake",
        d,
        "--out",
        all_out.to_str().unwrap(),
        "--space",
        "uv",
        "--res",
        "16",
        "--maps",
        "all",
        "--json",
    ]);
    assert_eq!(all["files"].as_array().unwrap().len(), 8, "{all}");

    // Unwrap a new set and bake it explicitly.
    run_ok(&["unwrap", d, "--add-set"]);
    let set_out = dir.join("set1");
    let set_bake = run_json(&[
        "bake",
        d,
        "--out",
        set_out.to_str().unwrap(),
        "--space",
        "uv",
        "--res",
        "16",
        "--uv-set",
        "1",
        "--maps",
        "ao",
        "--json",
    ]);
    assert_eq!(set_bake["uv_set"], 1, "{set_bake}");
    assert_eq!(set_bake["files"].as_array().unwrap().len(), 1);

    // Flags that belong to another space are refused with clear errors.
    let err = run_err(&[
        "bake",
        d,
        "--out",
        uv_out.to_str().unwrap(),
        "--space",
        "world",
        "--select",
    ]);
    assert!(err.contains("--select"), "{err}");
    let err = run_err(&[
        "bake",
        d,
        "--out",
        uv_out.to_str().unwrap(),
        "--space",
        "cage",
        "--maps",
        "cavity",
    ]);
    assert!(err.contains("--space uv"), "{err}");
    let err = run_err(&[
        "bake",
        d,
        "--out",
        uv_out.to_str().unwrap(),
        "--space",
        "uv",
        "--maps",
        "bogus",
    ]);
    assert!(err.contains("unknown map 'bogus'"), "{err}");
}

#[test]
fn v17_batch_render_and_turntable_cli() {
    let dir = tmp_dir("batch");
    // Render overlays: seams, cage wire and the select view.
    let doc = dir.join("r.gouge");
    let d = doc.to_str().unwrap();
    run_ok(&["new", d, "--shape", "sphere", "--res", "24"]);
    let ring_arg = format!("--points={RING}");
    run_ok(&["seam", d, &ring_arg, "--radius", "0.1"]);
    run_ok(&["select", d, &format!("--points={LOOP}")]);
    let png = dir.join("overlay.png");
    let r = run_json(&[
        "render",
        d,
        "--out",
        png.to_str().unwrap(),
        "--width",
        "96",
        "--height",
        "96",
        "--supersample",
        "1",
        "--view",
        "select",
        "--seams",
        "--cage",
        "0.05",
        "--json",
    ]);
    assert_eq!(r["seams"], true, "{r}");
    assert!((r["cage"].as_f64().unwrap() - 0.05).abs() < 1e-6, "{r}");
    assert_eq!(r["view"], "select", "{r}");
    assert!(r["overlay_lines"].as_u64().unwrap() > 10, "{r}");
    assert_eq!(r["vertex_color"], true, "{r}");
    assert_eq!(&std::fs::read(&png).unwrap()[..8], b"\x89PNG\r\n\x1a\n");
    let err = run_err(&["render", d, "--out", png.to_str().unwrap(), "--cage", "9"]);
    assert!(err.contains("--cage"), "{err}");

    // Turntable: PNG sequence and GIF.
    let out_dir = dir.join("turn");
    let help = run_ok(&["turntable", "--help"]);
    assert!(help.contains("--fps"));
    let tt = run_json(&[
        "turntable",
        d,
        "--out",
        out_dir.to_str().unwrap(),
        "--frames",
        "4",
        "--axis",
        "y",
        "--res",
        "96",
        "--fps",
        "12",
        "--json",
    ]);
    assert_eq!(tt["frames"], 4, "{tt}");
    assert_eq!(tt["axis"], "y");
    assert_eq!(tt["width"], 96);
    assert_eq!(tt["height"], 96);
    assert_eq!(tt["png_count"], 4);
    assert_eq!(tt["delay_cs"], 8);
    assert_eq!(tt["view"], "clay");
    for i in 0..4 {
        let p = out_dir.join(format!("turntable_{i:03}.png"));
        assert!(p.exists(), "{} missing", p.display());
        let bytes = std::fs::read(&p).unwrap();
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
        assert!(bytes.len() > 100);
    }
    let gif_path = out_dir.join("turntable.gif");
    let gif = std::fs::read(&gif_path).unwrap();
    assert_eq!(&gif[..6], b"GIF89a");
    assert_eq!(*gif.last().unwrap(), 0x3B);
    assert_eq!(gif.len() as u64, tt["gif_bytes"].as_u64().unwrap());
    assert!(gif.windows(11).any(|w| w == b"NETSCAPE2.0"));
    // Frames are different images (the sphere turns).
    let f0 = std::fs::read(out_dir.join("turntable_000.png")).unwrap();
    let f2 = std::fs::read(out_dir.join("turntable_002.png")).unwrap();
    assert_ne!(f0, f2, "frames differ as the model rotates");
    // Non-square frames with --width/--height and the x axis.
    let wide = run_json(&[
        "turntable",
        d,
        "--out",
        out_dir.to_str().unwrap(),
        "--frames",
        "2",
        "--axis",
        "x",
        "--width",
        "80",
        "--height",
        "48",
        "--view",
        "select",
        "--json",
    ]);
    assert_eq!(wide["width"], 80);
    assert_eq!(wide["height"], 48);
    assert_eq!(wide["axis"], "x");
    assert_eq!(wide["png_count"], 2);
    let err = run_err(&[
        "turntable",
        d,
        "--out",
        out_dir.to_str().unwrap(),
        "--axis",
        "w",
    ]);
    assert!(err.contains("unknown axis"), "{err}");
    let err = run_err(&[
        "turntable",
        d,
        "--out",
        out_dir.to_str().unwrap(),
        "--frames",
        "0",
    ]);
    assert!(err.contains("frames"), "{err}");

    // Batch: select, seam, select all, unwrap, cage bake, multiscale selective bake, render
    // overlays and turntable, all relative to the script folder.
    let bdoc = dir.join("batch.gouge");
    let script = json!({
        "steps": [
            {"cmd": "new", "shape": "sphere", "res": 24, "path": bdoc.to_str().unwrap()},
            {"cmd": "subdivide"},
            {"cmd": "set_level", "level": 0},
            {"cmd": "seam", "points": RING, "radius": 0.1},
            {"cmd": "seam", "list": true},
            {"cmd": "select", "points": LOOP, "feather": 0.0},
            {"cmd": "select", "to_mask": true},
            {"cmd": "select", "all": true},
            {"cmd": "unwrap", "angle": 66},
            {"cmd": "unwrap", "add_set": true},
            {"cmd": "uv_sets", "action": "list"},
            {"cmd": "uv_sets", "action": "activate", "index": 0},
            {"cmd": "bake", "space": "cage", "out": "batch_cage", "res": 32, "envelope": 0.05, "maps": ["normal", "ao", "curvature"]},
            {"cmd": "bake", "space": "uv", "out": "batch_uv", "res": 16, "select": true, "ao_wide": true, "curvature_wide": true, "maps": ["ao", "curvature"]},
            {"cmd": "render", "out": "batch.png", "width": 80, "height": 64, "supersample": 1, "view": "select", "seams": true, "cage": 0.05},
            {"cmd": "turntable", "out": "batch_turn", "frames": 3, "axis": "y", "res": 80, "fps": 10}
        ]
    });
    let script_path = dir.join("script.json");
    std::fs::write(&script_path, serde_json::to_string_pretty(&script).unwrap()).unwrap();
    let out = run_ok(&["batch", script_path.to_str().unwrap()]);
    assert!(out.contains("seam list segments="), "{out}");
    assert!(out.contains("seam paint"), "{out}");
    assert!(out.contains("select lasso"), "{out}");
    assert!(out.contains("select to_mask"), "{out}");
    assert!(out.contains("unwrap islands="), "{out}");
    assert!(out.contains("uv_sets count=2"), "{out}");
    assert!(out.contains("uv_sets activate set=0"), "{out}");
    assert!(out.contains("bake 3 map(s) 32x32 space=cage"), "{out}");
    assert!(
        out.contains("space=uv format=png8 normal_space=tangent set=0"),
        "{out}"
    );
    assert!(out.contains("select_only=true"), "{out}");
    assert!(
        out.contains("turntable frames=3 path=spin axis=y 80x80"),
        "{out}"
    );
    for f in [
        "batch_cage/normal.png",
        "batch_cage/ao.png",
        "batch_cage/curvature.png",
    ] {
        assert!(dir.join(f).exists(), "{f} missing");
    }
    assert!(dir.join("batch_uv/ao.png").exists());
    assert!(dir.join("batch_uv/ao_wide.png").exists());
    assert!(dir.join("batch_uv/curvature_wide.png").exists());
    assert!(dir.join("batch.png").exists());
    assert!(dir.join("batch_turn/turntable.gif").exists());
    assert!(dir.join("batch_turn/turntable_000.png").exists());
    assert!(dir.join("batch_turn/turntable_002.png").exists());
    let info = run_json(&["info", bdoc.to_str().unwrap(), "--json"]);
    assert_eq!(info["format_version"], 11, "{info}");
}
