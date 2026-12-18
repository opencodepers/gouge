//! `gouge`: headless command-line interface for the Gouge sculpt engine.

use clap::{Args, Parser, Subcommand};
use glam::Vec3;
use gouge_core::brush::BrushKind;
use gouge_core::doc::{RemeshOptions, SculptDoc, StrokeSpec};
use gouge_core::{
    build_shape, load_doc, save_doc, voxelize_mesh, BrushParams, Falloff, SHAPE_NAMES,
};
use gouge_mesh::Mesh;
use gouge_render::{Camera, Material, RenderSettings, Renderer, SceneMesh};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Instant;

#[derive(Parser, Debug)]
#[command(
    name = "gouge",
    version,
    about = "Gouge: headless sculpt engine for tens of millions of polygons",
    long_about = "Gouge sculpts a sparse voxel distance field, extracts a dual-contouring triangle mesh, and renders it with wgpu. Commands cover documents, brush strokes, remeshing, OBJ import/export, viewport renders, batch scripts and an MCP server."
)]
struct Cli {
    /// Worker threads for field edits, remesh and extraction (default: all cores, or GOUGE_THREADS)
    #[arg(long, global = true, value_name = "N")]
    threads: Option<usize>,
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Create a new document from a built-in starter shape
    New(NewArgs),
    /// Open a document and print its summary
    Open(OpenArgs),
    /// Report polygon count, bounds, resolution and memory use
    Info(InfoArgs),
    /// Apply sculpt brush strokes from a JSON spec or inline points
    Brush(BrushArgs),
    /// Resample the active level to a new resolution
    Remesh(RemeshArgs),
    /// Add a higher multires level at twice the top level resolution
    Subdivide(LevelReadArgs),
    /// Show the multires level stack and the active level
    Levels(LevelReadArgs),
    /// Switch the active multires level (0 = base)
    SetLevel(SetLevelArgs),
    /// Delete every multires level above the active one
    DeleteHigher(LevelReadArgs),
    /// Voxelize an OBJ mesh into a new .gouge document
    Import(ImportArgs),
    /// Export the extracted mesh as OBJ, PLY or STL
    Export(ExportArgs),
    /// Render the sculpt to a PNG with the wgpu viewport renderer
    Render(RenderArgs),
    /// Run a JSON batch script of steps in one process
    Batch(BatchArgs),
    /// Run the built-in MCP server over stdio
    Mcp,
}

#[derive(Args, Debug)]
struct NewArgs {
    /// Output .gouge path
    path: PathBuf,
    /// Starter shape: sphere, cube, head or blob
    #[arg(long, default_value = "blob")]
    shape: String,
    /// Voxels per world unit
    #[arg(long, default_value_t = 128.0)]
    res: f32,
    /// Document name
    #[arg(long)]
    name: Option<String>,
    /// Overwrite an existing file
    #[arg(long)]
    force: bool,
    /// Enable X mirror symmetry
    #[arg(long)]
    symmetry_x: bool,
}

#[derive(Args, Debug)]
struct OpenArgs {
    path: PathBuf,
}

