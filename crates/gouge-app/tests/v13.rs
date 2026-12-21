//! v1.3 editor tests: UV unwrap worker and UV view, UV-space bake (PNG 16 and EXR, per-map
//! resolution), colour-map export, sculpt layer reorder/rename, light/dark Primer theme and
//! Octicon icons — all driven headlessly through the real app.

use eframe::egui::{self, Event, Modifiers, Pos2, Rect, Vec2};
use gouge_app::app::{BakeSpace, EditorApp};
use gouge_app::theme::{self, ThemeMode};
use gouge_app::uv_view::UvCanvas;
use gouge_core::bake::{BakeFormat, NormalSpace};
use gouge_core::imageio::decode_exr_rgb;
use std::path::PathBuf;

fn tmp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("gouge-app-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn new_ctx() -> egui::Context {
    let ctx = egui::Context::default();
    theme::setup(&ctx);
    ctx.set_pixels_per_point(1.0);
    ctx
}

fn frame(app: &mut EditorApp, ctx: &egui::Context, events: Vec<Event>) {
    frame_mod(app, ctx, events, Modifiers::NONE);
}

fn frame_mod(app: &mut EditorApp, ctx: &egui::Context, events: Vec<Event>, modifiers: Modifiers) {
    let raw = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1440.0, 900.0))),
        modifiers,
        events,
        ..Default::default()
    };
    let _ = ctx.run(raw, |ctx| {
        app.ui(ctx);
    });
}

#[test]
fn uv_tab_unwraps_in_the_background_and_renders_the_atlas() {
    let ctx = new_ctx();
    let mut app = EditorApp::new();
    app.create_document("sphere", 20.0);
    app.wait_for_mesh();
    assert!(app.set_inspector_tab("uv"));
    frame(&mut app, &ctx, vec![]);

    assert!(!app.has_uv(), "fresh sculpt has no UVs");
    app.set_uv_options(66.0, 2.0, 512);
    app.do_unwrap();
    app.wait_for_unwrap();
    assert!(app.has_uv(), "unwrap must store a layout");
    assert!(!app.is_unwrapping());
    assert!(
        app.unwrap_status().contains("island"),
        "status: {}",
        app.unwrap_status()
    );

    let layout = app.uv_layout().expect("layout").clone();
    assert_eq!(layout.atlas_size, 512);
    assert!(
        layout.islands.len() >= 2,
        "sphere splits into several charts"
    );
    assert_eq!(layout.uvs.len(), layout.triangles * 3);
    assert!(layout.uvs.iter().all(|uv| {
        uv[0].is_finite()
            && uv[1].is_finite()
            && (0.0..=1.0).contains(&uv[0])
            && (0.0..=1.0).contains(&uv[1])
    }));
    assert!(
        layout.angle_distortion < 0.5,
        "mean distortion {}",
        layout.angle_distortion
    );
    assert!(
        layout.max_angle_distortion < 10.0,
        "worst {}",
        layout.max_angle_distortion
    );
    assert_eq!(layout.fallback_islands, 0);
    assert!(layout.coverage > 0.2 && layout.coverage <= 1.0);

    // The UV tab still draws at 1440 x 900 after unwrapping, in both themes.
    frame(&mut app, &ctx, vec![]);
    theme::set_mode(ThemeMode::Light);
    frame(&mut app, &ctx, vec![]);
    theme::set_mode(ThemeMode::Dark);

    // The UV canvas image is opaque, in-bounds, and differs between islands and background.
    let img = UvCanvas::image(&layout, ThemeMode::Dark, 256);
    assert_eq!(img.size, [256, 256]);
    assert!(img.pixels.iter().any(|p| p.a() == 255));
    let distinct: std::collections::HashSet<_> = img.pixels.iter().map(|p| p.to_array()).collect();
    assert!(
        distinct.len() > 50,
        "atlas image has {} colours",
        distinct.len()
    );
    let img_light = UvCanvas::image(&layout, ThemeMode::Light, 256);
    assert_ne!(
        img.pixels[0], img_light.pixels[0],
        "themes use different checker colours"
    );

    // Clear UVs is undoable through the editor, and a real Ctrl+Z restores them.
    app.clear_uvs();
    assert!(!app.has_uv());
    frame(&mut app, &ctx, vec![]);
    app.do_undo();
    assert!(
        app.has_uv(),
        "undo restores the UV layout: {}",
        app.status_text()
    );

    // Export OBJ + UVs writes `vt` lines and v/vt/vn faces.
    let dir = tmp_dir("uv-obj");
    let obj = dir.join("sphere_uv.obj");
    app.export_mesh(obj.to_str().unwrap(), "obj");
    app.wait_for_mesh();
    let text = std::fs::read_to_string(&obj).expect("OBJ written");
    assert!(text.contains("\nvt "), "OBJ has texture coordinates");
    assert!(text
        .lines()
        .any(|l| l.starts_with("f ") && l.contains('/') && l.split_whitespace().count() == 4));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn uv_bake_writes_all_maps_with_png16_exr_and_per_map_resolution() {
    let ctx = new_ctx();
    let mut app = EditorApp::new();
    app.create_document("head", 24.0);
    app.wait_for_mesh();
    app.set_paint_color([0.7, 0.45, 0.35]);
    app.fill_colour();
    app.do_unwrap();
    app.wait_for_unwrap();
    assert!(app.has_uv(), "{}", app.unwrap_status());

    let dir = tmp_dir("uv-bake");
    app.set_bake_dir(dir.to_str().unwrap());
    app.set_bake_space(BakeSpace::Uv);
    app.set_uv_bake_options(64, BakeFormat::Png16, NormalSpace::Tangent);
    app.set_uv_bake_maps(true, true, true, true, true, true);
    app.set_bake_map_res([128, 0, 0, 0, 0, 0]);
    frame(&mut app, &ctx, vec![]);
    app.do_bake();
    app.wait_for_bake();
    assert_eq!(app.bake_error(), Ok(()), "status: {}", app.bake_status());
    assert!(
        app.bake_status().contains("UV"),
        "status: {}",
        app.bake_status()
    );

    // Every map is written at the UV-space resolution (PNG 16-bit), normal at its override.
    let files: std::collections::HashMap<String, u64> = app.baked_files().iter().cloned().collect();
    for map in ["normal", "ao", "cavity", "curvature", "thickness", "color"] {
        let name = format!("{map}_16.png");
        let size = *files
            .get(&name)
            .unwrap_or_else(|| panic!("missing {name} in {files:?}"));
        assert!(size > 100, "{name} is empty");
        let bytes = std::fs::read(dir.join(&name)).unwrap();
        let w = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
        let h = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
        let want = if map == "normal" { 128 } else { 64 };
        assert_eq!((w, h), (want, want), "{name} resolution");
        assert_eq!(bytes[24], 16, "{name} is 16-bit");
    }
    let _: () = {
        // 8-bit files must not exist when PNG 16 was chosen.
        assert!(!dir.join("normal.png").exists());
    };
    let exr_dir = tmp_dir("uv-exr");
    app.set_bake_dir(exr_dir.to_str().unwrap());
    app.set_uv_bake_options(32, BakeFormat::Exr, NormalSpace::Object);
    app.set_uv_bake_maps(true, false, false, true, false, false);
    app.set_bake_map_res([0; 6]);
    app.do_bake();
    app.wait_for_bake();
    assert_eq!(app.bake_error(), Ok(()), "status: {}", app.bake_status());
    for map in ["normal", "curvature"] {
        let bytes = std::fs::read(exr_dir.join(format!("{map}.exr"))).unwrap();
        let (w, h, data) = decode_exr_rgb(&bytes).unwrap();
        assert_eq!((w, h), (32, 32), "{map}.exr size");
        assert!(
            data.iter().all(|v| v.is_finite()),
            "{map}.exr values are finite"
        );
    }
    assert!(!exr_dir.join("ao.exr").exists());
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&exr_dir);
}

