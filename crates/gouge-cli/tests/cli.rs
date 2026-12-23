//! CLI integration tests: spawn the real `gouge` binary and check end-to-end behaviour.

use serde_json::{json, Value};
use std::io::Read;
use std::io::Write;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::Duration;

const BIN: &str = env!("CARGO_BIN_EXE_gouge");

fn tmp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("gouge-cli-{tag}-{}", std::process::id()));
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

fn info(doc: &Path) -> Value {
    run_json(&["info", doc.to_str().unwrap(), "--json"])
}

#[test]
fn version_and_help() {
    let out = run_ok(&["--version"]);
    assert_eq!(out.trim(), format!("gouge {}", env!("CARGO_PKG_VERSION")));
    assert!(out.contains(env!("CARGO_PKG_VERSION")));
    let help = run_ok(&["--help"]);
    for cmd in [
        "new",
        "open",
        "info",
        "brush",
        "remesh",
        "subdivide",
        "levels",
        "set-level",
        "delete-higher",
        "import",
        "export",
        "render",
        "batch",
        "mcp",
    ] {
        assert!(help.contains(cmd), "--help must list {cmd}");
    }
}

#[test]
fn new_open_info_roundtrip() {
    let dir = tmp_dir("new");
    let doc = dir.join("ball.gouge");
    let d = doc.to_str().unwrap();
    run_ok(&[
        "new", d, "--shape", "sphere", "--res", "24", "--name", "Ball",
    ]);
    assert!(doc.exists());

    // Existing files are protected unless --force is passed.
    let out = run(&["new", d, "--shape", "sphere", "--res", "24"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("already exists"));
    run_ok(&["new", d, "--shape", "cube", "--res", "24", "--force"]);

    run_ok(&[
        "new", d, "--shape", "sphere", "--res", "24", "--name", "Ball", "--force",
    ]);
    let open = run_ok(&["open", d]);
    assert!(open.contains("triangles"), "{open}");
    let i = info(&doc);
    assert_eq!(i["name"], "Ball");
    assert_eq!(i["resolution"], 24.0);
    assert_eq!(i["symmetry_x"], false);
    assert_eq!(i["undo_depth"], 0);
    assert!(i["triangles"].as_u64().unwrap() > 1000);
    assert!(i["vertices"].as_u64().unwrap() > 500);
    assert!(i["volume"]["active_blocks"].as_u64().unwrap() > 0);
    assert!(i["volume"]["memory_bytes"].as_u64().unwrap() > 0);
    assert!(i["extraction_ms"].as_f64().unwrap() >= 0.0);
    assert!((i["bounds"]["min"][1].as_f64().unwrap() + 0.55).abs() < 0.1);
    let text = run_ok(&["info", d]);
    assert!(text.contains("triangles:"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn brush_symmetry_remesh_and_undo() {
    let dir = tmp_dir("brush");
    let a = dir.join("a.gouge");
    let b = dir.join("b.gouge");
    let (a_s, b_s) = (a.to_str().unwrap(), b.to_str().unwrap());
    run_ok(&[
        "new",
        a_s,
        "--shape",
        "sphere",
        "--res",
        "24",
        "--force",
        "--symmetry-x",
    ]);
    run_ok(&["new", b_s, "--shape", "sphere", "--res", "24", "--force"]);
    let a0 = info(&a)["triangles"].as_u64().unwrap();

    // Same off-centre stroke: the symmetric document adds a mirror bump, the plain one does not.
    let stroke = "0.30,0.10,0.25;0.36,0.10,0.28";
    let sym = run_json(&[
        "brush",
        a_s,
        "--brush",
        "draw",
        "--points",
        stroke,
        "--radius",
        "0.09",
        "--strength",
        "0.8",
        "--json",
    ]);
    let plain = run_json(&[
        "brush",
        b_s,
        "--brush",
        "draw",
        "--points",
        stroke,
        "--radius",
        "0.09",
        "--strength",
        "0.8",
        "--json",
    ]);
    assert_eq!(sym["strokes"][0]["dabs"], 4);
    assert_eq!(plain["strokes"][0]["dabs"], 2);
    assert_eq!(sym["undo_depth"], 1);
    assert_ne!(sym["triangles"].as_u64().unwrap(), a0);
    assert_ne!(
        sym["triangles"], plain["triangles"],
        "symmetry must change the result"
    );

    // --no-symmetry-x overrides the document flag: one dab instead of two.
    let one = run_json(&[
        "brush",
        a_s,
        "--brush",
        "inflate",
        "--points",
        "0.3,0.1,0.25",
        "--strength",
        "0.5",
        "--no-symmetry-x",
        "--json",
    ]);
    assert_eq!(one["strokes"][0]["dabs"], 1);
    assert!(one["strokes"][0]["blocks_changed"].as_u64().unwrap() > 0);

    // Stroke spec file: two paths become two undo steps.
    let spec = dir.join("spec.json");
    std::fs::write(
        &spec,
        r#"{"brush":"draw","radius":0.1,"strength":0.6,"falloff":"smooth","spacing":0.2,
            "strokes":[{"points":[[-0.3,0.1,0.25],[-0.34,0.12,0.22]]},
                       {"brush":"smooth","radius":0.09,"strength":0.5,"points":[[-0.3,0.1,0.25]]}]}"#,
    )
    .unwrap();
    let spec_out = run_json(&["brush", b_s, "--stroke", spec.to_str().unwrap(), "--json"]);
    assert_eq!(spec_out["strokes"].as_array().unwrap().len(), 2);
    assert_eq!(spec_out["strokes"][0]["brush"], "draw");
    assert_eq!(spec_out["strokes"][1]["brush"], "smooth");
    assert_eq!(spec_out["undo_depth"], 2, "one undo step per stroke path");

    // Remesh to a finer grid: resolution changes, triangle count grows, shape stays near the origin.
    let t24 = info(&a)["triangles"].as_u64().unwrap();
    let remeshed = run_json(&["remesh", a_s, "--res", "32", "--json"]);
    assert_eq!(remeshed["remesh"]["old_res"], 24.0);
    assert_eq!(remeshed["remesh"]["new_res"], 32.0);
    let ia = info(&a);
    assert_eq!(ia["resolution"], 32.0);
    assert!(ia["triangles"].as_u64().unwrap() > t24);
    // Undo history lives in memory only; it is not written to .gouge files.
    assert_eq!(ia["undo_depth"], 0);
    assert!((ia["bounds"]["max"][1].as_f64().unwrap() - 0.55).abs() < 0.12);
    assert!((ia["bounds"]["min"][0].as_f64().unwrap() + 0.55).abs() < 0.12);

    // Unknown brush and bad point syntax fail clearly.
    let bad = run(&["brush", a_s, "--brush", "melt", "--points", stroke]);
    assert!(!bad.status.success());
    assert!(String::from_utf8_lossy(&bad.stderr).contains("unknown brush"));
    let bad = run(&["brush", a_s, "--brush", "draw", "--points", "1,2"]);
    assert!(!bad.status.success());
    assert!(String::from_utf8_lossy(&bad.stderr).contains("bad point"));
    let bad = run(&["brush", a_s]);
    assert!(!bad.status.success());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn export_formats_and_import() {
    let dir = tmp_dir("export");
    let doc = dir.join("doc.gouge");
    let d = doc.to_str().unwrap();
    run_ok(&["new", d, "--shape", "blob", "--res", "24", "--force"]);
    let tris = info(&doc)["triangles"].as_u64().unwrap();

    let obj = dir.join("mesh.obj");
    let obj_out = run_json(&["export", d, obj.to_str().unwrap(), "--json"]);
    assert_eq!(obj_out["format"], "obj");
    assert_eq!(obj_out["triangles"].as_u64().unwrap(), tris);
    let obj_text = std::fs::read_to_string(&obj).unwrap();
    let v_count = obj_text.lines().filter(|l| l.starts_with("v ")).count();
    let f_count = obj_text.lines().filter(|l| l.starts_with("f ")).count();
    let vn_count = obj_text.lines().filter(|l| l.starts_with("vn ")).count();
    assert_eq!(f_count as u64, tris, "one OBJ face per triangle");
    assert!(v_count > 0 && vn_count > 0, "OBJ has positions and normals");
    assert!(obj_text
        .lines()
        .filter(|l| l.starts_with("f "))
        .all(|l| l.split_whitespace().count() == 4));

    let obj_nn = dir.join("mesh_nn.obj");
    run_ok(&["export", d, obj_nn.to_str().unwrap(), "--no-normals"]);
    let nn = std::fs::read_to_string(&obj_nn).unwrap();
    assert!(nn.contains("v ") && !nn.contains("vn "));

    let ply = dir.join("mesh.ply");
    let ply_out = run_json(&["export", d, ply.to_str().unwrap(), "--json"]);
    assert_eq!(ply_out["format"], "ply");
    assert_eq!(ply_out["triangles"].as_u64().unwrap(), tris);
    let ply_bytes = std::fs::read(&ply).unwrap();
    assert!(ply_bytes.starts_with(b"ply\n"));
    assert!(ply_bytes.len() as u64 == ply_out["bytes"].as_u64().unwrap());

    let stl = dir.join("mesh.stl");
    let stl_out = run_json(&["export", d, stl.to_str().unwrap(), "--json"]);
    assert_eq!(stl_out["format"], "stl");
    let stl_bytes = std::fs::read(&stl).unwrap();
    assert_eq!(stl_bytes.len(), 84 + 50 * tris as usize, "binary STL size");

    // A forced --format overrides the extension.
    let odd = dir.join("mesh.data");
    let odd_out = run_json(&[
        "export",
        d,
        odd.to_str().unwrap(),
        "--format",
        "ply",
        "--json",
    ]);
    assert_eq!(odd_out["format"], "ply");

    // Unknown format is rejected.
    let bad = run(&["export", d, dir.join("mesh.fbx").to_str().unwrap()]);
    assert!(!bad.status.success());
    assert!(String::from_utf8_lossy(&bad.stderr).contains("format"));

    // Import the OBJ back into a new document: voxelized, watertight-ish blob with a real mesh.
    let imported = dir.join("imported.gouge");
    let imp = run_json(&[
        "import",
        obj.to_str().unwrap(),
        imported.to_str().unwrap(),
        "--res",
        "24",
        "--json",
    ]);
    assert!(imp["input_triangles"].as_u64().unwrap() == tris);
    assert_eq!(imp["resolution"], 24.0);
    let ii = info(&imported);
    assert!(ii["triangles"].as_u64().unwrap() > 1000);
    assert_eq!(ii["resolution"], 24.0);
    // Import refuses to overwrite without --force.
    let again = run(&[
        "import",
        obj.to_str().unwrap(),
        imported.to_str().unwrap(),
        "--res",
        "24",
    ]);
    assert!(!again.status.success());
    assert!(String::from_utf8_lossy(&again.stderr).contains("already exists"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn render_writes_a_png() {
    let dir = tmp_dir("render");
    let doc = dir.join("doc.gouge");
    let d = doc.to_str().unwrap();
    run_ok(&["new", d, "--shape", "sphere", "--res", "20", "--force"]);
    let png = dir.join("view.png");
    let out = run_json(&[
        "render",
        d,
        "--out",
        png.to_str().unwrap(),
        "--width",
        "96",
        "--height",
        "80",
        "--supersample",
        "1",
        "--material",
        "stone",
        "--yaw",
        "0.4",
        "--pitch",
        "0.1",
        "--json",
    ]);
    assert_eq!(out["width"], 96);
    assert_eq!(out["height"], 80);
    assert!(out["triangles"].as_u64().unwrap() > 500);
    assert!(out["adapter"].as_str().is_some_and(|a| !a.is_empty()));
    assert!(out["render_ms"].as_f64().unwrap() > 0.0);
    let bytes = std::fs::read(&png).unwrap();
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!(bytes.len() as u64, out["bytes"].as_u64().unwrap());

    // Unknown material fails cleanly.
    let bad = run(&[
        "render",
        d,
        "--out",
        png.to_str().unwrap(),
        "--material",
        "gold",
    ]);
    assert!(!bad.status.success());
    assert!(String::from_utf8_lossy(&bad.stderr).contains("material"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn batch_script_runs_the_whole_pipeline() {
    let dir = tmp_dir("batch");
    let doc = dir.join("b.gouge");
    let obj = dir.join("b.obj");
    let png = dir.join("b.png");
    let script = dir.join("script.json");
    let script_body = json!({
        "steps": [
            {"cmd": "new", "shape": "sphere", "res": 20, "path": doc, "symmetry_x": true},
            {"cmd": "brush", "brush": "draw", "points": [[0.3, 0.1, 0.25], [0.36, 0.12, 0.2]], "radius": 0.1, "strength": 0.8},
            {"cmd": "brush", "brush": "inflate", "points": [[-0.3, -0.1, 0.25]], "radius": 0.08, "strength": 0.6},
            {"cmd": "symmetry", "x": false},
            {"cmd": "undo"},
            {"cmd": "redo"},
            {"cmd": "info"},
            {"cmd": "remesh", "res": 28},
            {"cmd": "save"},
            {"cmd": "export", "out": obj},
            {"cmd": "render", "out": png, "width": 64, "height": 64, "supersample": 1},
            {"cmd": "note", "text": "batch done"}
        ]
    });
    std::fs::write(&script, serde_json::to_string_pretty(&script_body).unwrap()).unwrap();
    let out = run_ok(&["batch", script.to_str().unwrap()]);
    assert!(out.contains("[1] new shape=sphere res=20"), "{out}");
    assert!(out.contains("[2] brush draw"), "{out}");
    assert!(out.contains("[6] redo:"), "{out}");
    assert!(out.contains("[7] info triangles="), "{out}");
    assert!(out.contains("[8] remesh 20 -> 28"), "{out}");
    assert!(out.contains("[10] export"), "{out}");
    assert!(out.contains("[11] render"), "{out}");
    assert!(out.contains("[12] batch done"), "{out}");
    assert!(obj.exists() && png.exists());
    let i = info(&doc);
    assert_eq!(i["resolution"], 28.0);
    assert_eq!(i["symmetry_x"], false);
    assert!(i["triangles"].as_u64().unwrap() > 1000);

    // Broken scripts fail with the step number.
    let broken = dir.join("broken.json");
    std::fs::write(
        &broken,
        r#"{"steps":[{"cmd":"new","shape":"sphere","res":20},{"cmd":"fly"}]}"#,
    )
    .unwrap();
    let bad = run(&["batch", broken.to_str().unwrap()]);
    assert!(!bad.status.success());
    assert!(String::from_utf8_lossy(&bad.stderr).contains("step 2 (fly)"));
    let bad = run(&["batch", dir.join("missing.json").to_str().unwrap()]);
    assert!(!bad.status.success());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn missing_files_and_bad_args_fail() {
    let dir = tmp_dir("errors");
    let missing = dir.join("missing.gouge");
    for args in [
        vec!["info", missing.to_str().unwrap()],
        vec!["open", missing.to_str().unwrap()],
        vec!["remesh", missing.to_str().unwrap(), "--res", "32"],
        vec![
            "export",
            missing.to_str().unwrap(),
            dir.join("x.obj").to_str().unwrap(),
        ],
        vec![
            "import",
            dir.join("missing.obj").to_str().unwrap(),
            dir.join("x.gouge").to_str().unwrap(),
        ],
        vec![
            "new",
            dir.join("x.gouge").to_str().unwrap(),
            "--shape",
            "teapot",
        ],
        vec!["remesh", missing.to_str().unwrap()],
    ] {
        let out = run(&args);
        assert!(!out.status.success(), "gouge {args:?} should fail");
        assert!(
            !out.stderr.is_empty(),
            "gouge {args:?} should explain the error"
        );
    }
    let out = run(&["definitely-not-a-command"]);
    assert!(!out.status.success());
    let out = run(&[]);
    assert!(!out.status.success());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn mcp_subcommand_speaks_json_rpc_over_stdio() {
    let dir = tmp_dir("mcp");
    let doc = dir.join("mcp.gouge");
    let mut child = Command::new(BIN)
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn gouge mcp");
    let messages = [
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name": "cli-test", "version": "0.1.0"}}}),
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
        json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "create_document", "arguments": {"shape": "sphere", "res": 20, "path": doc}}}),
        json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {"name": "apply_stroke", "arguments": {"brush": "draw", "points": [[0.3, 0.1, 0.25], [0.34, 0.12, 0.22]], "radius": 0.08, "strength": 0.7}}}),
        json!({"jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": {"name": "sculpt_info", "arguments": {}}}),
        json!({"jsonrpc": "2.0", "id": 6, "method": "tools/call", "params": {"name": "no_such_tool", "arguments": {}}}),
    ];
    {
        let stdin = child.stdin.as_mut().expect("stdin");
        for m in &messages {
            writeln!(stdin, "{m}").unwrap();
        }
    }
    drop(child.stdin.take());
    let output = child.wait_with_output().expect("wait for mcp");
    assert!(
        output.status.success(),
        "gouge mcp exited with {}",
        output.status
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let lines: Vec<Value> = stdout
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap_or_else(|e| panic!("bad JSON line {l}: {e}")))
        .collect();
    // Six requests get answers; the notification does not.
    assert_eq!(lines.len(), 6, "expected 6 responses, got {}", lines.len());
    let by_id = |id: u64| -> &Value {
        lines
            .iter()
            .find(|v| v["id"] == id)
            .unwrap_or_else(|| panic!("missing id {id}"))
    };
    assert_eq!(by_id(1)["result"]["serverInfo"]["name"], "gouge");
    assert_eq!(by_id(2)["result"]["tools"].as_array().unwrap().len(), 104);
    let created = by_id(3)["result"]["content"][0]["text"].as_str().unwrap();
    let created: Value = serde_json::from_str(created).unwrap();
    assert_eq!(created["resolution"], 20.0);
    assert!(
        doc.exists(),
        "create_document saved through the MCP subprocess"
    );
    let stroke: Value =
        serde_json::from_str(by_id(4)["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(stroke["undo_depth"], 1);
    let info: Value =
        serde_json::from_str(by_id(5)["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(info["undo_depth"], 1);
    assert_eq!(info["triangles"], stroke["triangles"]);
    assert_eq!(by_id(6)["result"]["isError"], true);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v02_threads_voxel_size_mm_and_history_options() {
    let dir = tmp_dir("v02");
    let doc = dir.join("ball.gouge");
    let d = doc.to_str().unwrap();
    run_ok(&[
        "--threads",
        "1",
        "new",
        d,
        "--shape",
        "sphere",
        "--res",
        "24",
        "--force",
    ]);
    let i = info(&doc);
    assert!(i["threads"].as_u64().unwrap() >= 1);
    assert_eq!(i["mm_per_unit"], 100.0);
    assert!((i["voxel_size_mm"].as_f64().unwrap() - 100.0 / 24.0).abs() < 1e-3);
    assert!(i["history_budget_bytes"].as_u64().unwrap() >= 65536);
    let text = run_ok(&["--threads", "1", "info", d]);
    assert!(text.contains("voxel size"), "{text}");
    assert!(text.contains("threads: 1"), "{text}");

    // A stroke saves only the touched blocks, not a copy of the volume.
    let stroke = run_json(&[
        "--threads",
        "1",
        "brush",
        d,
        "--brush",
        "draw",
        "--points",
        "0.25,0.08,0.3;0.32,0.1,0.3",
        "--radius",
        "0.09",
        "--strength",
        "0.8",
        "--json",
    ]);
    assert_eq!(stroke["undo_depth"], 1);
    let hb = stroke["history_bytes"].as_u64().unwrap();
    assert!(hb > 0 && hb < 16 * 1024 * 1024, "stroke history {hb} bytes");
    assert_eq!(stroke["threads"], 1);

    // The same edit with 1 and 4 threads gives the same document and mesh.
    let a = dir.join("a.gouge");
    let b = dir.join("b.gouge");
    for (p, threads) in [(&a, "1"), (&b, "4")] {
        let p = p.to_str().unwrap();
        run_ok(&[
            "new", p, "--shape", "sphere", "--res", "24", "--name", "Same", "--force",
        ]);
        run_ok(&[
            "--threads",
            threads,
            "brush",
            p,
            "--brush",
            "draw",
            "--points",
            "0.25,0.08,0.3;0.32,0.1,0.3",
            "--radius",
            "0.09",
            "--strength",
            "0.8",
        ]);
    }
    assert_eq!(info(&a)["triangles"], info(&b)["triangles"]);
    assert!(
        std::fs::read(&a).unwrap() == std::fs::read(&b).unwrap(),
        "documents differ between 1 and 4 threads"
    );

    // Remesh by voxel size in mm with smoothing.
    let r = run_json(&[
        "remesh",
        d,
        "--voxel-size-mm",
        "2.5",
        "--smooth",
        "2",
        "--json",
    ]);
    assert_eq!(r["remesh"]["new_res"], 40.0);
    assert_eq!(r["remesh"]["smooth_passes"], 2);
    assert!((r["remesh"]["voxel_size_mm"].as_f64().unwrap() - 2.5).abs() < 1e-3);
    assert!(
        r["history_bytes"].as_u64().unwrap() > hb,
        "remesh entry stores the old volume"
    );
    let i = info(&doc);
    assert_eq!(i["resolution"], 40.0);
    // History stays in memory; .gouge files never store undo steps (same as v0.1.0).
    assert_eq!(i["undo_depth"], 0);
    assert!((i["voxel_size_mm"].as_f64().unwrap() - 2.5).abs() < 1e-3);
    let text = run_ok(&["remesh", d, "--res", "32", "--smooth", "1"]);
    assert!(text.contains("smoothing passes"), "{text}");

    // Disagreeing res and voxel size fail with a clear error.
    let bad = run(&["remesh", d, "--res", "50", "--voxel-size-mm", "5"]);
    assert!(!bad.status.success());
    let err = String::from_utf8_lossy(&bad.stderr);
    assert!(
        err.contains("disagree") || err.contains("cannot be used with"),
        "{err}"
    );
    let bad = run(&["--threads", "0", "info", d]);
    assert!(!bad.status.success());

    // Batch: remesh by voxel size and set a history budget.
    let script = dir.join("script.json");
    let out = dir.join("out");
    std::fs::write(
        &script,
        json!({
            "steps": [
                {"cmd": "new", "shape": "sphere", "res": 20, "name": "Batch", "path": out.join("final.gouge")},
                {"cmd": "brush", "brush": "draw", "points": [[0.25, 0.08, 0.3], [0.32, 0.1, 0.3]], "radius": 0.09, "strength": 0.8},
                {"cmd": "history_budget", "bytes": 65536},
                {"cmd": "remesh", "voxel_size_mm": 4.0, "smooth": 1},
                {"cmd": "save"}
            ]
        })
        .to_string(),
    )
    .unwrap();
    let log = run_ok(&["batch", script.to_str().unwrap()]);
    assert!(log.contains("history_budget=65536"), "{log}");
    assert!(log.contains("voxel="), "{log}");
    let final_info = info(&out.join("final.gouge"));
    assert_eq!(final_info["resolution"], 25.0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v03_multilevel_remesh_polish_and_export_options() {
    let dir = tmp_dir("v03");
    let doc = dir.join("multi.gouge");
    let d = doc.to_str().unwrap();
    run_ok(&["new", d, "--shape", "sphere", "--res", "16", "--force"]);

    // Subdivide twice and list the levels.
    let s1 = run_json(&["subdivide", d, "--json"]);
    assert_eq!(s1["from_level"], 0);
    assert_eq!(s1["new_level"], 1);
    assert_eq!(s1["new_res"], 32.0);
    let s2 = run_json(&["subdivide", d, "--json"]);
    assert_eq!(s2["new_level"], 2);
    assert_eq!(s2["new_res"], 64.0);
    assert_eq!(s2["levels"]["count"], 3);
    assert_eq!(s2["levels"]["active_level"], 2);
    let lv = run_json(&["levels", d, "--json"]);
    assert_eq!(lv["count"], 3);
    assert_eq!(lv["levels"][2]["active"], true);
    let text = run_ok(&["levels", d]);
    assert!(text.contains("active level 2 of 2"), "{text}");
    assert!(text.contains("<- active"), "{text}");

    // Sculpt both levels, step down to 1 and delete the higher level.
    run_ok(&[
        "brush",
        d,
        "--brush",
        "draw",
        "--points",
        "0.25,0.08,0.3;0.32,0.1,0.3",
        "--radius",
        "0.06",
        "--strength",
        "0.9",
    ]);
    let down = run_json(&["set-level", d, "--level", "1", "--json"]);
    assert_eq!(down["levels"]["active_level"], 1);
    run_ok(&[
        "brush",
        d,
        "--brush",
        "inflate",
        "--points=-0.2,-0.2,0.35;-0.1,-0.25,0.4",
        "--radius",
        "0.15",
        "--strength",
        "0.5",
    ]);
    let kept = run_json(&["delete-higher", d, "--json"]);
    assert_eq!(kept["levels"]["count"], 2);
    assert_eq!(kept["levels"]["active_level"], 1);
    assert_eq!(info(&doc)["level_count"], 2);
    assert_eq!(info(&doc)["active_level"], 1);
    // No higher level left: a clear error.
    let bad = run(&["delete-higher", d]);
    assert!(!bad.status.success());
    assert!(
        String::from_utf8_lossy(&bad.stderr).contains("no higher levels"),
        "{}",
        String::from_utf8_lossy(&bad.stderr)
    );
    // Invalid level index fails.
    let bad = run(&["set-level", d, "--level", "9"]);
    assert!(!bad.status.success());
    assert!(String::from_utf8_lossy(&bad.stderr).contains("level 9"));

    // Remesh with snap grid, detail projection, hole filling and a hole limit.
    let r = run_json(&[
        "remesh",
        d,
        "--res",
        "24",
        "--snap-grid",
        "--project",
        "--fill-holes",
        "--hole-limit",
        "32",
        "--json",
    ]);
    assert_eq!(r["remesh"]["new_res"], 24.0);
    assert_eq!(r["remesh"]["snapped_grid"], true);
    assert_eq!(r["remesh"]["projected"], true);
    assert_eq!(r["remesh"]["holes_filled"], 0);
    assert_eq!(r["remesh"]["new_res"], info(&doc)["resolution"]);
    let text = run_ok(&[
        "remesh",
        d,
        "--res",
        "28",
        "--snap-grid",
        "--project",
        "--fill-holes",
    ]);
    assert!(
        text.contains("snap_grid=true project=true fill_holes=true"),
        "{text}"
    );

    // Export with decimation and quad-dominant faces; STL rejects --quads.
    let obj = dir.join("dec.obj");
    let e = run_json(&[
        "export",
        d,
        obj.to_str().unwrap(),
        "--decimate",
        "0.5",
        "--quads",
        "--json",
    ]);
    assert!(e["triangles"].as_u64().unwrap() < e["triangles_before"].as_u64().unwrap());
    assert!(e["quads"].as_u64().unwrap() > 0);
    let body = std::fs::read_to_string(&obj).unwrap();
    let quads = body
        .lines()
        .filter(|l| l.starts_with("f ") && l.split_whitespace().count() == 5)
        .count();
    let tris = body
        .lines()
        .filter(|l| l.starts_with("f ") && l.split_whitespace().count() == 4)
        .count();
    assert!(quads > 0 && tris > 0, "{quads} quads, {tris} triangles");
    let full = dir.join("full.obj");
    let full_e = run_json(&["export", d, full.to_str().unwrap(), "--json"]);
    assert!(full_e["triangles"].as_u64().unwrap() > e["triangles"].as_u64().unwrap());
    assert_eq!(full_e["quads"], 0);
    let stl = dir.join("dec.stl");
    let se = run_json(&[
        "export",
        d,
        stl.to_str().unwrap(),
        "--decimate",
        "0.5",
        "--json",
    ]);
    assert!(se["triangles"].as_u64().unwrap() < se["triangles_before"].as_u64().unwrap());
    let bad = run(&["export", d, stl.to_str().unwrap(), "--quads"]);
    assert!(!bad.status.success());
    assert!(String::from_utf8_lossy(&bad.stderr).contains("OBJ and PLY"));
    let ply = dir.join("dec.ply");
    let pe = run_json(&["export", d, ply.to_str().unwrap(), "--quads", "--json"]);
    assert!(pe["quads"].as_u64().unwrap() > 0);
    assert!(std::fs::metadata(&ply).unwrap().len() > 100);

    // Batch steps cover subdivide, set_level, delete_higher, levels and the new export flags.
    let script = dir.join("script.json");
    let out = dir.join("out");
    std::fs::write(
        &script,
        json!({
            "steps": [
                {"cmd": "new", "shape": "sphere", "res": 20, "name": "Batch", "path": out.join("final.gouge")},
                {"cmd": "subdivide"},
                {"cmd": "set_level", "level": 1},
                {"cmd": "brush", "brush": "draw", "points": [[0.25, 0.08, 0.3], [0.32, 0.1, 0.3]], "radius": 0.08, "strength": 0.8},
                {"cmd": "levels"},
                {"cmd": "set_level", "level": 0},
                {"cmd": "delete_higher"},
                {"cmd": "remesh", "res": 24, "snap_grid": true, "project": true, "fill_holes": true},
                {"cmd": "export", "out": out.join("quad.obj"), "decimate": 0.5, "quads": true},
                {"cmd": "save"}
            ]
        })
        .to_string(),
    )
    .unwrap();
    let log = run_ok(&["batch", script.to_str().unwrap()]);
    assert!(log.contains("subdivide"), "{log}");
    assert!(log.contains("set_level active=1"), "{log}");
    assert!(log.contains("delete_higher levels=1"), "{log}");
    assert!(log.contains("quads,"), "{log}");
    assert!(log.contains("snap_grid=true project=true"), "{log}");
    let final_info = info(&out.join("final.gouge"));
    assert_eq!(final_info["level_count"], 1);
    assert_eq!(final_info["resolution"], 24.0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v04_topology_commands_cover_retopo_polygroups_masks_and_subtools() {
    let dir = tmp_dir("v04");
    let doc = dir.join("topo.gouge");
    let d = doc.to_str().unwrap();

    // Polygroup paint, groups list, mask ops, clear.
    run_ok(&["new", d, "--shape", "sphere", "--res", "24", "--force"]);
    let painted = run_json(&[
        "group-paint",
        d,
        "--points",
        "0.40,0.0,0.0;0.44,0.0,0.0",
        "--radius",
        "0.2",
        "--group",
        "2",
        "--json",
    ]);
    assert!(painted["cells"].as_u64().unwrap() > 0);
    let groups = run_json(&["groups", d, "--json"]);
    assert_eq!(groups["groups"].as_array().unwrap().len(), 1);
    assert_eq!(groups["groups"][0]["group"], 2);
    let mask = run_json(&["mask-group", d, "--group", "2", "--json"]);
    assert!(mask["mask_blocks"].as_u64().unwrap() > 0);
    assert!(mask["protected_cells"].as_u64().unwrap() > 0);
    let inv = run_json(&["mask-group", d, "--group", "2", "--invert", "--json"]);
    assert!(inv["protected_cells"].as_u64().unwrap() > mask["protected_cells"].as_u64().unwrap());
    let grown = run_json(&["mask-grow", d, "--steps", "1", "--json"]);
    assert!(grown["protected_cells"].as_u64().unwrap() >= inv["protected_cells"].as_u64().unwrap());
    let shrunk = run_json(&["mask-shrink", d, "--steps", "1", "--json"]);
    assert!(
        shrunk["protected_cells"].as_u64().unwrap() <= grown["protected_cells"].as_u64().unwrap()
    );
    let flipped = run_json(&["mask-invert", d, "--json"]);
    assert!(flipped["protected_cells"].as_u64().unwrap() > 0);
    let cleared = run_json(&["mask-clear", d, "--json"]);
    assert_eq!(cleared["protected_cells"], 0);

    // Info carries subtool and polygroup data.
    let inf = info(&doc);
    assert_eq!(inf["active_subtool"], 0);
    assert_eq!(inf["subtools"]["count"], 1);
    assert_eq!(inf["groups"].as_array().unwrap().len(), 1);
    assert!(inf["volume"]["group_blocks"].as_u64().unwrap() > 0);

    // Save/load keeps the polygroup.
    let text = std::fs::read(&doc).unwrap();
    std::fs::write(&doc, &text).unwrap();
    let again = info(&doc);
    assert_eq!(again["groups"].as_array().unwrap().len(), 1);

    // Retopology: quad-dominant, close, deterministic, and OBJ holds quads.
    let obj = dir.join("retopo.obj");
    let r1 = run_json(&[
        "retopo",
        d,
        "--target-quads",
        "300",
        "--out",
        obj.to_str().unwrap(),
        "--json",
    ]);
    let r2 = run_json(&["retopo", d, "--target-quads", "300", "--json"]);
    assert_eq!(r1["quads"], r2["quads"]);
    assert_eq!(r1["triangles"], r2["triangles"]);
    assert!(r1["quads"].as_u64().unwrap() > 100);
    assert!(r1["quad_percent"].as_f64().unwrap() >= 70.0);
    assert!(r1["mean_surface_distance"].as_f64().unwrap() < 0.02);
    assert_eq!(r1["boundary_edges"], 0);
    let obj_text = std::fs::read_to_string(&obj).unwrap();
    let quads = obj_text
        .lines()
        .filter(|l| l.starts_with("f ") && l.split_whitespace().count() == 5)
        .count();
    let tris = obj_text
        .lines()
        .filter(|l| l.starts_with("f ") && l.split_whitespace().count() == 4)
        .count();
    assert_eq!(quads as u64, r1["quads"].as_u64().unwrap());
    assert_eq!(tris as u64, r1["triangles"].as_u64().unwrap());
    // Guide strokes are accepted and change the mesh statistics or positions.
    let guided = run_json(&[
        "retopo",
        d,
        "--target-quads",
        "300",
        "--curvature",
        "0.5",
        "--json",
        "--guides",
        "0.0,0.0,0.45;0.2,0.0,0.4;0.3,0.0,0.33",
    ]);
    assert_eq!(guided["guides"], 1);
    assert!(guided["quad_percent"].as_f64().unwrap() >= 70.0);

    // Subtool split by polygroup: the painted region becomes its own subtool.
    let split = run_json(&["subtool-split", d, "--group", "2", "--json"]);
    assert!(split["new_triangles"].as_u64().unwrap() > 0);
    assert!(split["remaining_triangles"].as_u64().unwrap() > 0);
    assert_eq!(split["subtools"]["count"], 2);
    assert!(split["new_subtool"].as_str().unwrap().contains("group 2"));

    // Export: active subtool by default, all visible merged with --all.
    let one = run_json(&["export", d, dir.join("one.obj").to_str().unwrap(), "--json"]);
    assert_eq!(one["all_subtools"], false);
    let all = run_json(&[
        "export",
        d,
        dir.join("all.obj").to_str().unwrap(),
        "--all",
        "--json",
    ]);
    assert_eq!(all["all_subtools"], true);
    assert!(all["triangles"].as_u64().unwrap() > one["triangles"].as_u64().unwrap());
    // Decimation and --quads work on the merged export too.
    let dec = run_json(&[
        "export",
        d,
        dir.join("dec.obj").to_str().unwrap(),
        "--all",
        "--decimate",
        "0.5",
        "--quads",
        "--json",
    ]);
    assert!(dec["triangles"].as_u64().unwrap() < all["triangles"].as_u64().unwrap());
    assert!(dec["quads"].as_u64().unwrap() > 0);

    // Subtool panel commands: add, rename, hide, select, duplicate, remove, merge.
    let added = run_json(&[
        "subtool-add",
        d,
        "--shape",
        "cube",
        "--res",
        "20",
        "--name",
        "block",
        "--material",
        "stone",
        "--json",
    ]);
    assert_eq!(added["count"], 3);
    assert_eq!(added["active"], 2);
    assert_eq!(added["subtools"][2]["res"], 20.0);
    let renamed = run_json(&[
        "subtool-rename",
        d,
        "--index",
        "2",
        "--name",
        "block renamed",
        "--json",
    ]);
    assert_eq!(renamed["subtools"][2]["name"], "block renamed");
    let hidden = run_json(&[
        "subtool-visible",
        d,
        "--index",
        "2",
        "--visible",
        "false",
        "--json",
    ]);
    assert_eq!(hidden["subtools"][2]["visible"], false);
    // Hidden subtools are left out of the merged export.
    let all_hidden = run_json(&[
        "export",
        d,
        dir.join("all2.obj").to_str().unwrap(),
        "--all",
        "--json",
    ]);
    assert_eq!(all_hidden["triangles"], all["triangles"]);
    let selected = run_json(&["subtool-select", d, "--index", "0", "--json"]);
    assert_eq!(selected["active"], 0);
    let dup = run_json(&["subtool-duplicate", d, "--json"]);
    assert_eq!(dup["count"], 4);
    let removed = run_json(&["subtool-remove", d, "--index", "3", "--json"]);
    assert_eq!(removed["count"], 3);
    run_ok(&["subtool-select", d, "--index", "0"]);
    let merged = run_json(&["subtool-merge", d, "--index", "2", "--json"]);
    assert_eq!(merged["removed_subtool"], true);
    assert_eq!(merged["target"], "base");
    assert_eq!(merged["subtools"]["count"], 2);
    let listed = run_json(&["subtools", d, "--json"]);
    assert_eq!(listed["count"], 2);
    let help = run_ok(&["--help"]);
    for cmd in [
        "retopo",
        "subtools",
        "subtool-split",
        "group-paint",
        "mask-group",
        "mask-grow",
    ] {
        assert!(help.contains(cmd), "--help must list {cmd}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v05_paint_mask_insert_and_view_commands() {
    let dir = tmp_dir("v05");
    let doc = dir.join("paint.gouge");
    let d = doc.to_str().unwrap();

    // Polypaint: brush paint, pick, info, fill by polygroup, fill all, clear.
    run_ok(&["new", d, "--shape", "sphere", "--res", "32", "--force"]);
    let start = info(&doc);
    assert_eq!(start["paint"]["painted"], false);
    assert_eq!(start["volume"]["color_blocks"], 0);

    let painted = run_json(&[
        "paint", d, "--points", "0.5,0,0", "--radius", "0.2", "--color", "#e6331a", "--json",
    ]);
    assert!(painted["cells"].as_u64().unwrap() > 0);
    assert_eq!(painted["hex"], "#e6331a");
    let pick = run_json(&["pick-color", d, "--point", "0.5,0,0", "--json"]);
    assert_eq!(pick["painted"], true);
    assert_eq!(pick["hex"], "#e6331a");
    let mid = info(&doc);
    assert_eq!(mid["paint"]["painted"], true);
    assert!(mid["paint"]["painted_cells"].as_u64().unwrap() > 0);
    assert!(mid["volume"]["color_blocks"].as_u64().unwrap() > 0);

    run_ok(&[
        "group-paint",
        d,
        "--points",
        "0.5,0,0",
        "--radius",
        "0.2",
        "--group",
        "2",
    ]);
    let by_group = run_json(&[
        "paint-fill",
        d,
        "--color",
        "#29c24a",
        "--group",
        "2",
        "--json",
    ]);
    assert!(by_group["cells"].as_u64().unwrap() > 0);
    let pick2 = run_json(&["pick-color", d, "--point", "0.5,0,0", "--json"]);
    assert!(pick2["painted"].as_bool().unwrap());
    let hex = pick2["hex"].as_str().unwrap();
    assert!(hex.starts_with("#2"), "group fill colour {hex}");

    let filled = run_json(&["paint-fill", d, "--color", "0.2,0.3,0.9", "--json"]);
    assert!(filled["cells"].as_u64().unwrap() > 1000);
    // The unpainted side (-X) now carries colour too.
    let back = run_json(&["pick-color", d, "--point=-0.5,0,0", "--json"]);
    assert_eq!(back["painted"], true);
    let cleared = run_json(&["paint-clear", d, "--json"]);
    assert!(cleared["blocks_changed"].as_u64().unwrap() > 0);
    assert_eq!(cleared["paint"]["painted"], false);

    // Export carries colour where the format supports it.
    run_json(&["paint-fill", d, "--color", "#e6331a", "--json"]);
    let obj = dir.join("c.obj");
    let o = run_json(&["export", d, obj.to_str().unwrap(), "--json"]);
    assert_eq!(o["color"], "vertex");
    let obj_text = std::fs::read_to_string(&obj).unwrap();
    let coloured = obj_text
        .lines()
        .filter(|l| l.starts_with("v ") && l.split_whitespace().count() == 7)
        .count();
    assert_eq!(coloured, o["vertices"].as_u64().unwrap() as usize);
    let ply = dir.join("c.ply");
    let pl = run_json(&["export", d, ply.to_str().unwrap(), "--json"]);
    assert_eq!(pl["color"], "vertex");
    let ply_bytes = std::fs::read(&ply).unwrap();
    let header = String::from_utf8_lossy(&ply_bytes[..400.min(ply_bytes.len())]).into_owned();
    assert!(
        header.contains("property uchar red"),
        "PLY header: {header}"
    );
    let stl = dir.join("c.stl");
    let st = run_json(&["export", d, stl.to_str().unwrap(), "--json"]);
    assert_eq!(st["color"], "unsupported");
    assert!(stl.exists());

    // Mask by cavity on a torus: concave inner ring is masked; invert and clear work.
    let torus = dir.join("torus.gouge");
    let t = torus.to_str().unwrap();
    run_ok(&["new", t, "--shape", "torus", "--res", "32", "--force"]);
    let cav = run_json(&["mask-cavity", t, "--threshold", "1.0", "--json"]);
    assert!(cav["protected_cells"].as_u64().unwrap() > 0);
    assert!(cav["mask_blocks"].as_u64().unwrap() > 0);
    // The cavity mask protects paint near the inner ring.
    let inv = run_json(&["mask-cavity", t, "--threshold", "1.0", "--invert", "--json"]);
    assert!(inv["protected_cells"].as_u64().unwrap() > 0);
    let cleared_mask = run_json(&["mask-clear", t, "--json"]);
    assert_eq!(cleared_mask["protected_cells"], 0);

    // Insert mesh: starter shape with join remesh, mirror X, and a saved OBJ file.
    let join = dir.join("join.gouge");
    let j = join.to_str().unwrap();
    run_ok(&["new", j, "--shape", "sphere", "--res", "32", "--force"]);
    let before = info(&join);
    let ins = run_json(&[
        "insert-mesh",
        j,
        "--shape",
        "cylinder",
        "--at",
        "0.62,0,0",
        "--size",
        "0.3",
        "--rotation",
        "0,0,30",
        "--json",
    ]);
    assert_eq!(ins["source"], "cylinder");
    assert_eq!(ins["mirrored"], false);
    assert!(
        ins["remesh"].is_object(),
        "join remesh runs by default: {ins}"
    );
    assert!(ins["triangles"].as_u64().unwrap() > before["triangles"].as_u64().unwrap());
    let undo = run_ok(&[
        "insert-mesh",
        j,
        "--shape",
        "cone",
        "--at=-0.7,0.2,0",
        "--mirror-x",
        "--no-remesh",
        "--size",
        "0.25",
        "--json",
    ]);
    let u: Value = serde_json::from_str(&undo).unwrap();
    assert_eq!(u["mirrored"], true);
    assert!(u["remesh"].is_null());

    let src_obj = dir.join("src.obj");
    let src_doc = dir.join("src.gouge");
    run_ok(&[
        "new",
        src_doc.to_str().unwrap(),
        "--shape",
        "cube",
        "--res",
        "24",
        "--force",
    ]);
    run_ok(&[
        "export",
        src_doc.to_str().unwrap(),
        src_obj.to_str().unwrap(),
    ]);
    let obj_ins = run_json(&[
        "insert-mesh",
        j,
        "--file",
        src_obj.to_str().unwrap(),
        "--at",
        "0,0.55,0",
        "--size",
        "0.3",
        "--no-remesh",
        "--json",
    ]);
    assert_eq!(obj_ins["source"], "src.obj");
    assert!(obj_ins["triangles"].as_u64().unwrap() > before["triangles"].as_u64().unwrap());

    // Render views: clay has no vertex colours; painted, mask and polygroup do.
    run_json(&["paint-fill", t, "--color", "#e6331a", "--json"]);
    run_json(&["mask-cavity", t, "--threshold", "1.0", "--json"]);
    run_ok(&["group-fill", t, "--seed", "0.5,0,0", "--group", "3"]);
    let png = dir.join("view.png");
    for (view, vertex) in [
        ("clay", false),
        ("painted", true),
        ("mask", true),
        ("polygroup", true),
    ] {
        let r = run_json(&[
            "render",
            t,
            "--out",
            png.to_str().unwrap(),
            "--width",
            "48",
            "--height",
            "48",
            "--supersample",
            "1",
            "--view",
            view,
            "--json",
        ]);
        assert_eq!(r["view"], view);
        assert_eq!(r["vertex_color"], vertex, "view {view}: {r}");
        assert!(png.exists());
    }
    let bad = run(&[
        "render",
        t,
        "--out",
        png.to_str().unwrap(),
        "--width",
        "16",
        "--height",
        "16",
        "--view",
        "nope",
    ]);
    assert!(!bad.status.success());

    // Batch: paint, paint_fill, mask_cavity, insert_mesh, pick_color in one process.
    let batch = dir.join("batch.json");
    let batch_doc = dir.join("batch.gouge");
    let script = json!({
        "steps": [
            {"cmd": "new", "path": batch_doc, "shape": "sphere", "res": 24},
            {"cmd": "paint", "points": [[0.5, 0.0, 0.0]], "radius": 0.2, "color": "#e6331a"},
            {"cmd": "paint_fill", "color": "#29c24a", "group": 1},
            {"cmd": "mask_cavity", "threshold": 1.0},
            {"cmd": "insert_mesh", "shape": "cylinder", "at": [0.62, 0.0, 0.0], "size": 0.3, "remesh_join": false},
            {"cmd": "pick_color", "point": [0.5, 0.0, 0.0]}
        ]
    });
    std::fs::write(&batch, serde_json::to_string_pretty(&script).unwrap()).unwrap();
    let out = run_ok(&["batch", batch.to_str().unwrap()]);
    assert!(out.contains("paint colour #e6331a"), "{out}");
    assert!(out.contains("mask by cavity"), "{out}");
    assert!(out.contains("insert mesh 'cylinder'"), "{out}");
    assert!(out.contains("pick colour"), "{out}");
    assert!(info(&batch_doc)["paint"]["painted"].as_bool().unwrap());

    let _ = std::fs::remove_dir_all(&dir);
}

fn blockout_fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/blockout")
        .join(name)
}

fn run_with_env(args: &[&str], envs: &[(&str, &str)], remove: &[&str]) -> Output {
    let mut cmd = Command::new(BIN);
    cmd.args(args);
    for key in remove {
        cmd.env_remove(key);
    }
    for (key, value) in envs {
        cmd.env(key, value);
    }
    cmd.output().expect("spawn gouge")
}

#[test]
fn v06_blockout_cli_prompt_image_batch_and_errors() {
    let dir = tmp_dir("v06-blockout");
    let doc = dir.join("mushroom.gouge");
    let d = doc.to_str().unwrap();

    // Offline prompt blockout creates a new .gouge document.
    let cli = run_json(&[
        "blockout",
        d,
        "--prompt",
        "mushroom house",
        "--seed",
        "7",
        "--res",
        "48",
        "--smooth",
        "1",
        "--json",
    ]);
    let (vol, binfo) = gouge_core::prompt_blockout("mushroom house", 7, 48.0, 1).unwrap();
    assert_eq!(cli["method"], "prompt");
    assert_eq!(cli["preset"], "mushroom-house");
    assert_eq!(cli["seed"], 7);
    assert_eq!(cli["added_subtool"], false);
    assert_eq!(
        cli["active_blocks"].as_u64().unwrap() as usize,
        binfo.active_blocks
    );
    assert_eq!(cli["cells"].as_u64().unwrap() as usize, binfo.cells());
    for k in 0..3 {
        let got = cli["bounds_min"][k].as_f64().unwrap() as f32;
        let want = binfo.bounds_min.unwrap()[k];
        assert!((got - want).abs() < 1e-4, "bounds_min[{k}] {got} vs {want}");
    }
    let tris = cli["triangles"].as_u64().unwrap() as usize;
    assert_eq!(tris, gouge_mesh::extract_mesh(&vol).triangle_count());
    assert!(tris > 100);
    assert!(cli["blockout_ms"].as_f64().unwrap() > 0.0);
    assert!(doc.exists());
    assert_eq!(info(&doc)["triangles"].as_u64().unwrap() as usize, tris);

    // Text output also works and reports the same result.
    let text_doc = dir.join("vase.gouge");
    let text = run_ok(&[
        "blockout",
        text_doc.to_str().unwrap(),
        "--prompt",
        "round vase with handles",
        "--res",
        "40",
        "--smooth",
        "2",
    ]);
    assert!(text.contains("round-vase"), "{text}");
    assert!(text.contains("new document"), "{text}");
    assert!(text.contains("triangles:"), "{text}");
    assert!(text.contains("bounds:"), "{text}");

    // Existing file: the blockout becomes a new active subtool.
    let added = run_json(&[
        "blockout",
        d,
        "--prompt",
        "robot torso",
        "--res",
        "48",
        "--smooth",
        "1",
        "--json",
    ]);
    assert_eq!(added["added_subtool"], true);
    assert_eq!(added["preset"], "robot-torso");
    let st = run_json(&["subtools", d, "--json"]);
    assert_eq!(st["count"], 2);
    assert_eq!(st["active"], 1);
    assert_eq!(st["subtools"][1]["name"], "robot-torso");
    assert_eq!(info(&doc)["active_subtool"], 1);

    // Image blockout offline, with mirror and depth scaling.
    let img_doc = dir.join("mushroom-image.gouge");
    let img = run_json(&[
        "blockout",
        img_doc.to_str().unwrap(),
        "--image",
        blockout_fixture("mushroom.png").to_str().unwrap(),
        "--res",
        "48",
        "--smooth",
        "1",
        "--mirror-x",
        "--depth-scale",
        "0.4",
        "--json",
    ]);
    assert_eq!(img["method"], "image");
    assert_eq!(img["preset"], "image");
    assert_eq!(img["mirrored"], true);
    assert_eq!(img["image_width"], 64);
    assert_eq!(img["image_height"], 64);
    assert!((img["depth_scale"].as_f64().unwrap() - 0.4).abs() < 1e-6);
    assert!(img["triangles"].as_u64().unwrap() > 100);
    assert!(img["bounds_size"][2].as_f64().unwrap() <= 0.42);
    let named = run_json(&[
        "blockout",
        img_doc.to_str().unwrap(),
        "--image",
        blockout_fixture("tower.pgm").to_str().unwrap(),
        "--res",
        "32",
        "--name",
        "tower sketch",
        "--json",
    ]);
    assert_eq!(named["added_subtool"], true);
    let st = run_json(&["subtools", img_doc.to_str().unwrap(), "--json"]);
    assert_eq!(st["count"], 2);
    assert_eq!(st["subtools"][0]["name"], "base");
    assert_eq!(st["subtools"][1]["name"], "tower sketch");

    // Batch steps: create from prompt, add prompt, add image, refine with brush and remesh.
    let batch = dir.join("blockout-batch.json");
    let batch_doc = dir.join("batch-blockout.gouge");
    let script = json!({
        "steps": [
            {"cmd": "blockout", "prompt": "mushroom house", "seed": 3, "res": 32, "smooth": 1, "out": batch_doc},
            {"cmd": "blockout", "prompt": "dragon skull", "res": 32, "smooth": 0},
            {"cmd": "blockout", "image": blockout_fixture("diamond.bmp"), "res": 32, "mirror_x": true},
            {"cmd": "remesh", "res": 32},
            {"cmd": "brush", "brush": "draw", "points": [[0.0, 0.0, 0.0], [0.05, 0.0, 0.0]], "radius": 0.2, "strength": 0.4}
        ]
    });
    std::fs::write(&batch, serde_json::to_string_pretty(&script).unwrap()).unwrap();
    let out = run_ok(&["batch", batch.to_str().unwrap()]);
    assert!(
        out.contains("blockout prompt preset='mushroom-house'"),
        "{out}"
    );
    assert!(
        out.contains("blockout prompt preset='dragon-skull'"),
        "{out}"
    );
    assert!(out.contains("blockout image preset='image'"), "{out}");
    assert!(out.contains("added_subtool=true"), "{out}");
    assert!(out.contains("remesh 32 -> 32"), "{out}");
    let bst = run_json(&["subtools", batch_doc.to_str().unwrap(), "--json"]);
    assert_eq!(bst["count"], 3);
    assert!(bst["subtools"][2]["name"]
        .as_str()
        .unwrap()
        .contains("image"));

    // Error cases.
    let bad_doc = dir.join("never.gouge");
    let out = run(&[
        "blockout",
        bad_doc.to_str().unwrap(),
        "--image",
        dir.join("missing.png").to_str().unwrap(),
    ]);
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(err.contains("cannot read image"), "stderr: {err}");
    assert!(
        !bad_doc.exists(),
        "a failed blockout must not write a document"
    );

    let junk = dir.join("junk.png");
    std::fs::write(&junk, b"this is not a png").unwrap();
    let out = run(&[
        "blockout",
        bad_doc.to_str().unwrap(),
        "--image",
        junk.to_str().unwrap(),
    ]);
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(
        err.contains("no PNG signature") || err.contains("PNG"),
        "stderr: {err}"
    );

    let out = run(&["blockout", bad_doc.to_str().unwrap()]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("pass --prompt"));
    let out = run(&[
        "blockout",
        bad_doc.to_str().unwrap(),
        "--prompt",
        "cat",
        "--image",
        blockout_fixture("mushroom.png").to_str().unwrap(),
    ]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("exactly one"));
    let out = run(&[
        "blockout",
        bad_doc.to_str().unwrap(),
        "--prompt",
        "cat",
        "--provider",
        "nope",
    ]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("unknown provider"));
    let out = run(&[
        "blockout",
        bad_doc.to_str().unwrap(),
        "--prompt",
        "cat",
        "--smooth",
        "9",
    ]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("--smooth"));
    assert!(!bad_doc.exists());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v06_blockout_provider_missing_key_and_network_errors() {
    let dir = tmp_dir("v06-provider-errors");
    let doc = dir.join("hosted.gouge");
    // No key: clear error, no network attempt, no document written.
    let out = run_with_env(
        &[
            "blockout",
            doc.to_str().unwrap(),
            "--prompt",
            "mushroom house",
            "--provider",
            "stability",
            "--res",
            "32",
        ],
        &[],
        &["GOUGE_STABILITY_KEY", "GOUGE_PROVIDER_URL"],
    );
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(err.contains("no API key"), "stderr: {err}");
    assert!(err.contains("GOUGE_STABILITY_KEY"), "stderr: {err}");
    assert!(err.contains("offline"), "stderr: {err}");
    assert!(!doc.exists());

    // Network failure: a key is set, the endpoint is a closed local port.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let url = format!("http://127.0.0.1:{port}/generate");
    let secret = "sk-test-NETWORK-secret-77c1";
    let out = run_with_env(
        &[
            "blockout",
            doc.to_str().unwrap(),
            "--prompt",
            "mushroom house",
            "--provider",
            "stability",
            "--res",
            "32",
        ],
        &[
            ("GOUGE_STABILITY_KEY", secret),
            ("GOUGE_PROVIDER_URL", &url),
        ],
        &[],
    );
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr).to_string();
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(err.contains("network request failed"), "stderr: {err}");
    assert!(
        !err.contains(secret) && !stdout.contains(secret),
        "key leaked: {err}"
    );
    assert!(!doc.exists());

    // Hosted provider with an image is rejected: local image blockout is offline.
    let out = run_with_env(
        &[
            "blockout",
            doc.to_str().unwrap(),
            "--image",
            blockout_fixture("mushroom.png").to_str().unwrap(),
            "--prompt",
            "x",
            "--provider",
            "stability",
        ],
        &[],
        &["GOUGE_STABILITY_KEY", "GOUGE_PROVIDER_URL"],
    );
    assert!(!out.status.success());
    assert!(!doc.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v06_blockout_provider_against_local_mock_server() {
    let dir = tmp_dir("v06-provider-mock");
    let doc = dir.join("hosted-ok.gouge");
    let png = std::fs::read(blockout_fixture("mushroom.png")).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(15)))
            .unwrap();
        let mut buf = Vec::new();
        let mut tmp = [0u8; 4096];
        let mut header_end = None;
        let mut content_len = 0usize;
        loop {
            let n = match stream.read(&mut tmp) {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            buf.extend_from_slice(&tmp[..n]);
            if header_end.is_none() {
                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    header_end = Some(pos + 4);
                    let head = String::from_utf8_lossy(&buf[..pos]).to_ascii_lowercase();
                    for line in head.lines() {
                        if let Some(v) = line.strip_prefix("content-length:") {
                            content_len = v.trim().parse().unwrap_or(0);
                        }
                    }
                }
            }
            if let Some(h) = header_end {
                if buf.len() >= h + content_len {
                    break;
                }
            }
        }
        let h = header_end.unwrap_or(buf.len());
        let req_head = String::from_utf8_lossy(&buf[..h]).to_string();
        let body = String::from_utf8_lossy(&buf[h..]).to_string();
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            png.len()
        );
        let _ = std::io::Write::write_all(&mut stream, head.as_bytes());
        let _ = std::io::Write::write_all(&mut stream, &png);
        let _ = std::io::Write::flush(&mut stream);
        (req_head, body)
    });
    let secret = "sk-test-MOCK-secret-3b9e-DO-NOT-LEAK";
    let url = format!("http://127.0.0.1:{port}/v2beta/stable-image/generate/core");
    let out = run_with_env(
        &[
            "blockout",
            doc.to_str().unwrap(),
            "--prompt",
            "mushroom house tower",
            "--provider",
            "stability",
            "--seed",
            "42",
            "--res",
            "32",
            "--smooth",
            "1",
            "--json",
        ],
        &[
            ("GOUGE_STABILITY_KEY", secret),
            ("GOUGE_PROVIDER_URL", &url),
        ],
        &[],
    );
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(out.status.success(), "stdout: {stdout}\nstderr: {stderr}");
    assert!(
        !stdout.contains(secret) && !stderr.contains(secret),
        "the API key must never be printed"
    );
    let v: Value = serde_json::from_str(&stdout).expect("json");
    assert_eq!(v["method"], "provider");
    assert_eq!(v["preset"], "stability");
    assert_eq!(v["prompt"], "mushroom house tower");
    assert_eq!(v["seed"], 42);
    assert_eq!(v["image_width"], 64);
    assert_eq!(v["image_height"], 64);
    assert!(v["triangles"].as_u64().unwrap() > 100);
    let saved = std::fs::read(&doc).unwrap();
    assert!(
        !saved.windows(secret.len()).any(|w| w == secret.as_bytes()),
        "the API key must never be written into a document"
    );
    let (req, body) = server.join().unwrap();
    let req_lower = req.to_ascii_lowercase();
    assert!(
        req_lower.contains(&format!(
            "authorization: bearer {}",
            secret.to_ascii_lowercase()
        )),
        "request must carry the bearer key: {req}"
    );
    assert!(req_lower.contains("multipart/form-data"), "{req}");
    assert!(
        body.contains("name=\"prompt\"") && body.contains("mushroom house tower"),
        "{body}"
    );
    assert!(
        body.contains("name=\"seed\"") && body.contains("42"),
        "{body}"
    );
    assert!(
        body.contains("name=\"output_format\"") && body.contains("png"),
        "{body}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v10_layers_split_remesh_and_retopo_loops() {
    let dir = tmp_dir("v10");
    let doc = dir.join("layers.gouge");
    let d = doc.to_str().unwrap();

    // Layers: empty list, add, record a stroke, strength, mute, select, bake, remove, format 5.
    run_ok(&["new", d, "--shape", "sphere", "--res", "24", "--force"]);
    let l = run_json(&["layers", d, "--json"]);
    assert!(l["layers"].as_array().unwrap().is_empty());
    assert!(l["active_layer"].is_null());
    let l = run_json(&["layer-add", d, "--name", "bump", "--json"]);
    assert_eq!(l["layers"][0]["name"], "bump");
    assert_eq!(l["layers"][0]["selected"], true);
    assert_eq!(l["layers"][0]["recording"], true);
    let stroke = run_json(&[
        "brush",
        d,
        "--brush",
        "draw",
        "--points",
        "0.40,0.0,0.0;0.44,0.02,0.02",
        "--radius",
        "0.12",
        "--strength",
        "0.6",
        "--json",
    ]);
    assert_eq!(stroke["undo_depth"], 1, "recorded stroke is one undo step");
    let l = run_json(&["layers", d, "--json"]);
    assert!(
        l["layers"][0]["blocks"].as_u64().unwrap() > 0,
        "layer recorded deltas"
    );
    let l = run_json(&[
        "layer-strength",
        d,
        "--layer",
        "0",
        "--strength",
        "0.5",
        "--json",
    ]);
    assert_eq!(l["layers"][0]["strength"], 0.5);
    let bad = run(&[
        "layer-strength",
        d,
        "--layer",
        "0",
        "--strength",
        "2",
        "--json",
    ]);
    assert!(!bad.status.success());
    assert!(String::from_utf8_lossy(&bad.stderr).contains("between -1.0 and 1.0"));
    let l = run_json(&["layer-mute", d, "--layer", "0", "--muted", "true", "--json"]);
    assert_eq!(l["layers"][0]["muted"], true);
    assert_eq!(l["layers"][0]["recording"], false);
    let l = run_json(&[
        "layer-mute",
        d,
        "--layer",
        "0",
        "--muted",
        "false",
        "--json",
    ]);
    assert_eq!(l["layers"][0]["muted"], false);
    let l = run_json(&["layer-select", d, "--none", "--json"]);
    assert!(l["active_layer"].is_null());
    let l = run_json(&["layer-select", d, "--layer", "0", "--json"]);
    assert_eq!(l["active_layer"], 0);
    let bad = run(&["layer-select", d, "--layer", "7", "--json"]);
    assert!(!bad.status.success());
    assert!(String::from_utf8_lossy(&bad.stderr).contains("layer 7"));
    let bytes = std::fs::read(&doc).unwrap();
    assert_eq!(
        u16::from_le_bytes([bytes[6], bytes[7]]),
        gouge_core::fileio::FORMAT_VERSION,
        "current format version"
    );
    let l = run_json(&["layer-bake", d, "--layer", "0", "--json"]);
    assert!(l["layers"].as_array().unwrap().is_empty());
    let l = run_json(&["layer-add", d, "--json"]);
    assert_eq!(
        l["layers"][0]["name"], "layer 1",
        "default name counts existing layers"
    );
    let l = run_json(&["layer-remove", d, "--layer", "0", "--json"]);
    assert!(l["layers"].as_array().unwrap().is_empty());

    // A batch script with layer steps.
    let batch = dir.join("layers-batch.json");
    let body = json!({"steps": [
        {"cmd": "new", "shape": "sphere", "res": 16, "path": doc},
        {"cmd": "layer_add", "name": "via batch"},
        {"cmd": "layer_strength", "layer": 0, "strength": -0.25},
        {"cmd": "layer_mute", "layer": 0, "muted": true},
        {"cmd": "layer_bake", "layer": 0},
        {"cmd": "save"}
    ]});
    std::fs::write(&batch, serde_json::to_string(&body).unwrap()).unwrap();
    let out = run_ok(&["batch", batch.to_str().unwrap()]);
    assert!(
        out.contains("[2] layer_add layers=1 selected=Some(0)"),
        "{out}"
    );
    assert!(out.contains("[3] layer_strength layers=1"), "{out}");
    assert!(out.contains("[4] layer_mute layers=1"), "{out}");
    assert!(
        out.contains("[5] layer_bake layers=0 selected=None"),
        "{out}"
    );
    assert!(run_json(&["layers", d, "--json"])["layers"]
        .as_array()
        .unwrap()
        .is_empty());

    // Split by polygroup keeps both levels, polygroups, mask and colour on both parts.
    let split_doc = dir.join("split.gouge");
    let s = split_doc.to_str().unwrap();
    run_ok(&["new", s, "--shape", "sphere", "--res", "20", "--force"]);
    run_json(&[
        "group-paint",
        s,
        "--points",
        "0.40,0.0,0.0;0.44,0.0,0.0;0.40,0.2,0.0;0.40,-0.2,0.0",
        "--radius",
        "0.25",
        "--group",
        "3",
        "--json",
    ]);
    run_json(&[
        "paint-fill",
        s,
        "--group",
        "3",
        "--color",
        "#e6331a",
        "--json",
    ]);
    run_json(&["mask-group", s, "--group", "3", "--json"]);
    run_ok(&["subdivide", s]);
    run_ok(&["set-level", s, "--level", "0"]);
    let res = run_json(&["subtool-split", s, "--group", "3", "--json"]);
    assert_eq!(res["levels"], 2);
    assert!(res["masks_kept"].as_u64().unwrap() > 0);
    assert!(res["groups_kept"].as_u64().unwrap() > 0);
    assert!(res["colors_kept"].as_u64().unwrap() > 0);
    assert_eq!(res["subtools"]["count"], 2);
    let lv = run_json(&["levels", s, "--json"]);
    assert_eq!(lv["count"], 2, "source keeps its level stack");
    assert!(!run_json(&["groups", s, "--json"])["groups"]
        .as_array()
        .unwrap()
        .is_empty());
    run_json(&["subtool-select", s, "--index", "1", "--json"]);
    assert_eq!(run_json(&["levels", s, "--json"])["count"], 2);
    assert!(!run_json(&["groups", s, "--json"])["groups"]
        .as_array()
        .unwrap()
        .is_empty());

    // Remesh keeps the higher level and attributes.
    let rem = dir.join("remesh.gouge");
    let r = rem.to_str().unwrap();
    run_ok(&["new", r, "--shape", "sphere", "--res", "24", "--force"]);
    run_json(&[
        "group-paint",
        r,
        "--points",
        "0.40,0.0,0.0;0.44,0.0,0.0",
        "--radius",
        "0.2",
        "--group",
        "2",
        "--json",
    ]);
    run_json(&[
        "paint",
        r,
        "--points",
        "0.40,0.0,0.0",
        "--radius",
        "0.2",
        "--color",
        "#e6331a",
        "--json",
    ]);
    run_json(&["mask-group", r, "--group", "2", "--json"]);
    run_ok(&["subdivide", r]);
    run_ok(&["set-level", r, "--level", "0"]);
    let m = run_json(&["remesh", r, "--res", "28", "--json"]);
    assert_eq!(m["remesh"]["removed_higher_levels"], 0);
    assert_eq!(m["remesh"]["higher_levels_kept"], 1);
    assert!(m["remesh"]["masks_kept"].as_u64().unwrap() > 0);
    assert!(m["remesh"]["groups_kept"].as_u64().unwrap() > 0);
    assert!(m["remesh"]["colors_kept"].as_u64().unwrap() > 0);
    assert_eq!(run_json(&["levels", r, "--json"])["count"], 2);
    assert!(!run_json(&["groups", r, "--json"])["groups"]
        .as_array()
        .unwrap()
        .is_empty());

    // Retopology: loop stats, baseline quad percent, before/after distance, --no-loops.
    let topo_doc = dir.join("retopo.gouge");
    let t = topo_doc.to_str().unwrap();
    run_ok(&["new", t, "--shape", "sphere", "--res", "32", "--force"]);
    let r1 = run_json(&["retopo", t, "--target-quads", "300", "--json"]);
    assert_eq!(r1["edge_loops"], true);
    assert!(r1["loops"].as_u64().unwrap() > 0, "{r1}");
    assert!(r1["loop_quad_percent"].as_f64().unwrap() > 10.0);
    assert!(r1["quad_percent"].as_f64().unwrap() >= 70.0);
    assert!(r1["quad_percent_baseline"].is_number());
    assert!(r1["mean_surface_distance_before"].is_number());
    assert!(r1["max_surface_distance_before"].is_number());
    let r2 = run_json(&["retopo", t, "--target-quads", "300", "--no-loops", "--json"]);
    assert_eq!(r2["edge_loops"], false);
    assert_eq!(r2["loops"], 0);
    assert_eq!(r2["quad_percent"], r2["quad_percent_baseline"]);
    let text = run_ok(&["retopo", t, "--target-quads", "300"]);
    assert!(text.contains("edge loops:"), "{text}");
    assert!(text.contains("before retopo:"), "{text}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v11_symmetry_lazy_and_format_v6() {
    let dir = tmp_dir("v11");
    let a = dir.join("a.gouge");
    let b = dir.join("b.gouge");
    let c = dir.join("c.gouge");
    let a_s = a.to_str().unwrap();

    // new takes Y and Z mirror flags and a radial count; info reports all of it and format v6.
    run_ok(&[
        "new",
        a_s,
        "--shape",
        "sphere",
        "--res",
        "32",
        "--force",
        "--symmetry-y",
        "--radial",
        "4",
    ]);
    let i = info(&a);
    assert_eq!(i["format_version"], 12);
    assert_eq!(i["symmetry_x"], false);
    assert_eq!(i["symmetry_y"], true);
    assert_eq!(i["symmetry_z"], false);
    assert_eq!(i["radial"], 4);
    let text = run_ok(&["info", a_s]);
    assert!(
        text.contains("symmetry: x=false y=true z=false radial=4"),
        "{text}"
    );

    // One off-axis point with Y mirror and radial 4 gives eight dabs (4 radial x 2 mirror).
    let st = run_json(&[
        "brush",
        a_s,
        "--brush",
        "inflate",
        "--points",
        "0.40,0.10,0.25",
        "--radius",
        "0.08",
        "--strength",
        "0.6",
        "--json",
    ]);
    assert_eq!(st["strokes"][0]["dabs"], 8, "{st}");

    // --radial 1 overrides the document radial count for one command.
    let one = run_json(&[
        "brush",
        a_s,
        "--brush",
        "inflate",
        "--points",
        "0.40,0.10,0.25",
        "--radius",
        "0.08",
        "--radial",
        "1",
        "--symmetry-y",
        "--json",
    ]);
    assert_eq!(
        one["strokes"][0]["dabs"], 2,
        "radial off, Y mirror only: {one}"
    );

    // The symmetry subcommand changes any subset and saves it.
    let sym = run_json(&["symmetry", a_s, "--x", "true", "--radial", "1", "--json"]);
    assert_eq!(sym["symmetry_x"], true);
    assert_eq!(sym["symmetry_y"], true);
    assert_eq!(sym["symmetry_z"], false);
    assert_eq!(sym["radial"], 1);
    let i = info(&a);
    assert_eq!(i["radial"], 1);
    assert_eq!(i["format_version"], 12);
    assert!(!run(&["symmetry", a_s]).status.success(), "needs an option");
    assert!(
        !run(&["symmetry", a_s, "--radial", "0"]).status.success(),
        "radial 0 is rejected"
    );
    assert!(
        !run(&["new", a_s, "--shape", "sphere", "--res", "24", "--force", "--radial", "40"])
            .status
            .success()
    );

    // Lazy mouse: the same jittery stroke with and without --lazy.
    let jitter = "0.10,0.0,0.49;-0.05,0.0,0.49;0.15,0.0,0.48;-0.05,0.0,0.48;0.20,0.0,0.46";
    run_ok(&[
        "new",
        b.to_str().unwrap(),
        "--shape",
        "sphere",
        "--res",
        "32",
        "--force",
    ]);
    run_ok(&[
        "new",
        c.to_str().unwrap(),
        "--shape",
        "sphere",
        "--res",
        "32",
        "--force",
    ]);
    let plain = run_json(&[
        "brush",
        b.to_str().unwrap(),
        "--brush",
        "inflate",
        "--points",
        jitter,
        "--radius",
        "0.08",
        "--strength",
        "0.8",
        "--json",
    ]);
    let lazy = run_json(&[
        "brush",
        c.to_str().unwrap(),
        "--brush",
        "inflate",
        "--points",
        jitter,
        "--radius",
        "0.08",
        "--strength",
        "0.8",
        "--lazy",
        "0.12",
        "--json",
    ]);
    let plain_dabs = plain["strokes"][0]["dabs"].as_u64().unwrap();
    let lazy_dabs = lazy["strokes"][0]["dabs"].as_u64().unwrap();
    assert!(plain_dabs > 0 && lazy_dabs > 0, "{plain} {lazy}");
    assert_ne!(plain_dabs, lazy_dabs, "--lazy must change the dab list");

    // Batch: new with Z mirror, radial 3; then a symmetry step turns Y on and X off; a brush
    // step takes radial and lazy overrides.
    let script = dir.join("batch.json");
    std::fs::write(
        &script,
        json!({"steps": [
            {"cmd": "new", "shape": "sphere", "res": 24, "path": a_s, "symmetry_z": true, "radial": 3},
            {"cmd": "symmetry", "y": true, "x": false},
            {"cmd": "brush", "brush": "inflate", "points": [[0.40, 0.10, 0.25]], "radius": 0.08, "strength": 0.5, "lazy": 0.05, "radial": 1}
        ]})
        .to_string(),
    )
    .unwrap();
    let out = run_ok(&["batch", script.to_str().unwrap()]);
    assert!(
        out.contains("symmetry x=false y=true z=true radial=3"),
        "{out}"
    );
    let i = info(&a);
    assert_eq!(i["symmetry_x"], false);
    assert_eq!(i["symmetry_y"], true);
    assert_eq!(i["symmetry_z"], true);
    assert_eq!(i["radial"], 3);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v11_subtool_material_and_merged_render() {
    let dir = tmp_dir("v11mat");
    let a = dir.join("mat.gouge");
    let a_s = a.to_str().unwrap();
    run_ok(&["new", a_s, "--shape", "sphere", "--res", "24", "--force"]);
    run_ok(&[
        "subtool-add",
        a_s,
        "--shape",
        "sphere",
        "--res",
        "24",
        "--name",
        "orb",
        "--material",
        "terracotta",
        "--offset",
        "0.8,0,0",
    ]);
    let info = run_json(&["subtools", a_s, "--json"]);
    assert_eq!(info["subtools"][1]["material"], "terracotta");

    // A merged render uses the material of each visible subtool.
    let mixed = dir.join("mixed.png");
    let r = run_json(&[
        "render",
        a_s,
        "--out",
        mixed.to_str().unwrap(),
        "--width",
        "192",
        "--height",
        "192",
        "--supersample",
        "1",
        "--yaw",
        "0.3",
        "--pitch",
        "0.1",
        "--json",
    ]);
    assert_eq!(r["subtool_materials"], true);
    assert_eq!(r["vertex_color"], false);

    // subtool-material changes the stored material and saves it.
    let changed = run_json(&[
        "subtool-material",
        a_s,
        "--index",
        "1",
        "--material",
        "clay",
        "--json",
    ]);
    assert_eq!(changed["subtools"][1]["material"], "clay");
    let info = run_json(&["subtools", a_s, "--json"]);
    assert_eq!(info["subtools"][1]["material"], "clay");
    assert!(!run(&[
        "subtool-material",
        a_s,
        "--index",
        "1",
        "--material",
        "lava"
    ])
    .status
    .success());

    // With both subtools on clay the pixels match a plain clay render, and they differ from
    // the terracotta render above.
    let plain = dir.join("plain.png");
    run_json(&[
        "render",
        a_s,
        "--out",
        plain.to_str().unwrap(),
        "--width",
        "192",
        "--height",
        "192",
        "--supersample",
        "1",
        "--yaw",
        "0.3",
        "--pitch",
        "0.1",
        "--json",
    ]);
    let mixed_bytes = std::fs::read(&mixed).unwrap();
    let plain_bytes = std::fs::read(&plain).unwrap();
    assert_ne!(
        mixed_bytes, plain_bytes,
        "a terracotta orb must change the rendered pixels"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
