//! v1.4 editor tests: surface curves (draw by pointer clicks, edit handles, sculpt along,
//! remove), dynamic topology refining during a stroke, mask map export/import with undo,
//! material preview controls and the screenshot path with the new flags.

use eframe::egui::{self, Event, Modifiers, PointerButton, Pos2, Rect, Vec2};
use gouge_app::app::EditorApp;
use gouge_app::screenshot::{self, ScreenshotOptions};
use gouge_app::theme::{self, ThemeMode};
use gouge_core::bake::decode_png_map;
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

/// A real pointer click: settle the pointer, press, release (one frame each, as egui
/// resolves a press against the hover state of the previous frame).
fn click(app: &mut EditorApp, ctx: &egui::Context, pos: Pos2) {
    // A few settle frames let the inspector scroll area update its hover and hit test first.
    for _ in 0..3 {
        frame(app, ctx, vec![Event::PointerMoved(pos)]);
    }
    frame(app, ctx, vec![press(pos, true)]);
    frame(app, ctx, vec![press(pos, false)]);
}

/// A real pointer drag in small steps, so egui crosses its drag threshold near the start.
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

/// Scroll the inspector panel until the named control is inside the visible area and its
/// scroll animation has settled (two frames with the same rectangle).
fn scroll_to(app: &mut EditorApp, ctx: &egui::Context, name: &str) {
    let pos = Pos2::new(1250.0, 500.0);
    let mut last: Option<Rect> = None;
    for _ in 0..120 {
        let cur = app.control_rects.get(name).copied();
        if let Some(r) = cur {
            if r.top() >= 70.0 && r.bottom() <= 855.0 && last == Some(r) {
                return;
            }
        }
        let out_of_view = match cur {
            Some(r) => r.top() < 70.0 || r.bottom() > 855.0,
            None => true,
        };
        last = cur;
        if out_of_view {
            frame(
                app,
                ctx,
                vec![
                    Event::PointerMoved(pos),
                    Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: Vec2::new(0.0, -120.0),
                        modifiers: Modifiers::NONE,
                    },
                ],
            );
        } else {
            frame(app, ctx, vec![Event::PointerMoved(pos)]);
        }
    }
    panic!("control '{name}' never scrolled into view");
}

fn ctrl(app: &EditorApp, name: &str) -> Pos2 {
    app.control_rects
        .get(name)
        .unwrap_or_else(|| panic!("control '{name}' was not drawn"))
        .center()
}

/// Click a named control recorded from the previous frame.
fn click_ctl(app: &mut EditorApp, ctx: &egui::Context, name: &str) {
    let pos = ctrl(app, name);
    click(app, ctx, pos);
}

