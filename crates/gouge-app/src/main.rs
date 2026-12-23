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
  --bake-format F   UV bake format: png (default), png16 or exr\n\
  --bake-maps LIST  Comma list of UV bake maps (default: all six)\n\
  --bake-res N      Bake resolution with --bake (default 512)\n\
  --unwrap          With --screenshot, run the UV unwrap first (UV and UV-bake shots)\n\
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
