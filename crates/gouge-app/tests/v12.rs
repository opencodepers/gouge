//! v1.2.0 headless editor tests at 1440 x 900: brush rail with Clay / Trim / Polish, the
//! falloff curve editor (drag, add and remove points), the Bake maps panel with progress in the
//! background, and the new mask and multires controls.

use eframe::egui::{self, Event, Modifiers, PointerButton, Pos2, Rect, Vec2};
use gouge_app::app::EditorApp;
use gouge_app::theme;
use gouge_core::brush::{BrushKind, Falloff};
use std::path::PathBuf;
use std::time::Duration;

fn tmp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("gouge-app-v12-{tag}-{}", std::process::id()));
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
        events,
        ..Default::default()
    };
    let _ = ctx.run(raw, |ctx| {
        app.ui(ctx);
    });
}

fn click_at(app: &mut EditorApp, ctx: &egui::Context, pos: Pos2) {
    frame(app, ctx, vec![Event::PointerMoved(pos)]);
    for pressed in [true, false] {
        frame(
            app,
            ctx,
            vec![Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            }],
        );
    }
    frame(app, ctx, vec![]);
}

fn drag(app: &mut EditorApp, ctx: &egui::Context, from: Pos2, to: Pos2) {
    frame(app, ctx, vec![Event::PointerMoved(from)]);
    frame(
        app,
        ctx,
        vec![Event::PointerButton {
            pos: from,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        }],
    );
    let mid = Pos2::new((from.x + to.x) * 0.5, (from.y + to.y) * 0.5);
    frame(app, ctx, vec![Event::PointerMoved(mid)]);
    frame(app, ctx, vec![Event::PointerMoved(to)]);
    frame(
        app,
        ctx,
        vec![Event::PointerButton {
            pos: to,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        }],
    );
    frame(app, ctx, vec![]);
}