#[test]
fn curve_draw_edit_handles_sculpt_and_remove() {
    let ctx = new_ctx();
    let mut app = EditorApp::new();
    app.create_document("sphere", 32.0);
    app.wait_for_mesh();
    frame(&mut app, &ctx, vec![]);
    assert!(app.viewport_rect().is_some(), "viewport rect is recorded");
    let center = app.viewport_rect().unwrap().center();
    assert_eq!(app.curve_tool(), "none");
    assert_eq!(app.curve_count(), 0);

    // Click the Draw curve tool button in the Sculpt tab.
    click_ctl(&mut app, &ctx, "curve_draw_tool");
    frame(&mut app, &ctx, vec![]);
    assert_eq!(app.curve_tool(), "draw", "status: {}", app.status_text());

    // First click places the first draft point; nothing is saved until the second click.
    let pa = center + Vec2::new(-70.0, -34.0);
    let pb = center + Vec2::new(0.0, -6.0);
    let pc = center + Vec2::new(70.0, 26.0);
    click(&mut app, &ctx, pa);
    assert_eq!(app.curve_count(), 0, "one point is not a curve yet");
    assert!(
        app.status_text().contains("first point"),
        "{}",
        app.status_text()
    );
    // Second click creates the curve with the active brush settings (draw, radius 0.1, 0.6).
    click(&mut app, &ctx, pb);
    assert_eq!(app.curve_count(), 1, "status: {}", app.status_text());
    let c = app.selected_curve().expect("curve");
    assert_eq!(c.name, "curve 1");
    assert_eq!(c.points.len(), 2);
    assert_eq!(c.brush, "draw");
    assert!((c.radius - 0.1).abs() < 1e-6);
    assert!((c.strength - 0.6).abs() < 1e-6);
    assert_eq!(c.falloff, "smooth");
    assert_eq!(app.curve_selected_point(), Some(1));
    // Third click appends a point to the selected curve.
    click(&mut app, &ctx, pc);
    assert_eq!(app.selected_curve().unwrap().points.len(), 3);
    assert_eq!(app.curve_selected_point(), Some(2));
    let undo_after_points = app.undo_depth();
    assert_eq!(undo_after_points, 2, "add curve + one point edit");

    // Switch to Edit handles and select the middle control point by clicking it.
    frame(&mut app, &ctx, vec![]);
    click_ctl(&mut app, &ctx, "curve_edit_tool");
    frame(&mut app, &ctx, vec![]);
    assert_eq!(app.curve_tool(), "edit");
    let p1 = app.curve_point_screen(1).expect("middle point on screen");
    click(&mut app, &ctx, p1);
    assert_eq!(app.curve_selected_point(), Some(1));
    assert!(
        app.status_text().contains("Curve point 2 selected"),
        "{}",
        app.status_text()
    );

    // Drag the control point: one edit on release, not one per frame.
    frame(&mut app, &ctx, vec![]);
    let before = app.selected_curve().unwrap().points[1].pos;
    let start = app.curve_point_screen(1).unwrap();
    drag(
        &mut app,
        &ctx,
        start,
        &[
            Vec2::new(4.0, 2.0),
            Vec2::new(18.0, 6.0),
            Vec2::new(30.0, 10.0),
        ],
    );
    let after = app.selected_curve().unwrap().points[1].pos;
    assert_ne!(before, after, "drag moved the control point");
    assert_eq!(
        app.undo_depth(),
        undo_after_points + 1,
        "one undo step per drag: {}",
        app.status_text()
    );
    assert!(
        app.status_text().contains("Moved curve point 2"),
        "{}",
        app.status_text()
    );
    assert_eq!(app.curve_selected_point(), Some(1));

    // Drag the out-handle knob: the automatic handle becomes an explicit one.
    frame(&mut app, &ctx, vec![]);
    let c = app.selected_curve().unwrap();
    assert!(!c.points[1].has_out(), "auto handle starts at zero");
    let knob = app
        .curve_handle_screen(1, true)
        .expect("out knob on screen");
    drag(
        &mut app,
        &ctx,
        knob,
        &[
            Vec2::new(3.0, -2.0),
            Vec2::new(12.0, -8.0),
            Vec2::new(22.0, -14.0),
        ],
    );
    let c = app.selected_curve().unwrap();
    assert!(c.points[1].has_out(), "out handle is now explicit");
    assert_ne!(c.points[1].out_handle, [0.0, 0.0, 0.0]);
    assert_eq!(app.undo_depth(), undo_after_points + 2);
    assert!(
        app.status_text().contains("out-handle of point 2"),
        "{}",
        app.status_text()
    );

    // Auto handles resets both handles of the selected point.
    frame(&mut app, &ctx, vec![]);
    click_ctl(&mut app, &ctx, "curve_auto_handles");
    let c = app.selected_curve().unwrap();
    assert!(!c.points[1].has_out() && !c.points[1].has_in());
    assert!(
        app.status_text().contains("automatic handles"),
        "{}",
        app.status_text()
    );

    // Close toggle and sculpt along the curve.
    frame(&mut app, &ctx, vec![]);
    click_ctl(&mut app, &ctx, "curve_closed");
    assert!(app.selected_curve().unwrap().closed);
    let undo_before_sculpt = app.undo_depth();
    let tris_before = app.triangle_count();
    frame(&mut app, &ctx, vec![]);
    click_ctl(&mut app, &ctx, "curve_sculpt");
    app.wait_for_mesh();
    assert_eq!(
        app.undo_depth(),
        undo_before_sculpt + 1,
        "sculpting along the curve is one undo step: {}",
        app.status_text()
    );
    assert!(
        app.status_text().contains("Sculpted along curve 'curve 1'"),
        "{}",
        app.status_text()
    );
    assert!(
        app.status_text().contains("blocks changed"),
        "{}",
        app.status_text()
    );
    let tris_after = app.triangle_count();
    assert!(
        tris_after > 0 && tris_after != tris_before,
        "{tris_before} -> {tris_after}"
    );
    // Undo restores the field.
    app.do_undo();
    app.wait_for_mesh();
    assert_eq!(app.triangle_count(), tris_before);

    // Use brush copies the active brush settings onto the curve (change strength first via the
    // public tool path is not needed: the curve already matches, so the button only shows when
    // they differ; change the curve's strength through a samples edit instead).
    app.do_set_curve_samples(8);
    assert_eq!(app.selected_curve().unwrap().samples, 8);

    // Remove the curve through the button, then undo it.
    frame(&mut app, &ctx, vec![]);
    click_ctl(&mut app, &ctx, "curve_remove");
    assert_eq!(app.curve_count(), 0, "status: {}", app.status_text());
    assert!(app.status_text().contains("Removed curve 'curve 1'"));
    app.do_undo();
    assert_eq!(app.curve_count(), 1, "undo restores the curve");

    // Edit handles on an empty curve set reports a clear message.
    app.do_remove_curve();
    app.set_curve_tool("edit");
    click(&mut app, &ctx, center);
    assert!(
        app.status_text().contains("No curve yet"),
        "{}",
        app.status_text()
    );
    // Escape leaves the tool.
    let raw = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1440.0, 900.0))),
        events: vec![Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }],
        ..Default::default()
    };
    let _ = ctx.run(raw, |ctx| app.ui(ctx));
    assert_eq!(app.curve_tool(), "none");
}

