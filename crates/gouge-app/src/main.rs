//! `gouge-editor`: the Gouge desktop app and its headless screenshot path.

use gouge_app::app::EditorApp;
use gouge_app::{screenshot, theme};
use std::path::PathBuf;
use std::process::ExitCode;

struct Args {
    open: Option<PathBuf>,
    demo: Option<String>,
    screenshot: Option<PathBuf>,
    width: u32,
    height: u32,
    social_card: bool,
    smoke_test: bool,
    view: Option<String>,
    tab: Option<String>,
    /// Bare `--curve`: open the custom falloff curve editor (Sculpt tab screenshots).
    curve: bool,
    /// Surface curve points "x,y,z;x,y,z" (the value form of `--curve`).
    surface_curve: Option<String>,
    curve_closed: bool,
    dyn_topo: bool,
    dyn_min_radius: Option<f32>,
    preview: bool,
    cavity: Option<f32>,
    curvature: Option<f32>,
    export_mask: Option<PathBuf>,
    import_mask: Option<PathBuf>,
    bake: Option<PathBuf>,
    theme: String,
    unwrap: bool,
    bake_space: String,
    bake_format: String,
    bake_maps: Option<String>,
    bake_res: Option<u32>,
    deform: Vec<String>,
    shell: Option<String>,
    thickness_check: bool,
    thin_min: Option<f32>,
    mark_thin: bool,
    brush: Option<String>,
    clip_mode: Option<String>,
    no_shell_copy: bool,
    rays: Option<u8>,
    cone_deg: Option<f32>,
    cage_envelope: Option<f32>,
    cage_preview: bool,
    bake_select: bool,
    bake_wide: bool,
    lasso: Option<String>,
    lasso_feather: Option<f32>,
    seams: Option<String>,
    uv_new_set: bool,
    turntable: bool,
    uv_island: Option<usize>,
    uv_snap: Option<f32>,
    uv_pack_margin: Option<f32>,
    uv_no_pack_rotate: bool,
    uv_tile: Option<u32>,
    uv_pick_edge: bool,
    cage_mode: Option<String>,
    bake_margin: Option<f32>,
    cage_rays: Option<u32>,
    cage_cone: Option<f32>,
    ao_cone: bool,
    ao_samples: Option<u32>,
    ao_cone_deg: Option<f32>,
    ao_denoise: Option<u32>,
    turntable_orbit: bool,
    turntable_end: Option<f32>,
    turntable_elevation: Option<f32>,
    turntable_radius: Option<f32>,
    gif_per_frame: bool,
    uv_island_b: Option<usize>,
    uv_cross_tile: bool,
    uv_stitch_pick: bool,
    margin_brush: Option<String>,
    margin_value: Option<f32>,
    margin_radius: Option<f32>,
    margin_points: Option<String>,
    cage_mesh_push: bool,
    cage_mesh_op: Option<String>,
    ao_denoise_mode: Option<String>,
    exr_compression: Option<String>,
    exr_tiles: Option<u32>,
    tile_res: Vec<String>,
    turntable_lossy: bool,
    webp_quality: Option<u8>,
    uv_merge_a: Option<usize>,
    uv_merge_b: Option<usize>,
    uv_no_auto_resolve: bool,
    uv_strong_pack: bool,
    uv_pack_tiles: Option<u32>,
    bake_material: Option<String>,
    bake_no_mirror_reuse: bool,
    uv_pack_run: bool,
}

fn next_arg(items: &mut impl Iterator<Item = String>, name: &str) -> Result<String, String> {
    items
        .next()
        .ok_or_else(|| format!("missing value for {name}"))
}

fn parse_unit(name: &str, text: &str) -> Result<f32, String> {
    let v: f32 = text
        .parse()
        .map_err(|_| format!("{name} must be a number between 0 and 1"))?;
    if v.is_finite() && (0.0..=1.0).contains(&v) {
        Ok(v)
    } else {
        Err(format!("{name} must be between 0 and 1"))
    }
}