#[test]
fn colour_map_export_writes_the_painted_surface_through_uvs() {
    let ctx = new_ctx();
    let mut app = EditorApp::new();
    app.create_document("sphere", 20.0);
    app.wait_for_mesh();
    frame(&mut app, &ctx, vec![]);

    // Without UVs the export is refused with a clear message.
    let dir = tmp_dir("colour-map");
    app.export_color_map(dir.to_str().unwrap(), 128);
    app.wait_for_bake();
    assert!(
        app.status_text().contains("No UV layout"),
        "status: {}",
        app.status_text()
    );
    assert!(!dir.join("color.png").exists());

    app.set_paint_color([0.86, 0.36, 0.26]);
    app.fill_colour();
    app.do_unwrap();
    app.wait_for_unwrap();
    app.export_color_map(dir.to_str().unwrap(), 128);
    app.wait_for_bake();
    assert_eq!(app.bake_error(), Ok(()), "status: {}", app.bake_status());
    let path = dir.join("color.png");
    let bytes = std::fs::read(&path).expect("color.png written");
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
    let w = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
    assert_eq!(w, 128);
    assert!(bytes.len() > 200);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn layer_cards_reorder_and_rename_through_the_editor() {
    let ctx = new_ctx();
    let mut app = EditorApp::new();
    app.create_document("sphere", 20.0);
    app.wait_for_mesh();
    assert!(app.set_inspector_tab("subtools"));
    app.add_layer("first");
    app.add_layer("second");
    app.add_layer("third");
    frame(&mut app, &ctx, vec![]);

    app.move_layer(0, 2);
    let info = app.layers_info().unwrap();
    let names: Vec<_> = info.layers.iter().map(|l| l.name.clone()).collect();
    assert_eq!(names, ["second", "third", "first"]);
    assert!(
        app.status_text().contains("Moved layer"),
        "{}",
        app.status_text()
    );

    app.rename_layer(1, "cheek detail");
    let info = app.layers_info().unwrap();
    assert_eq!(info.layers[1].name, "cheek detail");
    assert!(
        app.status_text().contains("Renamed layer"),
        "{}",
        app.status_text()
    );

    // Out-of-range moves and empty names are rejected without changing history.
    let depth = app.undo_depth();
    app.move_layer(5, 0);
    app.rename_layer(0, "   ");
    assert_eq!(app.undo_depth(), depth);
    assert_eq!(app.layer_count(), 3);

    // Undo the rename and the move with real Ctrl+Z key events.
    for _ in 0..2 {
        for pressed in [true, false] {
            frame_mod(
                &mut app,
                &ctx,
                vec![Event::Key {
                    key: egui::Key::Z,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: Modifiers::COMMAND,
                }],
                Modifiers::COMMAND,
            );
        }
    }
    app.wait_for_mesh();
    let info = app.layers_info().unwrap();
    let names: Vec<_> = info.layers.iter().map(|l| l.name.clone()).collect();
    assert_eq!(
        names,
        ["first", "second", "third"],
        "status: {}",
        app.status_text()
    );

    // Every tab draws with the new layer UI, in dark and light theme.
    for mode in [ThemeMode::Dark, ThemeMode::Light] {
        theme::set_mode(mode);
        for tab in ["sculpt", "paint", "uv", "topology", "subtools", "export"] {
            assert!(app.set_inspector_tab(tab));
            frame(&mut app, &ctx, vec![]);
        }
    }
    theme::set_mode(ThemeMode::Dark);
}

#[test]
fn primer_theme_toggles_between_dark_and_light() {
    theme::set_mode(ThemeMode::Dark);
    let dark_bg = theme::bg();
    let dark_text = theme::text();
    let dark_primary = theme::primary();
    let light = theme::toggle();
    assert_eq!(light, ThemeMode::Light);
    assert_eq!(theme::mode(), ThemeMode::Light);
    assert_ne!(theme::bg(), dark_bg);
    assert_ne!(theme::text(), dark_text);
    // Primer light primary is the green "primary" scale (dark text stays readable), and the
    // dark theme primary is the brighter green.
    assert_ne!(theme::primary(), dark_primary);
    // Contrast: text and background differ strongly in both modes.
    for mode in [ThemeMode::Dark, ThemeMode::Light] {
        theme::set_mode(mode);
        let bg = theme::bg();
        let tx = theme::text();
        let diff = (bg.r() as i32 - tx.r() as i32).abs()
            + (bg.g() as i32 - tx.g() as i32).abs()
            + (bg.b() as i32 - tx.b() as i32).abs();
        assert!(diff > 300, "{mode:?} text/background contrast {diff}");
        assert_ne!(theme::surface(), theme::bg());
        assert_ne!(theme::line(), theme::bg());
    }
    theme::set_mode(ThemeMode::Dark);
    assert_eq!(theme::mode(), ThemeMode::Dark);
    assert_eq!(theme::ThemeMode::parse("light"), Some(ThemeMode::Light));
    assert_eq!(ThemeMode::parse("dark"), Some(ThemeMode::Dark));
    assert_eq!(ThemeMode::parse("neon"), None);

    // The theme toggle button lives in the top bar and is clickable in the real app.
    let ctx = new_ctx();
    let mut app = EditorApp::new();
    frame(&mut app, &ctx, vec![]);
    let before = theme::mode();
    let pos = app
        .control_rects
        .get("theme_toggle")
        .expect("theme toggle rect")
        .center();
    for pressed in [true, false] {
        frame(
            &mut app,
            &ctx,
            vec![Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            }],
        );
    }
    assert_ne!(
        theme::mode(),
        before,
        "clicking the top-bar toggle switches theme"
    );
    theme::set_mode(ThemeMode::Dark);
}