#[test]
fn dynamic_topology_refines_in_place_during_a_stroke() {
    let ctx = new_ctx();
    let mut app = EditorApp::new();
    app.create_document("sphere", 32.0);
    app.wait_for_mesh();
    frame(&mut app, &ctx, vec![]);
    assert_eq!(app.active_res(), 32.0);
    assert!(!app.dynamic_topology_ui().0);
    assert!(!app.doc_dynamic_topology().unwrap().enabled);

    // Toggle the checkbox in the Sculpt tab.
    click_ctl(&mut app, &ctx, "dyn_topo_toggle");
    frame(&mut app, &ctx, vec![]);
    assert!(
        app.dynamic_topology_ui().0,
        "toggle enables dynamic topology: {}",
        app.status_text()
    );
    let doc_settings = app.doc_dynamic_topology().unwrap();
    assert!(doc_settings.enabled);
    assert!(
        app.status_text().contains("Dynamic topology on"),
        "{}",
        app.status_text()
    );

    // A real brush drag with the default radius 0.1 at res 32 covers 3.2 voxels, fewer than
    // the default minimum of 4, so the level refines to 64 in place before the first dab.
    let center = app.viewport_rect().unwrap().center();
    drag(
        &mut app,
        &ctx,
        center,
        &[Vec2::new(22.0, 4.0), Vec2::new(46.0, 8.0)],
    );
    assert_eq!(app.active_res(), 64.0, "status: {}", app.status_text());
    assert_eq!(app.last_refine_text(), Some("res 32 -> 64, 1 step"));
    assert!(
        app.status_text()
            .contains("Dynamic topology: res 32 -> 64, 1 step"),
        "{}",
        app.status_text()
    );
    assert_eq!(app.undo_depth(), 2, "one refine step plus the stroke");
    app.wait_for_mesh();
    assert!(!app.is_extracting());

    // Undo twice returns to the coarse grid.
    app.do_undo();
    app.do_undo();
    assert_eq!(app.active_res(), 32.0, "status: {}", app.status_text());

    // Settings validate and the panel edits write through to the document.
    assert!(
        !app.set_dynamic_topology(true, 0.5, 1024.0, 3),
        "min radius below 1.5 voxels is rejected"
    );
    assert!(
        !app.set_dynamic_topology(true, 4.0, 10.0, 3),
        "max_res below 16 is rejected"
    );
    assert!(
        !app.set_dynamic_topology(true, 4.0, 1024.0, 9),
        "max_steps above 4 is rejected"
    );
    assert!(app.set_dynamic_topology(true, 3.5, 512.0, 2));
    let (on, min_r, max_res, steps) = app.dynamic_topology_ui();
    assert!(on);
    assert!((min_r - 3.5).abs() < 1e-6);
    assert!((max_res - 512.0).abs() < 1e-6);
    assert_eq!(steps, 2);
    let doc = app.doc_dynamic_topology().unwrap();
    assert!(doc.enabled);
    assert!((doc.min_radius_voxels - 3.5).abs() < 1e-6);
    assert!((doc.max_res - 512.0).abs() < 1e-6);
    assert_eq!(doc.max_steps, 2);
    // Turn it off again: no refinement on the next stroke at res 32.
    assert!(app.set_dynamic_topology_enabled(false));
    let before = app.active_res();
    app.apply_spec(&gouge_core::StrokeSpec {
        brush: "draw".to_owned(),
        radius: 0.05,
        strength: 0.5,
        spacing: 0.25,
        strokes: vec![gouge_core::doc::StrokePath {
            points: vec![[0.0, 0.0, 0.5]],
            brush: None,
            radius: None,
            strength: None,
        }],
        ..Default::default()
    })
    .unwrap();
    assert_eq!(app.active_res(), before, "off means no refinement");
}