#[derive(Args, Debug)]
struct InfoArgs {
    path: PathBuf,
    /// Print JSON instead of text
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct BrushArgs {
    path: PathBuf,
    /// Brush: draw, inflate, smooth, flatten, pinch, grab, mask or unmask
    #[arg(long, default_value = "draw")]
    brush: String,
    /// Stroke points as "x,y,z;x,y,z" in world space
    #[arg(long)]
    points: Option<String>,
    /// JSON stroke spec file (see docs/CLI.md)
    #[arg(long)]
    stroke: Option<PathBuf>,
    /// Brush radius in world units
    #[arg(long, default_value_t = 0.1)]
    radius: f32,
    /// Brush strength, -1 to 1 (negative carves with inflate, flatten, pinch and smooth)
    #[arg(long, default_value_t = 0.5)]
    strength: f32,
    /// Falloff: smooth, linear, dome or sharp
    #[arg(long, default_value = "smooth")]
    falloff: String,
    /// Dab spacing as a fraction of the radius
    #[arg(long, default_value_t = 0.25)]
    spacing: f32,
    /// Mirror the stroke across the X = 0 plane for this command
    #[arg(long)]
    symmetry_x: bool,
    /// Disable the document symmetry for this command
    #[arg(long, conflicts_with = "symmetry_x")]
    no_symmetry_x: bool,
    /// Print JSON instead of text
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct RemeshArgs {
    path: PathBuf,
    /// New resolution in voxels per world unit
    #[arg(long, conflicts_with = "voxel_size_mm")]
    res: Option<f32>,
    /// Target voxel size in millimetres (1 world unit = 100 mm)
    #[arg(long, value_name = "MM")]
    voxel_size_mm: Option<f32>,
    /// Light Laplacian smoothing passes after resampling, 0 to 4 (softens seams, softens detail)
    #[arg(long, default_value_t = 0)]
    smooth: u32,
    /// Snap the new grid origin to a whole new voxel (moves the shape by at most half a new voxel)
    #[arg(long)]
    snap_grid: bool,
    /// Project new samples onto the old surface with up to 4 Newton steps (keeps detail sharper;
    /// costs extra field samples per new grid point)
    #[arg(long)]
    project: bool,
    /// Fill small enclosed holes (at most --hole-limit blocks each) and mark them solid
    #[arg(long)]
    fill_holes: bool,
    /// Largest hole in blocks that --fill-holes fills (default 64)
    #[arg(long, value_name = "BLOCKS")]
    hole_limit: Option<usize>,
    /// Print JSON instead of text
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct LevelReadArgs {
    path: PathBuf,
    /// Print JSON instead of text
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct SetLevelArgs {
    path: PathBuf,
    /// Level index to make active (0 = base)
    #[arg(long, value_name = "N")]
    level: usize,
    /// Print JSON instead of text
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct ImportArgs {
    /// Input OBJ file
    input: PathBuf,
    /// Output .gouge path
    output: PathBuf,
    /// Voxels per world unit
    #[arg(long, default_value_t = 128.0)]
    res: f32,
    /// Overwrite an existing file
    #[arg(long)]
    force: bool,
    /// Print JSON instead of text
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct ExportArgs {
    /// Input .gouge document
    path: PathBuf,
    /// Output mesh path (.obj, .ply or .stl)
    output: PathBuf,
    /// Force a format instead of using the output extension
    #[arg(long)]
    format: Option<String>,
    /// Omit vertex normals from OBJ output
    #[arg(long)]
    no_normals: bool,
    /// QEM decimation target triangle ratio, 0.01 to 1 (for example 0.5 halves the triangles)
    #[arg(long, value_name = "RATIO")]
    decimate: Option<f32>,
    /// Write quad-dominant faces (OBJ and PLY only; about 73% of faces become quads, STL stays triangles)
    #[arg(long)]
    quads: bool,
    /// Print JSON instead of text
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct RenderArgs {
    /// Input .gouge document
    path: PathBuf,
    /// Output PNG path
    #[arg(long)]
    out: PathBuf,
    #[arg(long, default_value_t = 1024)]
    width: u32,
    #[arg(long, default_value_t = 1024)]
    height: u32,
    /// Camera yaw in radians
    #[arg(long)]
    yaw: Option<f32>,
    /// Camera pitch in radians
    #[arg(long)]
    pitch: Option<f32>,
    /// Camera distance in world units
    #[arg(long)]
    distance: Option<f32>,
    /// Material: clay, stone, terracotta or graphite
    #[arg(long, default_value = "clay")]
    material: String,
    /// Supersampling factor (1 to 3)
    #[arg(long, default_value_t = 2)]
    supersample: u32,
    /// Hide the studio floor grid
    #[arg(long)]
    no_floor: bool,
    /// Print JSON instead of text
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct BatchArgs {
    /// Batch script JSON file, or "-" for stdin
    script: String,
}

fn peak_rss_bytes() -> Option<u64> {
    let text = std::fs::read_to_string("/proc/self/status").ok()?;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("VmHWM:") {
            let kb: u64 = rest.split_whitespace().next()?.parse().ok()?;
            return Some(kb * 1024);
        }
    }
    None
}

fn parse_points(text: &str) -> Result<Vec<Vec3>, String> {
    let mut out = Vec::new();
    for chunk in text.split(';') {
        let chunk = chunk.trim();
        if chunk.is_empty() {
            continue;
        }
        let parts: Vec<&str> = chunk.split(',').collect();
        if parts.len() != 3 {
            return Err(format!("bad point '{chunk}' (expected x,y,z)"));
        }
        let mut v = [0.0f32; 3];
        for i in 0..3 {
            v[i] = parts[i]
                .trim()
                .parse::<f32>()
                .map_err(|_| format!("bad number '{}' in point '{chunk}'", parts[i]))?;
        }
        out.push(Vec3::from_array(v));
    }
    if out.is_empty() {
        return Err("no points given".to_owned());
    }
    Ok(out)
}

fn parse_json_points(value: &Value) -> Result<Vec<Vec3>, String> {
    let arr = value
        .as_array()
        .ok_or_else(|| "points must be an array of [x, y, z]".to_owned())?;
    if arr.is_empty() {
        return Err("points must not be empty".to_owned());
    }
    let mut out = Vec::with_capacity(arr.len());
    for p in arr {
        let c = p
            .as_array()
            .filter(|c| c.len() == 3)
            .ok_or_else(|| "each point must be [x, y, z]".to_owned())?;
        let mut v = [0.0f32; 3];
        for i in 0..3 {
            v[i] = c[i]
                .as_f64()
                .ok_or_else(|| "point coordinates must be numbers".to_owned())?
                as f32;
        }
        out.push(Vec3::from_array(v));
    }
    Ok(out)
}

fn mesh_info_json(doc: &SculptDoc, mesh: &Mesh, extraction_ms: f64, load_ms: f64) -> Value {
    let stats = doc.volume.stats();
    let bounds = mesh
        .bounds()
        .map(|(lo, hi)| json!({"min": lo, "max": hi}))
        .unwrap_or(Value::Null);
    json!({
        "name": doc.name,
        "resolution": stats.res,
        "voxel_size": stats.voxel_size,
        "triangles": mesh.triangle_count(),
        "vertices": mesh.vertex_count(),
        "bounds": bounds,
        "voxel_size_mm": gouge_core::doc::voxel_mm_for_res(stats.res),
        "mm_per_unit": gouge_core::MM_PER_UNIT,
        "symmetry_x": doc.symmetry_x,
        "active_level": doc.active_level(),
        "level_count": doc.level_count(),
        "undo_depth": doc.undo_depth(),
        "redo_depth": doc.redo_depth(),
        "threads": gouge_core::threads::count(),
        "volume": {
            "active_blocks": stats.active_blocks,
            "solid_blocks": stats.solid_blocks,
            "mask_blocks": stats.mask_blocks,
            "memory_bytes": stats.memory_bytes
        },
        "history_bytes": doc.history_bytes(),
        "history_budget_bytes": doc.history_budget(),
        "extraction_ms": extraction_ms,
        "load_ms": load_ms,
        "peak_memory_bytes": peak_rss_bytes()
    })
}

fn print_info_text(info: &Value) {
    println!("name: {}", info["name"].as_str().unwrap_or(""));
    println!(
        "resolution: {} voxels/unit (voxel size {:.6} units, {:.3} mm)",
        info["resolution"],
        info["voxel_size"].as_f64().unwrap_or(0.0),
        info["voxel_size_mm"].as_f64().unwrap_or(0.0)
    );
    println!("triangles: {}", info["triangles"]);
    println!("vertices: {}", info["vertices"]);
    if let (Some(lo), Some(hi)) = (
        info["bounds"]["min"].as_array(),
        info["bounds"]["max"].as_array(),
    ) {
        println!(
            "bounds: [{:.4}, {:.4}, {:.4}] .. [{:.4}, {:.4}, {:.4}]",
            lo[0].as_f64().unwrap_or(0.0),
            lo[1].as_f64().unwrap_or(0.0),
            lo[2].as_f64().unwrap_or(0.0),
            hi[0].as_f64().unwrap_or(0.0),
            hi[1].as_f64().unwrap_or(0.0),
            hi[2].as_f64().unwrap_or(0.0)
        );
    }
    println!("symmetry_x: {}", info["symmetry_x"]);
    println!(
        "levels: {} (active {})",
        info["level_count"], info["active_level"]
    );
    println!(
        "blocks: {} active, {} solid, {} mask",
        info["volume"]["active_blocks"],
        info["volume"]["solid_blocks"],
        info["volume"]["mask_blocks"]
    );
    println!(
        "volume_memory_bytes: {} ({:.1} MiB)",
        info["volume"]["memory_bytes"],
        info["volume"]["memory_bytes"].as_f64().unwrap_or(0.0) / (1024.0 * 1024.0)
    );
    println!(
        "history: {} undo, {} redo, {} bytes (budget {} bytes)",
        info["undo_depth"], info["redo_depth"], info["history_bytes"], info["history_budget_bytes"]
    );
    println!(
        "threads: {}   mm_per_unit: {}",
        info["threads"], info["mm_per_unit"]
    );
    println!(
        "extraction_ms: {:.1}",
        info["extraction_ms"].as_f64().unwrap_or(0.0)
    );
    println!("load_ms: {:.1}", info["load_ms"].as_f64().unwrap_or(0.0));
    if let Some(peak) = info["peak_memory_bytes"].as_u64() {
        println!(
            "peak_memory_bytes: {} ({:.1} MiB)",
            peak,
            peak as f64 / (1024.0 * 1024.0)
        );
    }
}

fn load_doc_timed(path: &Path) -> Result<(SculptDoc, f64), String> {
    let t = Instant::now();
    let doc = load_doc(path)?;
    Ok((doc, t.elapsed().as_secs_f64() * 1000.0))
}

fn cmd_new(args: NewArgs) -> Result<(), String> {
    if args.path.exists() && !args.force {
        return Err(format!(
            "{} already exists (pass --force to overwrite)",
            args.path.display()
        ));
    }
    let t = Instant::now();
    let volume = build_shape(&args.shape, args.res)?;
    let build_ms = t.elapsed().as_secs_f64() * 1000.0;
    let name = args.name.unwrap_or_else(|| {
        args.path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "Untitled".to_owned())
    });
    let mut doc = SculptDoc::new(name, volume);
    doc.symmetry_x = args.symmetry_x;
    let bytes = save_doc(&doc, &args.path)?;
    let stats = doc.volume.stats();
    println!("Created {}", args.path.display());
    println!("shape: {}", args.shape);
    println!("resolution: {} voxels/unit", stats.res);
    println!(
        "blocks: {} active, {} solid",
        stats.active_blocks, stats.solid_blocks
    );
    println!(
        "volume_memory_bytes: {} ({:.1} MiB)",
        stats.memory_bytes,
        stats.memory_bytes as f64 / (1024.0 * 1024.0)
    );
    println!("file_bytes: {bytes}");
    println!("build_ms: {:.1}", build_ms);
    Ok(())
}

fn cmd_info(args: InfoArgs) -> Result<(), String> {
    let (doc, load_ms) = load_doc_timed(&args.path)?;
    let t = Instant::now();
    let mesh = gouge_mesh::extract_mesh(&doc.volume);
    let extraction_ms = t.elapsed().as_secs_f64() * 1000.0;
    let info = mesh_info_json(&doc, &mesh, extraction_ms, load_ms);
    if args.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&info).map_err(|e| e.to_string())?
        );
    } else {
        print_info_text(&info);
    }
    Ok(())
}

fn apply_stroke_args(doc: &mut SculptDoc, args: &Value) -> Result<Value, String> {
    let pts = parse_json_points(args.get("points").ok_or("`points` is required")?)?;
    let brush = args.get("brush").and_then(Value::as_str).unwrap_or("draw");
    let kind = BrushKind::parse(brush).ok_or_else(|| format!("unknown brush '{brush}'"))?;
    let falloff_name = args
        .get("falloff")
        .and_then(Value::as_str)
        .unwrap_or("smooth");
    let falloff =
        Falloff::parse(falloff_name).ok_or_else(|| format!("unknown falloff '{falloff_name}'"))?;
    let sym = match args.get("symmetry_x").and_then(Value::as_bool) {
        Some(v) => v,
        None => doc.symmetry_x,
    };
    let params = BrushParams {
        kind,
        radius: args.get("radius").and_then(Value::as_f64).unwrap_or(0.1) as f32,
        strength: args.get("strength").and_then(Value::as_f64).unwrap_or(0.5) as f32,
        falloff,
        spacing: args.get("spacing").and_then(Value::as_f64).unwrap_or(0.25) as f32,
        symmetry_x: sym,
    };
    let t = Instant::now();
    let stats = doc.apply_stroke(&params, &pts)?;
    let mut value = serde_json::to_value(&stats).map_err(|e| e.to_string())?;
    value["ms"] = json!(t.elapsed().as_secs_f64() * 1000.0);
    Ok(value)
}

fn cmd_brush(args: BrushArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let mut results = Vec::new();
    if let Some(stroke) = &args.stroke {
        let text = std::fs::read_to_string(stroke)
            .map_err(|e| format!("cannot read {}: {e}", stroke.display()))?;
        let spec: StrokeSpec = serde_json::from_str(&text)
            .map_err(|e| format!("invalid stroke spec {}: {e}", stroke.display()))?;
        if args.symmetry_x {
            doc.symmetry_x = true;
        }
        for stats in doc.apply_spec(&spec)? {
            results.push(serde_json::to_value(stats).map_err(|e| e.to_string())?);
        }
    } else {
        let Some(points) = &args.points else {
            return Err("pass either --points \"x,y,z;...\" or --stroke spec.json".to_owned());
        };
        let pts = parse_points(points)?;
        let kind = BrushKind::parse(&args.brush)
            .ok_or_else(|| format!("unknown brush '{}'", args.brush))?;
        let falloff = Falloff::parse(&args.falloff)
            .ok_or_else(|| format!("unknown falloff '{}'", args.falloff))?;
        let sym = if args.no_symmetry_x {
            false
        } else {
            args.symmetry_x || doc.symmetry_x
        };
        let params = BrushParams {
            kind,
            radius: args.radius,
            strength: args.strength,
            falloff,
            spacing: args.spacing,
            symmetry_x: sym,
        };
        let t = Instant::now();
        let stats = doc.apply_stroke(&params, &pts)?;
        let mut value = serde_json::to_value(stats).map_err(|e| e.to_string())?;
        value["ms"] = json!(t.elapsed().as_secs_f64() * 1000.0);
        results.push(value);
    }
    let save_bytes = save_doc(&doc, &args.path)?;
    let t = Instant::now();
    let mesh = gouge_mesh::extract_mesh(&doc.volume);
    let extraction_ms = t.elapsed().as_secs_f64() * 1000.0;
    if args.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "strokes": results,
                "triangles": mesh.triangle_count(),
                "vertices": mesh.vertex_count(),
                "extraction_ms": extraction_ms,
                "saved_bytes": save_bytes,
                "undo_depth": doc.undo_depth(),
                "history_bytes": doc.history_bytes(),
                "history_budget_bytes": doc.history_budget(),
                "resolution": doc.volume.res,
                "threads": gouge_core::threads::count()
            }))
            .map_err(|e| e.to_string())?
        );
    } else {
        for r in &results {
            println!(
                "stroke: brush={} dabs={} blocks_changed={} ms={:.1}",
                r["brush"].as_str().unwrap_or(""),
                r["dabs"],
                r["blocks_changed"],
                r["ms"].as_f64().unwrap_or(0.0)
            );
        }
        println!("resolution: {} voxels/unit", doc.volume.res);
        println!(
            "triangles: {} (vertices {})",
            mesh.triangle_count(),
            mesh.vertex_count()
        );
        println!("extraction_ms: {:.1}", extraction_ms);
        println!(
            "undo_depth: {} (history {} bytes)",
            doc.undo_depth(),
            doc.history_bytes()
        );
        println!("Saved {}", args.path.display());
    }
    Ok(())
}

