//! Headless editor tests: drive the real `EditorApp::ui` with egui input events and dropped files.
//! No window or display is needed.

use eframe::egui::{self, Event, Key, Modifiers, PointerButton, Pos2, Rect, Vec2};
use gouge_app::app::EditorApp;
use gouge_app::theme;
use gouge_core::{build_shape, save_doc, SculptDoc};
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

/// Run one frame of the editor with the given input events at 1440 x 900.
fn frame(app: &mut EditorApp, ctx: &egui::Context, events: Vec<Event>) {
    frame_mod(app, ctx, events, Modifiers::NONE);
}

/// Run one frame with held modifier keys (egui reads them from `RawInput::modifiers`).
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

fn key(k: Key, pressed: bool) -> Event {
    Event::Key {
        key: k,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: Modifiers::COMMAND,
    }
}

#[test]
fn dropped_files_open_documents_and_obj_meshes() {
    let dir = tmp_dir("drop");
    let doc_path = dir.join("drop.gouge");
    let obj_path = dir.join("drop.obj");
    let text_path = dir.join("notes.txt");

    let mut doc = SculptDoc::new("dropped sphere", build_shape("sphere", 24.0).unwrap());
    save_doc(&doc, &doc_path).unwrap();
    let mesh = gouge_mesh::extract_mesh(&doc.volume);
    gouge_mesh::write_obj(&obj_path, &mesh, true).unwrap();
    std::fs::write(&text_path, "not a sculpt").unwrap();

    let mut app = EditorApp::new();
    assert!(!app.has_document());

    app.handle_dropped(std::slice::from_ref(&doc_path));
    assert_eq!(app.doc_name(), Some("dropped sphere"));
    assert!(
        app.is_extracting(),
        "mesh extraction runs in the background"
    );
    assert_eq!(
        app.triangle_count(),
        0,
        "mesh is not ready until the worker finishes"
    );
    app.wait_for_mesh();
    assert!(!app.is_extracting());
    let doc_tris = app.triangle_count();
    assert!(doc_tris > 100);

    // Drop an OBJ: imported and voxelized.
    app.handle_dropped(std::slice::from_ref(&obj_path));
    app.wait_for_mesh();
    assert!(app.triangle_count() > 100);
    assert_ne!(app.doc_name(), Some("dropped sphere"));
    let imported_name = app.doc_name().map(str::to_owned);

    // Unknown extensions are reported and do not replace the open document.
    app.handle_dropped(&[text_path]);
    assert!(
        app.status_text()
            .contains("drop a .gouge document or an .obj mesh"),
        "status: {}",
        app.status_text()
    );
    assert_eq!(app.doc_name().map(str::to_owned), imported_name);

    // A mixed drop opens the good file and ignores the other one.
    app.handle_dropped(&[dir.join("missing.txt"), doc_path]);
    assert_eq!(app.doc_name(), Some("dropped sphere"));
    app.wait_for_mesh();
    assert_eq!(app.triangle_count(), doc_tris);

    let _ = std::fs::remove_dir_all(&dir);
    doc.name.clear();
}

#[test]
fn drag_stroke_updates_the_field_in_the_background_and_undo_is_local() {
    let ctx = new_ctx();
    let mut app = EditorApp::new();
    app.create_document("sphere", 48.0);
    app.wait_for_mesh();
    let before_tris = app.triangle_count();
    assert!(before_tris > 1000);
    assert_eq!(app.undo_depth(), 0);

    let p0 = Pos2::new(720.0, 450.0);
    let p1 = Pos2::new(745.0, 452.0);
    let p2 = Pos2::new(775.0, 458.0);
    frame(&mut app, &ctx, vec![Event::PointerMoved(p0)]);
    frame(
        &mut app,
        &ctx,
        vec![
            Event::PointerMoved(p0),
            Event::PointerButton {
                pos: p0,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            },
        ],
    );
    frame(&mut app, &ctx, vec![Event::PointerMoved(p1)]);
    // The stroke started: the field changed and extraction is requested, not awaited.
    assert_eq!(
        app.undo_depth(),
        0,
        "stroke is not committed until the button is released"
    );
    let extracting_mid_stroke = app.is_extracting();
    frame(&mut app, &ctx, vec![Event::PointerMoved(p2)]);
    frame(
        &mut app,
        &ctx,
        vec![
            Event::PointerMoved(p2),
            Event::PointerButton {
                pos: p2,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            },
        ],
    );
    assert_eq!(
        app.undo_depth(),
        1,
        "one stroke is one undo step: {}",
        app.status_text()
    );
    assert!(
        app.is_extracting(),
        "a fresh mesh is being extracted after the stroke"
    );
    app.wait_for_mesh();
    assert!(!app.is_extracting());
    let after_tris = app.triangle_count();
    assert!(
        after_tris > 0 && after_tris != before_tris,
        "stroke changed the mesh ({before_tris} -> {after_tris})"
    );
    let history = app.history_bytes();
    assert!(
        history > 0 && history < 2 * 1024 * 1024,
        "stroke undo entry is local: {history} bytes"
    );
    let _ = extracting_mid_stroke;

    // Ctrl+Z undoes, Ctrl+Shift+Z (or Ctrl+Y) redoes.
    frame_mod(&mut app, &ctx, vec![key(Key::Z, true)], Modifiers::COMMAND);
    frame(&mut app, &ctx, vec![key(Key::Z, false)]);
    assert_eq!(app.undo_depth(), 0, "status: {}", app.status_text());
    app.wait_for_mesh();
    assert_eq!(app.triangle_count(), before_tris, "undo restored the mesh");
    frame_mod(&mut app, &ctx, vec![key(Key::Y, true)], Modifiers::COMMAND);
    frame(&mut app, &ctx, vec![key(Key::Y, false)]);
    assert_eq!(app.undo_depth(), 1);
    app.wait_for_mesh();
    assert_eq!(app.triangle_count(), after_tris);
}

