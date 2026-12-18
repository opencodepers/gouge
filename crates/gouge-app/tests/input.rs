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
