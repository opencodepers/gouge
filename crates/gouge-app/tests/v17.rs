//! v1.7 editor tests: UV sets and painted seams, cage high-to-low bake with preview,
//! multi-scale and selective bakes, lasso and soft selection, turntable export and the
//! screenshots of every changed panel in both themes.

use eframe::egui::{self, Event, Modifiers, PointerButton, Pos2, Rect, Vec2};
use gouge_app::app::{BakeSpace, EditorApp};
use gouge_app::screenshot::{self, ScreenshotOptions};
use gouge_app::theme::{self, ThemeMode};
use gouge_core::bake::{decode_png_map, NormalSpace};
use gouge_core::select::SelectMode;
use gouge_core::{BakeFormat, SculptDoc};
use std::path::PathBuf;

fn tmp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("gouge-app-v17-{tag}-{}", std::process::id()));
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
fn v17_uv_sets_and_seams_above_fold() {
    let ctx = new_ctx();
    let mut app = EditorApp::new();
    app.create_document("sphere", 32.0);
    app.wait_for_mesh();
    frame(&mut app, &ctx, vec![]);
    assert!(app.set_inspector_tab("uv"));
    frame(&mut app, &ctx, vec![]);

    let controls = [
        "uv_set_new",
        "uv_set_prev",
        "uv_set_next",
        "uv_set_remove",
        "seam_paint_toggle",
        "seam_clear",
        "uv_unwrap",
        "uv_clear",
    ];
    assert_visible(&app, &controls);
    assert_eq!(app.uv_set_count(), 0);

    // Automatic unwrap creates set 0.
    click_ctl(&mut app, &ctx, "uv_unwrap");
    app.wait_for_unwrap();
    frame(&mut app, &ctx, vec![]);
    assert_eq!(app.uv_set_count(), 1, "status: {}", app.unwrap_status());
    assert_eq!(app.active_uv_set(), 0);
    let auto = app.uv_layout().cloned().expect("layout");
    assert!(
        app.unwrap_status().contains("Unwrapped"),
        "{}",
        app.unwrap_status()
    );

    // New set duplicates the active layout and makes it active; Prev/Next switch.
    click_ctl(&mut app, &ctx, "uv_set_new");
    frame(&mut app, &ctx, vec![]);
    assert_eq!(app.uv_set_count(), 2);
    assert_eq!(app.active_uv_set(), 1);
    click_ctl(&mut app, &ctx, "uv_set_prev");
    frame(&mut app, &ctx, vec![]);
    assert_eq!(app.active_uv_set(), 0);
    click_ctl(&mut app, &ctx, "uv_set_next");
    frame(&mut app, &ctx, vec![]);
    assert_eq!(app.active_uv_set(), 1);

    // Paint seams with a real viewport drag and check the undo step.
    click_ctl(&mut app, &ctx, "seam_paint_toggle");
    frame(&mut app, &ctx, vec![]);
    assert!(app.seam_tool_active(), "seam tool toggled on");
    let vp = app.viewport_rect().expect("viewport rect");
    let center = vp.center();
    let from = Pos2::new(center.x - vp.height() * 0.22, center.y + vp.height() * 0.02);
    let steps_v: Vec<Vec2> = (0..10)
        .map(|_| Vec2::new(vp.height() * 0.044, vp.height() * 0.01))
        .collect();
    let depth = app.undo_depth();
    drag(&mut app, &ctx, from, &steps_v);
    frame(&mut app, &ctx, vec![]);
    assert!(
        app.seam_count() > 0,
        "seams painted by the viewport drag (status: {})",
        app.status_text()
    );
    assert!(app.undo_depth() > depth, "seam paint is one undo step");

    // Unwrap again: painted seams cut the layout, so the UVs change.
    click_ctl(&mut app, &ctx, "uv_unwrap");
    app.wait_for_unwrap();
    frame(&mut app, &ctx, vec![]);
    let with_seams = app.uv_layout().cloned().expect("layout with seams");
    assert!(
        with_seams.uvs != auto.uvs || with_seams.islands.len() != auto.islands.len(),
        "painted seams change the unwrap (auto islands {}, with seams {})",
        auto.islands.len(),
        with_seams.islands.len()
    );
    assert_eq!(
        app.uv_set_count(),
        2,
        "unwrap replaced the active set, not added one"
    );

    // Clear seams with the button.
    click_ctl(&mut app, &ctx, "seam_clear");
    frame(&mut app, &ctx, vec![]);
    assert_eq!(app.seam_count(), 0);
    app.set_seam_tool(false);

    // Both themes keep all new controls visible at 900 px.
    for mode in [ThemeMode::Dark, ThemeMode::Light] {
        theme::set_mode(mode);
        frame(&mut app, &ctx, vec![]);
        assert_visible(&app, &controls);
    }
    theme::set_mode(ThemeMode::Dark);
    frame(&mut app, &ctx, vec![]);
}