fn parse_args() -> Result<Args, String> {
    let mut args = Args {
        open: None,
        demo: None,
        screenshot: None,
        width: 1440,
        height: 900,
        social_card: false,
        smoke_test: false,
        view: None,
        tab: None,
        curve: false,
        surface_curve: None,
        curve_closed: false,
        dyn_topo: false,
        dyn_min_radius: None,
        preview: false,
        cavity: None,
        curvature: None,
        export_mask: None,
        import_mask: None,
        bake: None,
        theme: "dark".to_owned(),
        unwrap: false,
        bake_space: "world".to_owned(),
        bake_format: "png".to_owned(),
        bake_maps: None,
        bake_res: None,
        deform: Vec::new(),
        shell: None,
        thickness_check: false,
        thin_min: None,
        mark_thin: false,
        brush: None,
        clip_mode: None,
        no_shell_copy: false,
        rays: None,
        cone_deg: None,
        cage_envelope: None,
        cage_preview: false,
        bake_select: false,
        bake_wide: false,
        lasso: None,
        lasso_feather: None,
        seams: None,
        uv_new_set: false,
        turntable: false,
        uv_island: None,
        uv_snap: None,
        uv_pack_margin: None,
        uv_no_pack_rotate: false,
        uv_tile: None,
        uv_pick_edge: false,
        cage_mode: None,
        bake_margin: None,
        cage_rays: None,
        cage_cone: None,
        ao_cone: false,
        ao_samples: None,
        ao_cone_deg: None,
        ao_denoise: None,
        turntable_orbit: false,
        turntable_end: None,
        turntable_elevation: None,
        turntable_radius: None,
        gif_per_frame: false,
        uv_island_b: None,
        uv_cross_tile: false,
        uv_stitch_pick: false,
        margin_brush: None,
        margin_value: None,
        margin_radius: None,
        margin_points: None,
        cage_mesh_push: false,
        cage_mesh_op: None,
        ao_denoise_mode: None,
        exr_compression: None,
        exr_tiles: None,
        tile_res: Vec::new(),
        turntable_lossy: false,
        webp_quality: None,
        uv_merge_a: None,
        uv_merge_b: None,
        uv_no_auto_resolve: false,
        uv_strong_pack: false,
        uv_pack_tiles: None,
        bake_material: None,
        bake_no_mirror_reuse: false,
        uv_pack_run: false,
    };
    let mut items = std::env::args().skip(1).peekable();
    while let Some(item) = items.next() {
        match item.as_str() {
            "--open" => args.open = Some(PathBuf::from(next_arg(&mut items, "--open")?)),
            "--demo" => args.demo = Some(next_arg(&mut items, "--demo")?),
            "--screenshot" => {
                args.screenshot = Some(PathBuf::from(next_arg(&mut items, "--screenshot")?))
            }
            "--view" => args.view = Some(next_arg(&mut items, "--view")?),
            "--tab" => args.tab = Some(next_arg(&mut items, "--tab")?),
            "--curve" => {
                // Two forms: bare `--curve` opens the falloff curve editor (older scripts);
                // `--curve "x,y,z;x,y,z"` draws a surface spline through those world points.
                // A point list can start with a negative coordinate, so only `--` flags end it.
                match items.peek() {
                    Some(next) if !next.starts_with("--") => {
                        args.surface_curve = Some(next_arg(&mut items, "--curve")?);
                    }
                    _ => args.curve = true,
                }
            }
            "--curve-closed" => args.curve_closed = true,
            "--dyn-topo" => args.dyn_topo = true,
            "--dyn-min-radius" => {
                let v: f32 = next_arg(&mut items, "--dyn-min-radius")?
                    .parse()
                    .map_err(|_| "--dyn-min-radius must be a number".to_owned())?;
                if !(v.is_finite() && (1.5..=32.0).contains(&v)) {
                    return Err("--dyn-min-radius must be between 1.5 and 32".to_owned());
                }
                args.dyn_min_radius = Some(v);
            }
            "--preview" => args.preview = true,
            "--cavity" => {
                let text = next_arg(&mut items, "--cavity")?;
                args.cavity = Some(parse_unit("--cavity", &text)?);
            }
            "--curvature" => {
                let text = next_arg(&mut items, "--curvature")?;
                args.curvature = Some(parse_unit("--curvature", &text)?);
            }
            "--export-mask" => {
                args.export_mask = Some(PathBuf::from(next_arg(&mut items, "--export-mask")?));
            }
            "--import-mask" => {
                args.import_mask = Some(PathBuf::from(next_arg(&mut items, "--import-mask")?));
            }
            "--deform" => args.deform.push(next_arg(&mut items, "--deform")?),
            "--shell" => args.shell = Some(next_arg(&mut items, "--shell")?),
            "--thickness-check" => args.thickness_check = true,
            "--thin-min" => {
                let v: f32 = next_arg(&mut items, "--thin-min")?
                    .parse()
                    .map_err(|_| "--thin-min must be a number".to_owned())?;
                args.thin_min = Some(v);
            }
            "--mark-thin" => args.mark_thin = true,
            "--brush" => args.brush = Some(next_arg(&mut items, "--brush")?),
            "--clip-mode" => args.clip_mode = Some(next_arg(&mut items, "--clip-mode")?),
            "--no-shell-copy" => args.no_shell_copy = true,
            "--rays" => {
                args.rays = Some(
                    next_arg(&mut items, "--rays")?
                        .parse()
                        .map_err(|_| "--rays must be an integer from 1 to 9".to_owned())?,
                )
            }
            "--cone-deg" => {
                args.cone_deg = Some(
                    next_arg(&mut items, "--cone-deg")?
                        .parse()
                        .map_err(|_| "--cone-deg must be a number".to_owned())?,
                )
            }
            "--cage-envelope" => {
                args.cage_envelope = Some(
                    next_arg(&mut items, "--cage-envelope")?
                        .parse()
                        .map_err(|_| "--cage-envelope must be a number".to_owned())?,
                )
            }
            "--cage-preview" => args.cage_preview = true,
            "--bake-select" => args.bake_select = true,
            "--bake-wide" => args.bake_wide = true,
            "--lasso" => args.lasso = Some(next_arg(&mut items, "--lasso")?),
            "--lasso-feather" => {
                args.lasso_feather = Some(
                    next_arg(&mut items, "--lasso-feather")?
                        .parse()
                        .map_err(|_| "--lasso-feather must be a number".to_owned())?,
                )
            }
            "--seams" => args.seams = Some(next_arg(&mut items, "--seams")?),
            "--uv-new-set" => args.uv_new_set = true,
            "--turntable" => args.turntable = true,
            "--uv-island" => {
                args.uv_island = Some(
                    next_arg(&mut items, "--uv-island")?
                        .parse()
                        .map_err(|_| "--uv-island must be an integer".to_owned())?,
                )
            }
            "--uv-snap" => {
                args.uv_snap = Some(
                    next_arg(&mut items, "--uv-snap")?
                        .parse()
                        .map_err(|_| "--uv-snap must be a number".to_owned())?,
                )
            }
            "--uv-pack-margin" => {
                args.uv_pack_margin = Some(
                    next_arg(&mut items, "--uv-pack-margin")?
                        .parse()
                        .map_err(|_| "--uv-pack-margin must be a number".to_owned())?,
                )
            }
            "--uv-no-pack-rotate" => args.uv_no_pack_rotate = true,
            "--uv-tile" => {
                args.uv_tile = Some(
                    next_arg(&mut items, "--uv-tile")?
                        .parse()
                        .map_err(|_| "--uv-tile must be a UDIM tile (1001 to 1100)".to_owned())?,
                )
            }
            "--uv-pick-edge" => args.uv_pick_edge = true,
            "--uv-island-b" => {
                args.uv_island_b = Some(
                    next_arg(&mut items, "--uv-island-b")?
                        .parse()
                        .map_err(|_| "--uv-island-b must be an island index".to_owned())?,
                )
            }
            "--uv-cross-tile" => args.uv_cross_tile = true,
            "--uv-stitch-pick" => args.uv_stitch_pick = true,
            "--margin-brush" => args.margin_brush = Some(next_arg(&mut items, "--margin-brush")?),
            "--margin-value" => {
                args.margin_value = Some(
                    next_arg(&mut items, "--margin-value")?
                        .parse()
                        .map_err(|_| "--margin-value must be a number".to_owned())?,
                )
            }
            "--margin-radius" => {
                args.margin_radius = Some(
                    next_arg(&mut items, "--margin-radius")?
                        .parse()
                        .map_err(|_| "--margin-radius must be a number".to_owned())?,
                )
            }
            "--margin-points" => {
                args.margin_points = Some(next_arg(&mut items, "--margin-points")?)
            }
            "--cage-mesh-push" => args.cage_mesh_push = true,
            "--cage-mesh-op" => args.cage_mesh_op = Some(next_arg(&mut items, "--cage-mesh-op")?),
            "--ao-denoise-mode" => {
                args.ao_denoise_mode = Some(next_arg(&mut items, "--ao-denoise-mode")?)
            }
            "--exr-compression" => {
                args.exr_compression = Some(next_arg(&mut items, "--exr-compression")?)
            }
            "--exr-tiles" => {
                args.exr_tiles = Some(
                    next_arg(&mut items, "--exr-tiles")?
                        .parse()
                        .map_err(|_| "--exr-tiles must be an integer from 1 to 4096".to_owned())?,
                )
            }
            "--tile-res" => args.tile_res.push(next_arg(&mut items, "--tile-res")?),
            "--turntable-lossy" => args.turntable_lossy = true,
            "--webp-quality" => {
                args.webp_quality = Some(
                    next_arg(&mut items, "--webp-quality")?
                        .parse()
                        .map_err(|_| {
                            "--webp-quality must be an integer from 50 to 95".to_owned()
                        })?,
                )
            }
            "--uv-merge-a" => {
                args.uv_merge_a = Some(
                    next_arg(&mut items, "--uv-merge-a")?
                        .parse()
                        .map_err(|_| "--uv-merge-a must be an island index".to_owned())?,
                )
            }
            "--uv-merge-b" => {
                args.uv_merge_b = Some(
                    next_arg(&mut items, "--uv-merge-b")?
                        .parse()
                        .map_err(|_| "--uv-merge-b must be an island index".to_owned())?,
                )
            }
            "--uv-no-auto-resolve" => args.uv_no_auto_resolve = true,
            "--uv-strong-pack" => args.uv_strong_pack = true,
            "--uv-pack-tiles" => {
                args.uv_pack_tiles = Some(
                    next_arg(&mut items, "--uv-pack-tiles")?
                        .parse()
                        .map_err(|_| "--uv-pack-tiles must be 1, 2, 4 or 8".to_owned())?,
                )
            }
            "--bake-material" => {
                args.bake_material = Some(next_arg(&mut items, "--bake-material")?)
            }
            "--bake-no-mirror-reuse" => args.bake_no_mirror_reuse = true,
            "--uv-pack-run" => args.uv_pack_run = true,
            "--cage-mode" => args.cage_mode = Some(next_arg(&mut items, "--cage-mode")?),
            "--bake-margin" => {
                args.bake_margin = Some(
                    next_arg(&mut items, "--bake-margin")?
                        .parse()
                        .map_err(|_| "--bake-margin must be a number".to_owned())?,
                )
            }
            "--cage-rays" => {
                args.cage_rays = Some(
                    next_arg(&mut items, "--cage-rays")?
                        .parse()
                        .map_err(|_| "--cage-rays must be an integer from 1 to 9".to_owned())?,
                )
            }
            "--cage-cone" => {
                args.cage_cone = Some(
                    next_arg(&mut items, "--cage-cone")?
                        .parse()
                        .map_err(|_| "--cage-cone must be a number".to_owned())?,
                )
            }
            "--ao-cone" => args.ao_cone = true,
            "--ao-samples" => {
                args.ao_samples = Some(
                    next_arg(&mut items, "--ao-samples")?
                        .parse()
                        .map_err(|_| "--ao-samples must be an integer from 1 to 256".to_owned())?,
                )
            }
            "--ao-cone-deg" => {
                args.ao_cone_deg = Some(
                    next_arg(&mut items, "--ao-cone-deg")?
                        .parse()
                        .map_err(|_| "--ao-cone-deg must be a number".to_owned())?,
                )
            }
            "--ao-denoise" => {
                args.ao_denoise = Some(
                    next_arg(&mut items, "--ao-denoise")?
                        .parse()
                        .map_err(|_| "--ao-denoise must be an integer from 0 to 4".to_owned())?,
                )
            }
            "--turntable-orbit" => args.turntable_orbit = true,
            "--turntable-end" => {
                args.turntable_end = Some(
                    next_arg(&mut items, "--turntable-end")?
                        .parse()
                        .map_err(|_| "--turntable-end must be a number".to_owned())?,
                )
            }
            "--turntable-elevation" => {
                args.turntable_elevation = Some(
                    next_arg(&mut items, "--turntable-elevation")?
                        .parse()
                        .map_err(|_| "--turntable-elevation must be a number".to_owned())?,
                )
            }
            "--turntable-radius" => {
                args.turntable_radius = Some(
                    next_arg(&mut items, "--turntable-radius")?
                        .parse()
                        .map_err(|_| "--turntable-radius must be a number".to_owned())?,
                )
            }
            "--gif-per-frame" => args.gif_per_frame = true,
            "--bake" => args.bake = Some(PathBuf::from(next_arg(&mut items, "--bake")?)),
            "--theme" => args.theme = next_arg(&mut items, "--theme")?,
            "--unwrap" => args.unwrap = true,
            "--bake-space" => args.bake_space = next_arg(&mut items, "--bake-space")?,
            "--bake-format" => args.bake_format = next_arg(&mut items, "--bake-format")?,
            "--bake-maps" => args.bake_maps = Some(next_arg(&mut items, "--bake-maps")?),
            "--bake-res" => {
                args.bake_res = Some(
                    next_arg(&mut items, "--bake-res")?
                        .parse()
                        .map_err(|_| "--bake-res must be a positive integer".to_owned())?,
                )
            }
            "--social-card" => args.social_card = true,
            "--smoke-test" => args.smoke_test = true,
            "--width" => {
                args.width = next_arg(&mut items, "--width")?
                    .parse()
                    .map_err(|_| "--width must be a positive integer".to_owned())?
            }
            "--height" => {
                args.height = next_arg(&mut items, "--height")?
                    .parse()
                    .map_err(|_| "--height must be a positive integer".to_owned())?
            }
            "--version" | "-V" => {
                println!("gouge-editor {}", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            "--help" | "-h" => {
                print_help();
                std::process::exit(0);
            }
            other => return Err(format!("unknown argument '{other}' (try --help)")),
        }
    }
    Ok(args)
}

fn print_help() {
    println!(
        "gouge-editor {} - Gouge desktop sculpting app\n\n\
Usage:\n  gouge-editor [--open FILE.gouge] [--demo stone]\n\
  gouge-editor --screenshot OUT.png [--width 1440] [--height 900] [--open FILE.gouge] [--demo stone]\n\
  gouge-editor --screenshot card.png --social-card --width 1280 --height 640\n\n\
Options:\n  --open FILE       Open a .gouge document at start\n\
  --demo NAME       Load a built-in demo sculpt (stone)\n\
  --screenshot PNG  Render the editor headlessly to a PNG and exit\n\
  --social-card     With --screenshot, render the brand social card\n\
  --view MODE       Initial viewport view: clay, painted, mask or polygroup\n\
  --tab NAME        Initial inspector tab: sculpt, paint, uv, topology, deform, shell, subtools or export\n\
  --deform SPEC     With --screenshot, add a deformer as kind:axis:strength (bend:y:0.4; repeatable)\n\
  --shell SPEC      With --screenshot, extract a shell as thickness,smooth,source (mask, paint or any)\n\
  --thickness-check With --screenshot, run the thickness and cavity check first\n\
  --thin-min F      Minimum thickness for the check in world units (default 0.04)\n\
  --mark-thin       With --thickness-check, mask the thin cells\n\
  --rays N          Thickness check rays per surface cell, 1 to 9 (default 5)\n\
  --cone-deg F      Thickness check ray cone half-angle in degrees, 0 to 60 (default 30)\n\
  --no-shell-copy   With --shell, do not copy mask, colour, polygroups and layers\n\
  --brush NAME      Select a brush before the screenshot (e.g. clip-curve)\n\
  --clip-mode MODE  Clip-curve mode: plane (default) or stroke\n\
  --curve [PTS]     With --screenshot: bare --curve opens the falloff curve editor;\n\
                    --curve \"x,y,z;x,y,z\" draws a surface curve through those world points\n\
  --curve-closed    With --curve PTS, close the surface curve\n\
  --dyn-topo        With --screenshot (or at start), turn dynamic topology on\n\
  --dyn-min-radius F  Minimum brush radius in voxels for dynamic topology (1.5 to 32)\n\
  --preview         Turn the material preview (cavity and curvature) on\n\
  --cavity F        Preview cavity strength, 0 to 1 (default 0.7)\n\
  --curvature F     Preview curvature strength, 0 to 1 (default 0.6)\n\
  --export-mask DIR With --screenshot, write mask.png through the UV layout first\n\
  --import-mask PNG With --screenshot, import a painted mask PNG first\n\
  --bake DIR        With --screenshot, bake the maps into DIR first (Export tab)\n\
  --bake-space SP   Bake space with --bake: world (default), uv or cage\n\
  --cage-envelope F Cage envelope in world units for --bake-space cage (default 0.05)\n\
  --cage-preview    Show the cage preview overlay in cage mode\n\
  --bake-select     Selective bake: only the lasso selection is shaded\n\
  --bake-wide       Enable the multi-scale maps ao_wide and curvature_wide\n\
  --lasso PTS       Apply a lasso loop \"x,y,z;...\" before the screenshot\n\
  --lasso-feather F Feather width of the lasso loop in world units\n\
  --seams PTS       Paint seam edges along \"x,y,z;...\" before the screenshot\n\
  --uv-new-set      Add a second UV set after the unwrap\n\
  --turntable       Run a small turntable export (4 frames, 128 px) before the screenshot\n\
  --turntable-orbit  Turntable orbit path (shows the orbit controls; default is fixed spin)\n\
  --turntable-end F  Orbit end azimuth in degrees (default 360)\n\
  --turntable-elevation F  Orbit camera elevation in degrees (default 15)\n\
  --turntable-radius F  Orbit camera distance in world units (0 = fitted)\n\
  --gif-per-frame   Per-frame GIF palettes for the turntable\n\
  --uv-island N     Select UV island N for hand-editing controls\n\
  --uv-snap F       UV snap grid step for hand edits and packing\n\
  --uv-pack-margin F  Pack margin in atlas pixels (default 2)\n\
  --uv-no-pack-rotate  Pack without rotating islands to fit\n\
  --uv-tile N       Assign the selected island to UDIM tile N (1001 to 1100) and activate it\n\
  --uv-pick-edge    Turn the per-edge seam pick tool on\n\
  --uv-island-b N   Second island (B) for the Merge button (v1.9)\n\
  --uv-cross-tile   Cross-tile packing across the used tile grid (v1.9)\n\
  --uv-stitch-pick  Turn the stitch edge pick tool on (v1.9)\n\
  --margin-brush T  Painted bake-margin brush: paint or erase (v1.9)\n\
  --margin-value F  Painted bake margin in world units, -0.5 to 0.5\n\
  --margin-radius F Margin brush radius in world units\n\
  --margin-points PTS  Paint or erase a margin stroke along x,y,z;...\n\
  --cage-mesh-push  Turn the cage push brush on (v1.9)\n\
  --cage-mesh-op OPS  Comma list of cage mesh ops: init, smooth, inflate, deflate, push, reset\n\
  --cage-mode MODE  Cage projection: ray (default), offset or mesh (Cage mesh)\n\
  --bake-margin F   Fallback per-vertex bake margin in world units, -0.5 to 0.5\n\
  --cage-rays N     Offset-shell and cage-mesh rays per texel, 1 to 9 (default 5)\n\
  --cage-cone F     Cage ray cone half-angle in degrees, 0 to 60 (default 20)\n\
  --ao-cone          Cone-traced AO with denoise for bakes\n\
  --ao-samples N    Cone AO rays per texel, 1 to 256 (default 32; 64 and 128 are the quality presets)\n\
  --ao-cone-deg F   Cone AO half-angle in degrees, 0 to 90 (default 60)\n\
  --ao-denoise N    Cone AO denoise passes, 0 to 4 (default 1)\n\
  --ao-denoise-mode M  AO denoise filter: bilateral (default) or blur\n\
  --exr-compression C  EXR compression: none (default), zip or zips\n\
  --exr-tiles N     EXR tile edge in pixels (default scanlines)\n\
  --tile-res U:R    Per-tile resolution override, UDIM:resolution (repeatable)\n\
  --bake-format F   Bake format: png (default), png16, exr or exr32 (32-bit float EXR)\n\
  --bake-maps LIST  Comma list of UV bake maps (default: all six)\n\
  --bake-res N      Bake resolution with --bake (default 512)\n\
  --unwrap          With --screenshot, run the UV unwrap first (UV and UV-bake shots)\n\
  --turntable-lossy With --turntable, also write the lossy VP8 WebP (turntable_lossy.webp)\n\
  --webp-quality Q  Lossy WebP quality 50 to 95 (default 75)\n\
  --uv-merge-a A    With --screenshot, merge island A with island B (--uv-merge-b B), auto re-solve\n\
  --uv-no-auto-resolve  With --screenshot, turn the auto re-solve after merge/stitch off\n\
  --uv-strong-pack  With --screenshot, use the strong cost-based packer\n\
  --uv-pack-tiles N Strong packer tiles: 1, 2, 4 or 8\n\
  --uv-pack-run     With --screenshot, click Pack (Shelf or Strong) before the shot\n\
  --bake-material NAME  With --bake, per-material file names (normal_<material>_<tile>.png)\n\
  --bake-no-mirror-reuse  With --bake, turn mirrored-island bake reuse off\n\\n\
  --theme MODE      Editor theme: dark (default) or light (Primer tokens)\n\
  --smoke-test      Open the windowed editor, hold the window for 6 seconds, then close (for CI)\n\
  --width N         Screenshot width (default 1440)\n\
  --height N        Screenshot height (default 900)\n\
  --version         Print the version",
        env!("CARGO_PKG_VERSION")
    );
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(2);
        }
    };
    if let Some(out) = &args.screenshot {
        let opts = screenshot::ScreenshotOptions {
            out: out.clone(),
            width: args.width,
            height: args.height,
            open: args.open.clone(),
            demo: args.demo.clone(),
            social_card: args.social_card,
            view: args.view.clone(),
            tab: args.tab.clone(),
            curve: args.curve,
            bake: args.bake.clone(),
            theme: args.theme.clone(),
            unwrap: args.unwrap,
            bake_space: args.bake_space.clone(),
            bake_format: args.bake_format.clone(),
            bake_maps: args.bake_maps.clone(),
            bake_res: args.bake_res,
            preview: args.preview,
            cavity: args.cavity,
            curvature: args.curvature,
            surface_curve: args.surface_curve.clone(),
            curve_closed: args.curve_closed,
            dyn_topo: args.dyn_topo,
            dyn_min_radius: args.dyn_min_radius,
            export_mask: args.export_mask.clone(),
            import_mask: args.import_mask.clone(),
            deform: args.deform.clone(),
            shell: args.shell.clone(),
            thickness_check: args.thickness_check,
            thin_min: args.thin_min,
            mark_thin: args.mark_thin,
            brush: args.brush.clone(),
            clip_mode: args.clip_mode.clone(),
            no_shell_copy: args.no_shell_copy,
            rays: args.rays,
            cone_deg: args.cone_deg,
            cage_envelope: args.cage_envelope,
            cage_preview: args.cage_preview,
            bake_select: args.bake_select,
            bake_wide: args.bake_wide,
            lasso: args.lasso.clone(),
            lasso_feather: args.lasso_feather,
            seams: args.seams.clone(),
            uv_new_set: args.uv_new_set,
            turntable: args.turntable,
            uv_island: args.uv_island,
            uv_snap: args.uv_snap,
            uv_pack_margin: args.uv_pack_margin,
            uv_no_pack_rotate: args.uv_no_pack_rotate,
            uv_tile: args.uv_tile,
            uv_pick_edge: args.uv_pick_edge,
            cage_mode: args.cage_mode,
            bake_margin: args.bake_margin,
            cage_rays: args.cage_rays,
            cage_cone: args.cage_cone,
            ao_cone: args.ao_cone,
            ao_samples: args.ao_samples,
            ao_cone_deg: args.ao_cone_deg,
            ao_denoise: args.ao_denoise,
            turntable_orbit: args.turntable_orbit,
            turntable_end: args.turntable_end,
            turntable_elevation: args.turntable_elevation,
            turntable_radius: args.turntable_radius,
            gif_per_frame: args.gif_per_frame,
            uv_island_b: args.uv_island_b,
            uv_cross_tile: args.uv_cross_tile,
            uv_stitch_pick: args.uv_stitch_pick,
            margin_brush: args.margin_brush.clone(),
            margin_value: args.margin_value,
            margin_radius: args.margin_radius,
            margin_points: args.margin_points.clone(),
            cage_mesh_push: args.cage_mesh_push,
            cage_mesh_op: args.cage_mesh_op.clone(),
            ao_denoise_mode: args.ao_denoise_mode.clone(),
            exr_compression: args.exr_compression.clone(),
            exr_tiles: args.exr_tiles,
            tile_res: args.tile_res.clone(),
            turntable_lossy: args.turntable_lossy,
            webp_quality: args.webp_quality,
            uv_merge_a: args.uv_merge_a,
            uv_merge_b: args.uv_merge_b,
            uv_no_auto_resolve: args.uv_no_auto_resolve,
            uv_strong_pack: args.uv_strong_pack,
            uv_pack_tiles: args.uv_pack_tiles,
            bake_material: args.bake_material.clone(),
            bake_no_mirror_reuse: args.bake_no_mirror_reuse,
            uv_pack_run: args.uv_pack_run,
        };
        return match screenshot::run(&opts) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("error: {e}");
                ExitCode::from(1)
            }
        };
    }
    let open = args.open.clone();
    let demo = args.demo.clone();
    let smoke = args.smoke_test;
    let view = args.view.clone();
    let tab = args.tab.clone();
    let preview_on = args.preview;
    let cavity = args.cavity.unwrap_or(0.7);
    let curvature = args.curvature.unwrap_or(0.6);
    let dyn_topo = args.dyn_topo;
    let dyn_min_radius = args.dyn_min_radius;
    let theme_mode = match theme::ThemeMode::parse(&args.theme) {
        Some(m) => m,
        None => {
            eprintln!(
                "error: unknown theme '{}' (expected dark or light)",
                args.theme
            );
            return ExitCode::from(2);
        }
    };
    theme::set_mode(theme_mode);
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([1080.0, 700.0])
            .with_title("Gouge"),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    let result = eframe::run_native(
        "Gouge",
        options,
        Box::new(move |cc| {
            theme::setup(&cc.egui_ctx);
            let mut app = EditorApp::new();
            app.set_preview_settings(preview_on, cavity, curvature);
            if let Some(demo) = &demo {
                let _ = app.load_demo(demo);
            }
            if let Some(path) = &open {
                app.open_document(&path.display().to_string());
            }
            if let Some(v) = &view {
                app.set_view_mode(v);
            }
            if let Some(t) = &tab {
                app.set_inspector_tab(t);
            }
            if dyn_topo {
                app.set_dynamic_topology(true, dyn_min_radius.unwrap_or(4.0), 1024.0, 3);
            }
            if smoke {
                app.set_smoke_exit(8.0);
            }
            Ok(Box::new(app))
        }),
    );
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}
