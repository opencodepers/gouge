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
    curve: bool,
    bake: Option<PathBuf>,
    theme: String,
    unwrap: bool,
    bake_space: String,
    bake_format: String,
    bake_maps: Option<String>,
    bake_res: Option<u32>,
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
        bake: None,
        theme: "dark".to_owned(),
        unwrap: false,
        bake_space: "world".to_owned(),
        bake_format: "png".to_owned(),
        bake_maps: None,
        bake_res: None,
    };
    let mut items = std::env::args().skip(1);
    while let Some(item) = items.next() {
        let mut next = |name: &str| -> Result<String, String> {
            items
                .next()
                .ok_or_else(|| format!("missing value for {name}"))
        };
        match item.as_str() {
            "--open" => args.open = Some(PathBuf::from(next("--open")?)),
            "--demo" => args.demo = Some(next("--demo")?),
            "--screenshot" => args.screenshot = Some(PathBuf::from(next("--screenshot")?)),
            "--view" => args.view = Some(next("--view")?),
            "--tab" => args.tab = Some(next("--tab")?),
            "--curve" => args.curve = true,
            "--bake" => args.bake = Some(PathBuf::from(next("--bake")?)),
            "--theme" => args.theme = next("--theme")?,
            "--unwrap" => args.unwrap = true,
            "--bake-space" => args.bake_space = next("--bake-space")?,
            "--bake-format" => args.bake_format = next("--bake-format")?,
            "--bake-maps" => args.bake_maps = Some(next("--bake-maps")?),
            "--bake-res" => {
                args.bake_res = Some(
                    next("--bake-res")?
                        .parse()
                        .map_err(|_| "--bake-res must be a positive integer".to_owned())?,
                )
            }
            "--social-card" => args.social_card = true,
            "--smoke-test" => args.smoke_test = true,
            "--width" => {
                args.width = next("--width")?
                    .parse()
                    .map_err(|_| "--width must be a positive integer".to_owned())?
            }
            "--height" => {
                args.height = next("--height")?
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
  --tab NAME        Initial inspector tab: sculpt, paint, uv, topology, subtools or export\n\
  --curve           With --screenshot, open the custom falloff curve editor (Sculpt tab)\n\
  --bake DIR        With --screenshot, bake the maps into DIR first (Export tab)\n\
  --bake-space SP   Bake space with --bake: world (default) or uv\n\
  --bake-format F   UV bake format: png (default), png16 or exr\n\
  --bake-maps LIST  Comma list of UV bake maps (default: all six)\n\
  --bake-res N      Bake resolution with --bake (default 512)\n\
  --unwrap          With --screenshot, run the UV unwrap first (UV and UV-bake shots)\n\
  --theme MODE      Editor theme: dark (default) or light (Primer tokens)\n\
  --smoke-test      Open the windowed editor, hold the window for 6 seconds, then close (for CI)\n\
  --width N         Screenshot width (default 1440)\n\
  --height N        Screenshot height (default 900)\n  --version         Print the version",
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