fn levels_json(doc: &SculptDoc) -> Value {
    serde_json::to_value(doc.levels_info()).unwrap_or(Value::Null)
}

fn print_levels_text(info: &Value) {
    println!(
        "levels: {} (active level {} of {}, max {})",
        info["count"],
        info["active_level"],
        info["count"].as_u64().unwrap_or(1).saturating_sub(1),
        info["max_levels"]
    );
    if let Some(levels) = info["levels"].as_array() {
        for l in levels {
            println!(
                "  level {}: {:.0} v/unit (voxel {:.3} mm), {} active blocks, {:.1} MiB{}",
                l["level"],
                l["res"].as_f64().unwrap_or(0.0),
                l["voxel_size_mm"].as_f64().unwrap_or(0.0),
                l["active_blocks"],
                l["memory_bytes"].as_f64().unwrap_or(0.0) / (1024.0 * 1024.0),
                if l["active"].as_bool().unwrap_or(false) {
                    "  <- active"
                } else {
                    ""
                }
            );
        }
    }
}

fn cmd_levels(args: LevelReadArgs) -> Result<(), String> {
    let doc = load_doc(&args.path)?;
    let info = levels_json(&doc);
    if args.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&info).map_err(|e| e.to_string())?
        );
    } else {
        print_levels_text(&info);
    }
    Ok(())
}