#[test]
fn empty_editor_draws_and_bad_drop_is_reported() {
    let ctx = new_ctx();
    let mut app = EditorApp::new();
    for _ in 0..3 {
        frame(&mut app, &ctx, vec![]);
    }
    assert!(!app.has_document());
    app.handle_dropped(&[PathBuf::from("/definitely/not/here.txt")]);
    assert!(app.status_text().contains("Cannot open"));
}

#[test]
fn opening_a_document_and_waiting_for_mesh_keeps_ui_responsive_frames() {
    // The mesh extraction worker returns the mesh after the UI has already drawn frames.
    let ctx = new_ctx();
    let mut app = EditorApp::new();
    app.create_document("cube", 32.0);
    // Frames before the mesh is ready must not panic and must keep the busy flag set.
    assert!(app.is_extracting());
    frame(&mut app, &ctx, vec![]);
    app.wait_for_mesh();
    assert!(!app.is_extracting());
    assert!(app.triangle_count() > 100);
    frame(&mut app, &ctx, vec![]);
}

#[test]
fn multires_remesh_polish_and_export_controls_work_headlessly() {
    let ctx = new_ctx();
    let dir = tmp_dir("controls");
    let mut app = EditorApp::new();
    app.create_document("sphere", 24.0);
    app.wait_for_mesh();
    frame(&mut app, &ctx, vec![]);

    // Multires: subdivide, step down/up, delete higher, with limits reported in the status.
    assert_eq!(app.level_info(), Some((0, 1, 24.0)));
    app.do_subdivide();
    app.wait_for_mesh();
    assert_eq!(app.level_info(), Some((1, 2, 48.0)));
    assert!(
        app.status_text().contains("level 1"),
        "status: {}",
        app.status_text()
    );
    app.step_level(1);
    assert!(
        app.status_text().contains("highest"),
        "status: {}",
        app.status_text()
    );
    app.step_level(-1);
    app.wait_for_mesh();
    assert_eq!(app.level_info(), Some((0, 2, 24.0)));
    app.step_level(-1);
    assert!(
        app.status_text().contains("base"),
        "status: {}",
        app.status_text()
    );
    // Sculpt on the base level, step up: both levels stay, the high level follows.
    app.apply_spec(
        &serde_json::from_str(r#"{"brush":"inflate","radius":0.2,"strength":0.5,"strokes":[{"points":[[0.0,-0.3,0.4],[0.1,-0.3,0.39]]}]}"#).unwrap(),
    )
    .unwrap();
    app.wait_for_mesh();
    app.step_level(1);
    app.wait_for_mesh();
    assert_eq!(app.level_info(), Some((1, 2, 48.0)));
    app.step_level(-1);
    app.wait_for_mesh();
    app.do_delete_higher();
    app.wait_for_mesh();
    assert_eq!(app.level_info(), Some((0, 1, 24.0)));
    assert_eq!(
        app.undo_depth(),
        3,
        "subdivide, stroke, delete higher; level switches are not undo steps"
    );
    frame_mod(&mut app, &ctx, vec![key(Key::Z, true)], Modifiers::COMMAND);
    frame(&mut app, &ctx, vec![key(Key::Z, false)]);
    app.wait_for_mesh();
    assert_eq!(
        app.level_info(),
        Some((0, 2, 24.0)),
        "undo restores the deleted level"
    );

    // Remesh polish: snap grid, project detail, fill holes are passed to the remesh.
    app.set_remesh_res(20.0);
    app.set_remesh_polish(true, true, true);
    app.do_remesh();
    app.wait_for_mesh();
    let status = app.status_text().to_owned();
    assert!(
        status.contains("snap grid") && status.contains("project") && status.contains("fill holes"),
        "status: {status}"
    );
    assert!(
        status.contains("kept 1 higher level(s)"),
        "status: {status}"
    );
    assert_eq!(app.level_info(), Some((0, 2, 20.0)));
    frame(&mut app, &ctx, vec![]);

    // Export decimation and quad-dominant output.
    app.set_export_decimation(0.5, true);
    let out = dir.join("decimated.obj");
    app.export_mesh(out.to_str().unwrap(), "obj");
    let status = app.status_text().to_owned();
    assert!(
        status.contains("decimated from") && status.contains("quads"),
        "status: {status}"
    );
    let text = std::fs::read_to_string(&out).unwrap();
    let quads = text
        .lines()
        .filter(|l| l.starts_with("f ") && l.split_whitespace().count() == 5)
        .count();
    let tris = text
        .lines()
        .filter(|l| l.starts_with("f ") && l.split_whitespace().count() == 4)
        .count();
    assert!(
        quads > 0 && tris > 0,
        "quad-dominant OBJ: {quads} quads, {tris} triangles"
    );
    let full = dir.join("full.obj");
    app.set_export_decimation(1.0, false);
    app.export_mesh(full.to_str().unwrap(), "obj");
    let full_text = std::fs::read_to_string(&full).unwrap();
    let full_tris = full_text.lines().filter(|l| l.starts_with("f ")).count();
    assert!(
        full_tris > quads + tris,
        "decimation removed faces ({full_tris} vs {})",
        quads + tris
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v04_editor_topology_controls_work_headlessly_at_900_px() {
    let ctx = new_ctx();
    let dir = tmp_dir("v04controls");
    let mut app = EditorApp::new();
    app.create_document("sphere", 24.0);
    app.wait_for_mesh();
    frame(&mut app, &ctx, vec![]);

    // Guide tool: a real pointer drag on the viewport records a guide polyline on the surface.
    app.set_guide_mode(true);
    assert_eq!(app.guide_count(), 0);
    let p0 = Pos2::new(720.0, 450.0);
    let p1 = Pos2::new(745.0, 452.0);
    let p2 = Pos2::new(765.0, 458.0);
    frame(&mut app, &ctx, vec![Event::PointerMoved(p0)]);
    frame(
        &mut app,
        &ctx,
        vec![
            Event::PointerMoved(p0),
            Event::PointerButton {
                pos: p0,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            },
        ],
    );
    frame(&mut app, &ctx, vec![Event::PointerMoved(p1)]);
    frame(&mut app, &ctx, vec![Event::PointerMoved(p2)]);
    frame(
        &mut app,
        &ctx,
        vec![
            Event::PointerMoved(p2),
            Event::PointerButton {
                pos: p2,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            },
        ],
    );
    assert_eq!(
        app.guide_count(),
        1,
        "drag in guide mode adds one guide: {}",
        app.status_text()
    );
    app.set_guide_mode(false);

    // Retopology controls and result stats.
    app.set_retopo_target(300, 0.5);
    app.run_retopo();
    let st = app.retopo_stats().expect("retopo stats");
    assert!(st.quads > 100 && st.triangles > 0);
    assert!(st.quad_percent >= 70.0, "quad percent {}", st.quad_percent);
    assert!(st.mean_surface_distance < 0.02);
    assert!(st.guides <= 1);
    assert!(
        app.status_text().contains("Retopo:"),
        "status: {}",
        app.status_text()
    );
    let obj = dir.join("retopo.obj");
    assert!(app.export_retopo(obj.to_str().unwrap()));
    let text = std::fs::read_to_string(&obj).unwrap();
    let quads = text
        .lines()
        .filter(|l| l.starts_with("f ") && l.split_whitespace().count() == 5)
        .count();
    assert_eq!(quads, st.quads);
    app.clear_guides();
    assert_eq!(app.guide_count(), 0);

    // Polygroup paint/mask controls at a real surface point.
    let probe = gouge_core::build_shape("sphere", 24.0).unwrap();
    let hit = probe
        .raycast(
            glam::Vec3::new(5.0, 0.0, 0.0),
            glam::Vec3::new(-1.0, 0.0, 0.0),
            50.0,
        )
        .unwrap()
        .1;
    let before = app.undo_depth();
    app.paint_group_at(hit, 0.2, 3);
    assert!(
        app.status_text().contains("Painted polygroup 3"),
        "status: {}",
        app.status_text()
    );
    app.mask_by_group(3, false);
    assert!(
        app.status_text().contains("protected cells"),
        "status: {}",
        app.status_text()
    );
    app.grow_mask(1);
    app.shrink_mask(1);
    app.invert_mask();
    app.clear_mask();
    assert!(
        app.status_text().contains("Clear mask"),
        "status: {}",
        app.status_text()
    );
    assert!(app.undo_depth() > before);
    app.wait_for_mesh();

    // Subtool panel: split by polygroup, rename, select, merge, undo; frames keep rendering.
    app.split_subtool(3);
    assert_eq!(app.subtool_count(), 2, "status: {}", app.status_text());
    app.wait_for_mesh();
    frame(&mut app, &ctx, vec![]);
    app.rename_subtool("wing");
    assert!(
        app.status_text().contains("wing"),
        "status: {}",
        app.status_text()
    );
    app.wait_for_mesh();
    app.select_subtool(0);
    app.wait_for_mesh();
    assert!(
        app.status_text().contains("Active subtool 0"),
        "status: {}",
        app.status_text()
    );
    app.merge_subtool(1);
    assert_eq!(app.subtool_count(), 1, "status: {}", app.status_text());
    app.wait_for_mesh();
    app.add_subtool("cube", 20.0);
    assert_eq!(app.subtool_count(), 2);
    app.wait_for_mesh();
    app.duplicate_subtool();
    assert_eq!(app.subtool_count(), 3);
    app.wait_for_mesh();
    app.set_subtool_visible(2, false);
    app.remove_subtool(2);
    assert_eq!(app.subtool_count(), 2, "status: {}", app.status_text());
    app.wait_for_mesh();
    // Undo the removal.
    frame_mod(&mut app, &ctx, vec![key(Key::Z, true)], Modifiers::COMMAND);
    frame_mod(&mut app, &ctx, vec![key(Key::Z, false)], Modifiers::NONE);
    app.wait_for_mesh();
    assert_eq!(app.subtool_count(), 3);
    // The whole new inspector still draws at 1440 x 900 without panicking.
    for _ in 0..3 {
        frame(&mut app, &ctx, vec![]);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v05_editor_paint_mask_insert_and_tabs_at_900_px() {
    use glam::Vec3;
    let ctx = new_ctx();
    let mut app = EditorApp::new();
    app.create_document("sphere", 24.0);
    app.wait_for_mesh();
    frame(&mut app, &ctx, vec![]);

    // The inspector opens on Sculpt. A real pointer click on the Paint tab switches to it.
    assert_eq!(app.inspector_tab(), "sculpt");
    let tab = app
        .control_rects
        .get("tab_paint")
        .expect("Paint tab is drawn")
        .center();
    frame(&mut app, &ctx, vec![Event::PointerMoved(tab)]);
    frame(
        &mut app,
        &ctx,
        vec![Event::PointerButton {
            pos: tab,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        }],
    );
    frame(
        &mut app,
        &ctx,
        vec![Event::PointerButton {
            pos: tab,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        }],
    );
    assert_eq!(
        app.inspector_tab(),
        "paint",
        "clicking the Paint tab must show it: {}",
        app.status_text()
    );
    frame(&mut app, &ctx, vec![]);

    // Colour brush: a real pointer drag over the viewport paints polypaint on the surface.
    app.set_colour_mode(true);
    app.set_paint_color([0.86, 0.36, 0.26]);
    let p0 = Pos2::new(720.0, 450.0);
    let p1 = Pos2::new(735.0, 452.0);
    let p2 = Pos2::new(750.0, 458.0);
    frame(&mut app, &ctx, vec![Event::PointerMoved(p0)]);
    frame(
        &mut app,
        &ctx,
        vec![
            Event::PointerMoved(p0),
            Event::PointerButton {
                pos: p0,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            },
        ],
    );
    frame(&mut app, &ctx, vec![Event::PointerMoved(p1)]);
    frame(&mut app, &ctx, vec![Event::PointerMoved(p2)]);
    frame(
        &mut app,
        &ctx,
        vec![
            Event::PointerMoved(p2),
            Event::PointerButton {
                pos: p2,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            },
        ],
    );
    assert!(
        app.painted_cells() > 0,
        "colour drag must paint cells: {}",
        app.status_text()
    );
    assert!(
        app.status_text().contains("Painted colour"),
        "status: {}",
        app.status_text()
    );
    assert_eq!(app.view_mode(), "painted");
    app.set_colour_mode(false);
    app.wait_for_mesh();
    assert!(
        app.has_painted_mesh(),
        "the extracted mesh must carry vertex colours"
    );

    // Pick colour at cursor, fill, fill by polygroup, clear.
    frame(&mut app, &ctx, vec![Event::PointerMoved(p1)]);
    app.pick_colour_at_cursor();
    assert!(
        app.status_text().contains("Picked colour"),
        "status: {}",
        app.status_text()
    );
    app.set_paint_color([0.2, 0.6, 0.8]);
    app.fill_colour();
    assert!(
        app.status_text().contains("Filled colour"),
        "status: {}",
        app.status_text()
    );
    app.wait_for_mesh();
    let probe = build_shape("sphere", 24.0).unwrap();
    let hit = probe
        .raycast(Vec3::new(5.0, 0.0, 0.0), Vec3::new(-1.0, 0.0, 0.0), 50.0)
        .unwrap()
        .1;
    app.paint_group_at(hit, 0.2, 3);
    app.set_paint_color([0.9, 0.7, 0.2]);
    app.fill_group_colour(3);
    assert!(
        app.status_text().contains("polygroup 3"),
        "status: {}",
        app.status_text()
    );
    app.wait_for_mesh();

    // Mask by cavity, grow, shrink, invert and clear.
    app.mask_by_cavity(1.0);
    assert!(
        app.status_text().contains("Mask by cavity"),
        "status: {}",
        app.status_text()
    );
    app.grow_mask(1);
    app.shrink_mask(1);
    app.invert_mask();
    app.clear_mask();
    assert!(
        app.status_text().contains("Clear mask"),
        "status: {}",
        app.status_text()
    );
    app.wait_for_mesh();

    // View mode switch draws all four modes and rejects an unknown name.
    for mode in ["clay", "painted", "mask", "polygroup"] {
        assert!(app.set_view_mode(mode));
        frame(&mut app, &ctx, vec![]);
        assert_eq!(app.view_mode(), mode);
    }
    assert!(!app.set_view_mode("bogus"));

    // Insert a rotated cylinder that overlaps the sphere, with remesh join.
    app.insert_shape_at(
        "cylinder",
        Vec3::new(0.55, 0.0, 0.0),
        Some(0.4),
        [0.0, 0.0, 30.0],
        false,
        true,
    );
    assert!(
        app.status_text().contains("Inserted"),
        "status: {}",
        app.status_text()
    );
    app.wait_for_mesh();
    frame(&mut app, &ctx, vec![]);
    assert!(app.triangle_count() > 100);

    // Undo the remesh and the insert with real Ctrl+Z key events.
    let depth_before = app.undo_depth();
    assert!(depth_before >= 2);
    frame_mod(&mut app, &ctx, vec![key(Key::Z, true)], Modifiers::COMMAND);
    frame_mod(&mut app, &ctx, vec![key(Key::Z, false)], Modifiers::NONE);
    app.wait_for_mesh();
    assert!(app.undo_depth() < depth_before);

    // Clear paint empties polypaint again.
    app.clear_colour();
    app.wait_for_mesh();
    assert_eq!(app.painted_cells(), 0);

    // Every inspector tab draws at 1440 x 900 without panicking.
    for tab in ["sculpt", "paint", "topology", "subtools", "export"] {
        assert!(app.set_inspector_tab(tab));
        for _ in 0..2 {
            frame(&mut app, &ctx, vec![]);
        }
    }
    assert!(!app.set_inspector_tab("nope"));
}

#[test]
fn v06_editor_blockout_controls_and_run_at_900_px() {
    let ctx = new_ctx();
    let mut app = EditorApp::new();
    frame(&mut app, &ctx, vec![]);

    // Blockout lives in the Subtools tab (second row of the tab grid).
    // A real pointer click on the Subtools tab switches to it.
    let tab = app
        .control_rects
        .get("tab_subtools")
        .expect("Subtools tab is drawn")
        .center();
    frame(&mut app, &ctx, vec![Event::PointerMoved(tab)]);
    for pressed in [true, false] {
        frame(
            &mut app,
            &ctx,
            vec![Event::PointerButton {
                pos: tab,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            }],
        );
    }
    assert_eq!(
        app.inspector_tab(),
        "subtools",
        "clicking the Subtools tab must show it: {}",
        app.status_text()
    );
    frame(&mut app, &ctx, vec![]);

    // Typing in the Prompt field with real key events updates the prompt. The field is
    // located from the rectangle the editor recorded for it on the last frame.
    let prompt_pos = app
        .control_rects
        .get("blockout_prompt")
        .expect("blockout prompt rect")
        .center();
    frame(&mut app, &ctx, vec![Event::PointerMoved(prompt_pos)]);
    for pressed in [true, false] {
        frame(
            &mut app,
            &ctx,
            vec![Event::PointerButton {
                pos: prompt_pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            }],
        );
    }
    // Select all and replace with a new prompt.
    frame_mod(&mut app, &ctx, vec![key(Key::A, true)], Modifiers::COMMAND);
    frame_mod(&mut app, &ctx, vec![key(Key::A, false)], Modifiers::NONE);
    frame(&mut app, &ctx, vec![Event::Text("robot torso".to_owned())]);
    frame(&mut app, &ctx, vec![]);

    // With no document open, a real pointer click on Run blockout starts a new document with
    // a coarse volume built from the typed prompt.
    app.set_blockout_image("");
    app.set_blockout_seed(5);
    app.set_blockout_res(40.0);
    app.set_blockout_smooth(1);
    app.set_blockout_mirror(false);
    app.set_blockout_hosted(false);
    let run_pos = app
        .control_rects
        .get("blockout_run")
        .expect("blockout run rect")
        .center();
    frame(&mut app, &ctx, vec![Event::PointerMoved(run_pos)]);
    for pressed in [true, false] {
        frame(
            &mut app,
            &ctx,
            vec![Event::PointerButton {
                pos: run_pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            }],
        );
    }
    app.wait_for_mesh();
    let result = app.blockout_result().unwrap_or("").to_owned();
    assert!(
        result.contains("robot-torso"),
        "typed prompt must reach the run: {result}"
    );
    assert!(result.contains("new document"), "result: {result}");
    assert!(result.contains("active blocks"), "result: {result}");
    assert!(result.contains("cells"), "result: {result}");
    assert!(result.contains("triangles"), "result: {result}");
    assert!(
        app.status_text().contains("Blockout ready"),
        "status: {}",
        app.status_text()
    );
    assert!(app.triangle_count() > 100, "mesh must exist after blockout");
    let tris_a = app.triangle_count();
    assert_eq!(app.undo_depth(), 0, "new document has no history yet");
    frame(&mut app, &ctx, vec![]);

    // Determinism through the editor: the same fields give the same triangle count.
    let ctx2 = new_ctx();
    let mut app2 = EditorApp::new();
    frame(&mut app2, &ctx2, vec![]);
    app2.set_blockout_prompt("robot torso");
    app2.set_blockout_seed(5);
    app2.set_blockout_res(40.0);
    app2.set_blockout_smooth(1);
    app2.run_blockout();
    app2.wait_for_mesh();
    assert_eq!(
        app2.triangle_count(),
        tris_a,
        "same seed must give the same blockout"
    );

    // With a document open, the blockout is added as a new active subtool: one undo step.
    app.set_blockout_prompt("round vase with handles");
    app.run_blockout();
    app.wait_for_mesh();
    assert_eq!(app.subtool_count(), 2);
    let result = app.blockout_result().unwrap_or("").to_owned();
    assert!(result.contains("round-vase"), "result: {result}");
    assert!(
        result.contains("active subtool (one undo step)"),
        "result: {result}"
    );
    assert!(app.undo_depth() >= 1);
    frame(&mut app, &ctx, vec![]);

    // One real Ctrl+Z undoes the blockout subtool.
    frame_mod(&mut app, &ctx, vec![key(Key::Z, true)], Modifiers::COMMAND);
    frame_mod(&mut app, &ctx, vec![key(Key::Z, false)], Modifiers::NONE);
    app.wait_for_mesh();
    assert_eq!(
        app.subtool_count(),
        1,
        "one undo must remove the blockout subtool"
    );

    // Image blockout from a checked-in PNG, mirrored, added as a subtool.
    let img =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/blockout/arrow.png");
    app.set_blockout_image(img.to_str().unwrap());
    app.set_blockout_mirror(true);
    app.set_blockout_res(40.0);
    app.run_blockout();
    app.wait_for_mesh();
    let result = app.blockout_result().unwrap_or("").to_owned();
    assert!(result.contains("image blockout"), "result: {result}");
    assert_eq!(app.subtool_count(), 2);
    frame(&mut app, &ctx, vec![]);

    // Error path: missing image file reports an error and adds no subtool.
    app.set_blockout_image("/no/such/sketch.png");
    app.run_blockout();
    assert_eq!(
        app.subtool_count(),
        2,
        "failed blockout must not add a subtool"
    );
    let result = app.blockout_result().unwrap_or("").to_owned();
    assert!(result.contains("Blockout failed"), "result: {result}");
    assert!(result.contains("cannot read image"), "result: {result}");
    assert!(
        app.status_text().contains("Blockout failed"),
        "status: {}",
        app.status_text()
    );
    app.set_blockout_image("");

    // All five inspector tabs draw at 1440 x 900 without panicking.
    for tab in ["sculpt", "paint", "topology", "subtools", "export"] {
        assert!(app.set_inspector_tab(tab));
        for _ in 0..2 {
            frame(&mut app, &ctx, vec![]);
        }
    }
    assert!(!app.set_inspector_tab("nope"));
}

#[test]
fn v10_editor_layers_controls_work_at_900_px() {
    let ctx = new_ctx();
    let mut app = EditorApp::new();
    app.create_document("sphere", 24.0);
    app.wait_for_mesh();
    assert_eq!(app.layer_count(), 0);
    frame(&mut app, &ctx, vec![]);

    // Sculpt layers sit in the middle of the Subtools tab, above Blockout. A real pointer
    // click on "Add layer" (located from the recorded control rectangle) adds a layer and
    // selects it for recording.
    assert!(app.set_inspector_tab("subtools"));
    frame(&mut app, &ctx, vec![]);
    let add_pos = app
        .control_rects
        .get("add_layer")
        .expect("add layer rect")
        .center();
    frame(&mut app, &ctx, vec![Event::PointerMoved(add_pos)]);
    for pressed in [true, false] {
        frame(
            &mut app,
            &ctx,
            vec![Event::PointerButton {
                pos: add_pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            }],
        );
    }
    assert_eq!(
        app.layer_count(),
        1,
        "clicking Add layer must add a layer: {}",
        app.status_text()
    );
    assert!(
        app.status_text().contains("Added layer"),
        "{}",
        app.status_text()
    );
    let info = app.layers_info().expect("layers info");
    assert!(info.layers[0].selected && info.layers[0].recording);
    assert_eq!(info.layers[0].blocks, 0);

    // A real viewport drag records its stroke into the selected layer.
    let p0 = Pos2::new(720.0, 450.0);
    let p1 = Pos2::new(745.0, 452.0);
    let p2 = Pos2::new(765.0, 458.0);
    frame(&mut app, &ctx, vec![Event::PointerMoved(p0)]);
    frame(
        &mut app,
        &ctx,
        vec![
            Event::PointerMoved(p0),
            Event::PointerButton {
                pos: p0,
                button: PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            },
        ],
    );
    frame(&mut app, &ctx, vec![Event::PointerMoved(p1)]);
    frame(&mut app, &ctx, vec![Event::PointerMoved(p2)]);
    frame(
        &mut app,
        &ctx,
        vec![
            Event::PointerMoved(p2),
            Event::PointerButton {
                pos: p2,
                button: PointerButton::Primary,
                pressed: false,
                modifiers: Modifiers::NONE,
            },
        ],
    );
    let info = app.layers_info().unwrap();
    assert!(info.layers[0].blocks > 0, "stroke recorded into the layer");
    assert!(app.status_text().contains("layer") || app.undo_depth() > 0);

    // Strength, mute, unmute, bake, undo and remove through the editor API.
    app.set_layer_strength(0, 0.5);
    assert!(
        app.status_text().contains("strength = 0.50"),
        "{}",
        app.status_text()
    );
    assert_eq!(app.layers_info().unwrap().layers[0].strength, 0.5);
    app.set_layer_muted(0, true);
    assert!(app.layers_info().unwrap().layers[0].muted);
    assert!(!app.layers_info().unwrap().layers[0].recording);
    app.set_layer_muted(0, false);
    assert!(app.layers_info().unwrap().layers[0].recording);
    app.bake_layer(0);
    assert_eq!(app.layer_count(), 0);
    assert!(
        app.status_text().contains("Baked layer 0"),
        "{}",
        app.status_text()
    );
    app.wait_for_mesh();
    // Undo the bake with real key events: the layer comes back.
    frame_mod(&mut app, &ctx, vec![key(Key::Z, true)], Modifiers::COMMAND);
    frame_mod(&mut app, &ctx, vec![key(Key::Z, false)], Modifiers::NONE);
    assert_eq!(app.layer_count(), 1, "status: {}", app.status_text());
    app.wait_for_mesh();
    app.remove_layer(0);
    assert_eq!(app.layer_count(), 0);
    app.add_layer("cape");
    assert_eq!(app.layer_count(), 1);
    app.select_layer(None);
    assert!(app.layers_info().unwrap().active_layer.is_none());

    // Every tab still draws at 1440 x 900 with layers present.
    for tab in ["sculpt", "paint", "topology", "subtools", "export"] {
        assert!(app.set_inspector_tab(tab));
        frame(&mut app, &ctx, vec![]);
        frame(&mut app, &ctx, vec![]);
    }
}

/// Real pointer click at a window position: move, press, release.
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
}

#[test]
fn v11_editor_symmetry_camera_wire_lazy_and_brush_keys_at_900_px() {
    let ctx = new_ctx();
    let mut app = EditorApp::new();
    app.create_document("sphere", 24.0);
    app.wait_for_mesh();
    frame(&mut app, &ctx, vec![]);

    // Symmetry row in the Sculpt tab at 1440 x 900: X, Y and Z toggle buttons and a radial value.
    assert_eq!(app.symmetry().unwrap(), gouge_core::Symmetry::default());
    let sym_pos = |app: &EditorApp, key: &str| app.control_rects.get(key).expect(key).center();
    let x_pos = sym_pos(&app, "sym_x");
    let y_pos = sym_pos(&app, "sym_y");
    let z_pos = sym_pos(&app, "sym_z");
    click_at(&mut app, &ctx, y_pos);
    let sym = app.symmetry().expect("document");
    assert!(
        sym.y,
        "a click on Y turns the Y mirror on: {sym:?} status {}",
        app.status_text()
    );
    assert!(!sym.x && !sym.z && sym.radial == 1, "{sym:?}");
    click_at(&mut app, &ctx, z_pos);
    assert!(app.symmetry().unwrap().z, "Z mirror toggled");
    click_at(&mut app, &ctx, x_pos);
    let sym = app.symmetry().unwrap();
    assert!(sym.x && sym.y && sym.z, "{sym:?}");
    // Toggle X, Y and Z off again with real clicks.
    for p in [x_pos, y_pos, z_pos] {
        click_at(&mut app, &ctx, p);
    }
    assert_eq!(app.symmetry().unwrap(), gouge_core::Symmetry::default());

    // Camera preset buttons along the bottom-left of the viewport.
    click_at(&mut app, &ctx, Pos2::new(108.0, 834.0));
    let (yaw, pitch) = app.camera_angles();
    assert!(
        yaw.abs() < 1e-4 && pitch.abs() < 1e-4,
        "Front preset: {yaw} {pitch}"
    );
    click_at(&mut app, &ctx, Pos2::new(320.0, 834.0));
    let (yaw, pitch) = app.camera_angles();
    assert!(
        yaw.abs() < 1e-4 && (pitch - 1.40).abs() < 1e-3,
        "Top preset: {yaw} {pitch}"
    );
    click_at(&mut app, &ctx, Pos2::new(161.0, 834.0));
    let (yaw, pitch) = app.camera_angles();
    assert!(
        (yaw - 0.62).abs() < 1e-3 && (pitch - 0.20).abs() < 1e-3,
        "3/4 preset: {yaw} {pitch}"
    );
    click_at(&mut app, &ctx, Pos2::new(214.0, 834.0));
    let (yaw, _) = app.camera_angles();
    assert!(
        (yaw - std::f32::consts::FRAC_PI_2).abs() < 1e-3,
        "Side preset: {yaw}"
    );

    // Wireframe toggle by click.
    assert!(!app.is_wireframe());
    click_at(&mut app, &ctx, Pos2::new(377.0, 834.0));
    assert!(app.is_wireframe(), "status: {}", app.status_text());
    click_at(&mut app, &ctx, Pos2::new(377.0, 834.0));
    assert!(!app.is_wireframe());

    // Quick brush keys without a modifier: ] and [ change the radius, . and , the strength.
    let press = |app: &mut EditorApp, ctx: &egui::Context, k: Key| {
        for pressed in [true, false] {
            frame_mod(
                app,
                ctx,
                vec![Event::Key {
                    key: k,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: Modifiers::NONE,
                }],
                Modifiers::NONE,
            );
        }
    };
    let (r0, s0, lazy0) = app.brush_settings();
    assert_eq!(lazy0, 0.0);
    press(&mut app, &ctx, Key::CloseBracket);
    let (r1, _, _) = app.brush_settings();
    assert!((r1 - r0 * 1.1).abs() < 1e-4, "radius {r0} -> {r1}");
    press(&mut app, &ctx, Key::OpenBracket);
    let (r2, _, _) = app.brush_settings();
    assert!((r2 - r0).abs() < 1e-3 && r2 < r1, "{r0} -> {r1} -> {r2}");
    press(&mut app, &ctx, Key::Period);
    assert!(
        (app.brush_settings().1 - (s0 + 0.05)).abs() < 1e-4,
        "strength up: {} -> {}",
        s0,
        app.brush_settings().1
    );
    press(&mut app, &ctx, Key::Comma);
    assert!((app.brush_settings().1 - s0).abs() < 1e-4);

    // Every tab still draws at 1440 x 900 with the new controls present.
    for tab in ["sculpt", "paint", "topology", "subtools", "export"] {
        assert!(app.set_inspector_tab(tab));
        frame(&mut app, &ctx, vec![]);
        frame(&mut app, &ctx, vec![]);
    }
}