#[test]
fn v17_bake_cage_and_field_wide_select() {
    let dir = tmp_dir("bake");
    let ctx = new_ctx();
    let mut app = EditorApp::new();
    app.create_document("sphere", 24.0);
    app.wait_for_mesh();
    frame(&mut app, &ctx, vec![]);
    // Two multires levels; step down so the base level is the low mesh and level 1 is high.
    app.do_subdivide();
    app.wait_for_mesh();
    app.step_level(-1);
    app.wait_for_mesh();
    app.do_unwrap();
    app.wait_for_unwrap();
    frame(&mut app, &ctx, vec![]);
    assert!(app.set_inspector_tab("export"));
    frame(&mut app, &ctx, vec![]);

    assert_visible(&app, &["bake_mode_field", "bake_mode_cage", "bake_run"]);
    click_ctl(&mut app, &ctx, "bake_mode_cage");
    frame(&mut app, &ctx, vec![]);
    assert_eq!(app.bake_mode_name(), "cage");
    let cage_controls = [
        "bake_mode_field",
        "bake_mode_cage",
        "cage_envelope",
        "bake_select",
        "cage_preview",
        "bake_run",
    ];
    assert_visible(&app, &cage_controls);

    // Cage preview toggle with a real click.
    assert!(!app.cage_preview_enabled());
    click_ctl(&mut app, &ctx, "cage_preview");
    frame(&mut app, &ctx, vec![]);
    assert!(app.cage_preview_enabled());

    app.set_bake_dir(&dir.display().to_string());
    app.set_uv_bake_options(64, BakeFormat::Png8, NormalSpace::Tangent);
    app.set_cage_options(0.05, true, true, true).unwrap();
    frame(&mut app, &ctx, vec![]);
    click_ctl(&mut app, &ctx, "bake_run");
    app.wait_for_bake();
    frame(&mut app, &ctx, vec![]);
    assert!(
        app.bake_error().is_ok(),
        "cage bake: {:?}",
        app.bake_error()
    );
    let names: Vec<String> = app.baked_files().iter().map(|(n, _)| n.clone()).collect();
    for f in ["normal.png", "ao.png", "curvature.png"] {
        assert!(names.contains(&f.to_owned()), "cage files: {names:?}");
        assert!(dir.join(f).exists(), "{f} written to disk");
    }
    assert!(
        app.bake_status().contains("cage"),
        "cage status: {}",
        app.bake_status()
    );

    // Field mode: UV space with wide maps and the selective bake.
    click_ctl(&mut app, &ctx, "bake_mode_field");
    frame(&mut app, &ctx, vec![]);
    assert_eq!(app.bake_mode_name(), "field");
    app.set_bake_space(BakeSpace::Uv);
    assert!(app.has_uv(), "uv already unwrapped for the cage bake");
    frame(&mut app, &ctx, vec![]);
    click_ctl(&mut app, &ctx, "bake_ao_wide");
    click_ctl(&mut app, &ctx, "bake_curvature_wide");
    click_ctl(&mut app, &ctx, "bake_select");
    frame(&mut app, &ctx, vec![]);
    assert!(app.bake_select_only());
    app.set_uv_bake_maps(true, true, false, true, false, false);
    frame(&mut app, &ctx, vec![]);
    let field_controls = [
        "bake_mode_field",
        "bake_mode_cage",
        "bake_ao_wide",
        "bake_curvature_wide",
        "bake_select",
        "bake_run",
    ];
    assert_visible(&app, &field_controls);
    click_ctl(&mut app, &ctx, "bake_run");
    app.wait_for_bake();
    frame(&mut app, &ctx, vec![]);
    assert!(
        app.bake_error().is_ok(),
        "field bake: {:?}",
        app.bake_error()
    );
    let names: Vec<String> = app.baked_files().iter().map(|(n, _)| n.clone()).collect();
    for f in [
        "normal.png",
        "ao.png",
        "curvature.png",
        "ao_wide.png",
        "curvature_wide.png",
    ] {
        assert!(names.contains(&f.to_owned()), "field files: {names:?}");
        assert!(dir.join(f).exists(), "{f} written to disk");
    }
    // Selective bake with no selection: AO stays open (255) where covered.
    let ao = decode_png_map(&std::fs::read(dir.join("ao.png")).unwrap())
        .unwrap()
        .3;
    assert!(ao.iter().any(|&v| v >= 254));
    assert!(
        ao.iter().all(|&v| v == 0 || v >= 254),
        "no selection leaves AO neutral"
    );

    // Both themes keep the cage and field controls visible at 900 px.
    for mode in [ThemeMode::Dark, ThemeMode::Light] {
        theme::set_mode(mode);
        frame(&mut app, &ctx, vec![]);
        assert_visible(&app, &field_controls);
        click_ctl(&mut app, &ctx, "bake_mode_cage");
        frame(&mut app, &ctx, vec![]);
        assert_visible(&app, &cage_controls);
        click_ctl(&mut app, &ctx, "bake_mode_field");
        frame(&mut app, &ctx, vec![]);
    }
    theme::set_mode(ThemeMode::Dark);
    frame(&mut app, &ctx, vec![]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v17_lasso_selection_and_mask_copies() {
    let ctx = new_ctx();
    let mut app = EditorApp::new();
    app.create_document("sphere", 32.0);
    app.wait_for_mesh();
    frame(&mut app, &ctx, vec![]);
    assert!(app.set_inspector_tab("paint"));
    frame(&mut app, &ctx, vec![]);
    let controls = [
        "lasso_replace",
        "lasso_add",
        "lasso_subtract",
        "lasso_tool",
        "lasso_feather",
        "lasso_all",
        "lasso_clear",
        "lasso_to_mask",
        "lasso_from_mask",
    ];
    assert_visible(&app, &controls);

    // Mode buttons with real clicks.
    click_ctl(&mut app, &ctx, "lasso_add");
    frame(&mut app, &ctx, vec![]);
    assert_eq!(app.lasso_mode(), SelectMode::Add);
    click_ctl(&mut app, &ctx, "lasso_subtract");
    frame(&mut app, &ctx, vec![]);
    assert_eq!(app.lasso_mode(), SelectMode::Subtract);
    click_ctl(&mut app, &ctx, "lasso_replace");
    frame(&mut app, &ctx, vec![]);
    assert_eq!(app.lasso_mode(), SelectMode::Replace);
    app.set_lasso_feather(0.05);
    assert_eq!(app.lasso_feather(), 0.05);
    app.set_lasso_feather(0.0);

    // Draw a closed lasso loop in the viewport with the lasso tool on.
    click_ctl(&mut app, &ctx, "lasso_tool");
    frame(&mut app, &ctx, vec![]);
    assert!(app.lasso_tool_active());
    let vp = app.viewport_rect().expect("viewport rect");
    let c = vp.center();
    let w = vp.width();
    let h = vp.height();
    let from = Pos2::new(c.x - w * 0.12, c.y - h * 0.10);
    let mut steps: Vec<Vec2> = Vec::new();
    for _ in 0..6 {
        steps.push(Vec2::new(w * 0.04, 0.0));
    }
    for _ in 0..5 {
        steps.push(Vec2::new(0.0, h * 0.04));
    }
    for _ in 0..6 {
        steps.push(Vec2::new(-w * 0.04, 0.0));
    }
    for _ in 0..5 {
        steps.push(Vec2::new(0.0, -h * 0.04));
    }
    let depth = app.undo_depth();
    drag(&mut app, &ctx, from, &steps);
    frame(&mut app, &ctx, vec![]);
    let info = app.selection_info();
    assert!(
        info.selected_cells > 0,
        "lasso selects surface cells (status: {}, info: {info:?})",
        app.status_text()
    );
    assert!(app.undo_depth() > depth, "lasso is one undo step");
    let selected = info.selected_cells;

    // Select all / Clear with real clicks.
    click_ctl(&mut app, &ctx, "lasso_clear");
    frame(&mut app, &ctx, vec![]);
    assert_eq!(app.selection_info().selected_cells, 0);
    click_ctl(&mut app, &ctx, "lasso_all");
    frame(&mut app, &ctx, vec![]);
    let all = app.selection_info();
    assert!(all.selected_cells > 100, "{all:?}");
    assert_eq!(
        all.selected_cells, all.full_cells,
        "select all is full weight"
    );

    // To mask copies the selection into the mask; From mask copies it back.
    click_ctl(&mut app, &ctx, "lasso_to_mask");
    app.wait_for_mesh();
    frame(&mut app, &ctx, vec![]);
    {
        let doc = app.doc_mut().expect("doc");
        let stats = doc.volume.stats();
        assert!(stats.mask_blocks > 0, "selection copied to mask blocks");
    }
    click_ctl(&mut app, &ctx, "lasso_clear");
    frame(&mut app, &ctx, vec![]);
    assert_eq!(app.selection_info().selected_cells, 0);
    click_ctl(&mut app, &ctx, "lasso_from_mask");
    frame(&mut app, &ctx, vec![]);
    assert_eq!(app.selection_info().selected_cells, all.selected_cells);

    // View mode Select is accepted by the app.
    assert!(app.set_view_mode("select"));
    assert_eq!(app.view_mode(), "select");
    frame(&mut app, &ctx, vec![]);
    app.set_lasso_tool(false);

    // A direct lasso loop applied through the public helper.
    let mut pts = Vec::new();
    for i in 0..10 {
        let a = std::f32::consts::TAU * i as f32 / 10.0;
        pts.push(glam::Vec3::new(a.cos() * 0.3, a.sin() * 0.3, 0.8));
    }
    let stats = app
        .apply_lasso_points(&pts, SelectMode::Replace, 0.0)
        .unwrap();
    assert!(
        stats.selected_cells > 0 && stats.selected_cells < selected.max(1) * 8,
        "{stats:?}"
    );
    assert!(app.undo_depth() > depth);

    // Both themes keep the lasso controls visible.
    for mode in [ThemeMode::Dark, ThemeMode::Light] {
        theme::set_mode(mode);
        frame(&mut app, &ctx, vec![]);
        assert_visible(&app, &controls);
    }
    theme::set_mode(ThemeMode::Dark);
    frame(&mut app, &ctx, vec![]);
}

#[test]
fn v17_turntable_export() {
    let dir = tmp_dir("turntable");
    let ctx = new_ctx();
    let mut app = EditorApp::new();
    app.create_document("sphere", 24.0);
    app.wait_for_mesh();
    frame(&mut app, &ctx, vec![]);
    assert!(app.set_inspector_tab("export"));
    frame(&mut app, &ctx, vec![]);
    let controls = [
        "turntable_frames",
        "tt_axis_x",
        "tt_axis_y",
        "tt_axis_z",
        "tt_res_512",
        "tt_res_1024",
        "turntable_export",
    ];
    assert_visible(&app, &controls);

    // Click the axis and resolution buttons, then restore them.
    click_ctl(&mut app, &ctx, "tt_axis_x");
    frame(&mut app, &ctx, vec![]);
    click_ctl(&mut app, &ctx, "tt_axis_y");
    frame(&mut app, &ctx, vec![]);
    click_ctl(&mut app, &ctx, "tt_res_1024");
    frame(&mut app, &ctx, vec![]);

    app.set_bake_dir(&dir.display().to_string());
    app.set_turntable_options(4, "y", 96).unwrap();
    assert!(app.set_turntable_options(2, "y", 96).is_err());
    assert!(app.set_turntable_options(4, "w", 96).is_err());
    frame(&mut app, &ctx, vec![]);
    click_ctl(&mut app, &ctx, "turntable_export");
    app.wait_for_turntable();
    frame(&mut app, &ctx, vec![]);
    let out = dir.join("turntable");
    for i in 0..4 {
        let p = out.join(format!("turntable_{i:03}.png"));
        let bytes = std::fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
    }
    assert!(!out.join("turntable_004.png").exists());
    let gif = std::fs::read(out.join("turntable.gif")).expect("turntable.gif");
    assert_eq!(&gif[..6], b"GIF89a");
    assert_eq!(*gif.last().unwrap(), 0x3B);
    assert!(gif.len() > 100, "gif has content: {}", gif.len());
    let status = app.turntable_status().to_owned();
    assert!(status.contains("4 frames"), "{status}");
    assert!(status.contains("turntable.gif"), "{status}");
    assert!(status.contains("96 x 96"), "{status}");
    assert!(app
        .turntable_files()
        .iter()
        .any(|(n, _)| n == "turntable.gif"));
    assert_eq!(
        app.turntable_files()
            .iter()
            .filter(|(n, _)| n.ends_with(".png"))
            .count(),
        4
    );

    for mode in [ThemeMode::Dark, ThemeMode::Light] {
        theme::set_mode(mode);
        frame(&mut app, &ctx, vec![]);
        assert_visible(&app, &controls);
    }
    theme::set_mode(ThemeMode::Dark);
    frame(&mut app, &ctx, vec![]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v17_screenshot_new_panels_both_themes() {
    let (dir, keep) = match std::env::var_os("GOUGE_V17_SHOTS_DIR") {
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
        let mut doc = SculptDoc::new("v17", gouge_core::build_shape("sphere", 24.0).unwrap());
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

    // UV tab: painted seams along a stroke and a second UV set, both themes.
    for theme_name in ["dark", "light"] {
        let path = dir.join(format!("uv-{theme_name}.png"));
        let opts = ScreenshotOptions {
            out: path.clone(),
            theme: theme_name.to_owned(),
            tab: Some("uv".to_owned()),
            unwrap: true,
            uv_new_set: true,
            seams: Some("-0.25,0.08,0.42;0,0.1,0.49;0.25,0.08,0.42".to_owned()),
            ..base.clone()
        };
        screenshot::run(&opts).expect("uv screenshot");
        let png = std::fs::read(&path).expect("uv screenshot written");
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        assert!(png.len() > 2000, "uv screenshot has content: {}", png.len());
    }

    // Export tab: cage mode with cage preview, a cage bake and a turntable result.
    let bake_dir = dir.join("bake-cage");
    for theme_name in ["dark", "light"] {
        let path = dir.join(format!("bake-cage-{theme_name}.png"));
        let opts = ScreenshotOptions {
            out: path.clone(),
            theme: theme_name.to_owned(),
            tab: Some("export".to_owned()),
            unwrap: true,
            bake: Some(bake_dir.clone()),
            bake_space: "cage".to_owned(),
            bake_res: Some(64),
            cage_envelope: Some(0.05),
            cage_preview: true,
            turntable: true,
            ..base.clone()
        };
        screenshot::run(&opts).expect("cage bake screenshot");
        let png = std::fs::read(&path).expect("cage screenshot written");
        assert!(
            png.len() > 2000,
            "cage screenshot has content: {}",
            png.len()
        );
        assert!(bake_dir.join("normal.png").exists());
        assert!(bake_dir.join("curvature.png").exists());
        assert!(bake_dir.join("turntable/turntable.gif").exists());
    }

    // Export tab: field UV bake with multi-scale maps and the selective toggle.
    let bake_dir2 = dir.join("bake-field");
    for theme_name in ["dark", "light"] {
        let path = dir.join(format!("bake-field-{theme_name}.png"));
        let opts = ScreenshotOptions {
            out: path.clone(),
            theme: theme_name.to_owned(),
            tab: Some("export".to_owned()),
            unwrap: true,
            bake: Some(bake_dir2.clone()),
            bake_space: "uv".to_owned(),
            bake_res: Some(64),
            bake_wide: true,
            bake_select: true,
            bake_maps: Some("ao,curvature,ao_wide,curvature_wide".to_owned()),
            ..base.clone()
        };
        screenshot::run(&opts).expect("field bake screenshot");
        let png = std::fs::read(&path).expect("field screenshot written");
        assert!(
            png.len() > 2000,
            "field screenshot has content: {}",
            png.len()
        );
        assert!(bake_dir2.join("ao_wide.png").exists());
        assert!(bake_dir2.join("curvature_wide.png").exists());
    }

    // Paint tab: lasso selection visible in the Select view, both themes.
    let lasso = "0.25,0,0.6;0.18,0.18,0.6;0,0.25,0.6;-0.18,0.18,0.6;-0.25,0,0.6;-0.18,-0.18,0.6;0,-0.25,0.6;0.18,-0.18,0.6";
    for theme_name in ["dark", "light"] {
        let path = dir.join(format!("lasso-{theme_name}.png"));
        let opts = ScreenshotOptions {
            out: path.clone(),
            theme: theme_name.to_owned(),
            tab: Some("paint".to_owned()),
            view: Some("select".to_owned()),
            lasso: Some(lasso.to_owned()),
            lasso_feather: Some(0.05),
            ..base.clone()
        };
        screenshot::run(&opts).expect("lasso screenshot");
        let png = std::fs::read(&path).expect("lasso screenshot written");
        assert!(
            png.len() > 2000,
            "lasso screenshot has content: {}",
            png.len()
        );
    }

    // Bad cage envelope fails with a clear error and writes nothing.
    let bad = dir.join("bad.png");
    let opts = ScreenshotOptions {
        out: bad.clone(),
        cage_envelope: Some(9.0),
        cage_preview: true,
        ..base
    };
    let err = screenshot::run(&opts).unwrap_err();
    assert!(err.contains("cage envelope"), "{err}");
    assert!(!bad.exists());
    if !keep {
        let _ = std::fs::remove_dir_all(&dir);
    }
}