fn cmd_subdivide(args: LevelReadArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let t = Instant::now();
    let stats = doc.subdivide()?;
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    let bytes = save_doc(&doc, &args.path)?;
    let info = levels_json(&doc);
    if args.json {
        let mut v = serde_json::to_value(&stats).map_err(|e| e.to_string())?;
        v["ms"] = json!(ms);
        v["saved_bytes"] = json!(bytes);
        v["levels"] = info;
        println!(
            "{}",
            serde_json::to_string_pretty(&v).map_err(|e| e.to_string())?
        );
    } else {
        println!(
            "Subdivided level {} ({:.0} v/unit) -> level {} ({:.0} v/unit), {} active blocks, {:.1} MiB in {:.1} ms",
            stats.from_level,
            stats.from_res,
            stats.new_level,
            stats.new_res,
            stats.active_blocks,
            stats.memory_bytes as f64 / (1024.0 * 1024.0),
            ms
        );
        println!("active level: {}", doc.active_level());
        println!("Saved {}", args.path.display());
    }
    Ok(())
}

fn cmd_set_level(args: SetLevelArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let info = doc.set_level(args.level)?;
    let bytes = save_doc(&doc, &args.path)?;
    let value = levels_json(&doc);
    if args.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "levels": value,
                "triangles": gouge_mesh::extract_mesh(&doc.volume).triangle_count(),
                "saved_bytes": bytes
            }))
            .map_err(|e| e.to_string())?
        );
    } else {
        println!(
            "Active level: {} of {} ({:.0} v/unit)",
            info.active_level,
            info.count - 1,
            info.levels[info.active_level].res
        );
        println!("Saved {}", args.path.display());
    }
    Ok(())
}

fn cmd_delete_higher(args: LevelReadArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let info = doc.delete_higher_levels()?;
    let bytes = save_doc(&doc, &args.path)?;
    let value = levels_json(&doc);
    if args.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "levels": value,
                "saved_bytes": bytes
            }))
            .map_err(|e| e.to_string())?
        );
    } else {
        println!(
            "Deleted higher levels; {} level(s) remain, active level {}",
            info.count, info.active_level
        );
        println!("Saved {}", args.path.display());
    }
    Ok(())
}

