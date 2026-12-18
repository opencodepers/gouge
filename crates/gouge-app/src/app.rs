//! Gouge editor: the Meridian UI, live viewport, brush inspector and document actions.

use crate::icons::draw_icon;
use crate::theme;
use eframe::egui::{
    self, Align, Align2, Color32, ColorImage, CornerRadius, CursorIcon, FontFamily, FontId, Layout,
    Margin, PointerButton, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, TextureHandle,
    TextureOptions, Ui, Vec2,
};
use glam::Vec3;
use gouge_core::brush::BrushKind;
use gouge_core::doc::SculptDoc;
use gouge_core::{
    build_shape, load_doc, save_doc, voxelize_mesh, BrushParams, Falloff, SHAPE_NAMES,
};
use gouge_mesh::Mesh;
use gouge_render::{Camera, Material, RenderSettings, Renderer, SceneMesh};
use std::path::PathBuf;

const BRUSHES: [(BrushKind, &str, &str); 8] = [
    (BrushKind::Draw, "brush", "Draw: build material up"),
    (
        BrushKind::Inflate,
        "expand",
        "Inflate: push the surface outward",
    ),
    (BrushKind::Smooth, "waves", "Smooth: relax the surface"),
    (
        BrushKind::Flatten,
        "slice",
        "Flatten: pull toward the average plane",
    ),
    (
        BrushKind::Pinch,
        "shrink",
        "Pinch: pull surface toward the brush",
    ),
    (
        BrushKind::Grab,
        "move",
        "Grab: move the surface with the drag",
    ),
    (
        BrushKind::Mask,
        "shield",
        "Mask: protect the area from other brushes",
    ),
    (BrushKind::Unmask, "shield-off", "Unmask: erase protection"),
];

fn brush_icon(kind: BrushKind) -> &'static str {
    BRUSHES
        .iter()
        .find(|(k, _, _)| *k == kind)
        .map(|(_, i, _)| *i)
        .unwrap_or("brush")
}

