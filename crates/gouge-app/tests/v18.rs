//! v1.8 editor tests: hand UV editing (island move/rotate/scale with snapping, packing with
//! fill ratio, UDIM tiles, per-edge seam picking), offset-shell cage bake with the per-vertex
//! bake margin and per-map coverage, cone AO with denoise and 32-bit float EXR, the orbit
//! turntable with per-frame GIF palettes and animated WebP, and screenshots of every changed
//! panel in both Primer themes.

use eframe::egui::{self, Event, Modifiers, PointerButton, Pos2, Rect, Vec2};
use gouge_app::app::{BakeSpace, EditorApp};
use gouge_app::screenshot::{self, ScreenshotOptions};
use gouge_app::theme::{self, ThemeMode};
use gouge_core::bake::NormalSpace;
use gouge_core::{BakeFormat, SculptDoc};
use std::path::PathBuf;

fn tmp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("gouge-app-v18-{tag}-{}", std::process::id()));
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
    let raw = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1440.0, 900.0))),
        modifiers: Modifiers::NONE,
        events,
        ..Default::default()
    };
    let _ = ctx.run(raw, |ctx| {
        app.ui(ctx);
    });
}

fn press(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

fn click(app: &mut EditorApp, ctx: &egui::Context, pos: Pos2) {
    for _ in 0..3 {
        frame(app, ctx, vec![Event::PointerMoved(pos)]);
    }
    frame(app, ctx, vec![press(pos, true)]);
    frame(app, ctx, vec![press(pos, false)]);
}

fn rect_of(app: &EditorApp, name: &str) -> Rect {
    app.control_rects
        .get(name)
        .copied()
        .unwrap_or_else(|| panic!("control '{name}' was not drawn"))
}

fn click_ctl(app: &mut EditorApp, ctx: &egui::Context, name: &str) {
    let pos = rect_of(app, name).center();
    click(app, ctx, pos);
}

fn assert_visible(app: &EditorApp, names: &[&str]) {
    for name in names {
        let r = rect_of(app, name);
        assert!(
            r.top() >= 70.0 && r.bottom() <= 855.0 && r.right() <= 1440.0,
            "control '{name}' must be fully visible at 900 px without scrolling: {r:?}"
        );
    }
}

#[test]
fn v18_uv_hand_editing_above_fold() {
    let ctx = new_ctx();
    let mut app = EditorApp::new();
    app.create_document("sphere", 32.0);
    app.wait_for_mesh();
    frame(&mut app, &ctx, vec![]);
    assert!(app.set_inspector_tab("uv"));
    frame(&mut app, &ctx, vec![]);

    click_ctl(&mut app, &ctx, "uv_unwrap");
    app.wait_for_unwrap();
    frame(&mut app, &ctx, vec![]);
    assert!(app.has_uv(), "status: {}", app.unwrap_status());
    assert!(
        app.unwrap_status().contains("Unwrapped"),
        "{}",
        app.unwrap_status()
    );

    let controls = [
        "seam_pick_toggle",
        "uv_rotate_to_fit",
        "uv_island",
        "uv_snap",
        "uv_move_du",
        "uv_move_dv",
        "uv_move_apply",
        "uv_rotate_deg",
        "uv_rotate_apply",
        "uv_scale_factor",
        "uv_scale_apply",
        "uv_pack_margin",
        "uv_pack_rotate",
        "uv_pack_apply",
        "uv_active_tile",
        "uv_island_tile",
        "uv_export_obj",
    ];
    assert_visible(&app, &controls);
    assert!(!app.seam_pick_active());

    // Move, rotate and scale the selected island with real clicks on the action buttons.
    app.set_uv_edit_options(0, 0.05, 3.0, false, true).unwrap();
    app.set_uv_edit_delta(-0.08, 0.04, 30.0, 0.75);
    frame(&mut app, &ctx, vec![]);
    let before = app.uv_layout().unwrap().islands[0].bbox;
    let depth = app.undo_depth();
    click_ctl(&mut app, &ctx, "uv_move_apply");
    frame(&mut app, &ctx, vec![]);
    let after = app.uv_layout().unwrap().islands[0].bbox;
    assert_ne!(before, after, "move changed the island bbox");
    assert!(
        app.unwrap_status().contains("Moved island 0"),
        "{}",
        app.unwrap_status()
    );
    assert!(
        app.unwrap_status().contains("snapped"),
        "{}",
        app.unwrap_status()
    );
    assert!(app.undo_depth() > depth, "island edit is undoable");
    let snapped = after[0].min(after[1]);
    let grid = (after[0] / 0.05).round() * 0.05;
    assert!(
        (after[0] - grid).abs() < 1e-4,
        "bbox min snapped: {after:?}"
    );

    click_ctl(&mut app, &ctx, "uv_scale_apply");
    frame(&mut app, &ctx, vec![]);
    assert!(
        app.unwrap_status().contains("Scaled island 0"),
        "{}",
        app.unwrap_status()
    );
    click_ctl(&mut app, &ctx, "uv_rotate_apply");
    frame(&mut app, &ctx, vec![]);
    assert!(
        app.unwrap_status().contains("Rotated island 0"),
        "{}",
        app.unwrap_status()
    );
    let _ = snapped;

    // Pack with the Packing controls: fill ratio reported.
    click_ctl(&mut app, &ctx, "uv_pack_rotate");
    frame(&mut app, &ctx, vec![]);
    click_ctl(&mut app, &ctx, "uv_pack_apply");
    frame(&mut app, &ctx, vec![]);
    let fill = app.uv_fill_ratio().expect("pack reports a fill ratio");
    assert!((0.0..=1.0).contains(&fill), "fill ratio {fill}");
    assert!(
        app.unwrap_status().contains("fill"),
        "{}",
        app.unwrap_status()
    );
    assert!(app.has_uv(), "document still has the packed layout");
    // Undo restores the pre-pack layout (replace_active_uv_layout is one undo step).
    app.do_undo();
    app.wait_for_mesh();
    frame(&mut app, &ctx, vec![]);
    assert!(app.has_uv());

    // UDIM tiles: assign the selected island to 1002 and make 1002 the active tile.
    assert!(app.do_set_island_tile(1002));
    frame(&mut app, &ctx, vec![]);
    let layout = app.uv_layout().unwrap().clone();
    assert_eq!(layout.islands[0].tile, 1);
    assert_eq!(layout.tiles_used(), vec![0, 1]);
    assert!(app.do_activate_uv_tile(1002));
    frame(&mut app, &ctx, vec![]);
    assert_eq!(app.uv_layout().unwrap().active_tile, 1);
    assert!(
        app.unwrap_status().contains("Active UDIM tile 1002"),
        "{}",
        app.unwrap_status()
    );

    // Per-edge seam picking: turn the tool on with a click and click the viewport.
    click_ctl(&mut app, &ctx, "seam_pick_toggle");
    frame(&mut app, &ctx, vec![]);
    assert!(app.seam_pick_active());
    assert!(!app.seam_tool_active());
    let vp = app.viewport_rect().expect("viewport rect");
    let seams_before = app.seam_count();
    click(&mut app, &ctx, vp.center());
    frame(&mut app, &ctx, vec![]);
    assert!(
        app.seam_count() > seams_before,
        "clicking the viewport picks an edge seam (status: {})",
        app.status_text()
    );
    assert!(
        app.status_text().contains("Picked seam edge"),
        "{}",
        app.status_text()
    );

    // Both themes keep all new controls inside the 900 px fold.
    for mode in [ThemeMode::Dark, ThemeMode::Light] {
        theme::set_mode(mode);
        frame(&mut app, &ctx, vec![]);
        assert_visible(&app, &controls);
    }
    theme::set_mode(ThemeMode::Dark);
    frame(&mut app, &ctx, vec![]);
}

#[test]
fn v18_export_cage_offset_and_cone_ao_above_fold() {
    let dir = tmp_dir("bake");
    let ctx = new_ctx();
    let mut app = EditorApp::new();
    app.create_document("sphere", 24.0);
    app.wait_for_mesh();
    frame(&mut app, &ctx, vec![]);
    app.do_subdivide();
    app.wait_for_mesh();
    app.step_level(-1);
    app.wait_for_mesh();
    app.do_unwrap();
    app.wait_for_unwrap();
    frame(&mut app, &ctx, vec![]);
    assert!(app.has_uv());
    assert!(app.set_inspector_tab("export"));
    frame(&mut app, &ctx, vec![]);

    let turntable_controls = [
        "tt_path_spin",
        "tt_path_orbit",
        "tt_palette_global",
        "tt_palette_frame",
        "turntable_export",
        "bake_mode_field",
        "bake_mode_cage",
        "bake_run",
    ];
    assert_visible(&app, &turntable_controls);

    click_ctl(&mut app, &ctx, "bake_mode_cage");
    frame(&mut app, &ctx, vec![]);
    assert_eq!(app.bake_mode_name(), "cage");
    assert_eq!(app.cage_mode_name(), "ray");
    click_ctl(&mut app, &ctx, "cage_mode_offset");
    frame(&mut app, &ctx, vec![]);
    assert_eq!(app.cage_mode_name(), "offset");

    let cage_controls = [
        "cage_mode_ray",
        "cage_mode_offset",
        "cage_envelope",
        "cage_margin",
        "cage_rays",
        "cage_cone",
        "ao_cone_toggle",
        "ao_samples",
        "ao_cone_deg",
        "ao_denoise",
        "bake_fmt_exr32",
        "bake_fmt_exr",
        "bake_fmt_png16",
        "bake_fmt_png8",
        "bake_run",
    ];
    assert_visible(&app, &cage_controls);

    // Offset-shell cage bake with 32-bit float EXR and cone AO, started with the Bake button.
    click_ctl(&mut app, &ctx, "bake_fmt_exr32");
    frame(&mut app, &ctx, vec![]);
    click_ctl(&mut app, &ctx, "ao_cone_toggle");
    frame(&mut app, &ctx, vec![]);
    app.set_bake_dir(&dir.display().to_string());
    app.set_uv_bake_options(64, BakeFormat::Exr32, NormalSpace::Tangent);
    app.set_cage_options(0.08, true, true, true).unwrap();
    app.set_cage_v18_options("offset", 0.02, 5, 30.0, true, 16, 60.0, 1)
        .unwrap();
    frame(&mut app, &ctx, vec![]);
    click_ctl(&mut app, &ctx, "bake_run");
    app.wait_for_bake();
    frame(&mut app, &ctx, vec![]);
    assert!(app.bake_error().is_ok(), "{:?}", app.bake_error());
    let names: Vec<String> = app.baked_files().iter().map(|(n, _)| n.clone()).collect();
    assert!(
        names.iter().all(|n| n.ends_with(".exr")),
        "EXR 32 files: {names:?}"
    );
    assert_eq!(names.len(), 3, "{names:?}");
    assert!(dir.join("normal.exr").exists());
    assert!(dir.join("ao.exr").exists());
    assert!(dir.join("curvature.exr").exists());
    let cov = app.bake_coverage().to_vec();
    assert_eq!(cov.len(), 3, "coverage per map: {cov:?}");
    assert!(cov.iter().all(|(_, _, c)| *c > 0.0), "{cov:?}");
    assert!(
        app.bake_status().contains("offset"),
        "{}",
        app.bake_status()
    );
    assert!(
        app.bake_status().contains("margin +0.02"),
        "{}",
        app.bake_status()
    );

    // UV bake with cone AO and EXR 32 through the UV panel.
    let dir2 = dir.join("uv");
    click_ctl(&mut app, &ctx, "bake_mode_field");
    frame(&mut app, &ctx, vec![]);
    app.set_bake_space(BakeSpace::Uv);
    app.set_bake_dir(&dir2.display().to_string());
    app.set_uv_bake_options(64, BakeFormat::Exr32, NormalSpace::Tangent);
    app.set_uv_bake_maps(false, true, false, false, false, false);
    frame(&mut app, &ctx, vec![]);
    assert_visible(
        &app,
        &[
            "bake_fmt_exr32",
            "ao_cone_toggle",
            "ao_samples",
            "ao_cone_deg",
            "ao_denoise",
            "bake_run",
        ],
    );
    click_ctl(&mut app, &ctx, "bake_run");
    app.wait_for_bake();
    frame(&mut app, &ctx, vec![]);
    assert!(app.bake_error().is_ok());
    assert_eq!(
        app.baked_files().first().map(|(n, _)| n.as_str()),
        Some("ao.exr")
    );
    assert!(app
        .bake_coverage()
        .iter()
        .any(|(m, _, c)| m == "ao" && *c > 0.0));
    assert!(dir2.join("ao.exr").exists());

    // Orbit path shows its angle, elevation and radius controls in both themes.
    click_ctl(&mut app, &ctx, "tt_path_orbit");
    frame(&mut app, &ctx, vec![]);
    let orbit_controls = ["tt_end", "tt_elevation", "tt_radius", "bake_run"];
    assert_visible(&app, &orbit_controls);
    for mode in [ThemeMode::Dark, ThemeMode::Light] {
        theme::set_mode(mode);
        frame(&mut app, &ctx, vec![]);
        assert_visible(&app, &orbit_controls);
        assert_visible(&app, &turntable_controls);
    }
    theme::set_mode(ThemeMode::Dark);
    frame(&mut app, &ctx, vec![]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v18_turntable_orbit_webp_and_per_frame_gif() {
    let dir = tmp_dir("turntable");
    let ctx = new_ctx();
    let mut app = EditorApp::new();
    app.create_document("sphere", 16.0);
    app.wait_for_mesh();
    frame(&mut app, &ctx, vec![]);
    assert!(app.set_inspector_tab("export"));
    frame(&mut app, &ctx, vec![]);
    click_ctl(&mut app, &ctx, "tt_path_orbit");
    click_ctl(&mut app, &ctx, "tt_palette_frame");
    frame(&mut app, &ctx, vec![]);
    app.set_bake_dir(&dir.display().to_string());
    app.set_turntable_options(4, "y", 64).unwrap();
    app.set_turntable_v18_options("orbit", 180.0, 20.0, 0.0, "frame")
        .unwrap();
    app.do_turntable();
    app.wait_for_turntable();
    frame(&mut app, &ctx, vec![]);
    let status = app.turntable_status().to_owned();
    assert!(status.contains("orbit path"), "turntable status: {status}");
    assert!(
        status.contains("per-frame GIF"),
        "turntable status: {status}"
    );
    let files: Vec<String> = app
        .turntable_files()
        .iter()
        .map(|(n, _)| n.clone())
        .collect();
    for i in 0..4 {
        assert!(
            files.contains(&format!("turntable_{i:03}.png")),
            "{files:?}"
        );
    }
    assert!(files.contains(&"turntable.gif".to_owned()), "{files:?}");
    assert!(files.contains(&"turntable.webp".to_owned()), "{files:?}");
    let tt = dir.join("turntable");
    let gif = std::fs::read(tt.join("turntable.gif")).expect("gif written");
    assert_eq!(&gif[..6], b"GIF89a");
    let webp = std::fs::read(tt.join("turntable.webp")).expect("webp written");
    assert_eq!(&webp[..4], b"RIFF");
    assert_eq!(&webp[8..12], b"WEBP");
    assert!(webp.len() > 200, "webp has content: {}", webp.len());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v18_screenshot_new_panels_both_themes() {
    let (dir, keep) = match std::env::var_os("GOUGE_V18_SHOTS_DIR") {
        Some(p) => {
            let p = PathBuf::from(p);
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            (p, true)
        }
        None => (tmp_dir("shots"), false),
    };
    let doc_path = dir.join("base.gouge");
    {
        let mut doc = SculptDoc::new("v18", gouge_core::build_shape("head", 24.0).unwrap());
        doc.subdivide().unwrap();
        doc.set_level(0).unwrap();
        assert_eq!(doc.level_count(), 2);
        assert_eq!(doc.active_level(), 0);
        gouge_core::save_doc(&doc, &doc_path).unwrap();
    }
    let base = ScreenshotOptions {
        out: dir.join("probe.png"),
        width: 1440,
        height: 900,
        open: Some(doc_path.clone()),
        demo: None,
        social_card: false,
        view: Some("clay".to_owned()),
        tab: Some("uv".to_owned()),
        curve: false,
        bake: None,
        theme: "dark".to_owned(),
        unwrap: false,
        bake_space: "world".to_owned(),
        bake_format: "png".to_owned(),
        bake_maps: None,
        bake_res: None,
        preview: false,
        cavity: None,
        curvature: None,
        surface_curve: None,
        curve_closed: false,
        dyn_topo: false,
        dyn_min_radius: None,
        export_mask: None,
        import_mask: None,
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
        ..Default::default()
    };

    // UV tab: hand editing, packing, UDIM tile 1002 and the edge pick tool, both themes.
    for theme_name in ["dark", "light"] {
        let path = dir.join(format!("uv-{theme_name}.png"));
        let opts = ScreenshotOptions {
            out: path.clone(),
            theme: theme_name.to_owned(),
            tab: Some("uv".to_owned()),
            unwrap: true,
            uv_island: Some(1),
            uv_snap: Some(0.05),
            uv_pack_margin: Some(3.0),
            uv_tile: Some(1002),
            uv_pick_edge: true,
            ..base.clone()
        };
        screenshot::run(&opts).expect("uv screenshot");
        let png = std::fs::read(&path).expect("uv screenshot written");
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        assert!(png.len() > 2000, "uv screenshot has content: {}", png.len());
    }

    // Export tab: offset-shell cage with margin, cone AO, EXR 32 and the bake result.
    let cage_dir = dir.join("bake-cage");
    for theme_name in ["dark", "light"] {
        let path = dir.join(format!("cage-{theme_name}.png"));
        let opts = ScreenshotOptions {
            out: path.clone(),
            theme: theme_name.to_owned(),
            tab: Some("export".to_owned()),
            unwrap: true,
            bake: Some(cage_dir.clone()),
            bake_space: "cage".to_owned(),
            bake_format: "exr32".to_owned(),
            bake_res: Some(64),
            cage_envelope: Some(0.08),
            cage_mode: Some("offset".to_owned()),
            bake_margin: Some(0.02),
            cage_rays: Some(6),
            cage_cone: Some(25.0),
            ao_cone: true,
            ao_samples: Some(24),
            ..base.clone()
        };
        screenshot::run(&opts).expect("cage offset screenshot");
        let png = std::fs::read(&path).expect("cage screenshot written");
        assert!(
            png.len() > 2000,
            "cage screenshot has content: {}",
            png.len()
        );
        assert!(cage_dir.join("normal.exr").exists());
        assert!(cage_dir.join("ao.exr").exists());
        assert!(cage_dir.join("curvature.exr").exists());
    }

    // Export tab: orbit turntable with per-frame GIF palettes and WebP, plus cone AO in UV mode.
    let uv_dir = dir.join("bake-uv");
    for theme_name in ["dark", "light"] {
        let path = dir.join(format!("orbit-{theme_name}.png"));
        let opts = ScreenshotOptions {
            out: path.clone(),
            theme: theme_name.to_owned(),
            tab: Some("export".to_owned()),
            unwrap: true,
            bake: Some(uv_dir.clone()),
            bake_space: "uv".to_owned(),
            bake_res: Some(64),
            bake_maps: Some("ao".to_owned()),
            ao_cone: true,
            ao_samples: Some(24),
            turntable: true,
            turntable_orbit: true,
            turntable_end: Some(240.0),
            turntable_elevation: Some(25.0),
            turntable_radius: Some(1.2),
            gif_per_frame: true,
            ..base.clone()
        };
        screenshot::run(&opts).expect("orbit screenshot");
        let png = std::fs::read(&path).expect("orbit screenshot written");
        assert!(
            png.len() > 2000,
            "orbit screenshot has content: {}",
            png.len()
        );
        assert!(uv_dir.join("ao.png").exists());
        assert!(uv_dir.join("turntable/turntable.gif").exists());
        assert!(uv_dir.join("turntable/turntable.webp").exists());
    }
    if !keep {
        let _ = std::fs::remove_dir_all(&dir);
    }
}
