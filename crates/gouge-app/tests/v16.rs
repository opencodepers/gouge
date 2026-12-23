//! v1.6 editor tests: clip-curve mode controls in the Sculpt tab, shell copy and thickness
//! rays/cone controls in the Shell tab (all above the fold at 900 px), real pointer clicks and
//! screenshots of the new panels in both themes.

use eframe::egui::{self, Event, Modifiers, PointerButton, Pos2, Rect, Vec2};
use gouge_app::app::EditorApp;
use gouge_app::screenshot::{self, ScreenshotOptions};
use gouge_app::theme::{self, ThemeMode};
use gouge_core::BrushKind;
use std::path::PathBuf;

fn tmp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("gouge-app-v16-{tag}-{}", std::process::id()));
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

fn drag(app: &mut EditorApp, ctx: &egui::Context, from: Pos2, steps: &[Vec2]) {
    for _ in 0..3 {
        frame(app, ctx, vec![Event::PointerMoved(from)]);
    }
    frame(app, ctx, vec![press(from, true)]);
    let mut p = from;
    for d in steps {
        p += *d;
        frame(app, ctx, vec![Event::PointerMoved(p)]);
    }
    frame(app, ctx, vec![press(p, false)]);
    frame(app, ctx, vec![Event::PointerMoved(p)]);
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
fn v16_clip_curve_mode_controls_and_stroke() {
    let ctx = new_ctx();
    let mut app = EditorApp::new();
    app.create_document("sphere", 32.0);
    app.wait_for_mesh();
    frame(&mut app, &ctx, vec![]);
    assert!(app.set_inspector_tab("sculpt"));
    app.set_brush_kind(BrushKind::ClipCurve);
    frame(&mut app, &ctx, vec![]);

    assert_visible(&app, &["clip_mode_plane", "clip_mode_stroke"]);
    assert_eq!(app.clip_mode().name(), "plane");

    // Click through the modes with real pointer clicks.
    click_ctl(&mut app, &ctx, "clip_mode_stroke");
    frame(&mut app, &ctx, vec![]);
    assert_eq!(app.clip_mode().name(), "stroke");
    click_ctl(&mut app, &ctx, "clip_mode_plane");
    frame(&mut app, &ctx, vec![]);
    assert_eq!(app.clip_mode().name(), "plane");
    click_ctl(&mut app, &ctx, "clip_mode_stroke");
    frame(&mut app, &ctx, vec![]);
    assert_eq!(app.clip_mode().name(), "stroke");

    // A stroke in the viewport with the stroke clip mode adds one undo step.
    let vp = app.viewport_rect().expect("viewport rect");
    let center = vp.center();
    let from = Pos2::new(center.x - vp.width() * 0.05, center.y - vp.height() * 0.02);
    let steps_v: Vec<Vec2> = (0..6)
        .map(|i| {
            let t = i as f32 / 6.0;
            Vec2::new(vp.width() * 0.10 / 6.0, vp.height() * 0.10 * (t - 0.3))
        })
        .collect();
    let steps = app.undo_depth();
    drag(&mut app, &ctx, from, &steps_v);
    app.wait_for_mesh();
    frame(&mut app, &ctx, vec![]);
    assert!(
        app.undo_depth() > steps,
        "clip stroke adds an undo step (status: {})",
        app.status_text()
    );
    assert_eq!(app.brush_kind(), BrushKind::ClipCurve);
    assert_eq!(app.clip_mode().name(), "stroke");
    app.do_undo();
    app.wait_for_mesh();
    assert_eq!(app.undo_depth(), steps);

    // Both themes draw the Sculpt tab with the clip controls.
    for mode in [ThemeMode::Dark, ThemeMode::Light] {
        theme::set_mode(mode);
        frame(&mut app, &ctx, vec![]);
        assert_visible(&app, &["clip_mode_plane", "clip_mode_stroke"]);
    }
    theme::set_mode(ThemeMode::Dark);
    frame(&mut app, &ctx, vec![]);
}

#[test]
fn v16_shell_tab_copy_rays_and_cone_above_fold() {
    let ctx = new_ctx();
    let mut app = EditorApp::new();
    app.create_document("sphere", 32.0);
    app.wait_for_mesh();
    app.mask_all();
    app.wait_for_mesh();
    frame(&mut app, &ctx, vec![]);
    assert!(app.set_inspector_tab("shell"));
    frame(&mut app, &ctx, vec![]);

    let all = [
        "shell_source_mask",
        "shell_source_paint",
        "shell_source_any",
        "shell_copy",
        "shell_extract",
        "thin_rays",
        "thin_cone",
        "thin_mark",
        "thin_check",
    ];
    assert_visible(&app, &all);
    assert!(app.shell_copy_enabled(), "copy defaults to on");

    // Toggle the copy control off and on with real clicks.
    click_ctl(&mut app, &ctx, "shell_copy");
    frame(&mut app, &ctx, vec![]);
    assert!(!app.shell_copy_enabled());
    click_ctl(&mut app, &ctx, "shell_copy");
    frame(&mut app, &ctx, vec![]);
    assert!(app.shell_copy_enabled());

    // Extract with copy: the shell carries the mask and the status names the copies.
    click_ctl(&mut app, &ctx, "shell_extract");
    app.wait_for_mesh();
    frame(&mut app, &ctx, vec![]);
    assert_eq!(app.subtool_count(), 2, "status: {}", app.status_text());
    let result = app.shell_result().unwrap_or("").to_owned();
    assert!(result.contains("Copied"), "{result}");
    assert!(result.contains("mask"), "{result}");

    // Thickness check with the new ray controls.
    app.set_thin_options(0.3, 1.0, false).unwrap();
    frame(&mut app, &ctx, vec![]);
    click_ctl(&mut app, &ctx, "thin_check");
    frame(&mut app, &ctx, vec![]);
    let report = app.thickness_report().cloned().expect("thickness report");
    assert_eq!(report.rays, 5);
    assert_eq!(report.cone_deg, 30.0);
    assert!(report.thin_cells > 0, "{report:?}");
    assert!(
        app.status_text().contains("5 rays"),
        "{}",
        app.status_text()
    );

    app.set_thin_ray_options(7, 45.0).unwrap();
    assert_eq!(app.thin_ray_options(), (7, 45.0));
    assert!(app.set_thin_ray_options(0, 30.0).is_err());
    assert!(app.set_thin_ray_options(5, 70.0).is_err());
    frame(&mut app, &ctx, vec![]);
    click_ctl(&mut app, &ctx, "thin_check");
    frame(&mut app, &ctx, vec![]);
    let report = app.thickness_report().cloned().unwrap();
    assert_eq!(report.rays, 7);
    assert_eq!(report.cone_deg, 45.0);
    assert!(
        app.status_text().contains("7 rays"),
        "{}",
        app.status_text()
    );
    assert_visible(&app, &all);

    // Both themes draw the Shell tab with the new controls.
    for mode in [ThemeMode::Dark, ThemeMode::Light] {
        theme::set_mode(mode);
        frame(&mut app, &ctx, vec![]);
        assert_visible(&app, &all);
    }
    theme::set_mode(ThemeMode::Dark);
    frame(&mut app, &ctx, vec![]);
}

#[test]
fn v16_screenshot_new_panels_both_themes() {
    let dir = tmp_dir("shots");
    let doc_path = dir.join("base.gouge");
    {
        let mut doc =
            gouge_core::SculptDoc::new("v16", gouge_core::build_shape("sphere", 40.0).unwrap());
        let cells: Vec<([i32; 3], u8)> = doc
            .volume
            .active_coords()
            .into_iter()
            .flat_map(|b| {
                let mut out = Vec::new();
                let base = [b[0] * 8, b[1] * 8, b[2] * 8];
                for lx in 0..8 {
                    for ly in 0..8 {
                        for lz in 0..8 {
                            let p = [base[0] + lx, base[1] + ly, base[2] + lz];
                            if doc.volume.sample_grid_f(p).abs() <= 3.0 && p[1] > 0 {
                                out.push((p, 255u8));
                            }
                        }
                    }
                }
                out
            })
            .collect();
        assert!(cells.len() > 100);
        doc.paint_mask_cells(&cells).unwrap();
        gouge_core::save_doc(&doc, &doc_path).unwrap();
    }
    let out = dir.join("probe.png");
    let base = ScreenshotOptions {
        out: out.clone(),
        width: 1440,
        height: 900,
        open: Some(doc_path.clone()),
        demo: None,
        social_card: false,
        view: Some("clay".to_owned()),
        tab: Some("sculpt".to_owned()),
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

    // Sculpt tab with the clip-curve brush and its Cut row, both themes.
    for theme_name in ["dark", "light"] {
        let path = dir.join(format!("clip-{theme_name}.png"));
        let opts = ScreenshotOptions {
            out: path.clone(),
            theme: theme_name.to_owned(),
            tab: Some("sculpt".to_owned()),
            brush: Some("clip-curve".to_owned()),
            clip_mode: Some("stroke".to_owned()),
            ..base.clone()
        };
        screenshot::run(&opts).expect("clip screenshot");
        let png = std::fs::read(&path).expect("clip screenshot written");
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        assert!(
            png.len() > 2000,
            "clip screenshot has content: {}",
            png.len()
        );
    }

    // Shell tab with copy, rays and cone plus the thickness report, both themes.
    for theme_name in ["dark", "light"] {
        let path = dir.join(format!("shell-{theme_name}.png"));
        let opts = ScreenshotOptions {
            out: path.clone(),
            theme: theme_name.to_owned(),
            tab: Some("shell".to_owned()),
            shell: Some("0.05,1,mask".to_owned()),
            thickness_check: true,
            thin_min: Some(0.3),
            mark_thin: true,
            rays: Some(7),
            cone_deg: Some(45.0),
            ..base.clone()
        };
        screenshot::run(&opts).expect("shell screenshot");
        let png = std::fs::read(&path).expect("shell screenshot written");
        assert!(
            png.len() > 2000,
            "shell screenshot has content: {}",
            png.len()
        );
    }

    // Deform tab with deformers baked (higher levels kept), both themes.
    for theme_name in ["dark", "light"] {
        let path = dir.join(format!("deform-{theme_name}.png"));
        let opts = ScreenshotOptions {
            out: path.clone(),
            theme: theme_name.to_owned(),
            tab: Some("deform".to_owned()),
            deform: vec!["taper:y:0.4".to_owned()],
            ..base.clone()
        };
        screenshot::run(&opts).expect("deform screenshot");
        let png = std::fs::read(&path).expect("deform screenshot written");
        assert!(
            png.len() > 2000,
            "deform screenshot has content: {}",
            png.len()
        );
    }

    // Bad clip mode fails with a clear error and writes nothing.
    let bad = dir.join("bad.png");
    let opts = ScreenshotOptions {
        out: bad.clone(),
        clip_mode: Some("diagonal".to_owned()),
        brush: Some("clip-curve".to_owned()),
        ..base
    };
    let err = screenshot::run(&opts).unwrap_err();
    assert!(err.contains("unknown clip mode 'diagonal'"), "{err}");
    assert!(!bad.exists());
    let _ = std::fs::remove_dir_all(&dir);
}