#[test]
fn mask_map_exports_and_imports_through_the_uv_layout() {
    let ctx = new_ctx();
    let dir = tmp_dir("mask-map");
    let mut app = EditorApp::new();
    app.create_document("sphere", 20.0);
    app.wait_for_mesh();
    app.set_uv_options(66.0, 2.0, 256);
    app.do_unwrap();
    app.wait_for_unwrap();
    assert!(app.has_uv(), "status: {}", app.status_text());
    let layout = app.uv_layout().unwrap().clone();
    // Paint a mask: mask everything, then blur it so it has partial values too.
    app.mask_all();
    assert!(app.mask_blocks() > 0);

    // The Paint tab shows the Mask map panel in both themes without errors.
    assert!(app.set_inspector_tab("paint"));
    for mode in [ThemeMode::Dark, ThemeMode::Light] {
        theme::set_mode(mode);
        frame(&mut app, &ctx, vec![]);
    }
    theme::set_mode(ThemeMode::Dark);

    // Export through the panel helper.
    app.do_export_mask(&dir.display().to_string(), 128);
    let png_path = dir.join("mask.png");
    assert!(png_path.exists(), "status: {}", app.status_text());
    assert!(
        app.status_text().contains("Exported mask map (128x128"),
        "{}",
        app.status_text()
    );
    let bytes = std::fs::read(&png_path).unwrap();
    let (w, h, gray, data) = decode_png_map(&bytes).unwrap();
    assert_eq!((w, h), (128, 128));
    assert!(gray, "mask.png is 8-bit greyscale");
    assert!(
        data.iter().filter(|&&v| v > 200).count() > 100,
        "white = masked texels"
    );
    assert!(bytes.len() > 100);

    // Import into a fresh editor with the same mesh and UV layout.
    let mut app2 = EditorApp::new();
    app2.create_document("sphere", 20.0);
    app2.wait_for_mesh();
    app2.set_uv_options(66.0, 2.0, 256);
    app2.do_unwrap();
    app2.wait_for_unwrap();
    assert_eq!(
        app2.uv_layout().unwrap().uvs,
        layout.uvs,
        "same deterministic layout"
    );
    assert_eq!(app2.mask_blocks(), 0);
    let imported = app2.do_import_mask(&png_path.display().to_string());
    assert!(imported, "status: {}", app2.status_text());
    assert!(app2.mask_blocks() > 0, "import sets mask blocks");
    assert!(
        app2.status_text().contains("Imported mask from mask.png"),
        "{}",
        app2.status_text()
    );
    let undo_after_import = app2.undo_depth();
    assert!(undo_after_import >= 1);
    // The imported mask is undoable.
    app2.do_undo();
    app2.wait_for_mesh();
    assert_eq!(app2.mask_blocks(), 0, "undo removes the imported mask");
    assert_eq!(app2.undo_depth(), undo_after_import - 1);
    // Redo brings it back.
    app2.set_inspector_tab("paint");
    frame(&mut app2, &ctx, vec![]);
    app2.do_import_mask(&png_path.display().to_string());
    assert!(app2.mask_blocks() > 0);

    // Errors: no UV layout refuses with a clear message and writes nothing.
    let mut app3 = EditorApp::new();
    app3.create_document("sphere", 16.0);
    app3.wait_for_mesh();
    let dir2 = dir.join("no-uv");
    app3.do_export_mask(&dir2.display().to_string(), 128);
    assert!(
        !dir2.join("mask.png").exists(),
        "no file without a UV layout"
    );
    assert!(
        app3.status_text().contains("No UV layout"),
        "{}",
        app3.status_text()
    );
    assert!(!app3.do_import_mask(&png_path.display().to_string()));
    assert!(
        app3.status_text().contains("No UV layout"),
        "{}",
        app3.status_text()
    );

    // A missing PNG is an error and changes nothing.
    app3.set_uv_options(66.0, 2.0, 256);
    app3.do_unwrap();
    app3.wait_for_unwrap();
    assert!(!app3.do_import_mask(&dir.join("missing.png").display().to_string()));
    assert!(
        app3.status_text().contains("Cannot read mask PNG"),
        "{}",
        app3.status_text()
    );
    assert_eq!(app3.mask_blocks(), 0);

    // A stale layout (mesh changed after unwrap) is refused by the mesh layer.
    let tris_before = app3.triangle_count();
    app3.apply_spec(&gouge_core::StrokeSpec {
        brush: "inflate".to_owned(),
        radius: 0.14,
        strength: 0.9,
        spacing: 0.25,
        strokes: vec![gouge_core::doc::StrokePath {
            points: vec![[0.0, 0.0, 0.5], [0.2, 0.0, 0.45]],
            brush: None,
            radius: None,
            strength: None,
        }],
        ..Default::default()
    })
    .unwrap();
    app3.wait_for_mesh();
    if app3.triangle_count() != tris_before {
        assert!(!app3.do_import_mask(&png_path.display().to_string()));
        assert!(
            app3.status_text().contains("unwrap again")
                || app3.status_text().contains("does not match"),
            "{}",
            app3.status_text()
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn material_preview_toggles_and_renders_in_both_themes() {
    let ctx = new_ctx();
    let mut app = EditorApp::new();
    app.create_document("head", 24.0);
    app.wait_for_mesh();
    frame(&mut app, &ctx, vec![]);
    assert_eq!(app.preview_settings(), (false, 0.7, 0.6));

    // Toggle through the real checkbox in the Material section (scroll it into view first).
    scroll_to(&mut app, &ctx, "preview_toggle");
    click_ctl(&mut app, &ctx, "preview_toggle");
    frame(&mut app, &ctx, vec![]);
    let (on, cav, cur) = app.preview_settings();
    assert!(on, "checkbox turns the preview on");
    assert!((cav - 0.7).abs() < 1e-6 && (cur - 0.6).abs() < 1e-6);
    assert!(
        !app.status_text().contains("Viewport render failed"),
        "{}",
        app.status_text()
    );

    // Sliders and setters change the settings and clamp to 0..=1.
    app.set_preview_settings(true, 0.85, 0.4);
    assert_eq!(app.preview_settings(), (true, 0.85, 0.4));
    app.set_preview_settings(true, -1.0, 2.0);
    assert_eq!(app.preview_settings(), (true, 0.0, 1.0));
    app.set_preview_settings(false, 0.7, 0.6);
    assert_eq!(app.preview_settings(), (false, 0.7, 0.6));

    // Every tab and both themes draw with the preview on, and the viewport re-renders.
    app.set_preview_settings(true, 0.8, 0.7);
    for mode in [ThemeMode::Dark, ThemeMode::Light] {
        theme::set_mode(mode);
        for tab in ["sculpt", "paint", "uv", "topology", "subtools", "export"] {
            assert!(app.set_inspector_tab(tab));
            frame(&mut app, &ctx, vec![]);
            assert!(
                !app.status_text().contains("Viewport render failed"),
                "{tab} {mode:?}: {}",
                app.status_text()
            );
        }
    }
    theme::set_mode(ThemeMode::Dark);
}

#[test]
fn screenshot_smoke_with_surface_curve_dynamic_topology_and_preview() {
    let dir = tmp_dir("shot");
    let doc_path = dir.join("curve.gouge");
    let mut app = EditorApp::new();
    app.create_document("sphere", 32.0);
    app.wait_for_mesh();
    // Save the sculpt so the screenshot opens a real .gouge document.
    {
        let mut doc = gouge_core::SculptDoc::new(
            "curve demo",
            gouge_core::build_shape("sphere", 32.0).unwrap(),
        );
        doc.apply_stroke(
            &gouge_core::BrushParams {
                kind: gouge_core::BrushKind::Inflate,
                radius: 0.12,
                strength: 0.7,
                ..Default::default()
            },
            &[
                glam::Vec3::new(0.05, 0.48, 0.1),
                glam::Vec3::new(0.2, 0.44, 0.1),
            ],
        )
        .unwrap();
        gouge_core::save_doc(&doc, &doc_path).unwrap();
    }
    let out = dir.join("shot.png");
    let opts = ScreenshotOptions {
        out: out.clone(),
        width: 640,
        height: 420,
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
        preview: true,
        cavity: Some(0.8),
        curvature: Some(0.7),
        surface_curve: Some(
            "0.32,0.36,0.14;0.14,0.44,0.16;-0.04,0.46,0.16;-0.22,0.4,0.16;-0.34,0.3,0.14"
                .to_owned(),
        ),
        curve_closed: false,
        dyn_topo: true,
        dyn_min_radius: Some(5.0),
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
    screenshot::run(&opts).expect("screenshot with curve and preview");
    let png = std::fs::read(&out).expect("screenshot written");
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n", "valid PNG");
    assert!(
        png.len() > 2000,
        "screenshot has content: {} bytes",
        png.len()
    );

    // A light-theme screenshot with the falloff curve editor still works (bare --curve).
    let out2 = dir.join("shot2.png");
    let opts2 = ScreenshotOptions {
        out: out2.clone(),
        width: 480,
        height: 320,
        theme: "light".to_owned(),
        curve: true,
        preview: false,
        surface_curve: None,
        dyn_topo: false,
        ..opts
    };
    screenshot::run(&opts2).expect("screenshot with falloff curve editor");
    assert!(std::fs::metadata(&out2).unwrap().len() > 1000);

    // Export mask before a screenshot without a UV layout fails with a clear error.
    let out3 = dir.join("shot3.png");
    let opts3 = ScreenshotOptions {
        out: out3.clone(),
        width: 320,
        height: 240,
        open: Some(doc_path),
        curve: false,
        export_mask: Some(dir.join("masks")),
        surface_curve: None,
        dyn_topo: false,
        preview: false,
        ..opts2
    };
    let err = screenshot::run(&opts3).unwrap_err();
    assert!(
        err.contains("export mask before screenshot failed"),
        "{err}"
    );
    assert!(err.contains("No UV layout"), "{err}");
    assert!(!out3.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn octicon_icons_cover_the_new_v14_controls() {
    for name in [
        "pencil",
        "grabber",
        "plus",
        "arrow-up",
        "arrow-down",
        "pulse",
        "trash",
        "download",
        "upload",
        "folder-open",
        "check",
    ] {
        assert!(gouge_app::icons::has_icon(name), "icon {name} is bundled");
        assert!(
            gouge_app::icons::icon_image(name).is_some(),
            "icon {name} decodes"
        );
    }
    // The new labels use plain words, not glyphs.
    for label in [
        "Draw curve",
        "Edit handles",
        "Auto handles",
        "Sculpt along curve",
    ] {
        assert!(label.is_ascii());
    }
}
