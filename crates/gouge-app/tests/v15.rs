//! v1.5 editor tests: hard-surface brush shelf and viewport strokes, the Deform tab (deformer
//! add, edit, remove, bake through real pointer clicks at 900 px), the Shell tab (shell
//! extraction, thickness check, mark through real pointer clicks) and screenshots.

use eframe::egui::{self, Event, Modifiers, PointerButton, Pos2, Rect, Vec2};
use gouge_app::app::EditorApp;
use gouge_app::screenshot::{self, ScreenshotOptions};
use gouge_app::theme::{self, ThemeMode};
use gouge_core::deform::{DeformAxis, DeformerKind};
use gouge_core::BrushKind;
use std::path::PathBuf;

fn tmp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("gouge-app-v15-{tag}-{}", std::process::id()));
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

/// Nothing in the new panels sits under the top bar or below the 900 px fold.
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
fn v15_brush_shelf_lists_and_applies_hard_surface_brushes() {
    let ctx = new_ctx();
    let mut app = EditorApp::new();
    app.create_document("sphere", 40.0);
    app.wait_for_mesh();
    frame(&mut app, &ctx, vec![]);
    assert!(app.set_inspector_tab("sculpt"));
    frame(&mut app, &ctx, vec![]);

    let kinds = [
        BrushKind::HPolish,
        BrushKind::Planar,
        BrushKind::TrimOuter,
        BrushKind::TrimInner,
        BrushKind::ClipCurve,
        BrushKind::FlattenPlane,
    ];
    // Every new brush has a shelf button fully on screen at 900 px.
    for kind in kinds {
        let r = app
            .brush_button_rect(kind)
            .unwrap_or_else(|| panic!("brush shelf button for {} missing", kind.name()));
        assert!(
            r.top() >= 60.0 && r.bottom() <= 880.0 && r.right() <= 1440.0,
            "{} shelf button on screen: {r:?}",
            kind.name()
        );
    }

    let vp = app.viewport_rect().expect("viewport rect");
    let center = vp.center();
    for kind in kinds {
        // Pick the brush with a real click on the shelf.
        let r = app.brush_button_rect(kind).unwrap();
        click(&mut app, &ctx, r.center());
        assert_eq!(
            app.brush_kind(),
            kind,
            "shelf click selects {}",
            kind.name()
        );
        let steps = app.undo_depth();
        let from = if kind == BrushKind::ClipCurve {
            Pos2::new(center.x - vp.width() * 0.05, center.y - vp.height() * 0.02)
        } else {
            Pos2::new(center.x - vp.width() * 0.08, center.y - vp.height() * 0.05)
        };
        let steps_v: Vec<Vec2> = if kind == BrushKind::ClipCurve {
            (0..6)
                .map(|i| {
                    let t = i as f32 / 6.0;
                    Vec2::new(vp.width() * 0.10 / 6.0, vp.height() * 0.10 * (t - 0.3))
                })
                .collect()
        } else {
            let mut v = Vec::new();
            for i in 0..4 {
                v.push(Vec2::new(
                    vp.width() * 0.04,
                    if i == 0 { 0.0 } else { -2.0 },
                ));
            }
            v
        };
        drag(&mut app, &ctx, from, &steps_v);
        app.wait_for_mesh();
        frame(&mut app, &ctx, vec![]);
        assert!(
            app.undo_depth() > steps,
            "{} viewport drag must add an undo step (status: {})",
            kind.name(),
            app.status_text()
        );
        // Undo brings the document back one step; the brush stays selected.
        app.do_undo();
        app.wait_for_mesh();
        assert_eq!(app.brush_kind(), kind);
    }
}

