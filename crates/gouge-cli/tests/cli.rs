//! CLI integration tests: spawn the real `gouge` binary and check end-to-end behaviour.

use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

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
    assert!(out.contains("0.1.0"));
    let help = run_ok(&["--help"]);
    for cmd in [
        "new", "open", "info", "brush", "remesh", "import", "export", "render", "batch", "mcp",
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
    assert_eq!(by_id(2)["result"]["tools"].as_array().unwrap().len(), 14);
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