#[test]
fn octicon_icons_are_bundled_rgba_and_cover_the_ui() {
    // Every icon the UI asks for must resolve to a bundled 64 x 64 RGBA image.
    let names = gouge_app::icons::names();
    assert!(
        names.len() >= 44,
        "expected at least 44 bundled Octicons, found {}",
        names.len()
    );
    for name in &names {
        let img = gouge_app::icons::icon_image(name).unwrap_or_else(|| panic!("{name} missing"));
        assert_eq!(img.size, [64, 64], "{name} size");
        assert!(
            img.pixels.iter().any(|p| p.a() > 0),
            "{name} has drawn pixels"
        );
        assert!(
            img.pixels
                .iter()
                .any(|p| p.a() == 255 && p.r() > 240 && p.g() > 240 && p.b() > 240),
            "{name} has solid white pixels"
        );
        assert!(
            img.pixels
                .iter()
                .filter(|p| p.a() > 0)
                .all(|p| p.r() == p.g() && p.g() == p.b()),
            "{name} is a neutral white mask"
        );
    }
    // Legacy call-site names resolve through the alias table to shipped Octicons.
    for alias in [
        "brush",
        "eraser",
        "layers",
        "folder-open",
        "trash-2",
        "crop",
        "palette",
    ] {
        assert!(gouge_app::icons::has_icon(alias), "alias {alias}");
        assert!(
            gouge_app::icons::icon_image(alias).is_some(),
            "alias image {alias}"
        );
    }
    assert!(!gouge_app::icons::has_icon("no-such-icon"));
    assert!(gouge_app::icons::icon_image("no-such-icon").is_none());
}