#[test]
fn v15_deform_tab_mouse_controls_above_fold() {
    let ctx = new_ctx();
    let mut app = EditorApp::new();
    app.create_document("sphere", 32.0);
    app.wait_for_mesh();
    frame(&mut app, &ctx, vec![]);
    assert!(app.set_inspector_tab("deform"));
    frame(&mut app, &ctx, vec![]);

    let initial = [
        "deform_kind_bend",
        "deform_kind_twist",
        "deform_kind_taper",
        "deform_kind_squash",
        "deform_axis_x",
        "deform_axis_y",
        "deform_axis_z",
        "deform_add",
    ];
    assert_visible(&app, &initial);

    // Pick taper along x and add it with real clicks.
    frame(&mut app, &ctx, vec![]);
    click_ctl(&mut app, &ctx, "deform_kind_taper");
    frame(&mut app, &ctx, vec![]);
    click_ctl(&mut app, &ctx, "deform_axis_x");
    frame(&mut app, &ctx, vec![]);
    let steps = app.undo_depth();
    click_ctl(&mut app, &ctx, "deform_add");
    app.wait_for_mesh();
    frame(&mut app, &ctx, vec![]);
    let list = app.deformers();
    assert_eq!(list.len(), 1, "status: {}", app.status_text());
    assert_eq!(list[0].kind, DeformerKind::Taper);
    assert_eq!(list[0].axis, DeformAxis::X);
    assert_eq!(app.undo_depth(), steps + 1, "add is one undo step");

    // Row controls and bake/clear are above the fold too.
    let rows = [
        "deform_row_0",
        "deform_remove_0",
        "deform_bake",
        "deform_clear",
    ];
    assert_visible(&app, &rows);

    // Select the row, change kind to bend and update it.
    click_ctl(&mut app, &ctx, "deform_row_0");
    frame(&mut app, &ctx, vec![]);
    assert_eq!(app.selected_deformer(), Some(0));
    assert_visible(&app, &["deform_update", "deform_add"]);
    click_ctl(&mut app, &ctx, "deform_kind_bend");
    frame(&mut app, &ctx, vec![]);
    click_ctl(&mut app, &ctx, "deform_update");
    app.wait_for_mesh();
    frame(&mut app, &ctx, vec![]);
    assert_eq!(
        app.deformers()[0].kind,
        DeformerKind::Bend,
        "status: {}",
        app.status_text()
    );

    // Add a second deformer as a new row, then remove it with its row button.
    click_ctl(&mut app, &ctx, "deform_kind_squash");
    frame(&mut app, &ctx, vec![]);
    click_ctl(&mut app, &ctx, "deform_axis_z");
    frame(&mut app, &ctx, vec![]);
    click_ctl(&mut app, &ctx, "deform_add");
    app.wait_for_mesh();
    frame(&mut app, &ctx, vec![]);
    assert_eq!(app.deformers().len(), 2, "status: {}", app.status_text());
    assert_visible(&app, &["deform_row_1", "deform_remove_1"]);
    click_ctl(&mut app, &ctx, "deform_remove_1");
    app.wait_for_mesh();
    frame(&mut app, &ctx, vec![]);
    assert_eq!(app.deformers().len(), 1);

    // Undo restores the removed deformer; redo removes it again.
    app.do_undo();
    app.wait_for_mesh();
    assert_eq!(app.deformers().len(), 2);
    app.do_redo();
    app.wait_for_mesh();
    assert_eq!(app.deformers().len(), 1);

    // Bake writes the deformer into the level and clears the list; undo restores the list.
    frame(&mut app, &ctx, vec![]);
    click_ctl(&mut app, &ctx, "deform_bake");
    app.wait_for_mesh();
    frame(&mut app, &ctx, vec![]);
    assert!(app.deformers().is_empty(), "status: {}", app.status_text());
    assert!(
        app.status_text().contains("Baked 1 deformer"),
        "{}",
        app.status_text()
    );
    app.do_undo();
    app.wait_for_mesh();
    assert_eq!(app.deformers().len(), 1, "undo restores the deformer list");

    // Clear removes the last deformer with a click; undo puts it back.
    frame(&mut app, &ctx, vec![]);
    click_ctl(&mut app, &ctx, "deform_clear");
    app.wait_for_mesh();
    assert!(app.deformers().is_empty());
    app.do_undo();
    app.wait_for_mesh();
    assert_eq!(app.deformers().len(), 1);

    // Both themes draw the Deform tab (with a deformer row) without errors.
    for mode in [ThemeMode::Dark, ThemeMode::Light] {
        theme::set_mode(mode);
        frame(&mut app, &ctx, vec![]);
    }
    theme::set_mode(ThemeMode::Dark);
    frame(&mut app, &ctx, vec![]);
}