fn cmd_remesh(args: RemeshArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let opts = RemeshOptions {
        res: args.res,
        voxel_size_mm: args.voxel_size_mm,
        smooth: args.smooth,
        snap_grid: args.snap_grid,
        project: args.project,
        fill_holes: args.fill_holes,
        hole_limit_blocks: args.hole_limit.unwrap_or(0),
    };
    if opts.res.is_none() && opts.voxel_size_mm.is_none() {
        return Err("pass --res (voxels per unit) or --voxel-size-mm".to_owned());
    }
    let t = Instant::now();
    let stats = doc.remesh_with(&opts)?;
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    let bytes = save_doc(&doc, &args.path)?;
    let t = Instant::now();
    let mesh = gouge_mesh::extract_mesh(&doc.volume);
    let extraction_ms = t.elapsed().as_secs_f64() * 1000.0;
    if args.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "remesh": stats,
                "ms": ms,
                "threads": gouge_core::threads::count(),
                "history_bytes": doc.history_bytes(),
                "triangles": mesh.triangle_count(),
                "vertices": mesh.vertex_count(),
                "extraction_ms": extraction_ms,
                "saved_bytes": bytes
            }))
            .map_err(|e| e.to_string())?
        );
    } else {
        println!(
            "remeshed {} -> {} voxels/unit (voxel size {:.3} mm, {} smoothing passes) in {:.1} ms",
            stats.old_res, stats.new_res, stats.voxel_size_mm, stats.smooth_passes, ms
        );
        println!(
            "blocks: {} -> {} active, memory {:.1} MiB, undo memory {} bytes",
            stats.old_active_blocks,
            stats.new_active_blocks,
            stats.memory_bytes as f64 / (1024.0 * 1024.0),
            doc.history_bytes()
        );
        println!(
            "options: snap_grid={} project={} fill_holes={} (holes filled {}, blocks {}), higher levels removed {}",
            stats.snapped_grid,
            stats.projected,
            opts.fill_holes,
            stats.holes_filled,
            stats.hole_blocks_filled,
            stats.removed_higher_levels
        );
        println!(
            "triangles: {} (vertices {})",
            mesh.triangle_count(),
            mesh.vertex_count()
        );
        println!("extraction_ms: {:.1}", extraction_ms);
        println!("Saved {}", args.path.display());
    }
    Ok(())
}

fn cmd_import(args: ImportArgs) -> Result<(), String> {
    if args.output.exists() && !args.force {
        return Err(format!(
            "{} already exists (pass --force to overwrite)",
            args.output.display()
        ));
    }
    let mesh = gouge_mesh::load_obj(&args.input)?;
    let t = Instant::now();
    let volume = voxelize_mesh(&mesh.positions, &mesh.indices, args.res)?;
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    let name = args
        .input
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "Imported".to_owned());
    let doc = SculptDoc::new(name, volume);
    let bytes = save_doc(&doc, &args.output)?;
    let stats = doc.volume.stats();
    let out = json!({
        "input": args.input.display().to_string(),
        "output": args.output.display().to_string(),
        "input_triangles": mesh.triangle_count(),
        "resolution": stats.res,
        "active_blocks": stats.active_blocks,
        "solid_blocks": stats.solid_blocks,
        "volume_memory_bytes": stats.memory_bytes,
        "file_bytes": bytes,
        "ms": ms
    });
    if args.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?
        );
    } else {
        println!(
            "Imported {} triangles from {} at {} voxels/unit",
            mesh.triangle_count(),
            args.input.display(),
            stats.res
        );
        println!(
            "blocks: {} active, {} solid",
            stats.active_blocks, stats.solid_blocks
        );
        println!(
            "Saved {} ({bytes} bytes) in {:.1} ms",
            args.output.display(),
            ms
        );
    }
    Ok(())
}

fn cmd_export(args: ExportArgs) -> Result<(), String> {
    let doc = load_doc(&args.path)?;
    let t = Instant::now();
    let mesh = gouge_mesh::extract_mesh(&doc.volume);
    let extraction_ms = t.elapsed().as_secs_f64() * 1000.0;
    let format = match args.format {
        Some(f) => f.to_ascii_lowercase(),
        None => args
            .output
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default(),
    };
    let t = Instant::now();
    let export_opts = gouge_mcp::ExportOptions {
        normals: !args.no_normals,
        decimate: args.decimate,
        quads: args.quads,
    };
    let outcome = gouge_mcp::export_with_options(&args.output, &mesh, &format, &export_opts)?;
    let write_ms = t.elapsed().as_secs_f64() * 1000.0;
    let out = json!({
        "output": args.output.display().to_string(),
        "format": format,
        "bytes": outcome.bytes,
        "triangles": outcome.triangles_after,
        "triangles_before": outcome.triangles_before,
        "vertices": outcome.vertices,
        "quads": outcome.quads,
        "decimate": args.decimate,
        "extraction_ms": extraction_ms,
        "write_ms": write_ms
    });
    if args.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?
        );
    } else {
        println!(
            "Exported {} triangles and {} vertices to {} ({format}, {} bytes)",
            outcome.triangles_after,
            outcome.vertices,
            args.output.display(),
            outcome.bytes
        );
        if outcome.triangles_before != outcome.triangles_after {
            println!(
                "decimated: {} -> {} triangles (ratio {})",
                outcome.triangles_before,
                outcome.triangles_after,
                args.decimate.unwrap_or(1.0)
            );
        }
        if outcome.quads > 0 {
            println!(
                "quad-dominant faces written: {} (the other faces stay triangles)",
                outcome.quads
            );
        }
        println!(
            "extraction_ms: {:.1}, write_ms: {:.1}",
            extraction_ms, write_ms
        );
    }
    Ok(())
}

struct RenderOutcome {
    json: Value,
}

fn run_render(doc: &SculptDoc, args: &RenderArgs) -> Result<RenderOutcome, String> {
    let material = Material::parse(&args.material)
        .ok_or_else(|| format!("unknown material '{}'", args.material))?;
    let t = Instant::now();
    let mesh = gouge_mesh::extract_mesh(&doc.volume);
    let extraction_ms = t.elapsed().as_secs_f64() * 1000.0;
    let mut settings = RenderSettings {
        width: args.width,
        height: args.height,
        material,
        show_floor: !args.no_floor,
        supersample: args.supersample.clamp(1, 3),
        ..RenderSettings::default()
    };
    let mut camera = Camera::default();
    if let Some((lo, hi)) = mesh.bounds() {
        camera.fit_bounds(lo, hi, args.width as f32 / args.height.max(1) as f32);
    }
    if let Some(yaw) = args.yaw {
        camera.yaw = yaw;
    }
    if let Some(pitch) = args.pitch {
        camera.pitch = pitch;
    }
    if let Some(distance) = args.distance {
        camera.distance = distance;
    }
    settings.camera = camera;
    let t = Instant::now();
    let mut renderer = Renderer::new()?;
    let scene = SceneMesh {
        key: 1,
        positions: &mesh.positions,
        normals: &mesh.normals,
        indices: &mesh.indices,
    };
    let rgba = renderer.render_rgba(Some(scene), &settings)?;
    let bytes = gouge_render::write_png(&args.out, settings.width, settings.height, &rgba)?;
    let render_ms = t.elapsed().as_secs_f64() * 1000.0;
    let adapter = renderer.adapter_description();
    let peak = peak_rss_bytes();
    Ok(RenderOutcome {
        json: json!({
            "output": args.out.display().to_string(),
            "width": settings.width,
            "height": settings.height,
            "supersample": settings.supersample,
            "material": material.name(),
            "triangles": mesh.triangle_count(),
            "vertices": mesh.vertex_count(),
            "bytes": bytes,
            "adapter": adapter,
            "extraction_ms": extraction_ms,
            "render_ms": render_ms,
            "peak_memory_bytes": peak
        }),
    })
}