fn brush_hint(kind: BrushKind) -> &'static str {
    match kind {
        BrushKind::Draw => "Builds material up with a soft sphere.",
        BrushKind::Inflate => "Pushes the surface outward. Negative strength carves.",
        BrushKind::Smooth => "Relaxes the field toward its neighbours' average.",
        BrushKind::Flatten => "Pulls the surface toward the average plane under the brush.",
        BrushKind::Pinch => "Pulls surface points toward the brush in the tangent plane.",
        BrushKind::Grab => "Moves the surface with the drag. Stroke from one point to another.",
        BrushKind::Mask => "Paints protection that weakens other brushes.",
        BrushKind::Unmask => "Erases protection so brushes work again.",
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum StatusKind {
    Info,
    Good,
    Warn,
    Error,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Dialog {
    New,
    Open,
    SaveAs,
    ImportObj,
    ExportObj,
    ExportPly,
}

struct StrokeDrag {
    snapshot: SculptDoc,
    params: BrushParams,
    points: Vec<Vec3>,
    start_hit: Vec3,
    plane_n: Vec3,
    current: Vec3,
    grab: bool,
}

pub struct EditorApp {
    doc: Option<SculptDoc>,
    mesh: Option<Mesh>,
    mesh_key: u64,
    renderer: Option<Result<Renderer, String>>,
    camera: Camera,
    viewport_tex: Option<TextureHandle>,
    viewport_px: [u32; 2],
    viewport_dirty: bool,
    brush: BrushKind,
    radius: f32,
    strength: f32,
    falloff: Falloff,
    spacing: f32,
    material: Material,
    show_floor: bool,
    remesh_res: f32,
    path: Option<PathBuf>,
    status: String,
    status_kind: StatusKind,
    dialog: Option<Dialog>,
    dialog_path: String,
    new_shape: usize,
    new_res: f32,
    drag: Option<StrokeDrag>,
    cursor_world: Option<Vec3>,
    adapter_desc: Option<String>,
}

impl Default for EditorApp {
    fn default() -> Self {
        Self::new()
    }
}

impl EditorApp {
    pub fn new() -> Self {
        Self {
            doc: None,
            mesh: None,
            mesh_key: 0,
            renderer: None,
            camera: Camera::default(),
            viewport_tex: None,
            viewport_px: [0, 0],
            viewport_dirty: false,
            brush: BrushKind::Draw,
            radius: 0.1,
            strength: 0.6,
            falloff: Falloff::Smooth,
            spacing: 0.25,
            material: Material::Clay,
            show_floor: true,
            remesh_res: 192.0,
            path: None,
            status: "Ready. Create a sculpt or open a .gouge file.".to_owned(),
            status_kind: StatusKind::Info,
            dialog: None,
            dialog_path: String::new(),
            new_shape: 3,
            new_res: 192.0,
            drag: None,
            cursor_world: None,
            adapter_desc: None,
        }
    }

    fn set_status(&mut self, kind: StatusKind, text: impl Into<String>) {
        self.status_kind = kind;
        self.status = text.into();
    }

    fn rebuild_mesh(&mut self) {
        if let Some(doc) = &self.doc {
            let mesh = gouge_mesh::extract_mesh(&doc.volume);
            self.mesh = Some(mesh);
            self.mesh_key = self.mesh_key.wrapping_add(1);
            self.viewport_dirty = true;
        } else {
            self.mesh = None;
        }
    }

    fn fit_camera(&mut self) {
        if let Some(mesh) = &self.mesh {
            if let Some((lo, hi)) = mesh.bounds() {
                let aspect = if self.viewport_px[1] > 0 {
                    self.viewport_px[0] as f32 / self.viewport_px[1] as f32
                } else {
                    1.2
                };
                self.camera.fit_bounds(lo, hi, aspect);
            }
        }
    }

    fn set_document(&mut self, doc: SculptDoc, path: Option<PathBuf>, message: &str) {
        self.symmetry_from_doc(&doc);
        self.mesh = None;
        self.mesh_key = self.mesh_key.wrapping_add(1);
        self.remesh_res = doc.volume.res;
        self.doc = Some(doc);
        self.path = path;
        self.drag = None;
        self.rebuild_mesh();
        self.fit_camera();
        self.set_status(StatusKind::Good, message);
    }

    fn symmetry_from_doc(&mut self, _doc: &SculptDoc) {}

    pub fn create_document(&mut self, shape: &str, res: f32) {
        match build_shape(shape, res) {
            Ok(volume) => {
                let doc = SculptDoc::new(shape.to_owned(), volume);
                self.set_document(
                    doc,
                    None,
                    &format!("New {shape} sculpt at {:.0} voxels per unit.", res),
                );
            }
            Err(e) => self.set_status(StatusKind::Error, e),
        }
    }

    pub fn open_document(&mut self, path: &str) {
        match load_doc(std::path::Path::new(path)) {
            Ok(doc) => {
                let p = Some(PathBuf::from(path));
                self.set_document(doc, p, &format!("Opened {path}."));
            }
            Err(e) => self.set_status(StatusKind::Error, e),
        }
    }

    fn save_document(&mut self, path: &str) -> bool {
        let Some(doc) = &self.doc else {
            self.set_status(StatusKind::Warn, "Nothing to save. Create a sculpt first.");
            return false;
        };
        match save_doc(doc, std::path::Path::new(path)) {
            Ok(bytes) => {
                self.path = Some(PathBuf::from(path));
                self.set_status(
                    StatusKind::Good,
                    format!("Saved {path} ({:.1} MiB).", bytes as f64 / 1048576.0),
                );
                true
            }
            Err(e) => {
                self.set_status(StatusKind::Error, e);
                false
            }
        }
    }

    fn import_obj(&mut self, path: &str, res: f32) {
        let result = gouge_mesh::load_obj(std::path::Path::new(path))
            .and_then(|mesh| voxelize_mesh(&mesh.positions, &mesh.indices, res).map(|v| (mesh, v)));
        match result {
            Ok((mesh, volume)) => {
                let name = std::path::Path::new(path)
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| "Imported".to_owned());
                let doc = SculptDoc::new(name, volume);
                self.set_document(
                    doc,
                    None,
                    &format!(
                        "Imported {} triangles from {path} at {res:.0} voxels per unit.",
                        mesh.triangle_count()
                    ),
                );
            }
            Err(e) => self.set_status(StatusKind::Error, e),
        }
    }

    fn export_mesh(&mut self, path: &str, format: &str) {
        let Some(mesh) = &self.mesh else {
            self.set_status(
                StatusKind::Warn,
                "Nothing to export. Create a sculpt first.",
            );
            return;
        };
        let p = std::path::Path::new(path);
        let result = match format {
            "ply" => gouge_mesh::write_ply(p, mesh),
            _ => gouge_mesh::write_obj(p, mesh, true),
        };
        match result {
            Ok(bytes) => self.set_status(
                StatusKind::Good,
                format!(
                    "Exported {} triangles to {path} ({}, {:.1} MiB).",
                    mesh.triangle_count(),
                    format.to_uppercase(),
                    bytes as f64 / 1048576.0
                ),
            ),
            Err(e) => self.set_status(StatusKind::Error, e),
        }
    }

    fn do_undo(&mut self) {
        let Some(doc) = &mut self.doc else { return };
        match doc.undo() {
            Some(label) => {
                self.rebuild_mesh();
                self.set_status(StatusKind::Info, format!("Undid {label}."));
            }
            None => self.set_status(StatusKind::Warn, "Nothing to undo."),
        }
    }

    fn do_redo(&mut self) {
        let Some(doc) = &mut self.doc else { return };
        match doc.redo() {
            Some(label) => {
                self.rebuild_mesh();
                self.set_status(StatusKind::Info, format!("Redid {label}."));
            }
            None => self.set_status(StatusKind::Warn, "Nothing to redo."),
        }
    }

    fn do_remesh(&mut self) {
        let Some(doc) = &mut self.doc else {
            self.set_status(
                StatusKind::Warn,
                "Nothing to remesh. Create a sculpt first.",
            );
            return;
        };
        let target = self.remesh_res.round().clamp(24.0, 2048.0);
        let t = std::time::Instant::now();
        match doc.remesh(target) {
            Ok(stats) => {
                let ms = t.elapsed().as_secs_f64() * 1000.0;
                self.rebuild_mesh();
                self.set_status(
                    StatusKind::Good,
                    format!(
                        "Remeshed {:.0} -> {:.0} voxels per unit in {ms:.0} ms ({} active blocks).",
                        stats.old_res, stats.new_res, stats.new_active_blocks
                    ),
                );
            }
            Err(e) => self.set_status(StatusKind::Error, e),
        }
    }

    fn params(&self, symmetry: bool) -> BrushParams {
        BrushParams {
            kind: self.brush,
            radius: self.radius,
            strength: self.strength,
            falloff: self.falloff,
            spacing: self.spacing,
            symmetry_x: symmetry,
        }
    }

    fn doc_symmetry(&self) -> bool {
        self.doc.as_ref().map(|d| d.symmetry_x).unwrap_or(false)
    }

    /// Apply a list of strokes to the current document (used by demos and tests).
    pub fn apply_spec(&mut self, spec: &gouge_core::StrokeSpec) -> Result<usize, String> {
        let doc = self
            .doc
            .as_mut()
            .ok_or_else(|| "no document open".to_owned())?;
        let stats = doc.apply_spec(spec)?;
        self.rebuild_mesh();
        Ok(stats.len())
    }

    pub fn load_demo(&mut self, name: &str) -> Result<(), String> {
        crate::demo::run(self, name)
    }

    pub fn set_material(&mut self, material: Material) {
        self.material = material;
        self.viewport_dirty = true;
    }

    pub fn set_camera(&mut self, camera: Camera) {
        self.camera = camera;
        self.viewport_dirty = true;
    }

    fn render_viewport(&mut self, ctx: &egui::Context) -> Result<(), String> {
        let [w, h] = self.viewport_px;
        if w == 0 || h == 0 {
            return Ok(());
        }
        let settings = RenderSettings {
            width: w,
            height: h,
            camera: self.camera,
            material: self.material,
            show_floor: self.show_floor,
            supersample: 1,
        };
        if self.renderer.is_none() {
            let created = Renderer::new();
            if let Ok(r) = &created {
                self.adapter_desc = Some(r.adapter_description());
            }
            self.renderer = Some(created);
        }
        let mesh = self.mesh.as_ref();
        let key = self.mesh_key;
        let rgba = {
            let renderer = match self.renderer.as_mut() {
                Some(Ok(r)) => r,
                Some(Err(e)) => return Err(e.clone()),
                None => return Err("renderer unavailable".to_owned()),
            };
            let scene = mesh.map(|m| SceneMesh {
                key,
                positions: &m.positions,
                normals: &m.normals,
                indices: &m.indices,
            });
            renderer.render_rgba(scene, &settings)?
        };
        let image = ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
        match &mut self.viewport_tex {
            Some(tex) => tex.set(image, TextureOptions::LINEAR),
            None => {
                self.viewport_tex =
                    Some(ctx.load_texture("gouge-viewport", image, TextureOptions::LINEAR));
            }
        }
        self.viewport_dirty = false;
        Ok(())
    }

    fn world_from_screen(&self, pos: Pos2, rect: Rect) -> Vec3 {
        let u = ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
        let v = ((pos.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
        let _ = self;
        let aspect = rect.width() / rect.height().max(1.0);
        let (origin, dir) = self.camera.ray(u, v, aspect);
        match &self.doc {
            Some(doc) => match doc.volume.raycast(origin, dir, 200.0) {
                Some((_, hit, _)) => hit,
                None => origin + dir * self.camera.distance,
            },
            None => origin + dir * self.camera.distance,
        }
    }

    fn begin_stroke(&mut self, pos: Pos2, rect: Rect) {
        let Some(doc) = &self.doc else { return };
        let u = ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
        let v = ((pos.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
        let aspect = rect.width() / rect.height().max(1.0);
        let (origin, dir) = self.camera.ray(u, v, aspect);
        let Some((_, hit, _)) = doc.volume.raycast(origin, dir, 200.0) else {
            self.set_status(StatusKind::Warn, "No surface under the cursor.");
            return;
        };
        let grab = self.brush == BrushKind::Grab;
        self.drag = Some(StrokeDrag {
            snapshot: doc.clone(),
            params: self.params(doc.symmetry_x),
            points: vec![hit],
            start_hit: hit,
            plane_n: -self.camera.forward(),
            current: hit,
            grab,
        });
        self.update_stroke(hit);
    }

    fn update_stroke(&mut self, world: Vec3) {
        let Some(drag) = &mut self.drag else { return };
        if drag.grab {
            drag.current = world;
        } else {
            drag.current = world;
            let last = *drag.points.last().unwrap();
            if (world - last).length() > self.radius * self.spacing.max(0.05) * 0.5 {
                drag.points.push(world);
            }
        }
        let snapshot = drag.snapshot.clone();
        let params = drag.params.clone();
        let points = if drag.grab {
            vec![drag.start_hit, drag.current]
        } else {
            drag.points.clone()
        };
        let mut doc = snapshot;
        match doc.apply_stroke(&params, &points) {
            Ok(_) => {
                self.doc = Some(doc);
                self.rebuild_mesh();
            }
            Err(e) => self.set_status(StatusKind::Error, e),
        }
    }

    fn end_stroke(&mut self) {
        if let Some(drag) = self.drag.take() {
            if let Some(doc) = &self.doc {
                let blocks: usize = doc.next_undo_label().map(|_| 1).unwrap_or(0);
                let _ = blocks;
                self.set_status(
                    StatusKind::Info,
                    format!(
                        "{} stroke applied. {} triangles, {} undo steps.",
                        self.brush,
                        theme::fmt_count(
                            self.mesh.as_ref().map(|m| m.triangle_count()).unwrap_or(0)
                        ),
                        doc.undo_depth()
                    ),
                );
            }
            let _ = drag;
        }
    }

    // ---------------------------------------------------------------- UI

    pub fn ui(&mut self, ctx: &egui::Context) {
        self.shortcuts(ctx);
        self.top_bar(ctx);
        self.status_bar(ctx);
        self.left_rail(ctx);
        self.inspector(ctx);
        self.viewport_panel(ctx);
        self.dialog_window(ctx);
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        let (undo, redo, save, open, new) = ctx.input(|i| {
            let cmd = i.modifiers.command;
            let shift = i.modifiers.shift;
            (
                cmd && !shift && i.key_pressed(egui::Key::Z),
                cmd && ((shift && i.key_pressed(egui::Key::Z)) || i.key_pressed(egui::Key::Y)),
                cmd && i.key_pressed(egui::Key::S),
                cmd && i.key_pressed(egui::Key::O),
                cmd && i.key_pressed(egui::Key::N),
            )
        });
        if undo {
            self.do_undo();
        }
        if redo {
            self.do_redo();
        }
        if new {
            self.dialog = Some(Dialog::New);
        }
        if open {
            self.open_dialog(Dialog::Open);
        }
        if save {
            match self.path.clone() {
                Some(p) => {
                    let s = p.display().to_string();
                    self.save_document(&s);
                }
                None => self.open_dialog(Dialog::SaveAs),
            }
        }
    }

    fn open_dialog(&mut self, dialog: Dialog) {
        self.dialog_path = match dialog {
            Dialog::Open => self
                .path
                .clone()
                .map(|p| p.display().to_string())
                .unwrap_or_default(),
            Dialog::SaveAs => self
                .path
                .clone()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "sculpt.gouge".to_owned()),
            Dialog::ImportObj => String::new(),
            Dialog::ExportObj => "sculpt.obj".to_owned(),
            Dialog::ExportPly => "sculpt.ply".to_owned(),
            Dialog::New => String::new(),
        };
        self.dialog = Some(dialog);
    }

    fn top_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("topbar")
            .exact_height(52.0)
            .frame(
                egui::Frame::NONE
                    .fill(theme::SURFACE)
                    .inner_margin(Margin::symmetric(14, 0)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    // Brand: mark + wordmark.
                    let (mark_rect, _) =
                        ui.allocate_exact_size(Vec2::new(24.0, 24.0), Sense::hover());
                    theme::draw_mark(
                        ui.painter(),
                        mark_rect.center(),
                        10.5,
                        theme::BRAND,
                        theme::SURFACE,
                    );
                    ui.label(
                        RichText::new("Gouge")
                            .size(15.0)
                            .strong()
                            .color(theme::TEXT),
                    );
                    ui.add_space(6.0);
                    let (divider, _) = ui.allocate_exact_size(Vec2::new(1.0, 20.0), Sense::hover());
                    ui.painter().rect_filled(divider, 0.0, theme::LINE);
                    ui.add_space(4.0);
                    let doc_title = self
                        .doc
                        .as_ref()
                        .map(|d| d.name.clone())
                        .unwrap_or_else(|| "No sculpt".to_owned());
                    ui.label(RichText::new(doc_title).size(13.0).color(theme::MUTED));
                    if let Some(path) = &self.path {
                        ui.label(
                            RichText::new(format!("·  {}", path.display()))
                                .size(11.5)
                                .color(theme::FAINT),
                        );
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let can_redo = self.doc.as_ref().map(|d| d.can_redo()).unwrap_or(false);
                        let can_undo = self.doc.as_ref().map(|d| d.can_undo()).unwrap_or(false);
                        if theme::icon_button(ui, "redo-2", "Redo (Ctrl+Shift+Z)", false, can_redo)
                            .clicked()
                        {
                            self.do_redo();
                        }
                        if theme::icon_button(ui, "undo-2", "Undo (Ctrl+Z)", false, can_undo)
                            .clicked()
                        {
                            self.do_undo();
                        }
                        ui.add_space(4.0);
                        let has_doc = self.doc.is_some();
                        if theme::action_button(ui, "download", "PLY", false, has_doc)
                            .on_hover_text("Export binary PLY")
                            .clicked()
                        {
                            self.open_dialog(Dialog::ExportPly);
                        }
                        if theme::action_button(ui, "download", "Export", false, has_doc)
                            .on_hover_text("Export OBJ mesh")
                            .clicked()
                        {
                            self.open_dialog(Dialog::ExportObj);
                        }
                        if theme::action_button(ui, "upload", "Import", false, true)
                            .on_hover_text("Import an OBJ mesh and voxelize it")
                            .clicked()
                        {
                            self.open_dialog(Dialog::ImportObj);
                        }
                        if theme::action_button(ui, "save", "Save", false, has_doc)
                            .on_hover_text("Save the .gouge document (Ctrl+S)")
                            .clicked()
                        {
                            match self.path.clone() {
                                Some(p) => {
                                    let s = p.display().to_string();
                                    self.save_document(&s);
                                }
                                None => self.open_dialog(Dialog::SaveAs),
                            }
                        }
                        if theme::action_button(ui, "folder-open", "Open", false, true)
                            .on_hover_text("Open a .gouge document (Ctrl+O)")
                            .clicked()
                        {
                            self.open_dialog(Dialog::Open);
                        }
                        if theme::action_button(ui, "file-plus", "New", false, true)
                            .on_hover_text("New sculpt from a starter shape (Ctrl+N)")
                            .clicked()
                        {
                            self.dialog = Some(Dialog::New);
                        }
                    });
                });
            });
    }

    fn status_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("statusbar")
            .exact_height(28.0)
            .frame(
                egui::Frame::NONE
                    .fill(theme::SURFACE)
                    .inner_margin(Margin::symmetric(14, 0)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    let color = match self.status_kind {
                        StatusKind::Info => theme::INFO,
                        StatusKind::Good => theme::SUCCESS,
                        StatusKind::Warn => theme::WARNING,
                        StatusKind::Error => theme::DANGER,
                    };
                    let (dot, _) = ui.allocate_exact_size(Vec2::new(8.0, 8.0), Sense::hover());
                    ui.painter().circle_filled(dot.center(), 3.0, color);
                    ui.label(RichText::new(&self.status).size(11.5).color(theme::MUTED));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if let Some(adapter) = &self.adapter_desc {
                            let short = adapter.split(" (").next().unwrap_or(adapter);
                            ui.label(RichText::new(short).size(11.0).color(theme::FAINT));
                        }
                        if let Some(doc) = &self.doc {
                            let stats = doc.volume.stats();
                            let tris = self.mesh.as_ref().map(|m| m.triangle_count()).unwrap_or(0);
                            let text = format!(
                                "RES {:.0}   ·   {} TRIS   ·   {}",
                                stats.res,
                                theme::fmt_count(tris),
                                theme::fmt_bytes(stats.memory_bytes)
                            );
                            ui.label(
                                RichText::new(text)
                                    .size(11.0)
                                    .color(theme::MUTED)
                                    .family(FontFamily::Monospace),
                            );
                        }
                    });
                });
            });
    }

    fn left_rail(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("rail")
            .exact_width(56.0)
            .resizable(false)
            .frame(
                egui::Frame::NONE
                    .fill(theme::SURFACE)
                    .inner_margin(Margin::symmetric(0, 12)),
            )
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(2.0);
                    for (kind, icon, tip) in BRUSHES {
                        let active = self.brush == kind;
                        if theme::icon_button(ui, icon, tip, active, true).clicked() {
                            self.brush = kind;
                            if matches!(kind, BrushKind::Grab) {
                                self.radius = self.radius.max(0.12);
                            }
                        }
                        ui.add_space(2.0);
                    }
                });
            });
    }

    fn inspector(&mut self, ctx: &egui::Context) {
        egui::SidePanel::right("inspector")
            .exact_width(300.0)
            .resizable(false)
            .frame(
                egui::Frame::NONE
                    .fill(theme::SURFACE)
                    .inner_margin(Margin::symmetric(16, 14)),
            )
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    // ---- Brush
                    theme::section_label(ui, "Brush");
                    ui.add_space(2.0);
                    ui.horizontal(|ui| {
                        let (icon_rect, _) =
                            ui.allocate_exact_size(Vec2::new(20.0, 20.0), Sense::hover());
                        draw_icon(
                            ui.painter(),
                            icon_rect,
                            brush_icon(self.brush),
                            theme::TEXT,
                            1.6,
                        );
                        ui.label(
                            RichText::new(self.brush.name().to_owned())
                                .size(13.0)
                                .strong(),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("{} dabs/R", self.spacing * 1.0 / 0.25))
                                    .size(11.0)
                                    .color(theme::FAINT),
                            );
                        });
                    });
                    ui.label(
                        RichText::new(brush_hint(self.brush))
                            .size(11.5)
                            .color(theme::MUTED),
                    );
                    ui.add_space(6.0);

                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Radius").size(12.0).color(theme::MUTED));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("{:.3}", self.radius))
                                    .size(12.0)
                                    .color(theme::TEXT)
                                    .family(FontFamily::Monospace),
                            );
                        });
                    });
                    ui.add(
                        egui::Slider::new(&mut self.radius, 0.02..=0.35)
                            .show_value(false)
                            .trailing_fill(true),
                    );
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Strength").size(12.0).color(theme::MUTED));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("{:.2}", self.strength))
                                    .size(12.0)
                                    .color(theme::TEXT)
                                    .family(FontFamily::Monospace),
                            );
                        });
                    });
                    ui.add(
                        egui::Slider::new(&mut self.strength, 0.02..=1.0)
                            .show_value(false)
                            .trailing_fill(true),
                    );
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Spacing").size(12.0).color(theme::MUTED));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("{:.2} R", self.spacing))
                                    .size(12.0)
                                    .color(theme::TEXT)
                                    .family(FontFamily::Monospace),
                            );
                        });
                    });
                    ui.add(
                        egui::Slider::new(&mut self.spacing, 0.05..=0.6)
                            .show_value(false)
                            .trailing_fill(true),
                    );
                    ui.add_space(8.0);

                    ui.label(RichText::new("Falloff").size(12.0).color(theme::MUTED));
                    ui.horizontal(|ui| {
                        for f in Falloff::ALL {
                            let selected = self.falloff == f;
                            let text = match f {
                                Falloff::Smooth => "Smooth",
                                Falloff::Linear => "Linear",
                                Falloff::Dome => "Dome",
                                Falloff::Sharp => "Sharp",
                            };
                            if segment_button(ui, text, selected).clicked() {
                                self.falloff = f;
                            }
                        }
                    });
                    ui.add_space(8.0);

                    // Symmetry toggle.
                    let mut sym = self.doc_symmetry();
                    let enabled = self.doc.is_some();
                    ui.horizontal(|ui| {
                        if theme::icon_button(
                            ui,
                            "flip-horizontal-2",
                            "Mirror strokes across X = 0",
                            sym,
                            enabled,
                        )
                        .clicked()
                        {
                            sym = !sym;
                        }
                        ui.vertical(|ui| {
                            ui.label(RichText::new("Mirror X").size(12.5).color(if enabled {
                                theme::TEXT
                            } else {
                                theme::FAINT
                            }));
                            ui.label(
                                RichText::new("Strokes repeat across the X = 0 plane.")
                                    .size(11.0)
                                    .color(theme::FAINT),
                            );
                        });
                        if let Some(doc) = &mut self.doc {
                            doc.symmetry_x = sym;
                        }
                    });
                    ui.add_space(10.0);
                    ui.separator();
                    ui.add_space(6.0);

                    // ---- Remesh
                    theme::section_label(ui, "Remesh");
                    ui.add_space(2.0);
                    let has_doc = self.doc.is_some();
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Resolution").size(12.0).color(theme::MUTED));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("{:.0} v/unit", self.remesh_res))
                                    .size(12.0)
                                    .color(theme::TEXT)
                                    .family(FontFamily::Monospace),
                            );
                        });
                    });
                    ui.add(
                        egui::Slider::new(&mut self.remesh_res, 32.0..=1024.0)
                            .logarithmic(true)
                            .show_value(false)
                            .trailing_fill(true),
                    );
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "Voxel {:.4} units",
                                1.0 / self.remesh_res.max(1.0)
                            ))
                            .size(11.0)
                            .color(theme::FAINT),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if theme::action_button(ui, "refresh-cw", "Remesh", false, has_doc)
                                .on_hover_text(
                                    "Resample the volume at the new resolution. Undoable.",
                                )
                                .clicked()
                            {
                                self.do_remesh();
                            }
                        });
                    });
                    ui.label(
                        RichText::new(
                            "Keeps the shape. Detail is re-sampled at the new voxel size.",
                        )
                        .size(11.0)
                        .color(theme::FAINT),
                    );
                    ui.add_space(10.0);
                    ui.separator();
                    ui.add_space(6.0);

                    // ---- Material
                    theme::section_label(ui, "Material");
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        for m in Material::ALL {
                            let selected = self.material == m;
                            let name = match m {
                                Material::Clay => "Clay",
                                Material::Stone => "Stone",
                                Material::Terracotta => "Terra",
                                Material::Graphite => "Graphite",
                            };
                            if theme::material_swatch(ui, m.swatch(), selected, name).clicked() {
                                self.set_material(m);
                            }
                        }
                    });
                    let mut floor = self.show_floor;
                    if ui
                        .checkbox(
                            &mut floor,
                            RichText::new("Studio floor and grid").size(12.0),
                        )
                        .changed()
                    {
                        self.show_floor = floor;
                        self.viewport_dirty = true;
                    }
                    ui.add_space(10.0);
                    ui.separator();
                    ui.add_space(6.0);

                    // ---- Document
                    theme::section_label(ui, "Document");
                    ui.add_space(4.0);
                    if let Some(doc) = &self.doc {
                        let stats = doc.volume.stats();
                        let tris = self.mesh.as_ref().map(|m| m.triangle_count()).unwrap_or(0);
                        let verts = self.mesh.as_ref().map(|m| m.vertex_count()).unwrap_or(0);
                        theme::kv_row(ui, "Resolution", &format!("{:.0} v/unit", stats.res));
                        theme::kv_row(ui, "Triangles", &theme::fmt_count(tris));
                        theme::kv_row(ui, "Vertices", &theme::fmt_count(verts));
                        theme::kv_row(ui, "Active blocks", &theme::fmt_count(stats.active_blocks));
                        theme::kv_row(ui, "Solid blocks", &theme::fmt_count(stats.solid_blocks));
                        theme::kv_row(ui, "Volume memory", &theme::fmt_bytes(stats.memory_bytes));
                        theme::kv_row(
                            ui,
                            "History",
                            &format!("{} / {} steps", doc.undo_depth(), doc.redo_depth()),
                        );
                    } else {
                        ui.label(
                            RichText::new("No sculpt open.")
                                .size(12.0)
                                .color(theme::FAINT),
                        );
                    }
                });
            });
    }

    fn viewport_panel(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(theme::BG).inner_margin(Margin::same(12)))
            .show(ctx, |ui| {
                let avail = ui.available_size();
                let (rect, response) = ui.allocate_exact_size(avail, Sense::click_and_drag());
                let painter = ui.painter_at(rect);

                if self.doc.is_none() {
                    self.empty_state(ui, &painter, rect);
                    return;
                }

                // Pixel size for the offscreen render.
                let ppp = ctx.pixels_per_point();
                let px = [
                    ((rect.width() * ppp).round() as u32).clamp(16, 4096),
                    ((rect.height() * ppp).round() as u32).clamp(16, 4096),
                ];
                if px != self.viewport_px {
                    self.viewport_px = px;
                    self.viewport_dirty = true;
                }

                // Input: orbit, pan, zoom, sculpt.
                let scrolled = ui.input(|i| i.raw_scroll_delta.y);
                if response.hovered() && scrolled.abs() > 0.01 {
                    self.camera.zoom((-scrolled * 0.0018).exp());
                    self.viewport_dirty = true;
                }
                let shift = ui.input(|i| i.modifiers.shift);
                if response.dragged_by(PointerButton::Secondary) && !shift {
                    let d = response.drag_delta();
                    self.camera.orbit(d.x * 0.008, d.y * 0.008);
                    self.viewport_dirty = true;
                    ctx.set_cursor_icon(CursorIcon::Grabbing);
                } else if response.dragged_by(PointerButton::Middle)
                    || (response.dragged_by(PointerButton::Secondary) && shift)
                {
                    let d = response.drag_delta();
                    self.camera.pan(d.x, d.y, rect.height());
                    self.viewport_dirty = true;
                    ctx.set_cursor_icon(CursorIcon::Grabbing);
                } else if response.drag_started_by(PointerButton::Primary) && !shift {
                    if let Some(pos) = response.interact_pointer_pos() {
                        self.begin_stroke(pos, rect);
                    }
                } else if response.dragged_by(PointerButton::Primary) && self.drag.is_some() {
                    if let Some(pos) = response.interact_pointer_pos() {
                        let world = self.drag_world(pos, rect);
                        self.update_stroke(world);
                    }
                }
                if response.drag_stopped() {
                    self.end_stroke();
                }

                // Hover cursor ring.
                let hover = response.hover_pos();
                self.cursor_world = hover.map(|p| self.world_from_screen(p, rect));
                let dragging = self.drag.is_some();

                // Render the viewport image if anything changed.
                if self.viewport_dirty || self.viewport_tex.is_none() {
                    if let Err(e) = self.render_viewport(ctx) {
                        self.set_status(StatusKind::Error, format!("Viewport render failed: {e}"));
                    }
                }
                if let Some(tex) = &self.viewport_tex {
                    painter.image(
                        tex.id(),
                        rect,
                        Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }

                // Brush cursor ring.
                if let (Some(pos), Some(world)) = (hover, self.cursor_world) {
                    if !dragging || self.drag.is_some() {
                        let eye = self.camera.eye();
                        let dist = (world - eye).length().max(0.05);
                        let px_per_unit = rect.height() * 0.5 / ((self.camera.fov_y * 0.5).tan() * dist);
                        let r = (self.radius * px_per_unit).clamp(3.0, rect.width().max(rect.height()));
                        let col = if dragging { theme::BRAND } else { theme::alpha(theme::TEXT, 150) };
                        painter.circle_stroke(pos, r, Stroke::new(1.25_f32, col));
                        painter.circle_filled(pos, 1.6, col);
                    }
                }

                // Corner hint.
                let hint = "Left drag  Sculpt     Right drag  Orbit     Shift + right / Middle  Pan     Wheel  Zoom";
                let hint_pos = Pos2::new(rect.left() + 14.0, rect.bottom() - 12.0);
                painter.text(
                    hint_pos,
                    Align2::LEFT_BOTTOM,
                    hint,
                    FontId::new(11.0, FontFamily::Proportional),
                    theme::alpha(theme::MUTED, 190),
                );
                // Top-left chip.
                let chip_rect = Rect::from_min_size(Pos2::new(rect.left() + 14.0, rect.top() + 14.0), Vec2::new(118.0, 24.0));
                painter.rect_filled(chip_rect, CornerRadius::same(12), theme::alpha(theme::SURFACE, 200));
                painter.rect_stroke(chip_rect, CornerRadius::same(12), Stroke::new(1.0_f32, theme::alpha(theme::LINE_STRONG, 200)), StrokeKind::Inside);
                let (ico, _) = (Pos2::new(chip_rect.left() + 14.0, chip_rect.center().y), 0);
                draw_icon(&painter, Rect::from_center_size(ico, Vec2::splat(13.0)), brush_icon(self.brush), theme::TEXT, 1.5);
                painter.text(
                    Pos2::new(chip_rect.left() + 27.0, chip_rect.center().y),
                    Align2::LEFT_CENTER,
                    format!("{}  {:.2}", self.brush.name(), self.radius),
                    FontId::new(11.0, FontFamily::Proportional),
                    theme::TEXT,
                );

                if dragging {
                    ctx.set_cursor_icon(CursorIcon::Crosshair);
                }
            });
    }

    fn drag_world(&self, pos: Pos2, rect: Rect) -> Vec3 {
        let u = ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
        let v = ((pos.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
        let aspect = rect.width() / rect.height().max(1.0);
        let (origin, dir) = self.camera.ray(u, v, aspect);
        let Some(drag) = &self.drag else {
            return origin + dir * self.camera.distance;
        };
        if !drag.grab {
            // Follow the surface when the ray hits it, otherwise stay on the drag plane.
            if let Some(doc) = &self.doc {
                if let Some((_, hit, _)) = doc.volume.raycast(origin, dir, 200.0) {
                    return hit;
                }
            }
        }
        let denom = dir.dot(drag.plane_n);
        if denom.abs() > 1e-6 {
            let t = (drag.start_hit - origin).dot(drag.plane_n) / denom;
            if t > 0.0 {
                return origin + dir * t;
            }
        }
        drag.current
    }

    fn empty_state(&mut self, ui: &mut Ui, painter: &egui::Painter, rect: Rect) {
        let center = rect.center();
        let (mark, _) = (center + Vec2::new(0.0, -110.0), 0);
        theme::draw_mark(
            painter,
            mark,
            30.0,
            theme::alpha(theme::TEXT, 220),
            theme::BG,
        );
        painter.text(
            center + Vec2::new(0.0, -48.0),
            Align2::CENTER_CENTER,
            "Start a sculpt",
            FontId::new(20.0, FontFamily::Proportional),
            theme::TEXT,
        );
        painter.text(
            center + Vec2::new(0.0, -22.0),
            Align2::CENTER_CENTER,
            "Pick a starter shape, or open a .gouge document.",
            FontId::new(13.0, FontFamily::Proportional),
            theme::MUTED,
        );
        let btn_size = Vec2::new(120.0, 36.0);
        let gap = 10.0;
        let total = 4.0 * btn_size.x + 3.0 * gap;
        let mut x = center.x - total * 0.5;
        for (shape, label, icon) in [
            ("blob", "Blob", "sparkles"),
            ("head", "Head", "circle"),
            ("sphere", "Sphere", "circle"),
            ("cube", "Cube", "box"),
        ] {
            let r = Rect::from_min_size(Pos2::new(x, center.y + 12.0), btn_size);
            let id = ui.id().with(("empty", shape));
            let response = ui.interact(r, id, Sense::click());
            let hovered = response.hovered();
            painter.rect_filled(
                r,
                CornerRadius::same(8),
                if hovered {
                    theme::SURFACE_3
                } else {
                    theme::SURFACE
                },
            );
            painter.rect_stroke(
                r,
                CornerRadius::same(8),
                Stroke::new(
                    1.0_f32,
                    if hovered {
                        theme::LINE_STRONG
                    } else {
                        theme::LINE
                    },
                ),
                StrokeKind::Inside,
            );
            draw_icon(
                painter,
                Rect::from_center_size(Pos2::new(r.left() + 22.0, r.center().y), Vec2::splat(15.0)),
                icon,
                theme::TEXT,
                1.5,
            );
            painter.text(
                Pos2::new(r.left() + 38.0, r.center().y),
                Align2::LEFT_CENTER,
                label,
                FontId::new(13.0, FontFamily::Proportional),
                theme::TEXT,
            );
            if response.clicked() {
                self.create_document(shape, self.new_res);
            }
            x += btn_size.x + gap;
        }
        let r = Rect::from_center_size(
            Pos2::new(center.x, center.y + 12.0 + 36.0 + 22.0),
            Vec2::new(300.0, 30.0),
        );
        let response = ui.interact(r, ui.id().with("empty-open"), Sense::click());
        let col = if response.hovered() {
            theme::TEXT
        } else {
            theme::MUTED
        };
        painter.text(
            r.center(),
            Align2::CENTER_CENTER,
            "or open an existing .gouge file  (Ctrl+O)",
            FontId::new(12.0, FontFamily::Proportional),
            col,
        );
        if response.clicked() {
            self.open_dialog(Dialog::Open);
        }
    }

    fn dialog_window(&mut self, ctx: &egui::Context) {
        let Some(dialog) = self.dialog else { return };
        let title = match dialog {
            Dialog::New => "New sculpt",
            Dialog::Open => "Open document",
            Dialog::SaveAs => "Save document as",
            Dialog::ImportObj => "Import OBJ mesh",
            Dialog::ExportObj => "Export OBJ mesh",
            Dialog::ExportPly => "Export PLY mesh",
        };
        let mut close = false;
        let mut confirm = false;
        egui::Window::new(title)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .min_width(420.0)
            .max_width(420.0)
            .frame(
                egui::Frame::NONE
                    .fill(theme::SURFACE)
                    .stroke(Stroke::new(1.0_f32, theme::LINE_STRONG))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::same(18)),
            )
            .show(ctx, |ui| {
                match dialog {
                    Dialog::New => {
                        ui.label(
                            RichText::new("Starter shape")
                                .size(12.0)
                                .color(theme::MUTED),
                        );
                        ui.horizontal(|ui| {
                            for (i, shape) in SHAPE_NAMES.iter().enumerate() {
                                if segment_button(ui, &capitalize(shape), self.new_shape == i)
                                    .clicked()
                                {
                                    self.new_shape = i;
                                }
                            }
                        });
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Resolution").size(12.0).color(theme::MUTED));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(
                                    RichText::new(format!("{:.0} voxels per unit", self.new_res))
                                        .size(12.0)
                                        .color(theme::TEXT)
                                        .family(FontFamily::Monospace),
                                );
                            });
                        });
                        ui.add(
                            egui::Slider::new(&mut self.new_res, 48.0..=768.0)
                                .logarithmic(true)
                                .show_value(false)
                                .trailing_fill(true),
                        );
                        ui.label(
                            RichText::new(
                                "Higher resolution gives more polygons and uses more memory.",
                            )
                            .size(11.0)
                            .color(theme::FAINT),
                        );
                    }
                    _ => {
                        let hint = match dialog {
                            Dialog::Open => "Path to a .gouge document",
                            Dialog::SaveAs => "Where to save the .gouge document",
                            Dialog::ImportObj => "Path to a Wavefront OBJ file",
                            Dialog::ExportObj => "Where to write the OBJ mesh",
                            Dialog::ExportPly => "Where to write the PLY mesh",
                            Dialog::New => "",
                        };
                        ui.label(RichText::new(hint).size(12.0).color(theme::MUTED));
                        let edit = ui.add(
                            egui::TextEdit::singleline(&mut self.dialog_path)
                                .desired_width(f32::INFINITY)
                                .font(FontId::new(12.5, FontFamily::Monospace))
                                .hint_text("path/to/file"),
                        );
                        if dialog == Dialog::ImportObj {
                            ui.label(
                                RichText::new(format!(
                                    "Voxelized at {:.0} voxels per unit (the remesh resolution).",
                                    self.remesh_res
                                ))
                                .size(11.0)
                                .color(theme::FAINT),
                            );
                        }
                        edit.request_focus();
                    }
                }
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let label = match dialog {
                            Dialog::New => "Create",
                            Dialog::SaveAs => "Save",
                            Dialog::ImportObj => "Import",
                            Dialog::ExportObj | Dialog::ExportPly => "Export",
                            Dialog::Open => "Open",
                        };
                        let primary = theme::action_button(ui, "check", label, true, true);
                        if primary.clicked() {
                            confirm = true;
                        }
                        if theme::action_button(ui, "x", "Cancel", false, true).clicked() {
                            close = true;
                        }
                    });
                });
            });
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            close = true;
        }
        if confirm {
            let path = self.dialog_path.trim().to_owned();
            match dialog {
                Dialog::New => {
                    let shape = SHAPE_NAMES[self.new_shape.min(SHAPE_NAMES.len() - 1)];
                    let res = self.new_res;
                    self.create_document(shape, res);
                    close = true;
                }
                Dialog::Open => {
                    if path.is_empty() {
                        self.set_status(StatusKind::Warn, "Enter a path to open.");
                    } else {
                        self.open_document(&path);
                        close = true;
                    }
                }
                Dialog::SaveAs => {
                    if path.is_empty() {
                        self.set_status(StatusKind::Warn, "Enter a path to save.");
                    } else if self.save_document(&path) {
                        close = true;
                    }
                }
                Dialog::ImportObj => {
                    if path.is_empty() {
                        self.set_status(StatusKind::Warn, "Enter an OBJ path to import.");
                    } else {
                        let res = self.remesh_res.round();
                        self.import_obj(&path, res);
                        close = true;
                    }
                }
                Dialog::ExportObj => {
                    if path.is_empty() {
                        self.set_status(StatusKind::Warn, "Enter a path to export.");
                    } else {
                        self.export_mesh(&path, "obj");
                        close = true;
                    }
                }
                Dialog::ExportPly => {
                    if path.is_empty() {
                        self.set_status(StatusKind::Warn, "Enter a path to export.");
                    } else {
                        self.export_mesh(&path, "ply");
                        close = true;
                    }
                }
            }
        }
        if close {
            self.dialog = None;
        }
    }
}

fn segment_button(ui: &mut Ui, label: &str, selected: bool) -> egui::Response {
    let font = FontId::new(12.0, FontFamily::Proportional);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), theme::TEXT);
    let width = (galley.size().x + 20.0).max(44.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 28.0), Sense::click());
    let fill = if selected || response.hovered() {
        theme::SURFACE_3
    } else {
        theme::SURFACE_2
    };
    ui.painter().rect_filled(rect, CornerRadius::same(8), fill);
    let stroke_col = if selected {
        theme::LINE_STRONG
    } else {
        theme::LINE
    };
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(8),
        Stroke::new(1.0_f32, stroke_col),
        StrokeKind::Inside,
    );
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        font,
        if selected { theme::TEXT } else { theme::MUTED },
    );
    response
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

impl eframe::App for EditorApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.ui(ctx);
    }
}