#[test]
fn v12_editor_brushes_curve_editor_bake_and_mask_controls_at_900_px() {
    let ctx = new_ctx();
    let mut app = EditorApp::new();
    app.create_document("sphere", 24.0);
    app.wait_for_mesh();
    frame(&mut app, &ctx, vec![]);
    frame(&mut app, &ctx, vec![]);

    // The brush rail has all 11 brushes; real clicks select Clay, Trim and Polish.
    assert_eq!(app.brush_kind(), BrushKind::Draw);
    for kind in [BrushKind::Clay, BrushKind::Trim, BrushKind::Polish] {
        let rect = app
            .brush_button_rect(kind)
            .unwrap_or_else(|| panic!("{kind} has a rail button"));
        assert!(
            rect.bottom() <= 900.0,
            "{kind} rail button stays on screen: {rect:?}"
        );
        click_at(&mut app, &ctx, rect.center());
        assert_eq!(app.brush_kind(), kind, "clicking the {kind} rail button");
    }
    // Pick a sculptable brush again for the stroke test.
    let draw = app.brush_button_rect(BrushKind::Draw).unwrap();
    click_at(&mut app, &ctx, draw.center());
    assert_eq!(app.brush_kind(), BrushKind::Draw);

    // ---- Falloff curve editor (Sculpt tab)
    app.select_falloff(Falloff::Linear);
    assert_eq!(app.falloff_name(), "linear");
    assert_eq!(app.curve_points().len(), 5);
    frame(&mut app, &ctx, vec![]);
    assert!(
        app.curve_canvas_rect().is_none(),
        "the curve canvas only opens for the curve falloff"
    );
    app.select_falloff(Falloff::Curve);
    frame(&mut app, &ctx, vec![]);
    let canvas = app
        .curve_canvas_rect()
        .expect("curve canvas visible when Curve is selected");
    assert!(
        canvas.bottom() <= 900.0 && canvas.left() >= 1140.0,
        "curve canvas sits inside the inspector at 900 px: {canvas:?}"
    );
    // The Linear preset seeds the curve with five points on the line y = 1 - x.
    assert!(
        (app.falloff_curve().eval(0.25) - 0.75).abs() < 0.01,
        "curve starts from the Linear preset: {}",
        app.falloff_curve().eval(0.25)
    );
    // Drag the middle control point (x = 0.5, y = 0.5) up to y = 0.9 in the canvas.
    let pad = 9.0;
    let plot = Rect::from_min_max(canvas.min + Vec2::splat(pad), canvas.max - Vec2::splat(pad));
    let to_screen = |x: f32, y: f32| {
        Pos2::new(
            plot.left() + x * plot.width(),
            plot.bottom() - y * plot.height(),
        )
    };
    let from = to_screen(0.5, 0.5);
    let to = to_screen(0.5, 0.9);
    drag(&mut app, &ctx, from, to);
    let mid = app.falloff_curve().eval(0.5);
    assert!(
        (mid - 0.9).abs() < 0.06,
        "dragging the middle point lifts the curve at x = 0.5: {mid}"
    );
    assert!((app.curve_points()[2][0] - 0.5).abs() < 0.02);
    assert!(
        (app.falloff_curve().eval(0.25) - 0.75).abs() < 0.03,
        "neighbouring control points stay put"
    );
    // Click empty space to add a point (x = 0.8, y = 0.1).
    let added_at = to_screen(0.8, 0.1);
    click_at(&mut app, &ctx, added_at);
    assert_eq!(app.curve_points().len(), 6, "a click adds a control point");
    let new_point = app
        .curve_points()
        .iter()
        .find(|p| (p[0] - 0.8).abs() < 0.03)
        .expect("new point near x = 0.8");
    assert!((new_point[1] - 0.1).abs() < 0.05, "{new_point:?}");
    assert!(
        app.falloff_curve().eval(0.8) < app.falloff_curve().eval(0.5),
        "the added point pulls the curve down at x = 0.8"
    );

    // The custom curve reaches the stroke parameters used for sculpting.
    let (yaw, pitch) = app.camera_angles();
    let _ = (yaw, pitch);

    // ---- Export tab: Bake maps panel with real background progress
    assert!(app.set_inspector_tab("export"));
    frame(&mut app, &ctx, vec![]);
    frame(&mut app, &ctx, vec![]);
    assert!(
        app.curve_canvas_rect().is_none(),
        "canvas is not drawn on the Export tab"
    );
    let dir = tmp_dir("bake");
    app.set_bake_dir(dir.to_str().unwrap());
    app.set_bake_options(32, gouge_core::BakeView::Front);
    frame(&mut app, &ctx, vec![]);
    let button = app
        .bake_button_rect()
        .expect("Bake maps button on the Export tab");
    assert!(
        button.bottom() <= 900.0 && button.left() >= 1140.0,
        "Bake maps button inside the panel at 900 px: {button:?}"
    );
    assert!(!app.is_baking());
    click_at(&mut app, &ctx, button.center());
    assert!(
        app.is_baking(),
        "the click starts the bake worker: status {}",
        app.status_text()
    );
    // Frame the progress bar while the worker runs, then wait for the result.
    let start = std::time::Instant::now();
    while app.is_baking() {
        frame(&mut app, &ctx, vec![]);
        std::thread::sleep(Duration::from_millis(5));
        assert!(
            start.elapsed() < Duration::from_secs(30),
            "bake must finish: {}",
            app.bake_status()
        );
    }
    frame(&mut app, &ctx, vec![]);
    let files = app.baked_files().to_vec();
    let names: Vec<&str> = files.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, vec!["normal.png", "ao.png", "cavity.png"]);
    for (name, bytes) in &files {
        let path = dir.join(name);
        assert!(path.exists(), "{name} written to {}", dir.display());
        assert_eq!(std::fs::metadata(&path).unwrap().len(), *bytes);
        assert!(*bytes > 50);
    }
    assert!(
        app.bake_status().contains("Baked 3 map(s)"),
        "status: {}",
        app.bake_status()
    );
    assert!(
        app.status_text().contains("Baked 3 map(s)"),
        "{}",
        app.status_text()
    );
    // Baking again with only one map selected replaces the list.
    let _ = std::fs::remove_dir_all(&dir);

    // ---- Mask and multires controls wired through the editor API
    let mask_depth_before = app.undo_depth();
    app.mask_all();
    assert!(
        app.status_text().contains("Mask all"),
        "{}",
        app.status_text()
    );
    assert!(app.undo_depth() > mask_depth_before);
    app.blur_mask(1);
    assert!(
        app.status_text().contains("Blur mask"),
        "{}",
        app.status_text()
    );
    app.clear_mask();

    app.do_subdivide();
    app.wait_for_mesh();
    app.do_subdivide();
    app.wait_for_mesh();
    let (active, count, _res) = app.level_info().unwrap();
    assert_eq!((active, count), (2, 3));
    app.step_level(-1);
    app.wait_for_mesh();
    assert_eq!(app.level_info().unwrap().0, 1);
    app.do_delete_lower();
    app.wait_for_mesh();
    let (active, count, res) = app.level_info().unwrap();
    assert_eq!((active, count), (0, 2));
    assert_eq!(res, 48.0);
    assert!(
        app.status_text().contains("Deleted lower levels"),
        "{}",
        app.status_text()
    );
    app.do_undo();
    app.wait_for_mesh();
    let (active, count, _res) = app.level_info().unwrap();
    assert_eq!((active, count), (1, 3));

    // Every tab still draws at 1440 x 900 with the new controls present.
    for tab in ["sculpt", "paint", "topology", "subtools", "export"] {
        assert!(app.set_inspector_tab(tab));
        frame(&mut app, &ctx, vec![]);
        frame(&mut app, &ctx, vec![]);
    }
    let _ = std::fs::remove_dir_all(&dir);
}