fn cmd_render(args: RenderArgs) -> Result<(), String> {
    let (doc, load_ms) = load_doc_timed(&args.path)?;
    let outcome = run_render(&doc, &args)?;
    let mut out = outcome.json;
    out["load_ms"] = json!(load_ms);
    if args.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?
        );
    } else {
        println!(
            "Rendered {} triangles to {} ({} x {}, {}x supersample, {})",
            out["triangles"],
            out["output"].as_str().unwrap_or(""),
            out["width"],
            out["height"],
            out["supersample"],
            out["material"].as_str().unwrap_or("")
        );
        println!("adapter: {}", out["adapter"].as_str().unwrap_or(""));
        println!(
            "load_ms: {:.1}, extraction_ms: {:.1}, render_ms: {:.1}",
            load_ms,
            out["extraction_ms"].as_f64().unwrap_or(0.0),
            out["render_ms"].as_f64().unwrap_or(0.0)
        );
        println!("png_bytes: {}", out["bytes"]);
        if let Some(peak) = out["peak_memory_bytes"].as_u64() {
            println!(
                "peak_memory_bytes: {} ({:.1} MiB)",
                peak,
                peak as f64 / (1024.0 * 1024.0)
            );
        }
    }
    Ok(())
}

/// Parse a batch script into steps and run them against one session.
fn run_batch(script: &Value, cwd: &Path) -> Result<(), String> {
    let steps = script
        .get("steps")
        .and_then(Value::as_array)
        .ok_or_else(|| "batch script needs a \"steps\" array".to_owned())?;
    let mut doc: Option<SculptDoc> = None;
    let mut path: Option<PathBuf> = None;
    let resolve = |p: &str| -> PathBuf {
        let pb = PathBuf::from(p);
        if pb.is_absolute() {
            pb
        } else {
            cwd.join(pb)
        }
    };
    let mut index = 0;
    for step in steps {
        index += 1;
        let cmd = step
            .get("cmd")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("step {index}: missing \"cmd\""))?;
        let step_no = |e: String| format!("step {index} ({cmd}): {e}");
        match cmd {
            "new" => {
                let shape = step.get("shape").and_then(Value::as_str).unwrap_or("blob");
                let res = step.get("res").and_then(Value::as_f64).unwrap_or(128.0) as f32;
                let volume = build_shape(shape, res).map_err(step_no)?;
                let name = step
                    .get("name")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .unwrap_or_else(|| "Untitled".to_owned());
                let mut d = SculptDoc::new(name, volume);
                d.symmetry_x = step
                    .get("symmetry_x")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                if let Some(p) = step.get("path").and_then(Value::as_str) {
                    save_doc(&d, &resolve(p)).map_err(step_no)?;
                    path = Some(resolve(p));
                } else {
                    path = None;
                }
                let stats = d.volume.stats();
                println!(
                    "[{index}] new shape={shape} res={} blocks={} memory={:.1} MiB",
                    stats.res,
                    stats.active_blocks,
                    stats.memory_bytes as f64 / (1024.0 * 1024.0)
                );
                doc = Some(d);
            }
            "open" => {
                let p = step
                    .get("path")
                    .and_then(Value::as_str)
                    .ok_or_else(|| step_no("\"path\" is required".to_owned()))?;
                let full = resolve(p);
                let d = load_doc(&full).map_err(step_no)?;
                println!("[{index}] open {} (res {})", full.display(), d.volume.res);
                doc = Some(d);
                path = Some(full);
            }
            "brush" => {
                let d = doc
                    .as_mut()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                let v = apply_stroke_args(d, step).map_err(step_no)?;
                if let Some(p) = &path {
                    save_doc(d, p).map_err(step_no)?;
                }
                println!(
                    "[{index}] brush {} dabs={} blocks_changed={} ms={:.1} history={} bytes",
                    v["brush"].as_str().unwrap_or(""),
                    v["dabs"],
                    v["blocks_changed"],
                    v["ms"].as_f64().unwrap_or(0.0),
                    d.history_bytes()
                );
            }
            "stroke" | "stroke_spec" => {
                let d = doc
                    .as_mut()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                let spec: StrokeSpec = if let Some(spec) = step.get("spec") {
                    serde_json::from_value(spec.clone())
                        .map_err(|e| step_no(format!("invalid spec: {e}")))?
                } else if let Some(file) = step.get("file").and_then(Value::as_str) {
                    let full = resolve(file);
                    let text = std::fs::read_to_string(&full)
                        .map_err(|e| step_no(format!("cannot read {}: {e}", full.display())))?;
                    serde_json::from_str(&text)
                        .map_err(|e| step_no(format!("invalid spec {}: {e}", full.display())))?
                } else {
                    return Err(step_no("pass \"file\" or \"spec\"".to_owned()));
                };
                let t = Instant::now();
                let stats = d.apply_spec(&spec).map_err(step_no)?;
                if let Some(p) = &path {
                    save_doc(d, p).map_err(step_no)?;
                }
                println!(
                    "[{index}] stroke {} paths={} blocks_changed={} ms={:.1}",
                    spec.brush,
                    stats.len(),
                    stats.iter().map(|s| s.blocks_changed).sum::<usize>(),
                    t.elapsed().as_secs_f64() * 1000.0
                );
            }
            "remesh" => {
                let d = doc
                    .as_mut()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                let opts = RemeshOptions {
                    res: step.get("res").and_then(Value::as_f64).map(|v| v as f32),
                    voxel_size_mm: step
                        .get("voxel_size_mm")
                        .and_then(Value::as_f64)
                        .map(|v| v as f32),
                    smooth: step.get("smooth").and_then(Value::as_u64).unwrap_or(0) as u32,
                    snap_grid: step
                        .get("snap_grid")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    project: step
                        .get("project")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    fill_holes: step
                        .get("fill_holes")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    hole_limit_blocks: step
                        .get("hole_limit_blocks")
                        .and_then(Value::as_u64)
                        .unwrap_or(0) as usize,
                };
                if opts.res.is_none() && opts.voxel_size_mm.is_none() {
                    return Err(step_no(
                        "pass \"res\" (voxels per unit) or \"voxel_size_mm\"".to_owned(),
                    ));
                }
                let t = Instant::now();
                let stats = d.remesh_with(&opts).map_err(step_no)?;
                if let Some(p) = &path {
                    save_doc(d, p).map_err(step_no)?;
                }
                println!(
                    "[{index}] remesh {} -> {} voxel={:.3}mm smooth={} active_blocks={} ms={:.1} history={} bytes",
                    stats.old_res,
                    stats.new_res,
                    stats.voxel_size_mm,
                    stats.smooth_passes,
                    stats.new_active_blocks,
                    t.elapsed().as_secs_f64() * 1000.0,
                    d.history_bytes()
                );
                if opts.snap_grid || opts.project || opts.fill_holes {
                    println!(
                        "[{index}] remesh options snap_grid={} project={} fill_holes={} holes_filled={} removed_higher_levels={}",
                        stats.snapped_grid,
                        stats.projected,
                        opts.fill_holes,
                        stats.holes_filled,
                        stats.removed_higher_levels
                    );
                }
            }
            "subdivide" => {
                let d = doc
                    .as_mut()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                let t = Instant::now();
                let stats = d.subdivide().map_err(step_no)?;
                if let Some(p) = &path {
                    save_doc(d, p).map_err(step_no)?;
                }
                println!(
                    "[{index}] subdivide {} -> {} new_level={} res={} active_blocks={} ms={:.1}",
                    stats.from_level,
                    stats.new_level,
                    stats.new_level,
                    stats.new_res,
                    stats.active_blocks,
                    t.elapsed().as_secs_f64() * 1000.0
                );
            }
            "set_level" => {
                let d = doc
                    .as_mut()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                let level = step
                    .get("level")
                    .and_then(Value::as_u64)
                    .ok_or_else(|| step_no("\"level\" is required".to_owned()))?
                    as usize;
                let info = d.set_level(level).map_err(step_no)?;
                if let Some(p) = &path {
                    save_doc(d, p).map_err(step_no)?;
                }
                println!(
                    "[{index}] set_level active={} res={}",
                    info.active_level, info.levels[info.active_level].res
                );
            }
            "delete_higher" | "delete_higher_levels" => {
                let d = doc
                    .as_mut()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                let info = d.delete_higher_levels().map_err(step_no)?;
                if let Some(p) = &path {
                    save_doc(d, p).map_err(step_no)?;
                }
                println!(
                    "[{index}] delete_higher levels={} active={}",
                    info.count, info.active_level
                );
            }
            "levels" => {
                let d = doc
                    .as_ref()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                let info = d.levels_info();
                println!(
                    "[{index}] levels count={} active={} resolutions={:?}",
                    info.count,
                    info.active_level,
                    d.level_resolutions()
                );
            }
            "history_budget" => {
                let d = doc
                    .as_mut()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                let bytes = step
                    .get("bytes")
                    .and_then(Value::as_u64)
                    .ok_or_else(|| step_no("\"bytes\" is required".to_owned()))?
                    as usize;
                d.set_history_budget(bytes);
                println!(
                    "[{index}] history_budget={} bytes depth={} history={} bytes",
                    d.history_budget(),
                    d.undo_depth(),
                    d.history_bytes()
                );
            }
            "symmetry" => {
                let d = doc
                    .as_mut()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                let x = step
                    .get("x")
                    .and_then(Value::as_bool)
                    .ok_or_else(|| step_no("\"x\" (boolean) is required".to_owned()))?;
                d.symmetry_x = x;
                if let Some(p) = &path {
                    save_doc(d, p).map_err(step_no)?;
                }
                println!("[{index}] symmetry_x={x}");
            }
            "undo" | "redo" => {
                let d = doc
                    .as_mut()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                let t = Instant::now();
                let label = if cmd == "undo" { d.undo() } else { d.redo() };
                let ms = t.elapsed().as_secs_f64() * 1000.0;
                if let Some(p) = &path {
                    save_doc(d, p).map_err(step_no)?;
                }
                println!(
                    "[{index}] {cmd}: {} in {ms:.1} ms history={} bytes",
                    label.as_deref().unwrap_or("(nothing to do)"),
                    d.history_bytes()
                );
            }
            "save" => {
                let d = doc
                    .as_ref()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                let p = match step.get("path").and_then(Value::as_str) {
                    Some(p) => resolve(p),
                    None => path
                        .clone()
                        .ok_or_else(|| step_no("no path set".to_owned()))?,
                };
                let bytes = save_doc(d, &p).map_err(step_no)?;
                path = Some(p.clone());
                println!("[{index}] save {} ({bytes} bytes)", p.display());
            }
            "import" => {
                let p = step
                    .get("path")
                    .and_then(Value::as_str)
                    .ok_or_else(|| step_no("\"path\" is required".to_owned()))?;
                let res = step.get("res").and_then(Value::as_f64).unwrap_or(128.0) as f32;
                let mesh = gouge_mesh::load_obj(&resolve(p)).map_err(step_no)?;
                let volume = voxelize_mesh(&mesh.positions, &mesh.indices, res).map_err(step_no)?;
                let d = SculptDoc::new("Imported", volume);
                if let Some(out) = step.get("out").and_then(Value::as_str) {
                    let full = resolve(out);
                    save_doc(&d, &full).map_err(step_no)?;
                    path = Some(full);
                } else {
                    path = None;
                }
                println!(
                    "[{index}] import {} ({} triangles) at res {}",
                    p,
                    mesh.triangle_count(),
                    res
                );
                doc = Some(d);
            }
            "export" => {
                let d = doc
                    .as_ref()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                let out = step
                    .get("out")
                    .and_then(Value::as_str)
                    .ok_or_else(|| step_no("\"out\" is required".to_owned()))?;
                let full = resolve(out);
                let format = match step.get("format").and_then(Value::as_str) {
                    Some(f) => f.to_ascii_lowercase(),
                    None => full
                        .extension()
                        .map(|e| e.to_string_lossy().to_ascii_lowercase())
                        .unwrap_or_default(),
                };
                let t = Instant::now();
                let mesh = gouge_mesh::extract_mesh(&d.volume);
                let opts = gouge_mcp::ExportOptions {
                    normals: true,
                    decimate: step
                        .get("decimate")
                        .and_then(Value::as_f64)
                        .map(|v| v as f32),
                    quads: step.get("quads").and_then(Value::as_bool).unwrap_or(false),
                };
                let outcome = gouge_mcp::export_with_options(&full, &mesh, &format, &opts)
                    .map_err(step_no)?;
                println!(
                    "[{index}] export {} -> {} triangles, {} quads, {bytes} bytes to {} ({format}) in {:.1} ms",
                    outcome.triangles_before,
                    outcome.triangles_after,
                    outcome.quads,
                    full.display(),
                    t.elapsed().as_secs_f64() * 1000.0,
                    bytes = outcome.bytes
                );
            }
            "info" => {
                let d = doc
                    .as_ref()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                let t = Instant::now();
                let mesh = gouge_mesh::extract_mesh(&d.volume);
                let info = mesh_info_json(d, &mesh, t.elapsed().as_secs_f64() * 1000.0, 0.0);
                if step.get("print").and_then(Value::as_bool).unwrap_or(true) {
                    println!(
                        "[{index}] info triangles={} vertices={} res={} active_blocks={} memory={:.1} MiB",
                        info["triangles"],
                        info["vertices"],
                        info["resolution"],
                        info["volume"]["active_blocks"],
                        info["volume"]["memory_bytes"].as_f64().unwrap_or(0.0) / (1024.0 * 1024.0)
                    );
                }
            }
            "render" => {
                let d = doc
                    .as_ref()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                let out = step
                    .get("out")
                    .and_then(Value::as_str)
                    .ok_or_else(|| step_no("\"out\" is required".to_owned()))?;
                let args = RenderArgs {
                    path: PathBuf::new(),
                    out: resolve(out),
                    width: step.get("width").and_then(Value::as_u64).unwrap_or(1024) as u32,
                    height: step.get("height").and_then(Value::as_u64).unwrap_or(1024) as u32,
                    yaw: step.get("yaw").and_then(Value::as_f64).map(|v| v as f32),
                    pitch: step.get("pitch").and_then(Value::as_f64).map(|v| v as f32),
                    distance: step
                        .get("distance")
                        .and_then(Value::as_f64)
                        .map(|v| v as f32),
                    material: step
                        .get("material")
                        .and_then(Value::as_str)
                        .unwrap_or("clay")
                        .to_owned(),
                    supersample: step.get("supersample").and_then(Value::as_u64).unwrap_or(2)
                        as u32,
                    no_floor: !step
                        .get("show_floor")
                        .and_then(Value::as_bool)
                        .unwrap_or(true),
                    json: false,
                };
                let outcome = run_render(d, &args).map_err(step_no)?;
                let j = &outcome.json;
                println!(
                    "[{index}] render {} triangles -> {} ({} x {}, {}) in {:.1} ms",
                    j["triangles"],
                    j["output"].as_str().unwrap_or(""),
                    j["width"],
                    j["height"],
                    j["adapter"].as_str().unwrap_or(""),
                    j["render_ms"].as_f64().unwrap_or(0.0)
                        + j["extraction_ms"].as_f64().unwrap_or(0.0)
                );
            }
            "note" | "echo" => {
                if let Some(text) = step.get("text").and_then(Value::as_str) {
                    println!("[{index}] {text}");
                }
            }
            other => return Err(step_no(format!("unknown batch step '{other}'"))),
        }
    }
    Ok(())
}