#[test]
fn v15_shell_tab_mouse_controls_above_fold() {
    let ctx = new_ctx();
    let mut app = EditorApp::new();
    app.create_document("sphere", 32.0);
    app.wait_for_mesh();
    app.mask_all();
    app.wait_for_mesh();
    frame(&mut app, &ctx, vec![]);
    assert!(app.set_inspector_tab("shell"));
    // Extract without copying attributes so the mask starts empty and Mark thin cells records
    // its own undo step (v1.6.0 copies masks by default).
    app.set_shell_copy(false);
    frame(&mut app, &ctx, vec![]);

    let all = [
        "shell_source_mask",
        "shell_source_paint",
        "shell_source_any",
        "shell_extract",
        "thin_mark",
        "thin_check",
    ];
    assert_visible(&app, &all);

    // Pick the mask source and extract a shell with a real click.
    click_ctl(&mut app, &ctx, "shell_source_mask");
    frame(&mut app, &ctx, vec![]);
    assert_eq!(app.subtool_count(), 1);
    click_ctl(&mut app, &ctx, "shell_extract");
    app.wait_for_mesh();
    frame(&mut app, &ctx, vec![]);
    assert_eq!(app.subtool_count(), 2, "status: {}", app.status_text());
    assert!(
        app.shell_result().unwrap_or("").contains("Shell subtool 1"),
        "status: {}",
        app.status_text()
    );

    // Set a thicker minimum and run the check: the 0.05 shell is thin everywhere.
    app.set_thin_options(0.3, 1.0, false).unwrap();
    frame(&mut app, &ctx, vec![]);
    click_ctl(&mut app, &ctx, "thin_check");
    frame(&mut app, &ctx, vec![]);
    let report = app.thickness_report().cloned().expect("thickness report");
    assert!(report.cells_checked > 20, "cells {}", report.cells_checked);
    assert!(report.thin_cells > 0, "thin cells {}", report.thin_cells);
    assert!(report.region_count >= 1);
    assert!(report.masked_cells == 0);

    // Toggle the mark control with a click, then check again: thin cells are masked.
    click_ctl(&mut app, &ctx, "thin_mark");
    frame(&mut app, &ctx, vec![]);
    assert!(app.mark_thin_enabled(), "thin_mark toggles on with a click");
    click_ctl(&mut app, &ctx, "thin_check");
    app.wait_for_mesh();
    frame(&mut app, &ctx, vec![]);
    let marked = app.thickness_report().cloned().unwrap();
    assert!(
        marked.masked_cells > 0,
        "mark paints thin cells: {marked:?}"
    );
    assert!(app.mask_blocks() > 0);

    // Undo removes the mask; undo again removes the shell subtool.
    app.do_undo();
    app.wait_for_mesh();
    assert_eq!(app.subtool_count(), 2);
    app.do_undo();
    app.wait_for_mesh();
    assert_eq!(app.subtool_count(), 1, "undo removes the shell subtool");

    // Both themes draw the Shell tab.
    for mode in [ThemeMode::Dark, ThemeMode::Light] {
        theme::set_mode(mode);
        frame(&mut app, &ctx, vec![]);
    }
    theme::set_mode(ThemeMode::Dark);
    frame(&mut app, &ctx, vec![]);
}

#[test]
fn v15_tabs_list_deform_and_shell() {
    let ctx = new_ctx();
    let mut app = EditorApp::new();
    app.create_document("sphere", 24.0);
    app.wait_for_mesh();
    frame(&mut app, &ctx, vec![]);
    for tab in [
        "sculpt", "paint", "uv", "topology", "deform", "shell", "subtools", "export",
    ] {
        assert!(app.set_inspector_tab(tab), "tab {tab}");
        frame(&mut app, &ctx, vec![]);
    }
    assert!(!app.set_inspector_tab("nonsense"));
}

#[test]
fn v15_screenshot_deform_shell_and_thickness() {
    let dir = tmp_dir("shots");
    // A sphere document with a mask on it so the shell path has a region.
    let doc_path = dir.join("base.gouge");
    {
        let mut doc =
            gouge_core::SculptDoc::new("v15", gouge_core::build_shape("sphere", 40.0).unwrap());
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
    let out = dir.join("deform.png");
    let base = ScreenshotOptions {
        out: out.clone(),
        width: 1440,
        height: 900,
        open: Some(doc_path.clone()),
        demo: None,
        social_card: false,
        view: Some("clay".to_owned()),
        tab: Some("deform".to_owned()),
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
        deform: vec!["bend:x:0.35".to_owned(), "twist:y:0.4".to_owned()],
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
    screenshot::run(&base).expect("deform screenshot");
    let png = std::fs::read(&out).expect("deform screenshot written");
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    assert!(
        png.len() > 2000,
        "deform screenshot has content: {}",
        png.len()
    );

    // Shell tab in light theme with shell extraction and the thickness check.
    let out2 = dir.join("shell.png");
    let opts2 = ScreenshotOptions {
        out: out2.clone(),
        tab: Some("shell".to_owned()),
        theme: "light".to_owned(),
        deform: Vec::new(),
        shell: Some("0.05,1,mask".to_owned()),
        thickness_check: true,
        thin_min: Some(0.3),
        mark_thin: true,
        ..base.clone()
    };
    screenshot::run(&opts2).expect("shell screenshot");
    let png2 = std::fs::read(&out2).expect("shell screenshot written");
    assert!(
        png2.len() > 2000,
        "shell screenshot has content: {}",
        png2.len()
    );

    // Bad specs fail with clear errors and write nothing.
    let out3 = dir.join("bad.png");
    let opts3 = ScreenshotOptions {
        out: out3.clone(),
        deform: vec!["warp:y:0.5".to_owned()],
        ..base
    };
    let err = screenshot::run(&opts3).unwrap_err();
    assert!(err.contains("unknown deformer kind 'warp'"), "{err}");
    assert!(!out3.exists());
    let _ = std::fs::remove_dir_all(&dir);
}