fn cmd_batch(args: BatchArgs) -> Result<(), String> {
    let (text, base) = if args.script == "-" {
        let mut buf = String::new();
        std::io::Read::read_to_string(&mut std::io::stdin(), &mut buf)
            .map_err(|e| format!("cannot read stdin: {e}"))?;
        (buf, std::env::current_dir().map_err(|e| e.to_string())?)
    } else {
        let path = PathBuf::from(&args.script);
        let text = std::fs::read_to_string(&path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let base = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
        (text, base)
    };
    let script: Value =
        serde_json::from_str(&text).map_err(|e| format!("invalid batch script: {e}"))?;
    let t = Instant::now();
    run_batch(&script, &base)?;
    println!(
        "Batch finished in {:.1} ms",
        t.elapsed().as_secs_f64() * 1000.0
    );
    Ok(())
}

fn main() {
    let cli = Cli::parse();
    if let Some(n) = cli.threads {
        if n == 0 {
            eprintln!("error: --threads must be at least 1");
            std::process::exit(2);
        }
        gouge_core::threads::set(n);
    }
    let result = match cli.command {
        Commands::New(a) => cmd_new(a),
        Commands::Open(a) => cmd_info(InfoArgs {
            path: a.path,
            json: false,
        }),
        Commands::Info(a) => cmd_info(a),
        Commands::Brush(a) => cmd_brush(a),
        Commands::Remesh(a) => cmd_remesh(a),
        Commands::Subdivide(a) => cmd_subdivide(a),
        Commands::Levels(a) => cmd_levels(a),
        Commands::SetLevel(a) => cmd_set_level(a),
        Commands::DeleteHigher(a) => cmd_delete_higher(a),
        Commands::Import(a) => cmd_import(a),
        Commands::Export(a) => cmd_export(a),
        Commands::Render(a) => cmd_render(a),
        Commands::Batch(a) => cmd_batch(a),
        Commands::Mcp => {
            let code = gouge_mcp::Server::new().run_stdio();
            std::process::exit(code);
        }
    };
    if let Err(err) = result {
        eprintln!("error: {err}");
        std::process::exit(1);
    }
    let _ = SHAPE_NAMES;
}
