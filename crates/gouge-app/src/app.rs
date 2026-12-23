//! Gouge editor: the Meridian UI, live viewport, brush inspector and document actions.

use crate::icons::draw_icon;
use crate::theme;
use crate::uv_view::UvCanvas;
use eframe::egui::{
    self, Align, Align2, Color32, ColorImage, CornerRadius, CursorIcon, FontFamily, FontId, Layout,
    Margin, PointerButton, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, TextureHandle,
    TextureOptions, Ui, Vec2,
};
use glam::Vec3;
use gouge_core::bake::{AoDenoiseMode, AoQualityPreset, CageMode, MirrorReuseStats};
use gouge_core::brush::{BrushKind, CURVE_MAX_POINTS};
use gouge_core::doc::{RemeshOptions, SculptDoc, StrokeSession};
use gouge_core::select::SelectMode;
use gouge_core::uv::{parse_udim, udim_label, UV_ISLAND_LIMIT};
use gouge_core::{
    bake_maps, build_shape, encode_gif_with, encode_webp_anim, encode_webp_anim_lossy, load_doc,
    sample_curve, save_doc, voxelize_mesh, write_bake_files, BakeFormat, BakeOptions, BakeView,
    BrushParams, CageBakeOptions, ClipMode, CurveEdit, CurvePoint, DeformAxis, DeformerKind,
    DynamicTopology, ExrCompression, Falloff, FalloffCurve, NormalSpace, ShellSource, SplineCurve,
    ThicknessReport, UvBakeOptions, UvLayout, UvOptions, WebpPreset, SHAPE_NAMES, UV_MAP_NAMES,
    WEBP_QUALITY_MAX, WEBP_QUALITY_MIN,
};
use gouge_mesh::{
    auto_cage, bake_cage_maps, bake_uv_maps, cage_inflate, cage_push, cage_smooth, cage_wire,
    edit_island, ensure_tri_island, export_mask_map, extract_doc_mesh, import_mask_map,
    measure_uv_distortion, merge_islands_resolved, pick_seam_edge, pick_seam_edge_in_view,
    repack_uv, seam_segments, selection_colors, set_island_tile, stitch_edges_resolved,
    strong_pack_uv, unwrap_mesh_with_seams, write_obj_uv, CageHigh, IslandEdit, Mesh, PackCost,
    ResolveStats, StrongPackOptions, UvDistortionReport, UvPackOptions,
};
use gouge_render::{
    render_orbit_frames, render_turntable_frames, turntable_axis_valid, Camera, LineSeg, Material,
    RenderSettings, Renderer, SceneMesh,
};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

const BRUSHES: [(BrushKind, &str, &str); 17] = [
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
        BrushKind::Clay,
        "layers",
        "Clay: build a planar layer toward a plane",
    ),
    (
        BrushKind::Trim,
        "crop",
        "Trim: cut peaks above the tangent plane",
    ),
    (
        BrushKind::Polish,
        "sparkles",
        "Polish: trim and smooth hard edges",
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
    (
        BrushKind::HPolish,
        "sparkle",
        "hPolish: hard polish to the tangent plane",
    ),
    (
        BrushKind::Planar,
        "tab",
        "Planar: flatten to one fixed plane",
    ),
    (
        BrushKind::TrimOuter,
        "zoom-out",
        "Trim outer: cut peaks above the plane",
    ),
    (
        BrushKind::TrimInner,
        "zoom-in",
        "Trim inner: fill valleys below the plane",
    ),
    (
        BrushKind::ClipCurve,
        "split-view",
        "Clip curve: cut along a plane fitted to the stroke",
    ),
    (
        BrushKind::FlattenPlane,
        "square",
        "Flatten by plane: pull to the exact tangent plane",
    ),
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
        BrushKind::Clay => {
            "Builds a flat layer toward a plane in front of the surface. Negative strength cuts."
        }
        BrushKind::Trim => {
            "Cuts peaks above the tangent plane through the brush. Negative strength fills valleys."
        }
        BrushKind::Polish => {
            "Trims toward the tangent plane and relaxes neighbours, rounding hard edges."
        }
        BrushKind::Pinch => "Pulls surface points toward the brush in the tangent plane.",
        BrushKind::Grab => "Moves the surface with the drag. Stroke from one point to another.",
        BrushKind::Mask => "Paints protection that weakens other brushes.",
        BrushKind::Unmask => "Erases protection so brushes work again.",
        BrushKind::HPolish => {
            "Hard polish: clamps peaks and valleys hard to the tangent plane, then barely relaxes."
        }
        BrushKind::Planar => {
            "Planar: pulls the surface to one fixed plane taken at the stroke start."
        }
        BrushKind::TrimOuter => "Trim outer: cuts every peak above the tangent plane.",
        BrushKind::TrimInner => "Trim inner: fills every valley below the tangent plane.",
        BrushKind::ClipCurve => {
            "Clip curve: drag a curved stroke; the solid is cut along the plane fitted to it. Plane cuts the whole solid, Stroke cuts inside the dab radius (works with dynamic topology). Negative strength keeps the other side."
        }
        BrushKind::FlattenPlane => {
            "Flatten by plane: pulls both sides to the exact tangent plane through the brush (no averaged offset)."
        }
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
}

/// Side-panel tabs: each group of controls stays reachable at 900 px height without scrolling.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum InspectorTab {
    Sculpt,
    Paint,
    Uv,
    Topology,
    Deform,
    Shell,
    Subtools,
    Export,
}

impl InspectorTab {
    pub const ALL: [InspectorTab; 8] = [
        InspectorTab::Sculpt,
        InspectorTab::Paint,
        InspectorTab::Uv,
        InspectorTab::Topology,
        InspectorTab::Deform,
        InspectorTab::Shell,
        InspectorTab::Subtools,
        InspectorTab::Export,
    ];

    pub fn label(self) -> &'static str {
        match self {
            InspectorTab::Sculpt => "Sculpt",
            InspectorTab::Paint => "Paint",
            InspectorTab::Uv => "UV",
            InspectorTab::Topology => "Topology",
            InspectorTab::Deform => "Deform",
            InspectorTab::Shell => "Shell",
            InspectorTab::Subtools => "Subtools",
            InspectorTab::Export => "Export",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            InspectorTab::Sculpt => "sculpt",
            InspectorTab::Paint => "paint",
            InspectorTab::Uv => "uv",
            InspectorTab::Topology => "topology",
            InspectorTab::Deform => "deform",
            InspectorTab::Shell => "shell",
            InspectorTab::Subtools => "subtools",
            InspectorTab::Export => "export",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|t| t.name().eq_ignore_ascii_case(name))
    }
}

/// Small palette offered next to the colour picker.
pub const PAINT_PALETTE: [[f32; 3]; 8] = [
    [0.86, 0.36, 0.26],
    [0.90, 0.70, 0.22],
    [0.93, 0.88, 0.78],
    [0.36, 0.72, 0.40],
    [0.20, 0.74, 0.74],
    [0.24, 0.56, 0.84],
    [0.64, 0.42, 0.80],
    [0.16, 0.14, 0.13],
];

struct StrokeDrag {
    session: StrokeSession,
    points: Vec<Vec3>,
    start_hit: Vec3,
    plane_n: Vec3,
    current: Vec3,
    grab: bool,
    blocks: usize,
}

struct ExtractRequest {
    generation: u64,
    volume: gouge_core::Volume,
    deformers: Vec<gouge_core::Deformer>,
    frame: Option<gouge_core::DeformFrame>,
}

struct ExtractDone {
    generation: u64,
    mesh: Mesh,
    ms: f64,
}

/// Mesh extraction worker. The UI thread sends the edited volume and keeps drawing; the worker
/// extracts the triangle mesh and sends it back when it is done.
struct Extractor {
    tx: Sender<ExtractRequest>,
    rx: Receiver<ExtractDone>,
}

impl Extractor {
    fn spawn() -> Self {
        let (tx, req_rx) = mpsc::channel::<ExtractRequest>();
        let (done_tx, rx) = mpsc::channel::<ExtractDone>();
        thread::Builder::new()
            .name("gouge-extract".to_owned())
            .spawn(move || {
                while let Ok(req) = req_rx.recv() {
                    let t = Instant::now();
                    let mut mesh = gouge_mesh::extract_mesh(&req.volume);
                    if let Some(frame) = &req.frame {
                        gouge_mesh::deform_mesh(&mut mesh, &req.deformers, frame);
                    }
                    let ms = t.elapsed().as_secs_f64() * 1000.0;
                    if done_tx
                        .send(ExtractDone {
                            generation: req.generation,
                            mesh,
                            ms,
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .expect("spawn mesh extraction worker");
        Self { tx, rx }
    }
}

/// Which projection a bake uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BakeSpace {
    World,
    Uv,
}

/// Bake mode of the Export tab: field resample (the existing world/UV bakes) or the v1.7.0
/// high-to-low cage bake.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BakeMode {
    Field,
    Cage,
}

impl BakeMode {
    pub fn name(self) -> &'static str {
        match self {
            BakeMode::Field => "field",
            BakeMode::Cage => "cage",
        }
    }

    pub fn parse(s: &str) -> Option<BakeMode> {
        match s.trim().to_ascii_lowercase().as_str() {
            "field" | "resample" | "uv" | "world" => Some(BakeMode::Field),
            "cage" | "high-to-low" | "high_to_low" => Some(BakeMode::Cage),
            _ => None,
        }
    }
}

/// Result of one background turntable export.
struct TurntableDone {
    result: Result<TurntableSummary, String>,
}

/// Byte sizes of the animated turntable encoders from one run (v1.10.0): GIF, lossless WebP
/// and lossy VP8 WebP at the Small (50), Web (75) and Quality (90) presets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WebpBytesReport {
    pub gif: u64,
    pub lossless: u64,
    pub lossy_small: u64,
    pub lossy_web: u64,
    pub lossy_quality: u64,
}

struct TurntableSummary {
    files: Vec<(String, u64)>,
    gif_bytes: u64,
    webp_bytes: u64,
    webp_report: WebpBytesReport,
    lossy_bytes: Option<u64>,
    status: String,
    dir: String,
}

/// Summary of one background bake or colour-map export.
struct BakeSummary {
    files: Vec<(String, u64)>,
    ms: f64,
    status: String,
    dir: String,
    color_only: bool,
    /// Per-map coverage from UV and cage bakes: (map, UDIM tile index, coverage 0..1).
    coverage: Vec<(String, u32, f32)>,
    /// Mirrored-island reuse summary of a UV bake (v1.10.0).
    mirror: Option<MirrorReuseStats>,
}

/// Result of one background map bake.
struct BakeDone {
    result: Result<BakeSummary, String>,
}

/// Active surface-curve tool in the viewport.
#[derive(Clone, Copy, PartialEq, Eq)]
enum CurveTool {
    /// Normal sculpting (no curve tool).
    None,
    /// Clicks on the surface place control points of a new or selected curve.
    Draw,
    /// Drag control points and tangent handles of the selected curve.
    Edit,
}

/// What a curve drag is moving.
#[derive(Clone, Copy, PartialEq, Eq)]
enum CurveDragKind {
    Point,
    InHandle,
    OutHandle,
}

/// One curve drag in progress. The document is edited once, on pointer release; while the
/// pointer is down the overlay draws a preview of the moved point or handle.
struct CurveDrag {
    curve: usize,
    point: usize,
    kind: CurveDragKind,
    /// Original world position of the control point.
    orig_pos: Vec3,
    /// World position of the grabbed control point or handle knob at drag start.
    knob: Vec3,
    /// World point under the pointer where it was pressed (on the camera-facing plane
    /// through `knob`). Deltas are measured from here, so the knob does not jump when egui
    /// starts the drag a few pixels after the press.
    start_hit: Vec3,
    /// Current world point on that plane.
    current: Vec3,
    plane_n: Vec3,
    moved: bool,
}

/// Active painted bake-margin brush (v1.9.0).
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MarginTool {
    None,
    Paint,
    Erase,
}

pub struct EditorApp {
    doc: Option<SculptDoc>,
    mesh: Option<Mesh>,
    mesh_key: u64,
    extractor: Extractor,
    mesh_generation: u64,
    extracting: Option<u64>,
    last_extract_ms: Option<f64>,
    renderer: Option<Result<Renderer, String>>,
    camera: Camera,
    viewport_tex: Option<TextureHandle>,
    viewport_px: [u32; 2],
    viewport_dirty: bool,
    brush: BrushKind,
    radius: f32,
    strength: f32,
    falloff: Falloff,
    /// Control points `[x, y]` of the custom falloff curve editor (x strictly increasing 0..1).
    curve_points: Vec<[f32; 2]>,
    /// Index of the curve control point being dragged, if any.
    curve_drag: Option<usize>,
    /// Screen rectangle of the falloff curve canvas from the last frame (for tests and tooltips).
    curve_canvas_rect: Option<Rect>,
    /// Screen rectangle of the Bake maps button from the last frame.
    bake_button_rect: Option<Rect>,
    /// Screen rectangles of the brush rail buttons from the last frame.
    brush_rects: Vec<(BrushKind, Rect)>,
    /// Screen rectangles of a few named controls from the last frame (for pointer tests).
    pub control_rects: std::collections::HashMap<&'static str, Rect>,
    spacing: f32,
    /// Lazy mouse radius in world units (0 = off).
    lazy: f32,
    material: Material,
    show_floor: bool,
    /// Draw the triangle edges over the shaded viewport mesh.
    wireframe: bool,
    remesh_res: f32,
    path: Option<PathBuf>,
    status: String,
    status_kind: StatusKind,
    dialog: Option<Dialog>,
    new_shape: usize,
    new_res: f32,
    remesh_unit_mm: bool,
    remesh_mm: f32,
    remesh_smooth: u32,
    remesh_snap_grid: bool,
    remesh_project: bool,
    remesh_fill_holes: bool,
    /// Export decimation target triangle ratio; 1.0 means no decimation.
    export_decimate: f32,
    /// Write quad-dominant faces in OBJ and PLY exports.
    export_quads: bool,
    /// Map bake settings and state (Export tab).
    bake_res: u32,
    bake_view: BakeView,
    bake_space: BakeSpace,
    bake_normal: bool,
    bake_ao: bool,
    bake_cavity: bool,
    bake_curvature: bool,
    bake_thickness: bool,
    bake_color: bool,
    bake_format: BakeFormat,
    bake_normal_space: NormalSpace,
    bake_map_res: [u32; 8],
    bake_padding: u32,
    /// Colour map export from the Paint tab.
    color_res: u32,
    color_dir: String,
    /// UV unwrap settings and state (UV tab).
    uv_angle: f32,
    uv_padding: f32,
    uv_atlas: u32,
    unwrap_running: bool,
    unwrap_tx: Sender<Result<UvLayout, String>>,
    unwrap_rx: Receiver<Result<UvLayout, String>>,
    unwrap_status: String,
    unwrap_status_kind: StatusKind,
    unwrap_ms: Option<f64>,
    uv_canvas: UvCanvas,
    bake_dir: String,
    bake_running: bool,
    bake_progress: Arc<AtomicU32>,
    bake_tx: Sender<BakeDone>,
    bake_rx: Receiver<BakeDone>,
    bake_status: String,
    bake_status_kind: StatusKind,
    bake_files: Vec<(String, u64)>,
    bake_last_ms: Option<f64>,
    last_remesh: Option<String>,
    retopo_target: u32,
    retopo_curvature: f32,
    guide_mode: bool,
    guides: Vec<Vec<[f32; 3]>>,
    guide_drag: Option<Vec<[f32; 3]>>,
    retopo_result: Option<gouge_mesh::RetopoResult>,
    retopo_path: Option<PathBuf>,
    group_id: u8,
    group_radius: f32,
    paint_count: u64,
    subtool_name: String,
    inspector_tab: InspectorTab,
    view_mode: String,
    colour_mode: bool,
    paint_color: [f32; 3],
    colour_drag: Option<Vec<Vec3>>,
    cavity_threshold: f32,
    insert_shape_idx: usize,
    insert_path: String,
    insert_use_size: bool,
    insert_size: f32,
    insert_rot: [f32; 3],
    insert_mirror: bool,
    insert_remesh: bool,
    blockout_prompt: String,
    blockout_image: String,
    blockout_seed: u64,
    blockout_res: f32,
    blockout_smooth: u32,
    blockout_mirror: bool,
    blockout_hosted: bool,
    blockout_result: Option<String>,
    smoke_deadline: Option<Instant>,
    smoke_armed: bool,
    drag: Option<StrokeDrag>,
    cursor_world: Option<Vec3>,
    adapter_desc: Option<String>,
    // ---- v1.4: surface curves
    curve_tool: CurveTool,
    selected_curve: usize,
    curve_selected_point: Option<usize>,
    spline_drag: Option<CurveDrag>,
    /// Points of a new curve being drawn: the document gets the curve on the second point.
    curve_draft: Vec<Vec3>,
    /// Viewport rectangle from the last frame (for curve hit testing and tests).
    viewport_rect: Option<Rect>,
    /// The next Draw click starts a new curve instead of appending to the selected curve.
    curve_new: bool,
    // ---- v1.4: dynamic topology (mirrored into the document when changed)
    dyn_topo_enabled: bool,
    dyn_min_radius: f32,
    dyn_max_res: f32,
    dyn_max_steps: u32,
    /// Text of the last dynamic topology refinement, e.g. "res 32 -> 128, 2 steps".
    last_refine: Option<String>,
    // ---- v1.4: mask map import and export (Paint tab)
    mask_res: u32,
    mask_dir: String,
    // ---- v1.4: material preview (cavity and curvature from the mesh)
    preview: bool,
    preview_cavity: f32,
    preview_curvature: f32,
    // ---- v1.5: non-destructive deformers (Deform tab)
    deform_kind: DeformerKind,
    deform_axis: DeformAxis,
    deform_strength: f32,
    deform_selected: Option<usize>,
    // ---- v1.6: clip-curve mode (Sculpt tab)
    clip_mode: ClipMode,
    // ---- v1.5: shell extraction and thickness check (Shell tab)
    shell_thickness: f32,
    shell_smooth: u32,
    shell_source: ShellSource,
    shell_copy: bool,
    shell_result: Option<String>,
    thin_min: f32,
    thin_cavity: f32,
    thin_rays: u8,
    thin_cone: f32,
    thin_mark: bool,
    thin_report: Option<ThicknessReport>,
    // ---- v1.7: cage bake, multi-scale and selective bakes (Export tab)
    bake_mode: BakeMode,
    bake_ao_wide: bool,
    bake_curvature_wide: bool,
    bake_select_only: bool,
    cage_envelope: f32,
    cage_normal: bool,
    cage_ao: bool,
    cage_curvature: bool,
    cage_preview: bool,
    // ---- v1.7: manual seams and UV sets (UV tab)
    seam_tool: bool,
    seam_drag: Option<Vec<Vec3>>,
    // ---- v1.7: lasso and soft selection (Paint tab)
    lasso_tool: bool,
    lasso_mode: SelectMode,
    lasso_feather: f32,
    lasso_drag: Option<Vec<Vec3>>,
    // ---- v1.7: turntable export (Export tab)
    turntable_frames: u32,
    turntable_axis: String,
    turntable_res: u32,
    turntable_running: bool,
    turntable_tx: Sender<TurntableDone>,
    turntable_rx: Receiver<TurntableDone>,
    turntable_status: String,
    turntable_status_kind: StatusKind,
    turntable_files: Vec<(String, u64)>,
    // ---- v1.8: hand UV editing, packing, UDIM tiles
    uv_rotate_to_fit: bool,
    uv_selected_island: usize,
    uv_snap: f32,
    uv_edit_du: f32,
    uv_edit_dv: f32,
    uv_edit_deg: f32,
    uv_edit_scale: f32,
    uv_pack_margin: f32,
    uv_pack_rotate: bool,
    uv_fill_ratio: Option<f32>,
    seam_pick: bool,
    // ---- v1.8: offset-shell cage bake, cone AO
    cage_mode: CageMode,
    bake_margin: f32,
    cage_rays: u32,
    cage_cone: f32,
    ao_cone: bool,
    ao_samples: u32,
    ao_cone_deg: f32,
    ao_denoise: u32,
    bake_coverage: Vec<(String, u32, f32)>,
    // ---- v1.8: turntable orbit path, WebP and per-frame GIF palettes
    turntable_path: String,
    turntable_end: f32,
    turntable_elevation: f32,
    turntable_radius: f32,
    turntable_palette: String,
    // ---- v1.9: chart merge/stitch, cross-tile packing, margins, cage mesh, filters, EXR, tiles
    uv_cross_tile: bool,
    uv_island_b: usize,
    stitch_pick: bool,
    stitch_picks: Vec<(usize, usize)>,
    margin_tool: MarginTool,
    margin_value: f32,
    margin_radius: f32,
    margin_drag: Option<Vec<Vec3>>,
    cage_mesh_push: bool,
    cage_delta: f32,
    cage_drag: Option<Vec<Vec3>>,
    ao_denoise_mode: AoDenoiseMode,
    exr_compression: ExrCompression,
    exr_tiles: Option<u32>,
    tile_res: Vec<(u32, u32)>,
    // ---- v1.10: lossy WebP, distortion re-solve, strong packer, mirror reuse, material names
    tt_webp_lossy: bool,
    tt_webp_quality: u8,
    turntable_webp: Option<WebpBytesReport>,
    uv_auto_resolve: bool,
    uv_resolve: Option<ResolveStats>,
    uv_resolve_kind: String,
    uv_revert_snapshot: Option<UvLayout>,
    uv_pack_strong: bool,
    uv_pack_tiles: u32,
    uv_pack_cost: Option<PackCost>,
    bake_material_on: bool,
    bake_material_name: String,
    bake_mirror_reuse: bool,
    bake_mirror: Option<MirrorReuseStats>,
}

/// Status suffix describing the auto re-solve after a merge or stitch (v1.10.0).
fn resolve_note(auto: bool, r: Option<&ResolveStats>) -> String {
    match (auto, r) {
        (true, Some(st)) => format!(
            "; auto re-solve island {}: angle {:.3} -> {:.3}, area {:.3} -> {:.3} (total {:.3}/{:.3} -> {:.3}/{:.3})",
            st.island,
            st.angle_before,
            st.angle_after,
            st.area_before,
            st.area_after,
            st.total_angle_before,
            st.total_area_before,
            st.total_angle_after,
            st.total_area_after
        ),
        (true, None) => "; auto re-solve skipped (solver kept the merged layout)".to_owned(),
        (false, _) => String::new(),
    }
}

impl Default for EditorApp {
    fn default() -> Self {
        Self::new()
    }
}

impl EditorApp {
    pub fn new() -> Self {
        let (bake_tx, bake_rx) = mpsc::channel::<BakeDone>();
        let (unwrap_tx, unwrap_rx) = mpsc::channel::<Result<UvLayout, String>>();
        let (turntable_tx, turntable_rx) = mpsc::channel::<TurntableDone>();
        Self {
            doc: None,
            mesh: None,
            mesh_key: 0,
            extractor: Extractor::spawn(),
            mesh_generation: 0,
            extracting: None,
            last_extract_ms: None,
            renderer: None,
            camera: Camera::default(),
            viewport_tex: None,
            viewport_px: [0, 0],
            viewport_dirty: false,
            brush: BrushKind::Draw,
            radius: 0.1,
            strength: 0.6,
            falloff: Falloff::Smooth,
            curve_points: preset_curve_points(Falloff::Smooth),
            curve_drag: None,
            curve_canvas_rect: None,
            bake_button_rect: None,
            brush_rects: Vec::new(),
            control_rects: std::collections::HashMap::new(),
            spacing: 0.25,
            lazy: 0.0,
            material: Material::Clay,
            show_floor: true,
            wireframe: false,
            remesh_res: 192.0,
            path: None,
            status: "Ready. Create a sculpt or open a .gouge file.".to_owned(),
            status_kind: StatusKind::Info,
            dialog: None,
            new_shape: 3,
            new_res: 192.0,
            remesh_unit_mm: false,
            remesh_mm: 100.0 / 192.0,
            remesh_smooth: 0,
            remesh_snap_grid: false,
            remesh_project: false,
            remesh_fill_holes: false,
            export_decimate: 1.0,
            export_quads: false,
            bake_res: 1024,
            bake_view: BakeView::Front,
            bake_space: BakeSpace::World,
            bake_normal: true,
            bake_ao: true,
            bake_cavity: true,
            bake_curvature: false,
            bake_thickness: false,
            bake_color: false,
            bake_format: BakeFormat::Png8,
            bake_normal_space: NormalSpace::Tangent,
            bake_map_res: [0; 8],
            bake_padding: 4,
            color_res: 1024,
            color_dir: "bake".to_owned(),
            uv_angle: gouge_core::uv::DEFAULT_ANGLE_DEG,
            uv_padding: gouge_core::uv::DEFAULT_PADDING,
            uv_atlas: gouge_core::uv::DEFAULT_ATLAS,
            unwrap_running: false,
            unwrap_tx,
            unwrap_rx,
            unwrap_status: String::new(),
            unwrap_status_kind: StatusKind::Info,
            unwrap_ms: None,
            uv_canvas: UvCanvas::new(),
            bake_dir: "bake".to_owned(),
            bake_running: false,
            bake_progress: Arc::new(AtomicU32::new(0)),
            bake_tx,
            bake_rx,
            bake_status: String::new(),
            bake_status_kind: StatusKind::Info,
            bake_files: Vec::new(),
            bake_last_ms: None,
            last_remesh: None,
            retopo_target: 2000,
            retopo_curvature: 0.5,
            guide_mode: false,
            guides: Vec::new(),
            guide_drag: None,
            retopo_result: None,
            retopo_path: None,
            group_id: 1,
            group_radius: 0.1,
            paint_count: 0,
            subtool_name: String::new(),
            inspector_tab: InspectorTab::Sculpt,
            view_mode: "clay".to_owned(),
            colour_mode: false,
            paint_color: PAINT_PALETTE[0],
            colour_drag: None,
            cavity_threshold: 1.0,
            insert_shape_idx: 0,
            insert_path: String::new(),
            insert_use_size: false,
            insert_size: 0.3,
            insert_rot: [0.0, 0.0, 0.0],
            insert_mirror: false,
            insert_remesh: true,
            blockout_prompt: "mushroom house".to_owned(),
            blockout_image: String::new(),
            blockout_seed: 0,
            blockout_res: 96.0,
            blockout_smooth: 1,
            blockout_mirror: false,
            blockout_hosted: false,
            blockout_result: None,
            smoke_deadline: None,
            smoke_armed: false,
            drag: None,
            cursor_world: None,
            adapter_desc: None,
            curve_tool: CurveTool::None,
            selected_curve: 0,
            curve_selected_point: None,
            spline_drag: None,
            curve_draft: Vec::new(),
            viewport_rect: None,
            curve_new: false,
            dyn_topo_enabled: false,
            dyn_min_radius: 4.0,
            dyn_max_res: 1024.0,
            dyn_max_steps: 3,
            last_refine: None,
            mask_res: 1024,
            mask_dir: "mask".to_owned(),
            preview: false,
            preview_cavity: 0.7,
            preview_curvature: 0.6,
            deform_kind: DeformerKind::Twist,
            deform_axis: DeformAxis::Y,
            deform_strength: 0.5,
            deform_selected: None,
            clip_mode: ClipMode::Plane,
            shell_thickness: 0.05,
            shell_smooth: 1,
            shell_source: ShellSource::Mask,
            shell_copy: true,
            shell_result: None,
            thin_min: 0.04,
            thin_cavity: 1.0,
            thin_rays: 5,
            thin_cone: 30.0,
            thin_mark: false,
            thin_report: None,
            bake_mode: BakeMode::Field,
            bake_ao_wide: false,
            bake_curvature_wide: false,
            bake_select_only: false,
            cage_envelope: 0.05,
            cage_normal: true,
            cage_ao: true,
            cage_curvature: true,
            cage_preview: false,
            seam_tool: false,
            seam_drag: None,
            lasso_tool: false,
            lasso_mode: SelectMode::Replace,
            lasso_feather: 0.0,
            lasso_drag: None,
            turntable_frames: 24,
            turntable_axis: "y".to_owned(),
            turntable_res: 512,
            turntable_running: false,
            turntable_tx,
            turntable_rx,
            turntable_status: String::new(),
            turntable_status_kind: StatusKind::Info,
            turntable_files: Vec::new(),
            uv_rotate_to_fit: true,
            uv_selected_island: 0,
            uv_snap: 0.0,
            uv_edit_du: 0.0,
            uv_edit_dv: 0.0,
            uv_edit_deg: 15.0,
            uv_edit_scale: 1.1,
            uv_pack_margin: 2.0,
            uv_pack_rotate: true,
            uv_fill_ratio: None,
            seam_pick: false,
            cage_mode: CageMode::Ray,
            bake_margin: 0.0,
            cage_rays: 5,
            cage_cone: 20.0,
            ao_cone: false,
            ao_samples: gouge_core::bake::DEFAULT_AO_SAMPLES,
            ao_cone_deg: 60.0,
            ao_denoise: 1,
            bake_coverage: Vec::new(),
            turntable_path: "spin".to_owned(),
            turntable_end: 360.0,
            turntable_elevation: 15.0,
            turntable_radius: 0.0,
            turntable_palette: "global".to_owned(),
            uv_cross_tile: false,
            uv_island_b: 1,
            stitch_pick: false,
            stitch_picks: Vec::new(),
            margin_tool: MarginTool::None,
            margin_value: 0.1,
            margin_radius: 0.15,
            margin_drag: None,
            cage_mesh_push: false,
            cage_delta: 0.02,
            cage_drag: None,
            ao_denoise_mode: AoDenoiseMode::Bilateral,
            exr_compression: ExrCompression::None,
            exr_tiles: None,
            tile_res: Vec::new(),
            tt_webp_lossy: false,
            tt_webp_quality: 75,
            turntable_webp: None,
            uv_auto_resolve: true,
            uv_resolve: None,
            uv_resolve_kind: String::new(),
            uv_revert_snapshot: None,
            uv_pack_strong: false,
            uv_pack_tiles: 0,
            uv_pack_cost: None,
            bake_material_on: false,
            bake_material_name: "material".to_owned(),
            bake_mirror_reuse: true,
            bake_mirror: None,
        }
    }

    fn set_status(&mut self, kind: StatusKind, text: impl Into<String>) {
        self.status_kind = kind;
        self.status = text.into();
    }

    /// Send the current volume to the extraction worker. The UI keeps running; the new mesh is
    /// installed when the worker finishes.
    fn request_mesh(&mut self) {
        if let Some(doc) = &self.doc {
            self.mesh_generation = self.mesh_generation.wrapping_add(1);
            let generation = self.mesh_generation;
            self.extracting = Some(generation);
            let _ = self.extractor.tx.send(ExtractRequest {
                generation,
                volume: doc.volume.clone(),
                deformers: doc.deformers().to_vec(),
                frame: gouge_mesh::deform_frame(&doc.volume),
            });
            self.viewport_dirty = true;
        } else {
            self.mesh = None;
            self.extracting = None;
        }
    }

    fn install_mesh(&mut self, done: ExtractDone) {
        self.mesh = Some(done.mesh);
        self.mesh_key = self.mesh_key.wrapping_add(1);
        self.extracting = None;
        self.last_extract_ms = Some(done.ms);
        self.viewport_dirty = true;
    }

    fn poll_mesh(&mut self) {
        while let Ok(done) = self.extractor.rx.try_recv() {
            if Some(done.generation) == self.extracting && done.generation == self.mesh_generation {
                self.install_mesh(done);
            }
        }
    }

    fn apply_bake(&mut self, done: BakeDone) {
        self.bake_running = false;
        match done.result {
            Ok(sum) => {
                self.bake_files = sum.files.clone();
                self.bake_last_ms = Some(sum.ms);
                self.bake_coverage = sum.coverage.clone();
                self.bake_mirror = sum.mirror;
                self.bake_status = sum.status;
                self.bake_status_kind = StatusKind::Good;
                if sum.color_only {
                    self.set_status(
                        StatusKind::Good,
                        format!("Exported colour map to {}.", sum.dir),
                    );
                } else {
                    self.set_status(
                        StatusKind::Good,
                        format!("Baked {} map(s) to {}.", sum.files.len(), sum.dir),
                    );
                }
            }
            Err(e) => {
                self.bake_status = e.clone();
                self.bake_status_kind = StatusKind::Error;
                self.set_status(StatusKind::Error, format!("Bake failed: {e}"));
            }
        }
    }

    fn poll_bake(&mut self, ctx: &egui::Context) {
        while let Ok(done) = self.bake_rx.try_recv() {
            self.apply_bake(done);
        }
        if self.bake_running {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
    }

    /// True while the background bake worker is running.
    pub fn is_baking(&self) -> bool {
        self.bake_running
    }

    /// Block until the current bake finishes (used by tests and screenshots).
    pub fn wait_for_bake(&mut self) {
        while self.bake_running {
            match self.bake_rx.recv() {
                Ok(done) => self.apply_bake(done),
                Err(_) => {
                    self.bake_running = false;
                    break;
                }
            }
        }
    }

    /// Map bake status text (for tests).
    pub fn bake_status(&self) -> &str {
        &self.bake_status
    }

    /// The last bake error, when the last bake failed.
    pub fn bake_error(&self) -> Result<(), String> {
        if self.bake_status_kind == StatusKind::Error {
            Err(self.bake_status.clone())
        } else {
            Ok(())
        }
    }

    /// Names and sizes of the maps from the last bake.
    pub fn baked_files(&self) -> &[(String, u64)] {
        &self.bake_files
    }

    /// Set the bake output folder (for tests and demos).
    pub fn set_bake_dir(&mut self, dir: &str) {
        self.bake_dir = dir.to_owned();
    }

    /// Set the bake resolution and view (for tests and demos).
    pub fn set_bake_options(&mut self, res: u32, view: BakeView) {
        self.bake_res = res;
        self.bake_view = view;
    }

    /// Select the world-space or UV-space bake (for tests and screenshots).
    pub fn set_bake_space(&mut self, space: BakeSpace) {
        self.bake_space = space;
    }

    /// Set the UV bake options (for tests and screenshots).
    pub fn set_uv_bake_options(&mut self, res: u32, format: BakeFormat, normal_space: NormalSpace) {
        self.bake_res = res;
        self.bake_format = format;
        self.bake_normal_space = normal_space;
    }

    /// Select the UV bake maps (for tests and screenshots).
    pub fn set_uv_bake_maps(
        &mut self,
        normal: bool,
        ao: bool,
        cavity: bool,
        curvature: bool,
        thickness: bool,
        color: bool,
    ) {
        self.bake_normal = normal;
        self.bake_ao = ao;
        self.bake_cavity = cavity;
        self.bake_curvature = curvature;
        self.bake_thickness = thickness;
        self.bake_color = color;
    }

    /// Set per-map resolution overrides in `UV_MAP_NAMES` order (0 = use the default). The
    /// six base maps are set; the wide maps keep their current override (0 by default).
    pub fn set_bake_map_res(&mut self, map_res: [u32; 6]) {
        self.bake_map_res[..6].copy_from_slice(&map_res);
    }

    /// Set the UV unwrap settings (for tests and screenshots).
    pub fn set_uv_options(&mut self, angle_deg: f32, padding_px: f32, atlas_size: u32) {
        self.uv_angle = angle_deg;
        self.uv_padding = padding_px;
        self.uv_atlas = atlas_size;
    }

    /// Start an automatic UV unwrap of the active level in the background.
    pub fn do_unwrap(&mut self) {
        if self.unwrap_running {
            return;
        }
        let Some(doc) = &self.doc else {
            self.unwrap_status = "Create a sculpt first.".to_owned();
            self.unwrap_status_kind = StatusKind::Warn;
            self.set_status(StatusKind::Warn, "Create a sculpt first.");
            return;
        };
        let opts = UvOptions {
            angle_deg: self.uv_angle,
            atlas_size: self.uv_atlas,
            padding_px: self.uv_padding,
            iterations: gouge_core::uv::DEFAULT_ITERATIONS,
            rotate_to_fit: self.uv_rotate_to_fit,
        };
        if let Err(e) = opts.validate() {
            self.unwrap_status = e.clone();
            self.unwrap_status_kind = StatusKind::Warn;
            self.set_status(StatusKind::Warn, e);
            return;
        }
        let snapshot = doc.clone();
        let tx = self.unwrap_tx.clone();
        self.unwrap_running = true;
        self.unwrap_status = "Unwrapping...".to_owned();
        self.unwrap_status_kind = StatusKind::Info;
        let spawned = thread::Builder::new()
            .name("gouge-unwrap".to_owned())
            .spawn(move || {
                let mesh = extract_doc_mesh(&snapshot, false);
                // Painted seams on the active subtool cut the unwrap in addition to the
                // automatic angle seams.
                let seams = snapshot.seams().to_vec();
                let _ = tx.send(unwrap_mesh_with_seams(&mesh, &opts, &seams));
            });
        if let Err(e) = spawned {
            self.unwrap_running = false;
            self.unwrap_status = format!("Cannot start unwrap worker: {e}");
            self.unwrap_status_kind = StatusKind::Error;
            self.set_status(StatusKind::Error, self.unwrap_status.clone());
        }
    }

    fn apply_unwrap(&mut self, result: Result<UvLayout, String>) {
        self.unwrap_running = false;
        match result {
            Ok(layout) => {
                let islands = layout.islands.len();
                let tris = layout.triangles;
                let distortion = layout.angle_distortion;
                let density = layout.texel_density;
                let ms = layout.ms;
                let fallback = layout.fallback_islands;
                if let Some(doc) = &mut self.doc {
                    if let Err(e) = doc.set_uv_layout(layout) {
                        self.unwrap_status = e.clone();
                        self.unwrap_status_kind = StatusKind::Error;
                        self.set_status(StatusKind::Error, e);
                        return;
                    }
                }
                self.unwrap_ms = Some(ms);
                self.uv_fill_ratio = None;
                self.uv_selected_island = 0;
                self.uv_canvas.invalidate();
                self.bake_status.clear();
                self.unwrap_status = format!(
                    "Unwrapped {tris} triangles into {islands} islands in {ms:.0} ms: mean distortion {distortion:.3}, {density:.1} px/unit at {} px.",
                    self.uv_atlas
                );
                self.unwrap_status_kind = StatusKind::Good;
                let mut msg =
                    format!("Unwrapped {tris} triangles into {islands} islands in {ms:.0} ms.");
                if fallback > 0 {
                    msg.push_str(&format!(" {fallback} island(s) used planar fallback."));
                }
                self.set_status(StatusKind::Good, msg);
            }
            Err(e) => {
                self.unwrap_status = e.clone();
                self.unwrap_status_kind = StatusKind::Error;
                self.set_status(StatusKind::Error, format!("Unwrap failed: {e}"));
            }
        }
    }

    /// Block until the background unwrap finishes (used by tests and screenshots).
    pub fn wait_for_unwrap(&mut self) {
        while self.unwrap_running {
            match self.unwrap_rx.recv() {
                Ok(result) => self.apply_unwrap(result),
                Err(_) => {
                    self.unwrap_running = false;
                    break;
                }
            }
        }
    }

    fn poll_unwrap(&mut self, ctx: &egui::Context) {
        while let Ok(result) = self.unwrap_rx.try_recv() {
            self.apply_unwrap(result);
        }
        if self.unwrap_running {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
    }

    /// True while the background unwrap worker is running.
    pub fn is_unwrapping(&self) -> bool {
        self.unwrap_running
    }

    /// Unwrap status text (for tests).
    pub fn unwrap_status(&self) -> &str {
        &self.unwrap_status
    }

    /// True when the active subtool has a saved UV layout.
    pub fn has_uv(&self) -> bool {
        self.doc.as_ref().is_some_and(|d| d.uv_layout().is_some())
    }

    /// UV layout of the active subtool, when present.
    pub fn uv_layout(&self) -> Option<&UvLayout> {
        self.doc.as_ref().and_then(|d| d.uv_layout())
    }

    /// Remove the UV layout of the active subtool (undoable).
    pub fn clear_uvs(&mut self) {
        let Some(doc) = &mut self.doc else {
            return;
        };
        match doc.clear_uv_layout() {
            Ok(()) => {
                self.uv_canvas.invalidate();
                self.unwrap_ms = None;
                self.unwrap_status = "UV layout cleared.".to_owned();
                self.unwrap_status_kind = StatusKind::Info;
                self.set_status(StatusKind::Info, "Cleared the UV layout.");
            }
            Err(e) => {
                self.unwrap_status = e.clone();
                self.unwrap_status_kind = StatusKind::Error;
                self.set_status(StatusKind::Error, e);
            }
        }
    }

    // ------------------------------------------------------ v1.7 UV sets, seams, lasso, turntable

    /// Number of UV sets on the active subtool.
    pub fn uv_set_count(&self) -> usize {
        self.doc.as_ref().map(|d| d.uv_set_count()).unwrap_or(0)
    }

    /// Active UV set index of the active subtool.
    pub fn active_uv_set(&self) -> usize {
        self.doc.as_ref().map(|d| d.active_uv_set()).unwrap_or(0)
    }

    /// Add a new UV set to the active subtool by duplicating the active layout (or unwrap
    /// first when there is no layout yet). Undoable; the new set becomes active.
    pub fn do_new_uv_set(&mut self) -> bool {
        let Some(doc) = &mut self.doc else {
            self.set_status(StatusKind::Warn, "Create a sculpt first.");
            return false;
        };
        let Some(layout) = doc.uv_layout().cloned() else {
            self.unwrap_status = "Unwrap first; then New set adds another UV set.".to_owned();
            self.unwrap_status_kind = StatusKind::Warn;
            self.set_status(
                StatusKind::Warn,
                "Unwrap first; then New set adds another UV set.",
            );
            return false;
        };
        match doc.add_uv_set(layout) {
            Ok(idx) => {
                self.uv_canvas.invalidate();
                self.unwrap_status = format!(
                    "Added UV set {idx}: {} set(s) now, set {idx} is active.",
                    doc.uv_set_count()
                );
                self.unwrap_status_kind = StatusKind::Good;
                self.set_status(StatusKind::Good, self.unwrap_status.clone());
                true
            }
            Err(e) => {
                self.unwrap_status = e.clone();
                self.unwrap_status_kind = StatusKind::Error;
                self.set_status(StatusKind::Error, e);
                false
            }
        }
    }

    /// Make UV set `index` the active set (the set export and baking use by default).
    pub fn do_activate_uv_set(&mut self, index: usize) -> bool {
        let Some(doc) = &mut self.doc else {
            return false;
        };
        match doc.activate_uv_set(index) {
            Ok(_) => {
                self.uv_canvas.invalidate();
                self.bake_status.clear();
                self.unwrap_status =
                    format!("Active UV set {} of {}.", index + 1, doc.uv_set_count());
                self.unwrap_status_kind = StatusKind::Info;
                true
            }
            Err(e) => {
                self.unwrap_status = e.clone();
                self.unwrap_status_kind = StatusKind::Error;
                self.set_status(StatusKind::Error, e);
                false
            }
        }
    }

    /// Remove UV set `index` from the active subtool.
    pub fn do_remove_uv_set(&mut self, index: usize) -> bool {
        let Some(doc) = &mut self.doc else {
            return false;
        };
        match doc.remove_uv_set(index) {
            Ok(()) => {
                self.uv_canvas.invalidate();
                self.bake_status.clear();
                self.unwrap_status = format!(
                    "Removed UV set {}; {} set(s) left.",
                    index + 1,
                    doc.uv_set_count()
                );
                self.unwrap_status_kind = StatusKind::Info;
                self.set_status(StatusKind::Info, self.unwrap_status.clone());
                true
            }
            Err(e) => {
                self.unwrap_status = e.clone();
                self.unwrap_status_kind = StatusKind::Error;
                self.set_status(StatusKind::Error, e);
                false
            }
        }
    }

    // ------------------------------------------------------ v1.8 hand UV editing, packing, UDIM

    /// Set the hand UV editing options (tests and screenshots): selected island, UV snap
    /// step, pack margin in pixels, pack rotate-to-fit and unwrap rotate-to-fit.
    pub fn set_uv_edit_options(
        &mut self,
        island: usize,
        snap: f32,
        pack_margin: f32,
        pack_rotate: bool,
        rotate_to_fit: bool,
    ) -> Result<(), String> {
        if !(snap.is_finite() && snap >= 0.0) {
            return Err("UV snap step must be a finite number >= 0".to_owned());
        }
        if !(pack_margin.is_finite() && (0.0..=32.0).contains(&pack_margin)) {
            return Err(format!("pack margin {pack_margin} is outside 0..=32 px"));
        }
        self.uv_selected_island = island;
        self.uv_snap = snap;
        self.uv_pack_margin = pack_margin;
        self.uv_pack_rotate = pack_rotate;
        self.uv_rotate_to_fit = rotate_to_fit;
        Ok(())
    }

    // ------------------------------------------------------ v1.9 merge/stitch, margins, cage, filters

    /// Set the v1.9 UV editing options: second island for merging (B), cross-tile packing and
    /// the stitch edge pick tool (tests and screenshots).
    pub fn set_uv_v19_options(
        &mut self,
        island_b: usize,
        cross_tile: bool,
        stitch_pick: bool,
    ) -> Result<(), String> {
        self.uv_island_b = island_b;
        self.uv_cross_tile = cross_tile;
        self.set_stitch_pick(stitch_pick);
        Ok(())
    }

    /// Second island index used by the Merge button.
    pub fn uv_island_b(&self) -> usize {
        self.uv_island_b
    }

    /// True when the packer runs across the whole used tile grid.
    pub fn uv_cross_tile(&self) -> bool {
        self.uv_cross_tile
    }

    // ------------------------------------------------------ v1.10 distortion, strong pack, WebP

    /// Set the v1.10 UV options: auto re-solve after merge/stitch, the cost-based strong packer
    /// and its tile count (0 = the used tiles / single tile, or 2, 4 or 8 tiles).
    pub fn set_uv_v110_options(
        &mut self,
        auto_resolve: bool,
        strong_pack: bool,
        pack_tiles: u32,
    ) -> Result<(), String> {
        if !matches!(pack_tiles, 0 | 2 | 4 | 8) {
            return Err(format!(
                "strong packer tile count {pack_tiles} is outside 0, 2, 4, 8"
            ));
        }
        self.uv_auto_resolve = auto_resolve;
        self.uv_pack_strong = strong_pack;
        self.uv_pack_tiles = pack_tiles;
        Ok(())
    }

    /// Set island A (the selected island) and island B for Merge (tests and screenshots).
    pub fn set_uv_merge_pair(&mut self, a: usize, b: usize) -> Result<(), String> {
        if a == b {
            return Err(format!("merge needs two different islands (both are {a})"));
        }
        self.uv_selected_island = a;
        self.uv_island_b = b;
        Ok(())
    }

    /// True when a merge or stitch can be reverted to the layout before the auto re-solve.
    pub fn uv_can_revert(&self) -> bool {
        self.uv_revert_snapshot.is_some()
    }

    /// Revert the last merge or stitch with its auto re-solve: the UV layout returns to the
    /// snapshot taken before the merge/stitch (undoable as one UV edit).
    pub fn uv_revert_resolve(&mut self) -> bool {
        let Some(snapshot) = self.uv_revert_snapshot.clone() else {
            self.set_uv_edit_status(
                StatusKind::Warn,
                "Nothing to revert: merge or stitch first (with Auto re-solve on).",
            );
            return false;
        };
        let kind = if self.uv_resolve_kind.is_empty() {
            "re-solve".to_owned()
        } else {
            self.uv_resolve_kind.clone()
        };
        let ok = self.finish_uv_edit(
            snapshot,
            "revert UV re-solve",
            format!("Reverted the {kind} and its auto re-solve: UV layout restored to before the merge/stitch."),
        );
        if ok {
            self.uv_revert_snapshot = None;
            self.uv_resolve = None;
            self.uv_resolve_kind.clear();
            self.uv_fill_ratio = None;
            self.uv_pack_cost = None;
        }
        ok
    }

    /// Before/after numbers of the last auto re-solve (merge or stitch).
    pub fn uv_resolve_stats(&self) -> Option<&ResolveStats> {
        self.uv_resolve.as_ref()
    }

    /// Angle and area distortion of every island and of the whole active UV layout (v1.10.0).
    pub fn current_uv_distortion(&self) -> Option<UvDistortionReport> {
        let doc = self.doc.as_ref()?;
        let uv = doc.uv_layout()?;
        let fallback;
        let mesh = match &self.mesh {
            Some(m) => m,
            None => {
                fallback = extract_doc_mesh(doc, false);
                &fallback
            }
        };
        Some(measure_uv_distortion(mesh, uv))
    }

    /// Cost breakdown of the last strong pack (`None` for the v1.9 shelf packer).
    pub fn uv_pack_cost(&self) -> Option<&PackCost> {
        self.uv_pack_cost.as_ref()
    }

    /// Set the v1.10 turntable options: write the lossy VP8 WebP next to the lossless one
    /// (lossless stays the default) and its quality (50 to 95).
    pub fn set_turntable_v110_options(&mut self, lossy: bool, quality: u8) -> Result<(), String> {
        if !(WEBP_QUALITY_MIN..=WEBP_QUALITY_MAX).contains(&quality) {
            return Err(format!(
                "lossy WebP quality {quality} is outside {WEBP_QUALITY_MIN}..={WEBP_QUALITY_MAX}"
            ));
        }
        self.tt_webp_lossy = lossy;
        self.tt_webp_quality = quality;
        Ok(())
    }

    /// Byte sizes of the last turntable run: GIF, lossless WebP and lossy WebP at the Small,
    /// Web and Quality presets.
    pub fn turntable_webp_report(&self) -> Option<WebpBytesReport> {
        self.turntable_webp
    }

    /// Set the v1.10 bake options: per-material file names (`Some`) and mirrored-island reuse.
    pub fn set_bake_v110_options(&mut self, material: Option<&str>, mirror_reuse: bool) {
        self.bake_material_on = material.is_some();
        if let Some(m) = material {
            self.bake_material_name = m.to_owned();
        }
        self.bake_mirror_reuse = mirror_reuse;
    }

    /// Mirrored-island reuse summary of the last UV bake.
    pub fn bake_mirror_stats(&self) -> Option<&MirrorReuseStats> {
        self.bake_mirror.as_ref()
    }

    fn bake_material_name_opt(&self) -> Option<String> {
        if self.bake_material_on {
            let t = self.bake_material_name.trim();
            Some(if t.is_empty() {
                "material".to_owned()
            } else {
                t.to_owned()
            })
        } else {
            None
        }
    }

    /// Turn the stitch edge pick tool on or off. With it on, two clicks on mesh edges in the
    /// viewport pick the two edges to stitch; the tool turns itself off after the second pick.
    pub fn set_stitch_pick(&mut self, on: bool) {
        self.stitch_pick = on;
        if on {
            self.seam_tool = false;
            self.seam_drag = None;
            self.seam_pick = false;
            self.lasso_tool = false;
            self.lasso_drag = None;
            self.stitch_picks.clear();
            self.margin_tool = MarginTool::None;
            self.margin_drag = None;
            self.cage_mesh_push = false;
            self.cage_drag = None;
            self.curve_tool = CurveTool::None;
            self.guide_mode = false;
            self.colour_mode = false;
            self.set_status(
                StatusKind::Info,
                "Stitch: click a mesh edge on the first island, then an edge on the second island.",
            );
        }
    }

    /// True while the stitch edge pick tool is on.
    pub fn stitch_pick_active(&self) -> bool {
        self.stitch_pick
    }

    /// Picked stitch edges as `(triangle, edge slot)` pairs (0 to 2).
    pub fn stitch_picks(&self) -> &[(usize, usize)] {
        &self.stitch_picks
    }

    /// Set the stitch edge picks directly (tests and scripted stitching): up to two
    /// `(triangle, edge slot)` pairs; two picks close the pick tool.
    pub fn set_stitch_picks(&mut self, picks: &[(usize, usize)]) -> Result<(), String> {
        if picks.len() > 2 {
            return Err("stitch accepts at most two picked edges".to_owned());
        }
        for &(tri, slot) in picks {
            if slot > 2 {
                return Err(format!("triangle edge slot {slot} is outside 0..=2"));
            }
            if let Some(uv) = self.doc.as_ref().and_then(|d| d.uv_layout()) {
                if tri >= uv.triangles {
                    return Err(format!(
                        "stitch edge triangle {tri} is out of range ({} triangles)",
                        uv.triangles
                    ));
                }
            }
        }
        self.stitch_picks = picks.to_vec();
        if self.stitch_picks.len() == 2 {
            self.stitch_pick = false;
        }
        Ok(())
    }

    /// Remove the picked stitch edges.
    pub fn do_clear_stitch_picks(&mut self) -> bool {
        let had = !self.stitch_picks.is_empty();
        self.stitch_picks.clear();
        if had {
            self.set_status(StatusKind::Info, "Cleared stitch edge picks.");
        }
        had
    }

    /// Merge the selected island (A) and the second island (B) into one chart when they share
    /// a 3D mesh edge (undoable). Reports the island count before and after.
    pub fn do_merge_islands(&mut self) -> bool {
        let Some((mesh, mut uv)) = self.uv_edit_begin() else {
            return false;
        };
        let n = uv.islands.len();
        if n < 2 {
            self.set_uv_edit_status(StatusKind::Warn, "Need at least two UV islands to merge.");
            return false;
        }
        let a = self.uv_selected_island.min(n - 1);
        let b = self.uv_island_b.min(n - 1);
        if a == b {
            self.set_uv_edit_status(
                StatusKind::Warn,
                format!("Islands A and B are both {a}: pick two different islands to merge."),
            );
            return false;
        }
        let before = uv.clone();
        let auto = self.uv_auto_resolve;
        match merge_islands_resolved(&mesh, &mut uv, a, b, auto) {
            Ok((res, resolve)) => {
                self.uv_selected_island = res.island;
                self.uv_island_b = if res.islands_after > 1 {
                    (res.island + 1) % res.islands_after
                } else {
                    0
                };
                let mut status = format!(
                    "Merged islands {a} and {b}: {} -> {} charts ({} triangles, UV scale {:.3}, rotation {:+.1} deg)",
                    res.islands_before,
                    res.islands_after,
                    res.triangles_merged,
                    res.uv_scale,
                    res.uv_rotation_deg
                );
                status.push_str(&resolve_note(auto, resolve.as_ref()));
                self.uv_resolve = resolve;
                self.uv_resolve_kind = "merge".to_owned();
                self.uv_revert_snapshot = if auto { Some(before) } else { None };
                self.uv_fill_ratio = None;
                self.uv_pack_cost = None;
                self.finish_uv_edit(uv, "merge UV islands", status)
            }
            Err(e) => {
                self.set_uv_edit_status(StatusKind::Error, e);
                false
            }
        }
    }

    /// Stitch the two picked edges into one chart (undoable). Reports the island count before
    /// and after.
    pub fn do_stitch_edges(&mut self) -> bool {
        let Some((mesh, mut uv)) = self.uv_edit_begin() else {
            return false;
        };
        if self.stitch_picks.len() != 2 {
            self.set_uv_edit_status(
                StatusKind::Warn,
                format!(
                    "Stitch needs two picked edges ({} picked): click Pick, then two edges in the viewport.",
                    self.stitch_picks.len()
                ),
            );
            return false;
        }
        let (edge_a, edge_b) = (self.stitch_picks[0], self.stitch_picks[1]);
        let before = uv.clone();
        let auto = self.uv_auto_resolve;
        match stitch_edges_resolved(&mesh, &mut uv, edge_a, edge_b, auto) {
            Ok((res, resolve)) => {
                self.stitch_picks.clear();
                self.uv_selected_island = res.island;
                let mut status = format!(
                    "Stitched edges: {} -> {} charts ({} triangles, UV scale {:.3}, rotation {:+.1} deg)",
                    res.islands_before,
                    res.islands_after,
                    res.triangles_merged,
                    res.uv_scale,
                    res.uv_rotation_deg
                );
                status.push_str(&resolve_note(auto, resolve.as_ref()));
                self.uv_resolve = resolve;
                self.uv_resolve_kind = "stitch".to_owned();
                self.uv_revert_snapshot = if auto { Some(before) } else { None };
                self.uv_fill_ratio = None;
                self.uv_pack_cost = None;
                self.finish_uv_edit(uv, "stitch UV edges", status)
            }
            Err(e) => {
                self.set_uv_edit_status(StatusKind::Error, e);
                false
            }
        }
    }

    fn stitch_pick_click(&mut self, pos: Pos2, rect: Rect) {
        let u = ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
        let v = ((pos.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
        let aspect = rect.width() / rect.height().max(1.0);
        let (origin, dir) = self.camera.ray(u, v, aspect);
        let mesh = match &self.mesh {
            Some(m) => m.clone(),
            None => match &self.doc {
                Some(d) => extract_doc_mesh(d, false),
                None => {
                    self.set_status(StatusKind::Warn, "Create a sculpt first.");
                    return;
                }
            },
        };
        match pick_seam_edge(&mesh, [origin.x, origin.y, origin.z], [dir.x, dir.y, dir.z]) {
            Some(pick) => {
                if self.stitch_picks.len() >= 2 {
                    self.stitch_picks.clear();
                }
                self.stitch_picks.push((pick.triangle, pick.edge_slot));
                let n = self.stitch_picks.len();
                if n == 2 {
                    self.stitch_pick = false;
                    self.set_status(
                        StatusKind::Good,
                        "Picked 2 stitch edges: click Join to stitch them into one chart.",
                    );
                } else {
                    self.set_status(
                        StatusKind::Info,
                        format!(
                            "Picked stitch edge 1/2 (triangle {}, edge slot {}): click an edge on the second island.",
                            pick.triangle, pick.edge_slot
                        ),
                    );
                }
            }
            None => self.set_status(StatusKind::Warn, "No mesh edge under the click."),
        }
    }

    /// Set the painted bake-margin brush: `tool` is `none`, `paint` or `erase`; `value` is the
    /// margin in world units (-0.5 to 0.5) and `radius` the brush radius in world units.
    pub fn set_margin_brush(&mut self, tool: &str, value: f32, radius: f32) -> Result<(), String> {
        let t = match tool.to_ascii_lowercase().as_str() {
            "none" | "off" => MarginTool::None,
            "paint" => MarginTool::Paint,
            "erase" => MarginTool::Erase,
            other => {
                return Err(format!(
                    "unknown margin brush '{other}' (expected paint, erase or none)"
                ))
            }
        };
        if !(value.is_finite() && (-0.5..=0.5).contains(&value)) {
            return Err(format!("painted bake margin {value} is outside -0.5..=0.5"));
        }
        if !(radius.is_finite() && radius > 0.0) {
            return Err("margin brush radius must be a number > 0".to_owned());
        }
        self.margin_tool = t;
        self.margin_value = value;
        self.margin_radius = radius;
        self.margin_drag = None;
        if t != MarginTool::None {
            self.seam_tool = false;
            self.seam_pick = false;
            self.lasso_tool = false;
            self.stitch_pick = false;
            self.cage_mesh_push = false;
            self.cage_drag = None;
            self.curve_tool = CurveTool::None;
            self.guide_mode = false;
            self.colour_mode = false;
            self.set_status(
                StatusKind::Info,
                if t == MarginTool::Paint {
                    "Margin paint brush on: drag across the surface to paint per-vertex bake margins."
                } else {
                    "Margin erase brush on: drag across the surface to erase painted margins."
                },
            );
        }
        Ok(())
    }

    /// Cone AO rays per texel.
    pub fn ao_samples(&self) -> u32 {
        self.ao_samples
    }

    /// Painted bake-margin brush radius in world units.
    pub fn margin_radius(&self) -> f32 {
        self.margin_radius
    }

    /// Active margin brush name: `none`, `paint` or `erase`.
    pub fn margin_brush_name(&self) -> &'static str {
        match self.margin_tool {
            MarginTool::None => "none",
            MarginTool::Paint => "paint",
            MarginTool::Erase => "erase",
        }
    }

    /// Summary of the painted bake margins of the active subtool.
    pub fn margin_info(&self) -> Option<gouge_core::BakeMarginInfo> {
        self.doc
            .as_ref()
            .map(|d| d.bake_margin_info(self.bake_margin))
    }

    /// Remove every painted bake margin of the active subtool (undoable).
    pub fn do_clear_bake_margins(&mut self) -> bool {
        let Some(doc) = &mut self.doc else {
            return false;
        };
        match doc.clear_bake_margins() {
            Ok(st) => {
                self.viewport_dirty = true;
                self.set_status(
                    StatusKind::Good,
                    format!("Cleared painted bake margins ({} erased).", st.erased),
                );
                true
            }
            Err(e) => {
                self.set_status(StatusKind::Error, e);
                false
            }
        }
    }

    fn margin_begin(&mut self, pos: Pos2, rect: Rect) {
        let u = ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
        let v = ((pos.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
        let aspect = rect.width() / rect.height().max(1.0);
        let (origin, dir) = self.camera.ray(u, v, aspect);
        let hit = self
            .doc
            .as_ref()
            .and_then(|d| d.volume.raycast(origin, dir, 200.0));
        match hit {
            Some((_, p, _)) => {
                self.margin_drag = Some(vec![p]);
            }
            None => self.set_status(StatusKind::Warn, "No surface under the cursor."),
        }
    }

    fn margin_update(&mut self, pos: Pos2, rect: Rect) {
        if self.margin_drag.is_none() {
            return;
        }
        let u = ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
        let v = ((pos.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
        let aspect = rect.width() / rect.height().max(1.0);
        let (origin, dir) = self.camera.ray(u, v, aspect);
        let hit = self
            .doc
            .as_ref()
            .and_then(|d| d.volume.raycast(origin, dir, 200.0));
        if let Some((_, p, _)) = hit {
            if let Some(pts) = &mut self.margin_drag {
                let last = *pts.last().unwrap();
                if (p - last).length() > self.margin_radius.max(0.005) * 0.25 {
                    pts.push(p);
                }
            }
        }
    }

    fn margin_end(&mut self) {
        let Some(pts) = self.margin_drag.take() else {
            return;
        };
        if let Err(e) = self.apply_margin_stroke(&pts) {
            self.set_status(StatusKind::Error, e);
        }
    }

    /// Apply one margin brush stroke along a world-space path (one undo step): paint the brush
    /// value or erase to the fallback margin for every mesh vertex inside the brush radius.
    pub fn apply_margin_stroke(&mut self, points: &[Vec3]) -> Result<usize, String> {
        let value = match self.margin_tool {
            MarginTool::None => return Err("the margin brush is off".to_owned()),
            MarginTool::Paint => Some(self.margin_value),
            MarginTool::Erase => None,
        };
        if points.is_empty() {
            return Err("margin stroke is empty".to_owned());
        }
        let radius = self.margin_radius;
        let fallback = self.bake_margin;
        let Some(doc) = &mut self.doc else {
            return Err("Create a sculpt first.".to_owned());
        };
        let low = extract_doc_mesh(doc, false);
        let pts: Vec<[f32; 3]> = points.iter().map(|p| p.to_array()).collect();
        let st = doc.paint_bake_margins(&low.positions, &pts, radius, value, fallback)?;
        self.viewport_dirty = true;
        self.set_status(
            StatusKind::Good,
            format!(
                "Margin {}: {} vertex/vertices touched, {} of {} painted.",
                st.action, st.touched, st.painted, st.vertices
            ),
        );
        Ok(st.touched)
    }

    fn cage_base(&self) -> Option<(Mesh, Vec<[f32; 3]>)> {
        let doc = self.doc.as_ref()?;
        let low = extract_doc_mesh(doc, false);
        let cage = if doc.cage_mesh().is_empty() {
            let m = doc.bake_margins();
            let vm = if m.is_empty() { None } else { Some(m) };
            auto_cage(&low, self.cage_envelope, vm, self.bake_margin)
        } else {
            doc.cage_mesh().to_vec()
        };
        Some((low, cage))
    }

    /// Initialise the editable cage mesh from the automatic offset shell when it is empty.
    /// Undoable.
    pub fn ensure_cage_mesh(&mut self) -> bool {
        let Some(doc) = &self.doc else {
            self.set_status(StatusKind::Warn, "Create a sculpt first.");
            return false;
        };
        if !doc.cage_mesh().is_empty() {
            return true;
        }
        let Some((_low, cage)) = self.cage_base() else {
            return false;
        };
        let Some(doc) = &mut self.doc else {
            return false;
        };
        match doc.set_cage_mesh(cage, "edit cage mesh") {
            Ok(info) => {
                self.viewport_dirty = true;
                self.set_status(
                    StatusKind::Good,
                    format!(
                        "Cage mesh initialised from the auto offset shell ({} vertices).",
                        info.vertices
                    ),
                );
                true
            }
            Err(e) => {
                self.set_status(StatusKind::Error, e);
                false
            }
        }
    }

    /// Apply a cage mesh operation: `smooth` (Laplacian), `inflate`, `deflate`, `reset` (back
    /// to auto) or `init` (initialise from auto). Undoable.
    pub fn do_cage_op(&mut self, op: &str) -> bool {
        let opn = op.to_ascii_lowercase();
        if opn == "init" || opn == "edit" {
            return self.ensure_cage_mesh();
        }
        if opn == "reset" {
            let Some(doc) = &mut self.doc else {
                return false;
            };
            match doc.clear_cage_mesh() {
                Ok(_) => {
                    self.cage_mesh_push = false;
                    self.viewport_dirty = true;
                    self.set_status(
                        StatusKind::Info,
                        "Cage mesh reset to the auto offset shell.",
                    );
                    true
                }
                Err(e) => {
                    self.set_status(StatusKind::Error, e);
                    false
                }
            }
        } else {
            let Some((low, cage)) = self.cage_base() else {
                self.set_status(StatusKind::Warn, "Create a sculpt first.");
                return false;
            };
            let delta = self.cage_delta;
            let (after, label) = match opn.as_str() {
                "smooth" => (cage_smooth(&cage, &low, 8, 0.5), "smooth cage mesh"),
                "inflate" => (cage_inflate(&cage, &low, delta), "inflate cage mesh"),
                "deflate" => (cage_inflate(&cage, &low, -delta), "deflate cage mesh"),
                other => {
                    self.set_status(
                        StatusKind::Error,
                        format!("unknown cage operation '{other}'"),
                    );
                    return false;
                }
            };
            let Some(doc) = &mut self.doc else {
                return false;
            };
            match doc.set_cage_mesh(after, label) {
                Ok(info) => {
                    self.viewport_dirty = true;
                    self.set_status(
                        StatusKind::Good,
                        format!("Cage mesh {opn}: {} vertices.", info.vertices),
                    );
                    true
                }
                Err(e) => {
                    self.set_status(StatusKind::Error, e);
                    false
                }
            }
        }
    }

    fn cage_begin(&mut self, pos: Pos2, rect: Rect) {
        let u = ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
        let v = ((pos.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
        let aspect = rect.width() / rect.height().max(1.0);
        let (origin, dir) = self.camera.ray(u, v, aspect);
        let hit = self
            .doc
            .as_ref()
            .and_then(|d| d.volume.raycast(origin, dir, 200.0));
        match hit {
            Some((_, p, _)) => self.cage_drag = Some(vec![p]),
            None => self.set_status(StatusKind::Warn, "No surface under the cursor."),
        }
    }

    fn cage_update(&mut self, pos: Pos2, rect: Rect) {
        if self.cage_drag.is_none() {
            return;
        }
        let u = ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
        let v = ((pos.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
        let aspect = rect.width() / rect.height().max(1.0);
        let (origin, dir) = self.camera.ray(u, v, aspect);
        let hit = self
            .doc
            .as_ref()
            .and_then(|d| d.volume.raycast(origin, dir, 200.0));
        if let Some((_, p, _)) = hit {
            if let Some(pts) = &mut self.cage_drag {
                let last = *pts.last().unwrap();
                if (p - last).length() > (self.radius * 0.2).max(0.005) {
                    pts.push(p);
                }
            }
        }
    }

    fn cage_end(&mut self) {
        let Some(pts) = self.cage_drag.take() else {
            return;
        };
        let delta = self.cage_delta;
        if let Err(e) = self.apply_cage_stroke(&pts, delta) {
            self.set_status(StatusKind::Error, e);
        }
    }

    /// Push the cage mesh along the low mesh normals inside the brush radius (one undo step).
    /// The cage mesh is initialised from the auto offset shell when it is still empty.
    pub fn apply_cage_stroke(&mut self, points: &[Vec3], delta: f32) -> Result<usize, String> {
        if points.is_empty() {
            return Err("cage push stroke is empty".to_owned());
        }
        if !delta.is_finite() {
            return Err("cage push delta must be a finite number".to_owned());
        }
        let Some((low, base)) = self.cage_base() else {
            return Err("Create a sculpt first.".to_owned());
        };
        let pts: Vec<[f32; 3]> = points.iter().map(|p| p.to_array()).collect();
        let (after, moved) = cage_push(&base, &low, &pts, self.radius.max(0.005), delta);
        if moved == 0 {
            return Ok(0);
        }
        let Some(doc) = &mut self.doc else {
            return Err("Create a sculpt first.".to_owned());
        };
        let info = doc.set_cage_mesh(after, "push cage mesh")?;
        self.viewport_dirty = true;
        self.set_status(
            StatusKind::Good,
            format!(
                "Cage mesh pushed: {moved} vertices, {} cage vertices.",
                info.vertices
            ),
        );
        Ok(moved)
    }

    /// Turn the cage push brush on or off. With it on, a drag in the viewport pushes the cage
    /// mesh along the low vertex normals by `cage_delta` inside the brush radius.
    pub fn set_cage_push(&mut self, on: bool) {
        self.cage_mesh_push = on;
        self.cage_drag = None;
        if on {
            self.margin_tool = MarginTool::None;
            self.margin_drag = None;
            self.seam_tool = false;
            self.seam_pick = false;
            self.lasso_tool = false;
            self.stitch_pick = false;
            self.curve_tool = CurveTool::None;
            self.guide_mode = false;
            self.colour_mode = false;
            self.set_status(
                StatusKind::Info,
                "Cage push on: drag across the surface to push the cage mesh.",
            );
        }
    }

    /// True while the cage push brush is on.
    pub fn cage_push_active(&self) -> bool {
        self.cage_mesh_push
    }

    /// Set the AO denoise mode of cone-traced AO: `blur` (3 x 3 average) or `bilateral`
    /// (5 x 5 edge-preserving filter, the default).
    pub fn set_ao_denoise_mode(&mut self, mode: &str) -> Result<(), String> {
        let m = AoDenoiseMode::parse(mode).ok_or_else(|| {
            format!("unknown AO denoise mode '{mode}' (expected blur or bilateral)")
        })?;
        self.ao_denoise_mode = m;
        Ok(())
    }

    /// AO denoise mode name: `blur` or `bilateral`.
    pub fn ao_denoise_mode_name(&self) -> &'static str {
        self.ao_denoise_mode.name()
    }

    /// Set the cone AO sample preset: `default` (32), `quality` (64) or `high` (128).
    pub fn set_ao_preset(&mut self, name: &str) -> Result<(), String> {
        let p = AoQualityPreset::parse(name).ok_or_else(|| {
            format!("unknown AO preset '{name}' (expected default, quality or high)")
        })?;
        self.ao_samples = p.samples();
        Ok(())
    }

    /// Name of the current cone AO sample preset: `default`, `quality`, `high` or `custom`.
    pub fn ao_preset_name(&self) -> &'static str {
        match self.ao_samples {
            32 => "default",
            64 => "quality",
            128 => "high",
            _ => "custom",
        }
    }

    /// Set the EXR writer options of float EXR bakes (v1.9.0): compression `none`, `zip` or
    /// `zips`, and an optional square tile edge in pixels (`None` = scanlines, 1 to 4096).
    pub fn set_exr_options(&mut self, compression: &str, tiles: Option<u32>) -> Result<(), String> {
        let c = match compression.to_ascii_lowercase().as_str() {
            "none" | "off" | "0" => ExrCompression::None,
            "zip" => ExrCompression::Zip,
            "zips" => ExrCompression::Zips,
            other => {
                return Err(format!(
                    "unknown EXR compression '{other}' (expected none, zip or zips)"
                ))
            }
        };
        if let Some(t) = tiles {
            if !(1..=4096).contains(&t) {
                return Err(format!("EXR tile size {t} is outside 1..=4096"));
            }
        }
        self.exr_compression = c;
        self.exr_tiles = tiles;
        Ok(())
    }

    /// EXR compression name: `none`, `zip` or `zips`.
    pub fn exr_compression_name(&self) -> &'static str {
        self.exr_compression.as_str()
    }

    /// EXR tile edge in pixels, or `None` for scanline files.
    pub fn exr_tiles(&self) -> Option<u32> {
        self.exr_tiles
    }

    /// Set the output resolution override of one UDIM tile (tile index 0 = UDIM 1001, 512
    /// typical; 0 removes the override and uses the default resolution).
    pub fn set_tile_res(&mut self, tile: u32, res: u32) -> Result<(), String> {
        if tile >= gouge_core::uv::MAX_UDIM_TILES {
            return Err(format!("tile {tile} is outside 0..100"));
        }
        if res != 0 && !(16..=4096).contains(&res) {
            return Err(format!("tile resolution {res} is outside 16..=4096"));
        }
        self.tile_res.retain(|(t, _)| *t != tile);
        if res != 0 {
            self.tile_res.push((tile, res));
            self.tile_res.sort_unstable();
        }
        Ok(())
    }

    /// Per-tile resolution overrides `(tile, resolution)`.
    pub fn tile_res(&self) -> &[(u32, u32)] {
        &self.tile_res
    }

    fn uv_edit_begin(&mut self) -> Option<(Mesh, UvLayout)> {
        let Some(doc) = &self.doc else {
            self.set_status(StatusKind::Warn, "Create a sculpt first.");
            return None;
        };
        let mesh = extract_doc_mesh(doc, false);
        let Some(mut uv) = doc.uv_layout().cloned() else {
            self.set_uv_edit_status(
                StatusKind::Warn,
                "Unwrap first: there is no UV layout to edit.",
            );
            return None;
        };
        if !uv.matches_mesh(mesh.positions.len(), mesh.triangle_count()) {
            self.set_uv_edit_status(
                StatusKind::Warn,
                "UV layout is out of date for this mesh: unwrap again.",
            );
            return None;
        }
        ensure_tri_island(&mesh, &mut uv);
        Some((mesh, uv))
    }

    fn set_uv_edit_status(&mut self, kind: StatusKind, text: impl Into<String>) {
        let text = text.into();
        self.unwrap_status = text.clone();
        self.unwrap_status_kind = kind;
        self.status_kind = kind;
        self.status = text;
    }

    fn finish_uv_edit(&mut self, layout: UvLayout, label: &str, status: String) -> bool {
        let Some(doc) = &mut self.doc else {
            return false;
        };
        match doc.replace_active_uv_layout(layout, label) {
            Ok(()) => {
                self.uv_canvas.invalidate();
                self.bake_status.clear();
                self.bake_coverage.clear();
                self.set_uv_edit_status(StatusKind::Good, status);
                true
            }
            Err(e) => {
                self.set_uv_edit_status(StatusKind::Error, e);
                false
            }
        }
    }

    /// Move, rotate or scale the selected UV island around its bbox centre (undoable), snapped
    /// to the `uv_snap` grid when it is non-zero.
    pub fn do_edit_island(&mut self, edit: IslandEdit) -> bool {
        let Some((_mesh, mut uv)) = self.uv_edit_begin() else {
            return false;
        };
        let island = self
            .uv_selected_island
            .min(uv.islands.len().saturating_sub(1));
        self.uv_selected_island = island;
        let snap = self.uv_snap;
        let action = match &edit {
            IslandEdit::Move { .. } => "Moved",
            IslandEdit::Rotate { .. } => "Rotated",
            IslandEdit::Scale { .. } => "Scaled",
        };
        match edit_island(&mut uv, island, edit, snap) {
            Ok(res) => {
                let coverage = uv.coverage * 100.0;
                let status = format!(
                    "{action} island {island}: bbox {:.2},{:.2} .. {:.2},{:.2}{}; coverage {:.1}%",
                    res.bbox_after[0],
                    res.bbox_after[1],
                    res.bbox_after[2],
                    res.bbox_after[3],
                    if snap > 0.0 {
                        format!(", snapped to {snap:.3}")
                    } else {
                        String::new()
                    },
                    coverage
                );
                self.uv_fill_ratio = None;
                self.finish_uv_edit(uv, "edit UV island", status)
            }
            Err(e) => {
                self.set_uv_edit_status(StatusKind::Error, e);
                false
            }
        }
    }

    /// Repack every island of the active UV set with the pack margin and rotate-to-fit
    /// option, and report the fill ratio (undoable).
    pub fn do_pack_uv(&mut self) -> bool {
        let Some((mesh, mut uv)) = self.uv_edit_begin() else {
            return false;
        };
        let strong = self.uv_pack_strong;
        let opts = UvPackOptions {
            margin_px: self.uv_pack_margin,
            rotate_to_fit: self.uv_pack_rotate,
            cross_tile: self.uv_cross_tile,
        };
        let result = if strong {
            let sopts = StrongPackOptions {
                margin_px: self.uv_pack_margin,
                rotate_to_fit: self.uv_pack_rotate,
                tile_count: self.uv_pack_tiles,
                ..StrongPackOptions::default()
            };
            strong_pack_uv(&mesh, &mut uv, &sopts)
        } else {
            repack_uv(&mesh, &mut uv, &opts)
        };
        match result {
            Ok(st) => {
                self.uv_fill_ratio = Some(st.fill_ratio);
                self.uv_pack_cost = st.cost;
                let coverage = uv.coverage * 100.0;
                let rot_note = if st.rotate_to_fit {
                    "rotate to fit"
                } else {
                    "no rotation"
                };
                let status = match &st.cost {
                    Some(c) => format!(
                        "Strong packed {} island(s) into {} tile(s) at {:.1} px margin ({}): fill {:.1}%, cost {:.3} (distortion {:.3}, seam {:.3} / {:.1}%, seam len {:.2}), coverage {:.1}%, tiles {}",
                        st.islands,
                        st.tiles.len(),
                        self.uv_pack_margin,
                        rot_note,
                        st.fill_ratio * 100.0,
                        c.total,
                        c.distortion,
                        c.seam_ratio,
                        c.seam_ratio * 100.0,
                        c.seam_length,
                        coverage,
                        st.tiles
                            .iter()
                            .map(|t| udim_label(*t).to_string())
                            .collect::<Vec<_>>()
                            .join(",")
                    ),
                    None => format!(
                        "Packed {} island(s) into {} tile(s) at {:.1} px margin ({}): fill {:.1}%, coverage {:.1}%{}",
                        st.islands,
                        st.tiles.len(),
                        self.uv_pack_margin,
                        rot_note,
                        st.fill_ratio * 100.0,
                        coverage,
                        if st.cross_tile {
                            ", cross-tile"
                        } else {
                            ""
                        }
                    ),
                };
                self.finish_uv_edit(
                    uv,
                    if strong {
                        "strong pack UV islands"
                    } else {
                        "pack UV islands"
                    },
                    status,
                )
            }
            Err(e) => {
                self.set_uv_edit_status(StatusKind::Error, e);
                false
            }
        }
    }

    /// Assign the selected island to a UDIM tile (1001 to 1100; undoable).
    pub fn do_set_island_tile(&mut self, udim: u32) -> bool {
        let Some(tile) = parse_udim(udim) else {
            self.set_uv_edit_status(
                StatusKind::Warn,
                format!("UDIM {udim} is outside 1001..=1100"),
            );
            return false;
        };
        let Some((_mesh, mut uv)) = self.uv_edit_begin() else {
            return false;
        };
        let island = self
            .uv_selected_island
            .min(uv.islands.len().saturating_sub(1));
        self.uv_selected_island = island;
        match set_island_tile(&mut uv, island, tile) {
            Ok(()) => {
                let status = format!(
                    "Assigned island {island} to UDIM {} ({} tile(s) in use)",
                    udim_label(tile),
                    uv.tiles_used().len()
                );
                self.finish_uv_edit(uv, "assign UV tile", status)
            }
            Err(e) => {
                self.set_uv_edit_status(StatusKind::Error, e);
                false
            }
        }
    }

    /// Make a UDIM tile (1001 to 1100) the active tile of the active UV set (undoable).
    pub fn do_activate_uv_tile(&mut self, udim: u32) -> bool {
        let Some(tile) = parse_udim(udim) else {
            self.set_uv_edit_status(
                StatusKind::Warn,
                format!("UDIM {udim} is outside 1001..=1100"),
            );
            return false;
        };
        let Some(doc) = &mut self.doc else {
            return false;
        };
        match doc.activate_uv_tile(tile) {
            Ok(prev) => {
                self.uv_canvas.invalidate();
                self.set_uv_edit_status(
                    StatusKind::Info,
                    format!(
                        "Active UDIM tile {} (was {}).",
                        udim_label(tile),
                        udim_label(prev)
                    ),
                );
                true
            }
            Err(e) => {
                self.set_uv_edit_status(StatusKind::Error, e);
                false
            }
        }
    }

    /// Set the move, rotate and scale fields used by the island action buttons (tests and
    /// screenshots).
    pub fn set_uv_edit_delta(&mut self, du: f32, dv: f32, deg: f32, scale: f32) {
        self.uv_edit_du = du;
        self.uv_edit_dv = dv;
        self.uv_edit_deg = deg;
        self.uv_edit_scale = scale;
    }

    /// Fill ratio reported by the last pack (0..1), when packing has run since the last edit.
    pub fn uv_fill_ratio(&self) -> Option<f32> {
        self.uv_fill_ratio
    }

    /// Selected UV island index (hand UV editing).
    pub fn uv_selected_island(&self) -> usize {
        self.uv_selected_island
    }

    /// Cage projection mode of the Export tab ("ray" or "offset").
    pub fn cage_mode_name(&self) -> &'static str {
        self.cage_mode.name()
    }

    /// Per-map coverage of the last UV or cage bake: (map, UDIM tile index, coverage 0..1).
    pub fn bake_coverage(&self) -> &[(String, u32, f32)] {
        &self.bake_coverage
    }

    /// Set the v1.8 cage options: projection mode, per-vertex bake margin, offset-shell rays
    /// and cone, and the cone AO options.
    #[allow(clippy::too_many_arguments)]
    pub fn set_cage_v18_options(
        &mut self,
        mode: &str,
        margin: f32,
        rays: u32,
        cone_deg: f32,
        ao_cone: bool,
        ao_samples: u32,
        ao_cone_deg: f32,
        ao_denoise: u32,
    ) -> Result<(), String> {
        let m = CageMode::parse(mode)
            .ok_or_else(|| format!("unknown cage mode '{mode}' (expected ray, offset or mesh)"))?;
        if !(margin.is_finite() && (-0.5..=0.5).contains(&margin)) {
            return Err(format!("bake margin {margin} is outside -0.5..=0.5"));
        }
        if !(1..=9).contains(&rays) {
            return Err(format!("cage rays {rays} are outside 1..=9"));
        }
        if !(cone_deg.is_finite() && (0.0..=60.0).contains(&cone_deg)) {
            return Err(format!("cage cone {cone_deg} is outside 0..=60 degrees"));
        }
        if !(1..=256).contains(&ao_samples) {
            return Err(format!("AO cone samples {ao_samples} are outside 1..=256"));
        }
        if !(ao_cone_deg.is_finite() && (0.0..=90.0).contains(&ao_cone_deg)) {
            return Err(format!(
                "AO cone angle {ao_cone_deg} is outside 0..=90 degrees"
            ));
        }
        if ao_denoise > 4 {
            return Err(format!("AO denoise passes {ao_denoise} are outside 0..=4"));
        }
        self.cage_mode = m;
        self.bake_margin = margin;
        self.cage_rays = rays;
        self.cage_cone = cone_deg;
        self.ao_cone = ao_cone;
        self.ao_samples = ao_samples;
        self.ao_cone_deg = ao_cone_deg;
        self.ao_denoise = ao_denoise;
        if m == CageMode::Mesh && self.doc.is_some() {
            self.ensure_cage_mesh();
        }
        self.viewport_dirty = true;
        Ok(())
    }

    /// Set the cone AO options of UV baking.
    pub fn set_uv_cone_ao(
        &mut self,
        on: bool,
        samples: u32,
        cone_deg: f32,
        denoise: u32,
    ) -> Result<(), String> {
        if !(1..=256).contains(&samples) {
            return Err(format!("AO cone samples {samples} are outside 1..=256"));
        }
        if !(cone_deg.is_finite() && (0.0..=90.0).contains(&cone_deg)) {
            return Err(format!(
                "AO cone angle {cone_deg} is outside 0..=90 degrees"
            ));
        }
        if denoise > 4 {
            return Err(format!("AO denoise passes {denoise} are outside 0..=4"));
        }
        self.ao_cone = on;
        self.ao_samples = samples;
        self.ao_cone_deg = cone_deg;
        self.ao_denoise = denoise;
        Ok(())
    }

    /// Set the v1.8 turntable options: path ("spin" or "orbit"), end angle, elevation,
    /// camera radius (0 = fitted distance) and GIF palette ("global" or "frame").
    pub fn set_turntable_v18_options(
        &mut self,
        path: &str,
        end: f32,
        elevation: f32,
        radius: f32,
        palette: &str,
    ) -> Result<(), String> {
        let p = path.to_ascii_lowercase();
        if p != "spin" && p != "orbit" {
            return Err(format!(
                "unknown turntable path '{path}' (expected spin or orbit)"
            ));
        }
        let pal = palette.to_ascii_lowercase();
        if pal != "global" && pal != "frame" {
            return Err(format!(
                "unknown turntable GIF palette '{palette}' (expected global or frame)"
            ));
        }
        if !end.is_finite() {
            return Err("turntable end angle must be a number".to_owned());
        }
        if !(elevation.is_finite() && (-89.0..=89.0).contains(&elevation)) {
            return Err(format!(
                "turntable elevation {elevation} is outside -89..=89 degrees"
            ));
        }
        if !(radius.is_finite() && radius >= 0.0) {
            return Err("turntable radius must be 0 (auto) or positive".to_owned());
        }
        self.turntable_path = p;
        self.turntable_end = end;
        self.turntable_elevation = elevation;
        self.turntable_radius = radius;
        self.turntable_palette = pal;
        Ok(())
    }

    /// Turn the seam painting tool on or off. With it on, a left drag in the viewport paints
    /// seam edges along the surface under the path (one undo step on release).
    pub fn set_seam_tool(&mut self, on: bool) {
        self.seam_tool = on;
        self.seam_drag = None;
        if on {
            self.seam_pick = false;
            self.stitch_pick = false;
            self.margin_tool = MarginTool::None;
            self.margin_drag = None;
            self.cage_mesh_push = false;
            self.cage_drag = None;
            self.lasso_tool = false;
            self.lasso_drag = None;
            self.curve_tool = CurveTool::None;
            self.guide_mode = false;
            self.colour_mode = false;
            self.set_status(
                StatusKind::Info,
                "Seam tool on: drag across the surface to paint seam edges.",
            );
        }
    }

    /// True while the seam painting tool is on.
    pub fn seam_tool_active(&self) -> bool {
        self.seam_tool
    }

    /// Number of painted seam segments on the active subtool.
    pub fn seam_count(&self) -> usize {
        self.doc.as_ref().map(|d| d.seams().len()).unwrap_or(0)
    }

    /// Clear the painted seams of the active subtool (undoable).
    pub fn do_clear_seams(&mut self) -> bool {
        let Some(doc) = &mut self.doc else {
            return false;
        };
        match doc.clear_seams() {
            Ok(st) => {
                self.viewport_dirty = true;
                self.set_status(
                    StatusKind::Info,
                    format!("Cleared painted seams ({} removed).", st.added),
                );
                true
            }
            Err(e) => {
                self.set_status(StatusKind::Error, e);
                false
            }
        }
    }

    /// Paint seams along a world-space path: pick mesh edges near the path (radius 0.06) and
    /// add them to the active subtool as one undo step. Returns the number of segments added.
    pub fn paint_seams_path(&mut self, points: &[Vec3], radius: f32) -> Result<usize, String> {
        let Some(doc) = &mut self.doc else {
            return Err("Create a sculpt first.".to_owned());
        };
        if points.len() < 2 {
            return Err("Seam stroke too short: drag across the surface.".to_owned());
        }
        let mesh = extract_doc_mesh(doc, false);
        let segs = seam_segments(&mesh, points, radius.max(0.005));
        let stats = doc.add_seams(&segs)?;
        self.viewport_dirty = true;
        if stats.added > 0 {
            self.set_status(
                StatusKind::Good,
                format!(
                    "Painted {} seam segment(s): {} total, {:.2} units.",
                    stats.added, stats.segments, stats.total_length
                ),
            );
        } else {
            self.set_status(StatusKind::Warn, "No mesh edges under the seam stroke.");
        }
        Ok(stats.added)
    }

    /// Turn the per-edge seam pick tool on or off. With it on, a left click in the viewport
    /// picks the nearest mesh edge under the cursor and adds it as a seam edge.
    pub fn set_seam_pick(&mut self, on: bool) {
        self.seam_pick = on;
        self.seam_drag = None;
        if on {
            self.seam_tool = false;
            self.stitch_pick = false;
            self.margin_tool = MarginTool::None;
            self.margin_drag = None;
            self.cage_mesh_push = false;
            self.cage_drag = None;
            self.lasso_tool = false;
            self.lasso_drag = None;
            self.curve_tool = CurveTool::None;
            self.guide_mode = false;
            self.colour_mode = false;
            self.set_status(
                StatusKind::Info,
                "Pick edge on: click an edge in the viewport to add it as a seam.",
            );
        }
    }

    /// True while the per-edge seam pick tool is on.
    pub fn seam_pick_active(&self) -> bool {
        self.seam_pick
    }

    fn add_picked_seam(&mut self, pick: &gouge_mesh::SeamPick) {
        let Some(doc) = &mut self.doc else {
            return;
        };
        match doc.add_seams(&[pick.points]) {
            Ok(st) => {
                self.viewport_dirty = true;
                self.set_status(
                    StatusKind::Good,
                    format!(
                        "Picked seam edge (triangle {}, {:.3} units): {} segment(s) total, {:.2} units.",
                        pick.triangle, pick.length, st.segments, st.total_length
                    ),
                );
            }
            Err(e) => self.set_status(StatusKind::Error, e),
        }
    }

    fn pick_seam_click(&mut self, pos: Pos2, rect: Rect) {
        let u = ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
        let v = ((pos.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
        let aspect = rect.width() / rect.height().max(1.0);
        let (origin, dir) = self.camera.ray(u, v, aspect);
        let mesh = match &self.mesh {
            Some(m) => m.clone(),
            None => match &self.doc {
                Some(d) => extract_doc_mesh(d, false),
                None => {
                    self.set_status(StatusKind::Warn, "Create a sculpt first.");
                    return;
                }
            },
        };
        match pick_seam_edge(&mesh, [origin.x, origin.y, origin.z], [dir.x, dir.y, dir.z]) {
            Some(pick) => self.add_picked_seam(&pick),
            None => self.set_status(StatusKind::Warn, "No mesh edge under the click."),
        }
    }

    /// Pick the nearest mesh edge in an orthographic view (front, back, left, right, top or
    /// bottom) at view coordinates `u`, `v` in 0..1 and add it as a seam edge (undoable).
    pub fn pick_seam_view(
        &mut self,
        view: &str,
        u: f32,
        v: f32,
    ) -> Result<gouge_mesh::SeamPick, String> {
        let Some(doc) = &self.doc else {
            return Err("Create a sculpt first.".to_owned());
        };
        let mesh = extract_doc_mesh(doc, false);
        let pick = pick_seam_edge_in_view(&mesh, view, u, v)
            .ok_or_else(|| format!("no mesh edge under the pick ({view} at {u:.2}, {v:.2})"))?;
        self.add_picked_seam(&pick);
        Ok(pick)
    }

    fn seam_begin(&mut self, pos: Pos2, rect: Rect) {
        let u = ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
        let v = ((pos.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
        let aspect = rect.width() / rect.height().max(1.0);
        let (origin, dir) = self.camera.ray(u, v, aspect);
        let hit = self
            .doc
            .as_ref()
            .and_then(|d| d.volume.raycast(origin, dir, 200.0));
        match hit {
            Some((_, p, _)) => {
                self.seam_drag = Some(vec![p]);
                self.set_status(StatusKind::Info, "Painting seams: drag across the surface.");
            }
            None => self.set_status(StatusKind::Warn, "No surface under the cursor."),
        }
    }

    fn seam_update(&mut self, pos: Pos2, rect: Rect) {
        if self.seam_drag.is_none() {
            return;
        }
        let u = ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
        let v = ((pos.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
        let aspect = rect.width() / rect.height().max(1.0);
        let (origin, dir) = self.camera.ray(u, v, aspect);
        let hit = self
            .doc
            .as_ref()
            .and_then(|d| d.volume.raycast(origin, dir, 200.0));
        if let Some((_, p, _)) = hit {
            if let Some(pts) = &mut self.seam_drag {
                let last = *pts.last().unwrap();
                if (p - last).length() > 0.01 {
                    pts.push(p);
                }
            }
        }
    }

    fn seam_end(&mut self) {
        let Some(pts) = self.seam_drag.take() else {
            return;
        };
        if pts.len() < 2 {
            self.set_status(
                StatusKind::Warn,
                "Seam stroke too short: drag across the surface.",
            );
            return;
        }
        if let Err(e) = self.paint_seams_path(&pts, 0.06) {
            self.set_status(StatusKind::Error, e);
        }
    }

    // ---- Lasso and soft selection

    /// Turn the lasso selection tool on or off. With it on, a left drag in the viewport
    /// describes a closed loop on the surface; releasing selects the cells inside it.
    pub fn set_lasso_tool(&mut self, on: bool) {
        self.lasso_tool = on;
        self.lasso_drag = None;
        if on {
            self.seam_tool = false;
            self.seam_drag = None;
            self.stitch_pick = false;
            self.margin_tool = MarginTool::None;
            self.margin_drag = None;
            self.cage_mesh_push = false;
            self.cage_drag = None;
            self.curve_tool = CurveTool::None;
            self.guide_mode = false;
            self.colour_mode = false;
            self.set_status(
                StatusKind::Info,
                "Lasso tool on: drag a loop around the region to select.",
            );
        }
    }

    /// True while the lasso selection tool is on.
    pub fn lasso_tool_active(&self) -> bool {
        self.lasso_tool
    }

    pub fn set_lasso_mode(&mut self, mode: SelectMode) {
        self.lasso_mode = mode;
    }

    pub fn lasso_mode(&self) -> SelectMode {
        self.lasso_mode
    }

    pub fn set_lasso_feather(&mut self, feather: f32) {
        self.lasso_feather = feather.clamp(0.0, 1.0);
    }

    pub fn lasso_feather(&self) -> f32 {
        self.lasso_feather
    }

    /// Summary of the lasso selection of the active level.
    pub fn selection_info(&self) -> gouge_core::SelectionInfo {
        self.doc
            .as_ref()
            .map(|d| d.selection_info())
            .unwrap_or(gouge_core::SelectionInfo {
                selected_cells: 0,
                full_cells: 0,
                band_cells: 0,
                selection_blocks: 0,
            })
    }

    /// Apply a lasso loop in world space (undoable). Used by tests and screenshots.
    pub fn apply_lasso_points(
        &mut self,
        points: &[Vec3],
        mode: SelectMode,
        feather: f32,
    ) -> Result<gouge_core::SelectStats, String> {
        let Some(doc) = &mut self.doc else {
            return Err("Create a sculpt first.".to_owned());
        };
        let stats = doc.lasso_select(points, mode, feather)?;
        self.viewport_dirty = true;
        self.set_status(
            StatusKind::Good,
            format!(
                "Lasso {}: {} cells inside, {} selected cells.",
                stats.mode, stats.inside_cells, stats.selected_cells
            ),
        );
        Ok(stats)
    }

    /// Select every surface-band cell of the active level with the full weight.
    pub fn do_select_all(&mut self) -> bool {
        let Some(doc) = &mut self.doc else {
            return false;
        };
        match doc.select_all() {
            Ok(info) => {
                self.viewport_dirty = true;
                self.set_status(
                    StatusKind::Info,
                    format!("Selected {} surface cells.", info.selected_cells),
                );
                true
            }
            Err(e) => {
                self.set_status(StatusKind::Error, e);
                false
            }
        }
    }

    /// Clear the lasso selection of the active level (undoable).
    pub fn do_clear_selection(&mut self) -> bool {
        let Some(doc) = &mut self.doc else {
            return false;
        };
        match doc.clear_selection() {
            Ok(info) => {
                self.viewport_dirty = true;
                self.set_status(
                    StatusKind::Info,
                    format!("Selection cleared ({} cells left).", info.selected_cells),
                );
                true
            }
            Err(e) => {
                self.set_status(StatusKind::Error, e);
                false
            }
        }
    }

    /// Copy the lasso selection into the protection mask (undoable).
    pub fn do_selection_to_mask(&mut self) -> bool {
        let Some(doc) = &mut self.doc else {
            return false;
        };
        match doc.selection_to_mask() {
            Ok(st) => {
                self.request_mesh();
                self.set_status(
                    StatusKind::Good,
                    format!(
                        "Selection copied to mask: {} protected cells, {} mask blocks.",
                        st.protected_cells, st.mask_blocks
                    ),
                );
                true
            }
            Err(e) => {
                self.set_status(StatusKind::Error, e);
                false
            }
        }
    }

    /// Copy the protection mask into the lasso selection (undoable).
    pub fn do_mask_to_selection(&mut self) -> bool {
        let Some(doc) = &mut self.doc else {
            return false;
        };
        match doc.mask_to_selection() {
            Ok(st) => {
                self.viewport_dirty = true;
                self.set_status(
                    StatusKind::Good,
                    format!(
                        "Mask copied to selection: {} selected cells.",
                        st.protected_cells
                    ),
                );
                true
            }
            Err(e) => {
                self.set_status(StatusKind::Error, e);
                false
            }
        }
    }

    /// A point for the lasso loop: surface hit under `pos`, else the camera-facing plane
    /// through `through` (so a loop can leave the silhouette and still close).
    fn lasso_point(&self, pos: Pos2, rect: Rect, through: Vec3) -> Vec3 {
        let u = ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
        let v = ((pos.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
        let aspect = rect.width() / rect.height().max(1.0);
        let (origin, dir) = self.camera.ray(u, v, aspect);
        if let Some(doc) = &self.doc {
            if let Some((_, hit, _)) = doc.volume.raycast(origin, dir, 200.0) {
                return hit;
            }
        }
        self.world_on_plane(pos, rect, through, -self.camera.forward())
            .unwrap_or(through)
    }

    fn lasso_begin(&mut self, pos: Pos2, rect: Rect) {
        let u = ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
        let v = ((pos.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
        let aspect = rect.width() / rect.height().max(1.0);
        let (origin, dir) = self.camera.ray(u, v, aspect);
        let hit = self
            .doc
            .as_ref()
            .and_then(|d| d.volume.raycast(origin, dir, 200.0));
        match hit {
            Some((_, p, _)) => {
                self.lasso_drag = Some(vec![p]);
                self.set_status(StatusKind::Info, "Lasso: drag a loop around the region.");
            }
            None => self.set_status(StatusKind::Warn, "No surface under the cursor."),
        }
    }

    fn lasso_update(&mut self, pos: Pos2, rect: Rect) {
        let Some(through) = self.lasso_drag.as_ref().and_then(|pts| pts.last().copied()) else {
            return;
        };
        let p = self.lasso_point(pos, rect, through);
        if (p - through).length() > 0.005 {
            if let Some(pts) = &mut self.lasso_drag {
                pts.push(p);
            }
        }
    }

    fn lasso_end(&mut self) {
        let Some(pts) = self.lasso_drag.take() else {
            return;
        };
        if pts.len() < 3 {
            self.set_status(
                StatusKind::Warn,
                "Lasso loop too short: drag a closed loop around the region.",
            );
            return;
        }
        let mode = self.lasso_mode;
        let feather = self.lasso_feather;
        if let Err(e) = self.apply_lasso_points(&pts, mode, feather) {
            self.set_status(StatusKind::Error, format!("Lasso failed: {e}"));
        } else if self.view_mode != "select"
            && self.view_mode != "painted"
            && self.view_mode != "mask"
        {
            self.view_mode = "select".to_owned();
            self.viewport_dirty = true;
        }
    }

    // ---- Turntable

    /// Set the turntable export options (frames 4..=120, axis x/y/z, square resolution).
    pub fn set_turntable_options(
        &mut self,
        frames: u32,
        axis: &str,
        res: u32,
    ) -> Result<(), String> {
        if !(4..=120).contains(&frames) {
            return Err(format!("turntable frames {frames} are outside 4..=120"));
        }
        if !turntable_axis_valid(axis) {
            return Err(format!(
                "unknown turntable axis '{axis}' (expected x, y or z)"
            ));
        }
        if !(64..=2048).contains(&res) {
            return Err(format!("turntable resolution {res} is outside 64..=2048"));
        }
        self.turntable_frames = frames;
        self.turntable_axis = axis.to_owned();
        self.turntable_res = res;
        Ok(())
    }

    /// Output folder of the turntable export (`<bake_dir>/turntable`).
    pub fn turntable_dir(&self) -> PathBuf {
        PathBuf::from(self.bake_dir.trim()).join("turntable")
    }

    /// Start the turntable export (PNG sequence and GIF) on a worker thread.
    pub fn do_turntable(&mut self) {
        if self.turntable_running {
            return;
        }
        let Some(doc) = &self.doc else {
            self.turntable_status = "Create a sculpt first.".to_owned();
            self.turntable_status_kind = StatusKind::Warn;
            self.set_status(StatusKind::Warn, "Create a sculpt first.");
            return;
        };
        let dir_text = self.bake_dir.trim().to_owned();
        if dir_text.is_empty() {
            self.turntable_status = "Pass an output folder for the turntable.".to_owned();
            self.turntable_status_kind = StatusKind::Warn;
            self.set_status(StatusKind::Warn, self.turntable_status.clone());
            return;
        }
        let frames = self.turntable_frames;
        let axis = self.turntable_axis.clone();
        let res = self.turntable_res;
        let path = self.turntable_path.to_ascii_lowercase();
        if path != "spin" && path != "orbit" {
            let msg = format!("Unknown turntable path '{path}' (expected spin or orbit).");
            self.turntable_status = msg.clone();
            self.turntable_status_kind = StatusKind::Warn;
            self.set_status(StatusKind::Warn, msg);
            return;
        }
        let per_frame = self.turntable_palette.eq_ignore_ascii_case("frame");
        let end = self.turntable_end;
        let elevation = self.turntable_elevation;
        let radius = self.turntable_radius;
        if path == "orbit" {
            let bad = if !end.is_finite() {
                Some("Turntable end angle must be a number.".to_owned())
            } else if !(elevation.is_finite() && (-89.0..=89.0).contains(&elevation)) {
                Some(format!(
                    "Turntable elevation {elevation} is outside -89..=89 degrees."
                ))
            } else if !(radius.is_finite() && radius >= 0.0) {
                Some("Turntable radius must be 0 (auto) or a positive number.".to_owned())
            } else {
                None
            };
            if let Some(msg) = bad {
                self.turntable_status = msg.clone();
                self.turntable_status_kind = StatusKind::Warn;
                self.set_status(StatusKind::Warn, msg);
                return;
            }
        }
        let lossy = self.tt_webp_lossy;
        let quality = self.tt_webp_quality;
        if !(WEBP_QUALITY_MIN..=WEBP_QUALITY_MAX).contains(&quality) {
            let msg = format!(
                "Lossy WebP quality {quality} is outside {WEBP_QUALITY_MIN}..={WEBP_QUALITY_MAX}."
            );
            self.turntable_status = msg.clone();
            self.turntable_status_kind = StatusKind::Warn;
            self.set_status(StatusKind::Warn, msg);
            return;
        }
        let material = self.material;
        let light = theme::mode() == theme::ThemeMode::Light;
        let snapshot = doc.clone();
        let tx = self.turntable_tx.clone();
        let dir = self.turntable_dir();
        self.turntable_running = true;
        self.turntable_files.clear();
        self.turntable_status =
            format!("Rendering {frames} turntable frames ({path}) at {res} x {res}...");
        self.turntable_status_kind = StatusKind::Info;
        let spawned = thread::Builder::new()
            .name("gouge-turntable".to_owned())
            .spawn(move || {
                let result = (|| -> Result<TurntableSummary, String> {
                    let t = Instant::now();
                    let (mesh, slots) = gouge_mesh::extract_doc_mesh_materials(&snapshot);
                    if mesh.triangle_count() == 0 {
                        return Err("the active level has no surface".to_owned());
                    }
                    let mut settings = RenderSettings {
                        width: res,
                        height: res,
                        material,
                        show_floor: true,
                        supersample: 1,
                        light_background: light,
                        ..RenderSettings::default()
                    };
                    if let Some((lo, hi)) = mesh.bounds() {
                        settings.camera.fit_bounds(lo, hi, 1.0);
                    }
                    let mut renderer = Renderer::new()?;
                    let images = if path == "orbit" {
                        let r = if radius > 0.0 {
                            radius
                        } else {
                            settings.camera.distance
                        };
                        render_orbit_frames(
                            &mut renderer,
                            &mesh,
                            None,
                            Some(slots.as_slice()),
                            &settings,
                            frames,
                            0.0,
                            end,
                            elevation,
                            r,
                        )?
                    } else {
                        render_turntable_frames(
                            &mut renderer,
                            &mesh,
                            None,
                            Some(slots.as_slice()),
                            &settings,
                            frames,
                            &axis,
                            0.0,
                        )?
                    };
                    std::fs::create_dir_all(&dir).map_err(|e| {
                        format!("cannot create {}: {e}", dir.display())
                    })?;
                    let mut files = Vec::new();
                    for (i, rgba) in images.iter().enumerate() {
                        let name = format!("turntable_{i:03}.png");
                        let path = dir.join(&name);
                        let bytes = gouge_render::write_png(&path, res, res, rgba)?;
                        files.push((name, bytes));
                    }
                    let gif = encode_gif_with(res, res, &images, 4, per_frame)?;
                    let gif_path = dir.join("turntable.gif");
                    std::fs::write(&gif_path, &gif)
                        .map_err(|e| format!("cannot write {}: {e}", gif_path.display()))?;
                    let gif_bytes = gif.len() as u64;
                    files.push(("turntable.gif".to_owned(), gif_bytes));
                    let webp = encode_webp_anim(res, res, &images, 40, 0)?;
                    let webp_path = dir.join("turntable.webp");
                    std::fs::write(&webp_path, &webp)
                        .map_err(|e| format!("cannot write {}: {e}", webp_path.display()))?;
                    let webp_bytes = webp.len() as u64;
                    files.push(("turntable.webp".to_owned(), webp_bytes));
                    // v1.10.0: lossy VP8 WebP at all three presets in this same run, so the
                    // GIF / lossless / lossy byte comparison needs no extra render. Frames are
                    // RGBA; the lossy VP8 path takes RGB.
                    let rgb_frames: Vec<Vec<u8>> = images
                        .iter()
                        .map(|f| {
                            let mut rgb = Vec::with_capacity(f.len() / 4 * 3);
                            for px in f.as_chunks::<4>().0 {
                                rgb.extend_from_slice(&px[..3]);
                            }
                            rgb
                        })
                        .collect();
                    let lossy_small =
                        encode_webp_anim_lossy(res, res, &rgb_frames, 40, WebpPreset::Small.quality())?;
                    let lossy_web =
                        encode_webp_anim_lossy(res, res, &rgb_frames, 40, WebpPreset::Web.quality())?;
                    let lossy_quality = encode_webp_anim_lossy(
                        res,
                        res,
                        &rgb_frames,
                        40,
                        WebpPreset::Quality.quality(),
                    )?;
                    let webp_report = WebpBytesReport {
                        gif: gif_bytes,
                        lossless: webp_bytes,
                        lossy_small: lossy_small.len() as u64,
                        lossy_web: lossy_web.len() as u64,
                        lossy_quality: lossy_quality.len() as u64,
                    };
                    let mut lossy_bytes = None;
                    if lossy {
                        let encoded = match quality {
                            q if q == WebpPreset::Small.quality() => lossy_small,
                            q if q == WebpPreset::Web.quality() => lossy_web,
                            q if q == WebpPreset::Quality.quality() => lossy_quality,
                            q => encode_webp_anim_lossy(res, res, &rgb_frames, 40, q)?,
                        };
                        let lossy_path = dir.join("turntable_lossy.webp");
                        std::fs::write(&lossy_path, &encoded)
                            .map_err(|e| format!("cannot write {}: {e}", lossy_path.display()))?;
                        files.push(("turntable_lossy.webp".to_owned(), encoded.len() as u64));
                        lossy_bytes = Some(encoded.len() as u64);
                    }
                    let ms = t.elapsed().as_secs_f64() * 1000.0;
                    let path_note = if path == "orbit" {
                        "orbit path".to_owned()
                    } else {
                        format!("around {axis}")
                    };
                    let status = match lossy_bytes {
                        Some(_) => format!(
                            "Exported {frames} frames at {res} x {res} ({path_note}, {} GIF) to turntable.gif, turntable.webp and turntable_lossy.webp (q{quality}) in {ms:.0} ms.",
                            if per_frame { "per-frame" } else { "global" }
                        ),
                        None => format!(
                            "Exported {frames} frames at {res} x {res} ({path_note}, {} GIF) to turntable.gif and turntable.webp in {ms:.0} ms.",
                            if per_frame { "per-frame" } else { "global" }
                        ),
                    };
                    Ok(TurntableSummary {
                        files,
                        gif_bytes,
                        webp_bytes,
                        webp_report,
                        lossy_bytes,
                        status,
                        dir: dir.display().to_string(),
                    })
                })();
                let _ = tx.send(TurntableDone { result });
            });
        if let Err(e) = spawned {
            self.turntable_running = false;
            self.turntable_status = format!("Cannot start turntable worker: {e}");
            self.turntable_status_kind = StatusKind::Error;
            self.set_status(StatusKind::Error, self.turntable_status.clone());
        }
    }

    fn apply_turntable(&mut self, done: TurntableDone) {
        self.turntable_running = false;
        match done.result {
            Ok(sum) => {
                self.turntable_files = sum.files;
                self.turntable_webp = Some(sum.webp_report);
                self.turntable_status = sum.status;
                self.turntable_status_kind = StatusKind::Good;
                self.set_status(
                    StatusKind::Good,
                    match sum.lossy_bytes {
                        Some(lossy) => format!(
                            "Turntable exported to {} ({} bytes GIF, {} bytes lossless WebP, {} bytes lossy WebP at q{}).",
                            sum.dir, sum.gif_bytes, sum.webp_bytes, lossy, self.tt_webp_quality
                        ),
                        None => format!(
                            "Turntable exported to {} ({} bytes GIF, {} bytes WebP).",
                            sum.dir, sum.gif_bytes, sum.webp_bytes
                        ),
                    },
                );
            }
            Err(e) => {
                self.turntable_status = e.clone();
                self.turntable_status_kind = StatusKind::Error;
                self.set_status(StatusKind::Error, format!("Turntable failed: {e}"));
            }
        }
    }

    fn poll_turntable(&mut self, ctx: &egui::Context) {
        while let Ok(done) = self.turntable_rx.try_recv() {
            self.apply_turntable(done);
        }
        if self.turntable_running {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
    }

    /// Block until the turntable worker finishes (used by tests and screenshots).
    pub fn wait_for_turntable(&mut self) {
        while self.turntable_running {
            match self.turntable_rx.recv() {
                Ok(done) => self.apply_turntable(done),
                Err(_) => {
                    self.turntable_running = false;
                    break;
                }
            }
        }
    }

    pub fn turntable_status(&self) -> &str {
        &self.turntable_status
    }

    pub fn turntable_files(&self) -> &[(String, u64)] {
        &self.turntable_files
    }

    // ---- Cage bake and multi-scale bake helpers

    pub fn set_bake_mode(&mut self, mode: &str) -> bool {
        match BakeMode::parse(mode) {
            Some(m) => {
                self.bake_mode = m;
                true
            }
            None => false,
        }
    }

    pub fn bake_mode_name(&self) -> &'static str {
        self.bake_mode.name()
    }

    /// Set the cage bake options: envelope (0..=2 world units) and map selection.
    pub fn set_cage_options(
        &mut self,
        envelope: f32,
        normal: bool,
        ao: bool,
        curvature: bool,
    ) -> Result<(), String> {
        if !(envelope.is_finite() && (0.0..=2.0).contains(&envelope)) {
            return Err(format!("cage envelope {envelope} is outside 0..=2"));
        }
        self.cage_envelope = envelope;
        self.cage_normal = normal;
        self.cage_ao = ao;
        self.cage_curvature = curvature;
        self.viewport_dirty = true;
        Ok(())
    }

    pub fn set_cage_preview(&mut self, on: bool) {
        self.cage_preview = on;
        self.viewport_dirty = true;
    }

    pub fn cage_preview_enabled(&self) -> bool {
        self.cage_preview
    }

    pub fn set_bake_wide(&mut self, ao_wide: bool, curvature_wide: bool) {
        self.bake_ao_wide = ao_wide;
        self.bake_curvature_wide = curvature_wide;
    }

    pub fn set_bake_select_only(&mut self, on: bool) {
        self.bake_select_only = on;
    }

    pub fn bake_select_only(&self) -> bool {
        self.bake_select_only
    }

    /// Start a background bake of the selected maps from the active level.
    pub fn do_bake(&mut self) {
        if self.bake_running {
            return;
        }
        if self.bake_mode == BakeMode::Cage && self.cage_mode == CageMode::Mesh {
            self.ensure_cage_mesh();
        }
        let Some(doc) = &self.doc else {
            self.set_status(StatusKind::Warn, "Create a sculpt first.");
            return;
        };
        let dir_text = self.bake_dir.trim().to_owned();
        if dir_text.is_empty() {
            self.set_status(
                StatusKind::Warn,
                "Pass an output folder for the baked maps.",
            );
            return;
        }
        let dir = PathBuf::from(&dir_text);
        let tx = self.bake_tx.clone();
        let progress = Arc::clone(&self.bake_progress);
        progress.store(0, Ordering::Relaxed);
        self.bake_running = true;
        self.bake_files.clear();
        self.bake_last_ms = None;
        self.bake_status_kind = StatusKind::Info;

        if self.bake_mode == BakeMode::Cage {
            let vertex_margin = {
                let m = doc.bake_margins();
                if m.is_empty() {
                    None
                } else {
                    Some(m.to_vec())
                }
            };
            let cage_mesh = {
                let c = doc.cage_mesh();
                if c.is_empty() {
                    None
                } else {
                    Some(c.to_vec())
                }
            };
            let opts = CageBakeOptions {
                resolution: self.bake_res,
                map_res: [0; 3],
                envelope: self.cage_envelope,
                normal: self.cage_normal,
                ao: self.cage_ao,
                curvature: self.cage_curvature,
                format: self.bake_format,
                select_only: self.bake_select_only,
                mode: self.cage_mode,
                margin: self.bake_margin,
                vertex_margin,
                cage_mesh,
                rays: self.cage_rays,
                cone_deg: self.cage_cone,
                ao_cone: self.ao_cone,
                ao_samples: self.ao_samples,
                ao_cone_deg: self.ao_cone_deg,
                ao_denoise: self.ao_denoise,
                ao_denoise_mode: self.ao_denoise_mode,
                exr_compression: self.exr_compression,
                exr_tiles: self.exr_tiles,
                tile_res: self.tile_res.clone(),
                material: self.bake_material_name_opt(),
                ..CageBakeOptions::default()
            };
            if let Err(e) = opts.validate() {
                self.bake_running = false;
                self.bake_status = e.clone();
                self.bake_status_kind = StatusKind::Warn;
                self.set_status(StatusKind::Warn, e);
                return;
            }
            let top = doc.level_count() - 1;
            if top <= doc.active_level() || doc.level_count() < 2 {
                self.bake_running = false;
                let msg = if doc.level_count() < 2 {
                    "The cage bake needs a higher multires level: subdivide first or use field resample.".to_owned()
                } else {
                    "The cage bake bakes down to a lower level: step down to a lower multires level first (Sculpt tab Level).".to_owned()
                };
                self.bake_status = msg.clone();
                self.bake_status_kind = StatusKind::Error;
                self.set_status(StatusKind::Error, msg);
                return;
            }
            let Some(uv) = doc.uv_layout().cloned() else {
                self.bake_running = false;
                let msg = "No UV layout. Run Unwrap in the UV tab first.".to_owned();
                self.bake_status = msg.clone();
                self.bake_status_kind = StatusKind::Warn;
                self.set_status(StatusKind::Warn, msg);
                return;
            };
            let high = doc.levels()[top].clone();
            let doc = doc.clone();
            self.bake_status = format!(
                "Baking cage maps at {} px ({} envelope {:.2}, margin {:+.2}) from level {top}...",
                opts.resolution,
                opts.mode.label().to_ascii_lowercase(),
                opts.envelope,
                opts.margin
            );
            let spawned = thread::Builder::new()
                .name("gouge-cage-bake".to_owned())
                .spawn(move || {
                    let cb = |p: f32| {
                        progress.store((p * 1000.0).round() as u32, Ordering::Relaxed);
                    };
                    let result = (|| -> Result<BakeSummary, String> {
                        let low_mesh = extract_doc_mesh(&doc, false);
                        let res = bake_cage_maps(
                            &low_mesh,
                            &uv,
                            CageHigh::Volume(&high),
                            &opts,
                            &cb,
                        )?;
                        write_bake_files(&dir, &res.files)?;
                        let status = format!(
                            "Baked {} cage map(s) from level {top} in {:.0} ms: {} env {:.2}, margin {:+.2}, {:.1}% coverage",
                            res.files.len(),
                            res.ms,
                            opts.mode.label().to_ascii_lowercase(),
                            opts.envelope,
                            opts.margin,
                            res.coverage * 100.0
                        );
                        Ok(BakeSummary {
                            files: res
                                .files
                                .iter()
                                .map(|f| (f.file_name.clone(), f.bytes))
                                .collect(),
                            ms: res.ms,
                            status,
                            dir: dir.display().to_string(),
                            color_only: false,
                            coverage: res
                                .map_coverage
                                .iter()
                                .map(|c| (c.map.clone(), c.tile, c.coverage))
                                .collect(),
                            mirror: None,
                        })
                    })();
                    let _ = tx.send(BakeDone { result });
                });
            if let Err(e) = spawned {
                self.bake_running = false;
                self.set_status(StatusKind::Error, format!("Cannot start bake worker: {e}"));
            }
            return;
        }

        if self.bake_space == BakeSpace::Uv {
            let opts = UvBakeOptions {
                resolution: self.bake_res,
                map_res: self.bake_map_res,
                normal: self.bake_normal,
                ao: self.bake_ao,
                cavity: self.bake_cavity,
                curvature: self.bake_curvature,
                thickness: self.bake_thickness,
                color: self.bake_color,
                ao_wide: self.bake_ao_wide,
                curvature_wide: self.bake_curvature_wide,
                ao_wide_radius_voxels: gouge_core::bake::DEFAULT_AO_WIDE_RADIUS_VOXELS,
                curvature_wide_radius_voxels:
                    gouge_core::bake::DEFAULT_CURVATURE_WIDE_RADIUS_VOXELS,
                select_only: self.bake_select_only,
                format: self.bake_format,
                normal_space: self.bake_normal_space,
                ao_directions: 12,
                ao_steps: 6,
                ao_radius_voxels: 16.0,
                cavity_radius_voxels: 4.0,
                thickness_steps: 64,
                thickness_max_voxels: 48.0,
                padding: self.bake_padding,
                ao_cone: self.ao_cone,
                ao_samples: self.ao_samples,
                ao_cone_deg: self.ao_cone_deg,
                ao_denoise: self.ao_denoise,
                ao_denoise_mode: self.ao_denoise_mode,
                exr_compression: self.exr_compression,
                exr_tiles: self.exr_tiles,
                tile_res: self.tile_res.clone(),
                material: self.bake_material_name_opt(),
                mirror_reuse: self.bake_mirror_reuse,
            };
            if let Err(e) = opts.validate() {
                self.bake_running = false;
                self.bake_status = e.clone();
                self.bake_status_kind = StatusKind::Warn;
                self.set_status(StatusKind::Warn, e);
                return;
            }
            let doc = doc.clone();
            if doc.uv_layout().is_none() {
                self.bake_running = false;
                let msg = "No UV layout. Run Unwrap in the UV tab first.".to_owned();
                self.bake_status = msg.clone();
                self.bake_status_kind = StatusKind::Warn;
                self.set_status(StatusKind::Warn, msg);
                return;
            }
            self.bake_status = format!(
                "Baking UV maps at {} px ({})...",
                opts.resolution, opts.format
            );
            let spawned = thread::Builder::new()
                .name("gouge-uv-bake".to_owned())
                .spawn(move || {
                    let cb = |p: f32| {
                        progress.store((p * 1000.0).round() as u32, Ordering::Relaxed);
                    };
                    let result = (|| -> Result<BakeSummary, String> {
                        let uv = doc
                            .uv_layout()
                            .ok_or_else(|| {
                                "no UV layout: run Unwrap in the UV tab first".to_owned()
                            })?
                            .clone();
                        let mesh = extract_doc_mesh(&doc, false);
                        let res = bake_uv_maps(&doc.volume, &mesh, &uv, &opts, &cb)?;
                        write_bake_files(&dir, &res.files)?;
                        let status = format!(
                            "Baked {} map(s) in {:.0} ms: UV layout, {} coverage {:.1}% -> {}",
                            res.files.len(),
                            res.ms,
                            res.format,
                            res.coverage * 100.0,
                            dir.display()
                        );
                        Ok(BakeSummary {
                            files: res
                                .files
                                .iter()
                                .map(|f| (f.file_name.clone(), f.bytes))
                                .collect(),
                            ms: res.ms,
                            status,
                            dir: dir.display().to_string(),
                            color_only: false,
                            mirror: Some(res.mirror),
                            coverage: res
                                .map_coverage
                                .iter()
                                .map(|c| (c.map.clone(), c.tile, c.coverage))
                                .collect(),
                        })
                    })();
                    let _ = tx.send(BakeDone { result });
                });
            if let Err(e) = spawned {
                self.bake_running = false;
                self.set_status(StatusKind::Error, format!("Cannot start bake worker: {e}"));
            }
            return;
        }

        let opts = BakeOptions {
            resolution: self.bake_res,
            view: self.bake_view,
            normal: self.bake_normal,
            ao: self.bake_ao,
            cavity: self.bake_cavity,
            ..BakeOptions::default()
        };
        if let Err(e) = opts.validate() {
            self.bake_running = false;
            self.bake_status = e.clone();
            self.bake_status_kind = StatusKind::Warn;
            self.set_status(StatusKind::Warn, e);
            return;
        }
        let volume = doc.volume.clone();
        self.bake_status = format!(
            "Baking {}x{} from {}...",
            opts.resolution,
            opts.resolution,
            opts.view.name()
        );
        let spawned = thread::Builder::new()
            .name("gouge-bake".to_owned())
            .spawn(move || {
                let cb = |p: f32| {
                    progress.store((p * 1000.0).round() as u32, Ordering::Relaxed);
                };
                let result = bake_maps(&volume, &opts, &cb).and_then(|res| {
                    write_bake_files(&dir, &res.files)?;
                    let status = format!(
                        "Baked {} map(s) in {:.0} ms: {} hits ({:.1}% coverage) -> {}",
                        res.files.len(),
                        res.ms,
                        res.hits,
                        res.coverage * 100.0,
                        dir.display()
                    );
                    Ok(BakeSummary {
                        files: res
                            .files
                            .iter()
                            .map(|f| (f.file_name.clone(), f.bytes))
                            .collect(),
                        ms: res.ms,
                        status,
                        dir: dir.display().to_string(),
                        color_only: false,
                        mirror: None,
                        coverage: Vec::new(),
                    })
                });
                let _ = tx.send(BakeDone { result });
            });
        if let Err(e) = spawned {
            self.bake_running = false;
            self.set_status(StatusKind::Error, format!("Cannot start bake worker: {e}"));
        }
    }

    /// Start exporting the polypaint colour map through the UV layout to `dir/color.png`.
    pub fn export_color_map(&mut self, dir: &str, res: u32) {
        if self.bake_running {
            return;
        }
        let Some(doc) = &self.doc else {
            self.set_status(StatusKind::Warn, "Create a sculpt first.");
            return;
        };
        if doc.uv_layout().is_none() {
            self.set_status(
                StatusKind::Warn,
                "No UV layout. Run Unwrap in the UV tab first.",
            );
            return;
        }
        let out_dir = PathBuf::from(dir.trim());
        if dir.trim().is_empty() {
            self.set_status(
                StatusKind::Warn,
                "Pass an output folder for the colour map.",
            );
            return;
        }
        let opts = UvBakeOptions {
            resolution: res,
            normal: false,
            ao: false,
            cavity: false,
            curvature: false,
            thickness: false,
            color: true,
            format: BakeFormat::Png8,
            ..UvBakeOptions::default()
        };
        if let Err(e) = opts.validate() {
            self.set_status(StatusKind::Warn, e);
            return;
        }
        let doc = doc.clone();
        let tx = self.bake_tx.clone();
        let progress = Arc::clone(&self.bake_progress);
        progress.store(0, Ordering::Relaxed);
        self.bake_running = true;
        self.bake_files.clear();
        self.bake_last_ms = None;
        self.bake_status_kind = StatusKind::Info;
        self.bake_status = format!("Exporting colour map at {res} px...");
        let spawned = thread::Builder::new()
            .name("gouge-color-map".to_owned())
            .spawn(move || {
                let cb = |p: f32| {
                    progress.store((p * 1000.0).round() as u32, Ordering::Relaxed);
                };
                let result = (|| -> Result<BakeSummary, String> {
                    let uv = doc
                        .uv_layout()
                        .ok_or_else(|| "no UV layout: run Unwrap in the UV tab first".to_owned())?
                        .clone();
                    let mesh = extract_doc_mesh(&doc, false);
                    let res = bake_uv_maps(&doc.volume, &mesh, &uv, &opts, &cb)?;
                    write_bake_files(&out_dir, &res.files)?;
                    Ok(BakeSummary {
                        status: format!(
                            "Exported colour map ({}x{}) in {:.0} ms -> {}",
                            res.files.first().map_or(0, |f| f.width),
                            res.files.first().map_or(0, |f| f.height),
                            res.ms,
                            out_dir.display()
                        ),
                        files: res
                            .files
                            .iter()
                            .map(|f| (f.file_name.clone(), f.bytes))
                            .collect(),
                        ms: res.ms,
                        dir: out_dir.display().to_string(),
                        color_only: true,
                        mirror: None,
                        coverage: Vec::new(),
                    })
                })();
                let _ = tx.send(BakeDone { result });
            });
        if let Err(e) = spawned {
            self.bake_running = false;
            self.set_status(
                StatusKind::Error,
                format!("Cannot start colour map worker: {e}"),
            );
        }
    }

    /// Block until the current extraction is installed (used by screenshots and tests).
    pub fn wait_for_mesh(&mut self) {
        while let Some(wanted) = self.extracting {
            match self.extractor.rx.recv() {
                Ok(done) => {
                    if done.generation == wanted {
                        self.install_mesh(done);
                    }
                }
                Err(_) => {
                    self.extracting = None;
                    break;
                }
            }
        }
    }

    /// True while the extraction worker is producing a fresh mesh.
    pub fn is_extracting(&self) -> bool {
        self.extracting.is_some()
    }

    pub fn triangle_count(&self) -> usize {
        self.mesh.as_ref().map(|m| m.triangle_count()).unwrap_or(0)
    }

    pub fn doc_name(&self) -> Option<&str> {
        self.doc.as_ref().map(|d| d.name.as_str())
    }

    pub fn has_document(&self) -> bool {
        self.doc.is_some()
    }

    pub fn undo_depth(&self) -> usize {
        self.doc.as_ref().map(|d| d.undo_depth()).unwrap_or(0)
    }

    pub fn history_bytes(&self) -> usize {
        self.doc.as_ref().map(|d| d.history_bytes()).unwrap_or(0)
    }

    pub fn status_text(&self) -> &str {
        &self.status
    }

    /// Ask the windowed editor to close itself after `seconds`. Used by `--smoke-test` in CI.
    pub fn set_smoke_exit(&mut self, seconds: f32) {
        self.smoke_deadline = Some(Instant::now() + Duration::from_secs_f32(seconds.max(0.1)));
    }

    fn fit_camera(&mut self) {
        let bounds = self.mesh.as_ref().and_then(|m| m.bounds()).or_else(|| {
            self.doc
                .as_ref()
                .and_then(|d| d.volume.bounds())
                .map(|(a, b)| (a.to_array(), b.to_array()))
        });
        if let Some((lo, hi)) = bounds {
            let aspect = if self.viewport_px[1] > 0 {
                self.viewport_px[0] as f32 / self.viewport_px[1] as f32
            } else {
                1.2
            };
            self.camera.fit_bounds(lo, hi, aspect);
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
        self.last_remesh = None;
        self.curve_tool = CurveTool::None;
        self.selected_curve = 0;
        self.curve_selected_point = None;
        self.spline_drag = None;
        self.curve_draft.clear();
        self.curve_new = false;
        self.last_refine = None;
        self.refresh_dyn_topo_from_doc();
        self.fit_camera();
        self.request_mesh();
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

    /// Export the current mesh to `path`. Uses the export decimation ratio and the
    /// quad-dominant option from the inspector (`quads` applies to OBJ and PLY only).
    pub fn export_mesh(&mut self, path: &str, format: &str) {
        if self.extracting.is_some() {
            self.wait_for_mesh();
        }
        let Some(mesh) = &self.mesh else {
            self.set_status(
                StatusKind::Warn,
                "Nothing to export. Create a sculpt first.",
            );
            return;
        };
        let p = std::path::Path::new(path);
        let before = mesh.triangle_count();
        let (out_mesh, stats) = if self.export_decimate < 0.999 {
            let (m, st) = gouge_mesh::decimate_mesh(mesh, self.export_decimate);
            (m, Some(st))
        } else {
            (mesh.clone(), None)
        };
        let quads = self.export_quads && format != "stl";
        let quads_count = if quads {
            gouge_mesh::quad_faces(&out_mesh, 30.0)
                .iter()
                .filter(|f| f.len() == 4)
                .count()
        } else {
            0
        };
        let uv_for_export = if format == "obj" && !quads && stats.is_none() {
            self.doc
                .as_ref()
                .and_then(|d| d.uv_layout())
                .filter(|u| u.matches_mesh(out_mesh.positions.len(), out_mesh.triangle_count()))
                .map(|u| {
                    let mut layout = u.clone();
                    ensure_tri_island(&out_mesh, &mut layout);
                    (0..layout.uvs.len())
                        .map(|c| layout.udim_uv(c))
                        .collect::<Vec<_>>()
                })
        } else {
            None
        };
        let result = if quads {
            match format {
                "ply" => gouge_mesh::write_ply_quads(p, &out_mesh, true),
                _ => gouge_mesh::write_obj_quads(p, &out_mesh, true, true),
            }
        } else if let Some(uvs) = &uv_for_export {
            write_obj_uv(p, &out_mesh, true, Some(uvs))
        } else {
            match format {
                "ply" => gouge_mesh::write_ply(p, &out_mesh),
                _ => gouge_mesh::write_obj(p, &out_mesh, true),
            }
        };
        match result {
            Ok(bytes) => {
                let mut msg = format!(
                    "Exported {} triangles to {path} ({}, {:.1} MiB)",
                    out_mesh.triangle_count(),
                    format.to_uppercase(),
                    bytes as f64 / 1048576.0
                );
                if let Some(st) = stats {
                    msg.push_str(&format!(", decimated from {}", st.before_triangles));
                }
                if quads_count > 0 {
                    msg.push_str(&format!(", {quads_count} quads"));
                }
                if uv_for_export.is_some() {
                    msg.push_str(", with UVs");
                }
                let _ = before;
                msg.push('.');
                self.set_status(StatusKind::Good, msg);
            }
            Err(e) => self.set_status(StatusKind::Error, e),
        }
    }

    /// Set the remesh polish options (grid snap, detail projection, hole filling).
    pub fn set_remesh_polish(&mut self, snap_grid: bool, project: bool, fill_holes: bool) {
        self.remesh_snap_grid = snap_grid;
        self.remesh_project = project;
        self.remesh_fill_holes = fill_holes;
    }

    /// Set the remesh target resolution in voxels per unit (switches the unit to v / unit).
    pub fn set_remesh_res(&mut self, res: f32) {
        self.remesh_unit_mm = false;
        self.remesh_res = res.clamp(20.0, 1024.0);
        self.remesh_mm = gouge_core::doc::voxel_mm_for_res(self.remesh_res);
    }

    /// Set export decimation (triangle ratio 0.01..1; 1 = off) and quad-dominant output.
    pub fn set_export_decimation(&mut self, ratio: f32, quads: bool) {
        self.export_decimate = ratio.clamp(0.01, 1.0);
        self.export_quads = quads;
    }

    /// Active multires level, level count and active resolution, when a document is open.
    pub fn level_info(&self) -> Option<(usize, usize, f32)> {
        self.doc
            .as_ref()
            .map(|d| (d.active_level(), d.level_count(), d.volume.res))
    }

    /// Add a multires level at twice the top resolution and make it active.
    pub fn do_subdivide(&mut self) {
        let Some(doc) = &mut self.doc else {
            self.set_status(StatusKind::Warn, "Create a sculpt first.");
            return;
        };
        match doc.subdivide() {
            Ok(stats) => {
                self.request_mesh();
                self.set_status(
                    StatusKind::Good,
                    format!(
                        "Subdivided to level {} ({:.0} v/unit, {:.3} mm voxels).",
                        stats.new_level,
                        stats.new_res,
                        gouge_core::doc::voxel_mm_for_res(stats.new_res)
                    ),
                );
            }
            Err(e) => self.set_status(StatusKind::Warn, e),
        }
    }

    /// Switch the active multires level by `delta` (+1 up, -1 down).
    pub fn step_level(&mut self, delta: i32) {
        let Some(doc) = &mut self.doc else {
            self.set_status(StatusKind::Warn, "Create a sculpt first.");
            return;
        };
        let target = doc.active_level() as i32 + delta;
        if target < 0 || target as usize >= doc.level_count() {
            let msg = if delta < 0 {
                "Already at the base level."
            } else {
                "Already at the highest level."
            };
            self.set_status(StatusKind::Warn, msg);
            return;
        }
        match doc.set_level(target as usize) {
            Ok(info) => {
                self.request_mesh();
                self.set_status(
                    StatusKind::Info,
                    format!(
                        "Active level {} of {} ({:.0} v/unit).",
                        info.active_level,
                        info.count - 1,
                        info.levels[info.active_level].res
                    ),
                );
            }
            Err(e) => self.set_status(StatusKind::Warn, e),
        }
    }

    /// Delete every multires level above the active one.
    pub fn do_delete_higher(&mut self) {
        let Some(doc) = &mut self.doc else {
            self.set_status(StatusKind::Warn, "Create a sculpt first.");
            return;
        };
        match doc.delete_higher_levels() {
            Ok(info) => {
                self.request_mesh();
                self.set_status(
                    StatusKind::Good,
                    format!(
                        "Deleted higher levels; {} level(s) remain, active level {}.",
                        info.count, info.active_level
                    ),
                );
            }
            Err(e) => self.set_status(StatusKind::Warn, e),
        }
    }

    /// Make the active level the new base level (delete every level below it).
    pub fn do_delete_lower(&mut self) {
        let Some(doc) = &mut self.doc else {
            self.set_status(StatusKind::Warn, "Create a sculpt first.");
            return;
        };
        match doc.delete_lower_levels() {
            Ok(info) => {
                self.request_mesh();
                self.set_status(
                    StatusKind::Good,
                    format!(
                        "Deleted lower levels; active level 0 is now the base ({:.0} v/unit), {} level(s) remain.",
                        info.levels[0].res, info.count
                    ),
                );
            }
            Err(e) => self.set_status(StatusKind::Warn, e),
        }
    }

    pub fn do_undo(&mut self) {
        let Some(doc) = &mut self.doc else { return };
        match doc.undo() {
            Some(label) => {
                self.request_mesh();
                self.set_status(StatusKind::Info, format!("Undid {label}."));
            }
            None => self.set_status(StatusKind::Warn, "Nothing to undo."),
        }
    }

    pub fn do_redo(&mut self) {
        let Some(doc) = &mut self.doc else { return };
        match doc.redo() {
            Some(label) => {
                self.request_mesh();
                self.set_status(StatusKind::Info, format!("Redid {label}."));
            }
            None => self.set_status(StatusKind::Warn, "Nothing to redo."),
        }
    }

    pub fn do_remesh(&mut self) {
        let Some(doc) = &mut self.doc else {
            self.set_status(
                StatusKind::Warn,
                "Nothing to remesh. Create a sculpt first.",
            );
            return;
        };
        let opts = if self.remesh_unit_mm {
            RemeshOptions {
                res: None,
                voxel_size_mm: Some(self.remesh_mm.clamp(0.2, 5.0)),
                smooth: self.remesh_smooth,
                snap_grid: self.remesh_snap_grid,
                project: self.remesh_project,
                fill_holes: self.remesh_fill_holes,
                hole_limit_blocks: 64,
            }
        } else {
            RemeshOptions {
                res: Some(self.remesh_res.round().clamp(20.0, 1024.0)),
                voxel_size_mm: None,
                smooth: self.remesh_smooth,
                snap_grid: self.remesh_snap_grid,
                project: self.remesh_project,
                fill_holes: self.remesh_fill_holes,
                hole_limit_blocks: 64,
            }
        };
        let t = Instant::now();
        match doc.remesh_with(&opts) {
            Ok(stats) => {
                let ms = t.elapsed().as_secs_f64() * 1000.0;
                self.remesh_res = stats.new_res;
                self.remesh_mm = stats.voxel_size_mm;
                let mut extras = Vec::new();
                if stats.snapped_grid {
                    extras.push("snap grid".to_owned());
                }
                if stats.projected {
                    extras.push("project".to_owned());
                }
                if self.remesh_fill_holes {
                    extras.push(format!("fill holes {}", stats.holes_filled));
                }
                if stats.higher_levels_kept > 0 {
                    extras.push(format!("kept {} higher level(s)", stats.higher_levels_kept));
                }
                let summary = format!(
                    "{:.0} -> {:.0} v/unit (voxel {:.3} mm), {} blocks, {:.1} MiB, {:.0} ms{}",
                    stats.old_res,
                    stats.new_res,
                    stats.voxel_size_mm,
                    stats.new_active_blocks,
                    stats.memory_bytes as f64 / 1048576.0,
                    ms,
                    if extras.is_empty() {
                        String::new()
                    } else {
                        format!("; {}", extras.join(", "))
                    }
                );
                self.last_remesh = Some(summary.clone());
                self.request_mesh();
                self.set_status(StatusKind::Good, format!("Remeshed {summary}."));
            }
            Err(e) => self.set_status(StatusKind::Error, e),
        }
    }

    // ---------------------------------------------------------------- native dialogs

    fn native_open_dialog(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("Gouge document", &["gouge"])
            .set_title("Open Gouge document")
            .pick_file()
        {
            let s = path.display().to_string();
            self.open_document(&s);
        }
    }

    fn native_save_dialog(&mut self) {
        if self.doc.is_none() {
            self.set_status(StatusKind::Warn, "Nothing to save. Create a sculpt first.");
            return;
        }
        if let Some(mut path) = rfd::FileDialog::new()
            .add_filter("Gouge document", &["gouge"])
            .set_title("Save Gouge document")
            .set_file_name("sculpt.gouge")
            .save_file()
        {
            if path.extension().is_none() {
                path.set_extension("gouge");
            }
            let s = path.display().to_string();
            self.save_document(&s);
        }
    }

    fn native_import_dialog(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("Wavefront OBJ", &["obj"])
            .set_title("Import OBJ mesh")
            .pick_file()
        {
            let res = self.remesh_res.round();
            let s = path.display().to_string();
            self.import_obj(&s, res);
        }
    }

    fn native_export_dialog(&mut self, format: &str) {
        if self.doc.is_none() {
            self.set_status(
                StatusKind::Warn,
                "Nothing to export. Create a sculpt first.",
            );
            return;
        }
        let (name, filter, title) = if format == "ply" {
            ("sculpt.ply", "Binary PLY", "Export PLY mesh")
        } else {
            ("sculpt.obj", "Wavefront OBJ", "Export OBJ mesh")
        };
        if let Some(mut path) = rfd::FileDialog::new()
            .add_filter(filter, &[format])
            .set_title(title)
            .set_file_name(name)
            .save_file()
        {
            if path.extension().is_none() {
                path.set_extension(format);
            }
            let s = path.display().to_string();
            self.export_mesh(&s, format);
        }
    }

    /// Open dropped files: `.gouge` documents and `.obj` meshes. Other files are reported.
    pub fn handle_dropped(&mut self, paths: &[PathBuf]) {
        let mut opened = 0usize;
        let mut imported = 0usize;
        let mut skipped: Option<String> = None;
        for p in paths {
            let ext = p
                .extension()
                .map(|e| e.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            let s = p.display().to_string();
            match ext.as_str() {
                "gouge" => {
                    self.open_document(&s);
                    opened += 1;
                }
                "obj" => {
                    let res = self.remesh_res.round();
                    self.import_obj(&s, res);
                    imported += 1;
                }
                _ => skipped = Some(s),
            }
        }
        if opened + imported > 0 {
            return;
        }
        if let Some(name) = skipped {
            self.set_status(
                StatusKind::Warn,
                format!("Cannot open {name}: drop a .gouge document or an .obj mesh."),
            );
        }
    }

    fn params(&self) -> BrushParams {
        let sym = self.doc.as_ref().map(|d| d.symmetry()).unwrap_or_default();
        BrushParams {
            kind: self.brush,
            radius: self.radius,
            strength: self.strength,
            falloff: self.falloff,
            spacing: self.spacing,
            symmetry_x: sym.x,
            symmetry_y: sym.y,
            symmetry_z: sym.z,
            radial: sym.radial,
            lazy: self.lazy,
            curve: self.curve(),
            clip_mode: self.clip_mode,
        }
    }

    /// Clip-curve mode selected in the Sculpt tab.
    pub fn clip_mode(&self) -> ClipMode {
        self.clip_mode
    }

    /// Select the clip-curve mode (`plane` or `stroke`).
    pub fn set_clip_mode(&mut self, mode: ClipMode) {
        self.clip_mode = mode;
    }

    /// True when shell extraction copies mask, colour, polygroups and layers.
    pub fn shell_copy_enabled(&self) -> bool {
        self.shell_copy
    }

    /// Turn copying of mask, colour, polygroups and layers onto a shell on or off.
    pub fn set_shell_copy(&mut self, copy: bool) {
        self.shell_copy = copy;
    }

    /// Rays and cone angle of the Shell tab thickness check.
    pub fn thin_ray_options(&self) -> (u8, f32) {
        (self.thin_rays, self.thin_cone)
    }

    /// Set rays (1 to 9) and cone angle in degrees (0 to 60) of the thickness check.
    pub fn set_thin_ray_options(&mut self, rays: u8, cone_deg: f32) -> Result<(), String> {
        gouge_core::ThicknessOptions {
            rays,
            cone_deg,
            ..Default::default()
        }
        .validate()?;
        self.thin_rays = rays;
        self.thin_cone = cone_deg;
        Ok(())
    }

    /// The custom falloff curve from the editor control points.
    fn curve(&self) -> FalloffCurve {
        let pts: Vec<(f32, f32)> = self.curve_points.iter().map(|p| (p[0], p[1])).collect();
        FalloffCurve::from_points(&pts).unwrap_or_default()
    }

    /// Current brush falloff preset name (for tests and status).
    pub fn falloff_name(&self) -> &'static str {
        self.falloff.name()
    }

    /// Current brush kind.
    pub fn brush_kind(&self) -> BrushKind {
        self.brush
    }

    /// Select the active brush kind.
    pub fn set_brush_kind(&mut self, kind: BrushKind) {
        self.brush = kind;
    }

    /// Screen rectangle of the falloff curve canvas from the last frame, when the curve is open.
    pub fn curve_canvas_rect(&self) -> Option<Rect> {
        self.curve_canvas_rect
    }

    /// Screen rectangle of the Bake maps button from the last frame, when the Export tab is open.
    pub fn bake_button_rect(&self) -> Option<Rect> {
        self.bake_button_rect
    }

    /// Control points of the custom falloff curve.
    pub fn curve_points(&self) -> &[[f32; 2]] {
        &self.curve_points
    }

    /// Screen rectangle of a brush rail button from the last frame.
    pub fn brush_button_rect(&self, kind: BrushKind) -> Option<Rect> {
        self.brush_rects
            .iter()
            .find(|(k, _)| *k == kind)
            .map(|(_, r)| *r)
    }

    /// Current custom falloff curve table.
    pub fn falloff_curve(&self) -> FalloffCurve {
        self.curve()
    }

    /// Set the custom curve control points and select the curve falloff (for demos and tests).
    pub fn set_falloff_curve(&mut self, points: &[[f32; 2]]) -> Result<(), String> {
        let pts: Vec<(f32, f32)> = points.iter().map(|p| (p[0], p[1])).collect();
        FalloffCurve::from_points(&pts)?;
        self.curve_points = points.to_vec();
        self.falloff = Falloff::Curve;
        Ok(())
    }

    pub fn camera_angles(&self) -> (f32, f32) {
        (self.camera.yaw, self.camera.pitch)
    }

    pub fn is_wireframe(&self) -> bool {
        self.wireframe
    }

    pub fn symmetry(&self) -> Option<gouge_core::Symmetry> {
        self.doc.as_ref().map(|d| d.symmetry())
    }

    /// (radius, strength, lazy radius) of the current brush settings.
    pub fn brush_settings(&self) -> (f32, f32, f32) {
        (self.radius, self.strength, self.lazy)
    }

    /// Apply a list of strokes to the current document (used by demos and tests).
    pub fn apply_spec(&mut self, spec: &gouge_core::StrokeSpec) -> Result<usize, String> {
        let doc = self
            .doc
            .as_mut()
            .ok_or_else(|| "no document open".to_owned())?;
        let stats = doc.apply_spec(spec)?;
        self.request_mesh();
        Ok(stats.len())
    }

    pub fn load_demo(&mut self, name: &str) -> Result<(), String> {
        crate::demo::run(self, name)
    }

    /// Pick a material for the viewport and store it on the active subtool, so merged renders
    /// show each subtool with its own material.
    pub fn set_material(&mut self, material: Material) {
        self.material = material;
        if let Some(doc) = &mut self.doc {
            let index = doc.active_subtool();
            let _ = doc.set_subtool_material(index, material.name());
        }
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
            wireframe: self.wireframe,
            light_background: theme::mode() == theme::ThemeMode::Light,
            preview: self.preview,
            cavity: self.preview_cavity,
            curvature: self.preview_curvature,
        };
        if self.renderer.is_none() {
            let created = Renderer::new();
            if let Ok(r) = &created {
                self.adapter_desc = Some(r.adapter_description());
            }
            self.renderer = Some(created);
        }
        let mesh = self.mesh.as_ref();
        let mode_tag: u64 = match self.view_mode.as_str() {
            "painted" => 1,
            "mask" => 2,
            "polygroup" => 3,
            "select" => 4,
            _ => 0,
        } + if theme::mode() == theme::ThemeMode::Light {
            8
        } else {
            0
        };
        let key = self.mesh_key.wrapping_mul(16).wrapping_add(mode_tag);
        let colours: Option<Vec<[f32; 3]>> = if self.view_mode == "select" {
            match (mesh, self.doc.as_ref()) {
                (Some(m), Some(d)) => Some(selection_colors(&d.volume, m)),
                _ => None,
            }
        } else {
            mesh.and_then(|m| gouge_mesh::view_colors(m, &self.view_mode).ok().flatten())
        };
        // Overlay lines: painted seams (blue) and the cage preview wireframe (orange).
        let mut lines: Vec<LineSeg> = Vec::new();
        if let Some(doc) = &self.doc {
            for s in doc.seams() {
                lines.push(LineSeg {
                    a: s[0],
                    b: s[1],
                    color: [0.24, 0.52, 0.95],
                });
            }
        }
        if self.cage_preview && self.bake_mode == BakeMode::Cage {
            if let Some(m) = mesh {
                let cage = if self.cage_mode == CageMode::Mesh {
                    self.doc
                        .as_ref()
                        .map(|d| d.cage_mesh())
                        .filter(|c| c.len() == m.positions.len())
                        .map(|c| c.to_vec())
                } else {
                    None
                };
                if let Some(cage) = cage {
                    for tri in m.indices.as_chunks::<3>().0 {
                        for (a, b) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
                            lines.push(LineSeg {
                                a: cage[a as usize],
                                b: cage[b as usize],
                                color: [1.0, 0.55, 0.15],
                            });
                        }
                    }
                } else {
                    for s in cage_wire(m, self.cage_envelope) {
                        lines.push(LineSeg {
                            a: s[0],
                            b: s[1],
                            color: [1.0, 0.55, 0.15],
                        });
                    }
                }
            }
        }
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
                colors: colours.as_deref(),
                materials: None,
                indices: &m.indices,
                lines: if lines.is_empty() {
                    None
                } else {
                    Some(lines.as_slice())
                },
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
        let u = ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
        let v = ((pos.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
        let aspect = rect.width() / rect.height().max(1.0);
        let (origin, dir) = self.camera.ray(u, v, aspect);
        let grab = self.brush == BrushKind::Grab;
        let params = self.params();
        let plane_n = -self.camera.forward();
        let mut started: Option<StrokeDrag> = None;
        let mut error: Option<String> = None;
        let mut missed = false;
        if let Some(doc) = &mut self.doc {
            match doc.volume.raycast(origin, dir, 200.0) {
                Some((_, hit, _)) => {
                    let pts = [hit];
                    match doc.begin_stroke(&params, &pts) {
                        Ok(mut session) => {
                            let blocks = doc.step_stroke(&mut session, &pts).unwrap_or(0);
                            started = Some(StrokeDrag {
                                session,
                                points: vec![hit],
                                start_hit: hit,
                                plane_n,
                                current: hit,
                                grab,
                                blocks,
                            });
                        }
                        Err(e) => error = Some(e),
                    }
                }
                None => missed = true,
            }
        }
        if missed {
            self.set_status(StatusKind::Warn, "No surface under the cursor.");
            return;
        }
        if let Some(e) = error {
            self.set_status(StatusKind::Error, e);
            return;
        }
        if started.is_some() {
            self.drag = started;
            self.request_mesh();
        }
    }

    fn update_stroke(&mut self, world: Vec3) {
        let pts = {
            let Some(drag) = &mut self.drag else { return };
            drag.current = world;
            if !drag.grab {
                let last = *drag.points.last().unwrap();
                if (world - last).length() > self.radius * self.spacing.max(0.05) * 0.5 {
                    drag.points.push(world);
                }
            }
            if drag.grab {
                vec![drag.start_hit, drag.current]
            } else {
                drag.points.clone()
            }
        };
        let result = match (&mut self.doc, &mut self.drag) {
            (Some(doc), Some(drag)) => doc
                .step_stroke(&mut drag.session, &pts)
                .map(|changed| drag.blocks += changed),
            _ => return,
        };
        match result {
            Ok(_) => self.request_mesh(),
            Err(e) => self.set_status(StatusKind::Error, e),
        }
    }

    fn end_stroke(&mut self) {
        let Some(drag) = self.drag.take() else { return };
        let Some(doc) = &mut self.doc else { return };
        let mut pts = drag.points;
        if !drag.grab && (drag.current - *pts.last().unwrap()).length() > 1e-5 {
            pts.push(drag.current);
        }
        let stats = doc.finish_stroke(drag.session, &pts);
        let mut msg = format!(
            "{} stroke: {} dabs, {} blocks changed. Undo memory {:.1} MiB ({} steps).",
            stats.brush,
            stats.dabs,
            stats.blocks_changed,
            doc.history_bytes() as f64 / 1048576.0,
            doc.undo_depth()
        );
        if stats.dyn_topo_steps > 0 {
            if let Some(res) = stats.dyn_topo_res {
                let steps = stats.dyn_topo_steps;
                let prev = res / 2f32.powi(steps as i32);
                let text = format!(
                    "res {:.0} -> {:.0}, {} step{}",
                    prev,
                    res,
                    steps,
                    if steps == 1 { "" } else { "s" }
                );
                msg.push_str(&format!(" Dynamic topology: {text}."));
                self.last_refine = Some(text);
            }
        }
        self.set_status(StatusKind::Info, msg);
        self.request_mesh();
    }

    // ---------------------------------------------------------------- v1.5 transform tools

    /// Mutable access to the open document (for tools and the screenshot path).
    pub fn doc_mut(&mut self) -> Option<&mut SculptDoc> {
        self.doc.as_mut()
    }

    /// Request a fresh mesh after a change made directly on the document.
    pub fn refresh_after_transform(&mut self) {
        self.request_mesh();
    }

    /// Minimum thickness and cavity threshold of the Shell tab check.
    pub fn thin_options(&self) -> (f32, f32) {
        (self.thin_min, self.thin_cavity)
    }

    /// True when the Shell tab check paints thin cells into the protection mask.
    pub fn mark_thin_enabled(&self) -> bool {
        self.thin_mark
    }

    /// Deformers of the active subtool in order.
    pub fn deformers(&self) -> Vec<gouge_core::Deformer> {
        self.doc
            .as_ref()
            .map(|d| d.deformers().to_vec())
            .unwrap_or_default()
    }

    /// Index of the deformer loaded into the Deform tab controls, when any.
    pub fn selected_deformer(&self) -> Option<usize> {
        let n = self.deformers().len();
        self.deform_selected.filter(|&i| i < n)
    }

    /// Kind, axis and strength shown in the Deform tab controls.
    pub fn deform_controls(&self) -> (gouge_core::DeformerKind, gouge_core::DeformAxis, f32) {
        (self.deform_kind, self.deform_axis, self.deform_strength)
    }

    /// Load a deformer into the Deform tab controls for editing.
    pub fn select_deformer(&mut self, index: usize) -> bool {
        match self.deformers().get(index).cloned() {
            Some(d) => {
                self.deform_selected = Some(index);
                self.deform_kind = d.kind;
                self.deform_axis = d.axis;
                self.deform_strength = d.strength;
                true
            }
            None => false,
        }
    }

    /// Add a deformer with the Deform tab controls. Undoable.
    pub fn do_add_deformer(&mut self) -> bool {
        let (kind, axis, strength) = (self.deform_kind, self.deform_axis, self.deform_strength);
        let Some(doc) = &mut self.doc else {
            self.set_status(StatusKind::Warn, "Create a sculpt first.");
            return false;
        };
        match doc.add_deformer(kind, axis, strength) {
            Ok(list) => {
                let index = list.len() - 1;
                self.deform_selected = None;
                self.set_status(
                    StatusKind::Good,
                    format!(
                        "Added deformer {index}: {} along {} at {:+.2}.",
                        kind.name(),
                        axis.name(),
                        strength
                    ),
                );
                self.request_mesh();
                true
            }
            Err(e) => {
                self.set_status(StatusKind::Error, e);
                false
            }
        }
    }

    /// Update deformer `index` with the Deform tab controls. Undoable.
    pub fn do_update_deformer(&mut self, index: usize) -> bool {
        let (kind, axis, strength) = (self.deform_kind, self.deform_axis, self.deform_strength);
        let Some(doc) = &mut self.doc else {
            self.set_status(StatusKind::Warn, "Create a sculpt first.");
            return false;
        };
        match doc.set_deformer(index, Some(kind), Some(axis), Some(strength)) {
            Ok(_) => {
                self.set_status(
                    StatusKind::Good,
                    format!(
                        "Updated deformer {index}: {} along {} at {:+.2}.",
                        kind.name(),
                        axis.name(),
                        strength
                    ),
                );
                self.request_mesh();
                true
            }
            Err(e) => {
                self.set_status(StatusKind::Error, e);
                false
            }
        }
    }

    /// Remove deformer `index`. Undoable.
    pub fn do_remove_deformer(&mut self, index: usize) -> bool {
        let Some(doc) = &mut self.doc else {
            return false;
        };
        match doc.remove_deformer(index) {
            Ok(list) => {
                self.deform_selected = None;
                self.set_status(
                    StatusKind::Good,
                    format!("Removed deformer {index}; {} remain.", list.len()),
                );
                self.request_mesh();
                true
            }
            Err(e) => {
                self.set_status(StatusKind::Error, e);
                false
            }
        }
    }

    /// Remove every deformer of the active subtool. Undoable.
    pub fn do_clear_deformers(&mut self) -> bool {
        let Some(doc) = &mut self.doc else {
            return false;
        };
        match doc.clear_deformers() {
            Ok(list) => {
                self.deform_selected = None;
                self.set_status(
                    StatusKind::Good,
                    format!("Cleared deformers; {} remain.", list.len()),
                );
                self.request_mesh();
                true
            }
            Err(e) => {
                self.set_status(StatusKind::Error, e);
                false
            }
        }
    }

    /// Bake the deformer list into the active level. Undoable in one step.
    pub fn do_bake_deformers(&mut self) -> bool {
        let Some(doc) = &mut self.doc else {
            return false;
        };
        match doc.bake_deformers() {
            Ok(stats) => {
                self.deform_selected = None;
                self.set_status(
                    StatusKind::Good,
                    format!(
                        "Baked {} deformer(s) into {} level(s), {} higher kept, {} layer(s) resampled ({} blocks).",
                        stats.deformers_baked,
                        stats.levels_baked,
                        stats.higher_levels_kept,
                        stats.layers_resampled,
                        stats.active_blocks
                    ),
                );
                self.request_mesh();
                true
            }
            Err(e) => {
                self.set_status(StatusKind::Error, e);
                false
            }
        }
    }

    /// Shell extraction settings of the Shell tab.
    pub fn set_shell_options(
        &mut self,
        thickness: f32,
        smooth: u32,
        source: gouge_core::ShellSource,
    ) -> Result<(), String> {
        gouge_core::ShellOptions {
            thickness,
            smooth,
            source,
            ..Default::default()
        }
        .validate()?;
        self.shell_thickness = thickness;
        self.shell_smooth = smooth;
        self.shell_source = source;
        Ok(())
    }

    /// Thickness and cavity check settings of the Shell tab.
    pub fn set_thin_options(
        &mut self,
        min_thickness: f32,
        cavity_threshold: f32,
        mark: bool,
    ) -> Result<(), String> {
        gouge_core::ThicknessOptions {
            min_thickness,
            cavity_threshold,
            max_regions: 16,
            ..Default::default()
        }
        .validate()?;
        self.thin_min = min_thickness;
        self.thin_cavity = cavity_threshold;
        self.thin_mark = mark;
        Ok(())
    }

    /// Summary line of the last shell extraction.
    pub fn shell_result(&self) -> Option<&str> {
        self.shell_result.as_deref()
    }

    /// Report of the last thickness and cavity check.
    pub fn thickness_report(&self) -> Option<&gouge_core::ThicknessReport> {
        self.thin_report.as_ref()
    }

    /// Extract a shell subtool from the selected region with the Shell tab settings. Undoable.
    pub fn do_extract_shell(&mut self) -> bool {
        let opts = gouge_core::ShellOptions {
            thickness: self.shell_thickness,
            smooth: self.shell_smooth,
            source: self.shell_source,
            copy: self.shell_copy,
        };
        let Some(doc) = &mut self.doc else {
            self.set_status(StatusKind::Warn, "Create a sculpt first.");
            return false;
        };
        match doc.extract_shell(&opts) {
            Ok(stats) => {
                let index = doc.active_subtool();
                let copied = if stats.copy {
                    format!(
                        " Copied {} mask, {} colour and {} group cells, {} layer(s).",
                        stats.masks_copied,
                        stats.color_cells,
                        stats.groups_copied,
                        stats.layers_copied
                    )
                } else {
                    String::new()
                };
                let text = format!(
                    "Shell subtool {} from {}: {:.3} units ({:.1} mm), {} blocks, {} region cells.{}",
                    index,
                    stats.source.name(),
                    stats.thickness,
                    stats.thickness_mm,
                    stats.active_blocks,
                    stats.region_cells,
                    copied
                );
                self.shell_result = Some(text.clone());
                self.set_status(StatusKind::Good, text);
                self.request_mesh();
                true
            }
            Err(e) => {
                self.set_status(StatusKind::Error, e);
                false
            }
        }
    }

    /// Run the thickness and cavity check with the Shell tab settings.
    pub fn do_thickness_check(&mut self) -> bool {
        let opts = gouge_core::ThicknessOptions {
            min_thickness: self.thin_min,
            cavity_threshold: self.thin_cavity,
            max_regions: 16,
            rays: self.thin_rays,
            cone_deg: self.thin_cone,
        };
        let mark = self.thin_mark;
        let Some(doc) = &mut self.doc else {
            self.set_status(StatusKind::Warn, "Create a sculpt first.");
            return false;
        };
        match doc.thickness_check(&opts, mark) {
            Ok(report) => {
                let text = if report.thin_cells == 0 {
                    format!(
                        "Thickness check ({} rays, {} deg cone): {} cells, no thin cells below {:.3} units ({} cavity cells, {} void cells, {:.1} ms).",
                        report.rays,
                        report.cone_deg,
                        report.cells_checked,
                        report.min_thickness,
                        report.cavity_cells,
                        report.void_cells,
                        report.ms
                    )
                } else {
                    format!(
                        "Thickness check ({} rays, {} deg cone): {} thin of {} cells ({:.1}%) in {} region(s); cavity cells {}, void cells {}, min {:.4} units{}.",
                        report.rays,
                        report.cone_deg,
                        report.thin_cells,
                        report.cells_checked,
                        report.thin_percent,
                        report.region_count,
                        report.cavity_cells,
                        report.void_cells,
                        report.min_measured,
                        if report.masked_cells > 0 {
                            format!("; masked {} cells", report.masked_cells)
                        } else {
                            String::new()
                        }
                    )
                };
                self.thin_report = Some(report);
                if mark {
                    self.request_mesh();
                }
                self.set_status(StatusKind::Info, text);
                true
            }
            Err(e) => {
                self.set_status(StatusKind::Error, e);
                false
            }
        }
    }

    fn ui_deform(&mut self, ui: &mut Ui) {
        theme::section_label(ui, "Deformers");
        ui.add_space(2.0);
        ui.label(
            RichText::new(
                "Non-destructive bend, twist, taper and squash. They stay editable and apply to the viewport, exports and renders.",
            )
            .size(11.5)
            .color(theme::muted()),
        );
        ui.add_space(6.0);
        let has_doc = self.doc.is_some();
        let selected = self.selected_deformer();
        let kind = self.deform_kind;
        ui.horizontal(|ui| {
            ui.label(RichText::new("Kind").size(12.0).color(theme::muted()));
            for k in gouge_core::DeformerKind::ALL {
                let r = compact_segment_button(ui, k.name(), kind == k).on_hover_text(match k {
                    gouge_core::DeformerKind::Bend => {
                        "Bend around the axis toward the next axis (parabolic-free circular arc)"
                    }
                    gouge_core::DeformerKind::Twist => "Twist the cross-section around the axis",
                    gouge_core::DeformerKind::Taper => "Scale the cross-section along the axis",
                    gouge_core::DeformerKind::Squash => {
                        "Scale along the axis and inversely across it (volume preserved)"
                    }
                });
                let key = match k {
                    gouge_core::DeformerKind::Bend => "deform_kind_bend",
                    gouge_core::DeformerKind::Twist => "deform_kind_twist",
                    gouge_core::DeformerKind::Taper => "deform_kind_taper",
                    gouge_core::DeformerKind::Squash => "deform_kind_squash",
                };
                self.control_rects.insert(key, r.rect);
                if r.clicked() {
                    self.deform_kind = k;
                }
            }
        });
        ui.add_space(2.0);
        let axis = self.deform_axis;
        ui.horizontal(|ui| {
            ui.label(RichText::new("Axis").size(12.0).color(theme::muted()));
            for a in gouge_core::DeformAxis::ALL {
                let r = compact_segment_button(ui, a.name(), axis == a)
                    .on_hover_text("Main axis of the deformer");
                let key = match a {
                    gouge_core::DeformAxis::X => "deform_axis_x",
                    gouge_core::DeformAxis::Y => "deform_axis_y",
                    gouge_core::DeformAxis::Z => "deform_axis_z",
                };
                self.control_rects.insert(key, r.rect);
                if r.clicked() {
                    self.deform_axis = a;
                }
            }
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Strength").size(12.0).color(theme::muted()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("{:+.2}", self.deform_strength))
                        .size(12.0)
                        .color(theme::text())
                        .family(FontFamily::Monospace),
                );
            });
        });
        ui.add(
            egui::Slider::new(&mut self.deform_strength, -1.0..=1.0)
                .show_value(false)
                .trailing_fill(true),
        )
        .on_hover_text("Deformer strength, -1 to 1. 0 is the identity.");
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if let Some(i) = selected {
                let r = theme::action_button(ui, "check", "Update", true, has_doc)
                    .on_hover_text("Apply the kind, axis and strength to the selected deformer");
                self.control_rects.insert("deform_update", r.rect);
                if r.clicked() {
                    self.do_update_deformer(i);
                }
                let r = theme::icon_button(
                    ui,
                    "plus",
                    "Add as a new deformer instead of updating the selected one",
                    false,
                    has_doc,
                );
                self.control_rects.insert("deform_add", r.rect);
                if r.clicked() {
                    self.do_add_deformer();
                }
                let r =
                    theme::icon_button(ui, "x", "Stop editing the selected deformer", false, true);
                self.control_rects.insert("deform_deselect", r.rect);
                if r.clicked() {
                    self.deform_selected = None;
                }
            } else {
                let r = theme::action_button(ui, "plus", "Add deformer", false, has_doc)
                    .on_hover_text(
                        "Add a deformer with the kind, axis and strength above (undoable)",
                    );
                self.control_rects.insert("deform_add", r.rect);
                if r.clicked() {
                    self.do_add_deformer();
                }
            }
        });
        ui.add_space(8.0);
        let deformers = self.deformers();
        if deformers.is_empty() {
            ui.label(
                RichText::new("No deformers. The mesh is its stored shape.")
                    .size(11.5)
                    .color(theme::faint()),
            );
        } else {
            const ROW_KEYS: [&str; 4] = [
                "deform_row_0",
                "deform_row_1",
                "deform_row_2",
                "deform_row_3",
            ];
            const DEL_KEYS: [&str; 4] = [
                "deform_remove_0",
                "deform_remove_1",
                "deform_remove_2",
                "deform_remove_3",
            ];
            for (i, d) in deformers.iter().take(4).enumerate() {
                ui.horizontal(|ui| {
                    let label = format!(
                        "{i}  {} · {} · {:+.2}",
                        d.kind.name(),
                        d.axis.name(),
                        d.strength
                    );
                    let r = compact_segment_button(ui, &label, selected == Some(i))
                        .on_hover_text("Click to load this deformer into the controls above");
                    self.control_rects.insert(ROW_KEYS[i], r.rect);
                    if r.clicked() {
                        self.select_deformer(i);
                    }
                    let r = theme::icon_button(
                        ui,
                        "trash",
                        "Remove this deformer (undoable)",
                        false,
                        has_doc,
                    );
                    self.control_rects.insert(DEL_KEYS[i], r.rect);
                    if r.clicked() {
                        self.do_remove_deformer(i);
                    }
                });
                ui.add_space(2.0);
            }
            if deformers.len() > 4 {
                ui.label(
                    RichText::new(format!("+{} more deformers", deformers.len() - 4))
                        .size(11.0)
                        .color(theme::faint()),
                );
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let r = theme::action_button(ui, "package", "Bake to mesh", false, has_doc)
                    .on_hover_text(
                        "Write the deformers into the active and higher multires levels, keeping higher levels and resampling layer deltas (undo restores)",
                    );
                self.control_rects.insert("deform_bake", r.rect);
                if r.clicked() {
                    self.do_bake_deformers();
                }
                let r = theme::icon_button(ui, "trash", "Clear all deformers (undoable)", false, has_doc);
                self.control_rects.insert("deform_clear", r.rect);
                if r.clicked() {
                    self.do_clear_deformers();
                }
            });
        }
        ui.add_space(8.0);
        ui.label(
            RichText::new("Deformers are saved in .gouge format v9 and undo in one step each.")
                .size(11.0)
                .color(theme::faint()),
        );
    }

    fn ui_shell(&mut self, ui: &mut Ui) {
        theme::section_label(ui, "Extract shell");
        ui.add_space(2.0);
        ui.label(
            RichText::new(
                "Build a new subtool from the masked or painted cells: the outer surface stays, a back surface sits one thickness below it.",
            )
            .size(11.5)
            .color(theme::muted()),
        );
        ui.add_space(6.0);
        let has_doc = self.doc.is_some();
        let source = self.shell_source;
        ui.horizontal(|ui| {
            ui.label(RichText::new("Region").size(12.0).color(theme::muted()));
            for s in gouge_core::ShellSource::ALL {
                let r = compact_segment_button(ui, s.name(), source == s).on_hover_text(match s {
                    gouge_core::ShellSource::Mask => "Cells with protection mask above zero",
                    gouge_core::ShellSource::Paint => "Cells with polypaint colour",
                    gouge_core::ShellSource::Any => "Cells with a mask or paint",
                });
                let key = match s {
                    gouge_core::ShellSource::Mask => "shell_source_mask",
                    gouge_core::ShellSource::Paint => "shell_source_paint",
                    gouge_core::ShellSource::Any => "shell_source_any",
                };
                self.control_rects.insert(key, r.rect);
                if r.clicked() {
                    self.shell_source = s;
                }
            }
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Thickness").size(12.0).color(theme::muted()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(format!(
                        "{:.3} units · {:.1} mm",
                        self.shell_thickness,
                        self.shell_thickness * 100.0
                    ))
                    .size(12.0)
                    .color(theme::text())
                    .family(FontFamily::Monospace),
                );
            });
        });
        ui.add(
            egui::Slider::new(&mut self.shell_thickness, 0.005..=0.2)
                .show_value(false)
                .trailing_fill(true),
        )
        .on_hover_text("Shell thickness in world units (1 unit = 100 mm), 0.005 to 0.2.");
        ui.horizontal(|ui| {
            ui.label(RichText::new("Smooth").size(12.0).color(theme::muted()));
            let mut smooth = self.shell_smooth;
            if ui
                .add(egui::DragValue::new(&mut smooth).range(0..=4).speed(0.1))
                .on_hover_text("Laplacian smoothing passes on the new shell (0 to 4)")
                .changed()
            {
                self.shell_smooth = smooth.clamp(0, 4);
            }
            let r = compact_segment_button(ui, "Copy attributes", self.shell_copy)
                .on_hover_text(
                    "Copy the protection mask, polypaint colour, polygroups and active-level sculpt layers onto the shell",
                );
            self.control_rects.insert("shell_copy", r.rect);
            if r.clicked() {
                self.shell_copy = !self.shell_copy;
            }
        });
        ui.add_space(4.0);
        let r = theme::action_button(ui, "download", "Extract shell", false, has_doc)
            .on_hover_text(
                "Create a new subtool from the selected region with this thickness and smoothing (one undo step)",
            );
        self.control_rects.insert("shell_extract", r.rect);
        if r.clicked() {
            self.do_extract_shell();
        }
        if let Some(text) = &self.shell_result {
            ui.add_space(4.0);
            ui.label(RichText::new(text).size(11.0).color(theme::muted()));
        }
        ui.add_space(10.0);
        ui.separator();
        ui.add_space(6.0);
        theme::section_label(ui, "Thickness and cavity check");
        ui.add_space(2.0);
        ui.label(
            RichText::new(
                "March inward from surface cells, report cells thinner than the minimum, concave cavity cells and connected thin regions.",
            )
            .size(11.5)
            .color(theme::muted()),
        );
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Min thickness")
                    .size(12.0)
                    .color(theme::muted()),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(format!(
                        "{:.3} units · {:.1} mm",
                        self.thin_min,
                        self.thin_min * 100.0
                    ))
                    .size(12.0)
                    .color(theme::text())
                    .family(FontFamily::Monospace),
                );
            });
        });
        ui.add(
            egui::Slider::new(&mut self.thin_min, 0.005..=0.2)
                .show_value(false)
                .trailing_fill(true),
        )
        .on_hover_text("Cells thinner than this are reported (world units, 1 unit = 100 mm).");
        ui.horizontal(|ui| {
            ui.label(RichText::new("Cavity").size(12.0).color(theme::muted()));
            let mut cav = self.thin_cavity;
            if ui
                .add(egui::DragValue::new(&mut cav).range(0.0..=10.0).speed(0.05))
                .on_hover_text("Concave curvature threshold in inverse world units (higher = only deeper creases)")
                .changed()
            {
                self.thin_cavity = cav.clamp(0.0, 10.0);
            }
            ui.label(RichText::new("per unit").size(11.5).color(theme::muted()));
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("Rays").size(12.0).color(theme::muted()));
            let mut rays = self.thin_rays;
            let r = ui
                .add(egui::DragValue::new(&mut rays).range(1..=9).speed(0.1))
                .on_hover_text("Rays per surface cell: 1 normal ray plus rays - 1 on a cone around it (1 to 9)");
            self.control_rects.insert("thin_rays", r.rect);
            if r.changed() {
                self.thin_rays = rays.clamp(1, 9);
            }
            ui.label(RichText::new("Cone").size(12.0).color(theme::muted()));
            let mut cone = self.thin_cone;
            let r = ui
                .add(egui::DragValue::new(&mut cone).range(0.0..=60.0).speed(0.5))
                .on_hover_text("Half-angle of the ray cone in degrees (0 to 60; 0 = normal ray only)");
            self.control_rects.insert("thin_cone", r.rect);
            if r.changed() {
                self.thin_cone = cone.clamp(0.0, 60.0);
            }
            ui.label(RichText::new("deg").size(11.5).color(theme::muted()));
        });
        ui.add_space(4.0);
        let r = compact_segment_button(ui, "Mark thin cells", self.thin_mark)
            .on_hover_text("Write the thin surface cells into the protection mask (one undo step)");
        self.control_rects.insert("thin_mark", r.rect);
        if r.clicked() {
            self.thin_mark = !self.thin_mark;
        }
        ui.add_space(4.0);
        let r = theme::action_button(ui, "shield", "Check thickness", false, has_doc)
            .on_hover_text("Run the thickness and cavity check on the active level");
        self.control_rects.insert("thin_check", r.rect);
        if r.clicked() {
            self.do_thickness_check();
        }
        if let Some(rep) = self.thin_report.clone() {
            ui.add_space(4.0);
            let mono = |s: String| {
                RichText::new(s)
                    .size(11.0)
                    .color(theme::muted())
                    .family(FontFamily::Monospace)
            };
            ui.label(mono(format!(
                "{} cells · thin {} ({:.2}%)",
                theme::fmt_count(rep.cells_checked),
                theme::fmt_count(rep.thin_cells),
                rep.thin_percent
            )));
            ui.label(mono(format!(
                "cavity {} · thin+cavity {} · void {} · {} rays · {} deg",
                theme::fmt_count(rep.cavity_cells),
                theme::fmt_count(rep.thin_cavity_cells),
                theme::fmt_count(rep.void_cells),
                rep.rays,
                rep.cone_deg
            )));
            ui.label(mono(format!(
                "min {:.4} · mean {:.4}",
                rep.min_measured, rep.mean_thickness
            )));
            ui.label(mono(format!("thin regions: {}", rep.region_count)));
            for (i, region) in rep.thin_regions.iter().take(3).enumerate() {
                ui.label(mono(format!(
                    "  #{i}: {} cells · min {:.4}",
                    region.cells, region.min_thickness
                )));
            }
            if rep.region_count > 3 {
                ui.label(mono(format!("  +{} more regions", rep.region_count - 3)));
            }
            if rep.masked_cells > 0 {
                ui.label(mono(format!("masked {} thin cells", rep.masked_cells)));
            }
        }
    }

    // ---------------------------------------------------------------- v1.4 curves

    fn curve_index(&self) -> Option<usize> {
        let doc = self.doc.as_ref()?;
        let n = doc.curves().len();
        if n == 0 {
            None
        } else {
            Some(self.selected_curve.min(n - 1))
        }
    }

    /// Active curve tool: "none", "draw" or "edit".
    pub fn curve_tool(&self) -> &'static str {
        match self.curve_tool {
            CurveTool::None => "none",
            CurveTool::Draw => "draw",
            CurveTool::Edit => "edit",
        }
    }

    /// Select the curve tool: "none", "draw" or "edit". Returns false for an unknown name or
    /// when there is no sculpt to draw on.
    pub fn set_curve_tool(&mut self, tool: &str) -> bool {
        let t = match tool {
            "none" => CurveTool::None,
            "draw" => CurveTool::Draw,
            "edit" => CurveTool::Edit,
            _ => return false,
        };
        if t != CurveTool::None && self.doc.is_none() {
            self.set_status(StatusKind::Warn, "Create a sculpt first.");
            return false;
        }
        self.curve_tool = t;
        self.spline_drag = None;
        self.curve_draft.clear();
        self.curve_new = t == CurveTool::Draw && self.curve_index().is_none();
        self.viewport_dirty = true;
        true
    }

    fn toggle_curve_tool(&mut self, tool: CurveTool) {
        if self.curve_tool == tool {
            self.set_curve_tool("none");
        } else {
            let name = match tool {
                CurveTool::Draw => "draw",
                CurveTool::Edit => "edit",
                CurveTool::None => "none",
            };
            self.set_curve_tool(name);
        }
    }

    /// Number of curves on the active subtool.
    pub fn curve_count(&self) -> usize {
        self.doc.as_ref().map_or(0, |d| d.curves().len())
    }

    /// Index of the selected curve (0 when there is none).
    pub fn selected_curve_index(&self) -> usize {
        self.curve_index().unwrap_or(0)
    }

    /// Selected control point of the selected curve, if any.
    pub fn curve_selected_point(&self) -> Option<usize> {
        self.curve_selected_point
    }

    /// Select control point `point` of the selected curve (None clears the selection).
    pub fn set_curve_selected_point(&mut self, point: Option<usize>) -> bool {
        let Some(doc) = &self.doc else {
            return false;
        };
        let Some(ci) = self.curve_index() else {
            return false;
        };
        if let Some(p) = point {
            if p >= doc.curves()[ci].points.len() {
                return false;
            }
        }
        self.curve_selected_point = point;
        self.viewport_dirty = true;
        true
    }

    /// Viewport rectangle from the last frame, in screen points.
    pub fn viewport_rect(&self) -> Option<Rect> {
        self.viewport_rect
    }

    /// Screen position of control point `point` of the selected curve, from the last frame.
    pub fn curve_point_screen(&self, point: usize) -> Option<Pos2> {
        let rect = self.viewport_rect?;
        let doc = self.doc.as_ref()?;
        let ci = self.curve_index()?;
        let preview = self.curve_preview(&doc.curves()[ci]);
        let p = preview.points.get(point)?;
        self.project_world(p.position(), rect)
    }

    /// Screen position of the in/out handle knob of control point `point`, from the last frame.
    pub fn curve_handle_screen(&self, point: usize, out: bool) -> Option<Pos2> {
        let rect = self.viewport_rect?;
        let doc = self.doc.as_ref()?;
        let ci = self.curve_index()?;
        let preview = self.curve_preview(&doc.curves()[ci]);
        if point >= preview.points.len() {
            return None;
        }
        let world = Self::curve_handle_knob(&preview, point, out);
        self.project_world(world, rect)
    }

    /// Number of mask blocks on the active level.
    pub fn mask_blocks(&self) -> usize {
        self.doc
            .as_ref()
            .map_or(0, |d| d.volume.stats().mask_blocks)
    }

    /// The selected curve with its points and handles (a copy).
    pub fn selected_curve(&self) -> Option<SplineCurve> {
        let doc = self.doc.as_ref()?;
        let ci = self.curve_index()?;
        doc.curves().get(ci).cloned()
    }

    /// Dynamic topology settings stored in the open document.
    pub fn doc_dynamic_topology(&self) -> Option<DynamicTopology> {
        self.doc.as_ref().map(|d| d.dynamic_topology().clone())
    }

    /// Resolution of the active level in voxels per world unit.
    pub fn active_res(&self) -> f32 {
        self.doc.as_ref().map_or(0.0, |d| d.volume.res)
    }

    /// Select curve `index`; returns false when it does not exist.
    pub fn select_curve(&mut self, index: usize) -> bool {
        let Some(doc) = &self.doc else {
            return false;
        };
        if index >= doc.curves().len() {
            return false;
        }
        self.selected_curve = index;
        self.curve_selected_point = None;
        self.curve_draft.clear();
        self.spline_drag = None;
        self.curve_new = false;
        self.viewport_dirty = true;
        true
    }

    /// True when the active brush settings differ from the selected curve's settings.
    fn curve_uses_other_brush(&self) -> bool {
        let Some(doc) = &self.doc else {
            return false;
        };
        let Some(ci) = self.curve_index() else {
            return false;
        };
        let c = &doc.curves()[ci];
        c.brush != self.brush.name()
            || (c.radius - self.radius).abs() > 1e-5
            || (c.strength - self.strength).abs() > 1e-5
            || c.falloff != self.falloff.name()
            || (c.spacing - self.spacing).abs() > 1e-5
    }

    fn refresh_dyn_topo_from_doc(&mut self) {
        if let Some(doc) = &self.doc {
            let d = doc.dynamic_topology();
            self.dyn_topo_enabled = d.enabled;
            self.dyn_min_radius = d.min_radius_voxels;
            self.dyn_max_res = d.max_res;
            self.dyn_max_steps = d.max_steps;
        }
    }

    /// Add a curve through world `points` with the active brush settings and select it.
    /// Returns the index of the new curve.
    pub fn do_add_curve_points(&mut self, points: &[Vec3]) -> Result<usize, String> {
        let mut curve = SplineCurve {
            name: String::new(),
            closed: false,
            points: Vec::new(),
            brush: self.brush.name().to_owned(),
            radius: self.radius,
            strength: self.strength,
            falloff: self.falloff.name().to_owned(),
            spacing: self.spacing,
            samples: gouge_core::CURVE_DEFAULT_SAMPLES,
        };
        curve.points = points.iter().map(|&p| CurvePoint::new(p)).collect();
        let Some(doc) = &mut self.doc else {
            return Err("create a sculpt first".to_owned());
        };
        curve.name = format!("curve {}", doc.curves().len() + 1);
        let info = doc.add_curve(curve)?;
        self.selected_curve = info.index;
        self.curve_selected_point = Some(info.points.saturating_sub(1));
        self.curve_draft.clear();
        self.curve_new = false;
        self.set_status(
            StatusKind::Info,
            format!(
                "Curve '{}': {} points, {:.2} units. Switch to Edit handles to drag points and handles, or sculpt along it.",
                info.name, info.points, info.length
            ),
        );
        self.viewport_dirty = true;
        Ok(info.index)
    }

    fn curve_hit(&self, pos: Pos2, rect: Rect) -> Option<Vec3> {
        let u = ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
        let v = ((pos.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
        let aspect = rect.width() / rect.height().max(1.0);
        let (origin, dir) = self.camera.ray(u, v, aspect);
        let doc = self.doc.as_ref()?;
        doc.volume
            .raycast(origin, dir, 200.0)
            .map(|(_, hit, _)| hit)
    }

    /// Project a world point into viewport pixels. None when the point is behind the camera.
    fn project_world(&self, world: Vec3, rect: Rect) -> Option<Pos2> {
        let aspect = rect.width() / rect.height().max(1.0);
        let clip = self.camera.view_proj(aspect) * world.extend(1.0);
        if clip.w <= 1e-5 {
            return None;
        }
        let ndc = clip.truncate() / clip.w;
        if !ndc.x.is_finite() || !ndc.y.is_finite() {
            return None;
        }
        Some(Pos2::new(
            rect.left() + (ndc.x * 0.5 + 0.5) * rect.width(),
            rect.top() + (0.5 - ndc.y * 0.5) * rect.height(),
        ))
    }

    /// World point under `pos` on the camera-facing plane through `through`.
    fn world_on_plane(&self, pos: Pos2, rect: Rect, through: Vec3, plane_n: Vec3) -> Option<Vec3> {
        let u = ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
        let v = ((pos.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
        let aspect = rect.width() / rect.height().max(1.0);
        let (origin, dir) = self.camera.ray(u, v, aspect);
        let denom = dir.dot(plane_n);
        if denom.abs() < 1e-6 {
            return None;
        }
        let t = (through - origin).dot(plane_n) / denom;
        if t > 0.0 {
            Some(origin + dir * t)
        } else {
            None
        }
    }

    /// World position of the in/out tangent handle knob of `point`. An explicit handle sits at
    /// its stored offset; an automatic (zero) handle shows a hollow knob along the automatic
    /// tangent so it can be dragged out.
    fn curve_handle_knob(curve: &SplineCurve, point: usize, out: bool) -> Vec3 {
        let n = curve.points.len();
        if n == 0 || point >= n {
            return Vec3::ZERO;
        }
        let p = &curve.points[point];
        let pos = p.position();
        if out && p.has_out() {
            return p.out_world();
        }
        if !out && p.has_in() {
            return p.in_world();
        }
        let pts: Vec<Vec3> = curve.points.iter().map(|q| q.position()).collect();
        let prev = if curve.closed {
            pts[(point + n - 1) % n]
        } else if point > 0 {
            pts[point - 1]
        } else {
            pos
        };
        let next = if curve.closed {
            pts[(point + 1) % n]
        } else if point + 1 < n {
            pts[point + 1]
        } else {
            pos
        };
        let tangent = if curve.closed {
            (next - prev) * 0.5
        } else if point == 0 {
            next - pos
        } else if point == n - 1 {
            pos - prev
        } else {
            (next - prev) * 0.5
        };
        let len = tangent.length();
        let dir = if len > 1e-6 { tangent / len } else { Vec3::X };
        let reach = (curve.radius.max(0.04) * 1.1).clamp(0.06, 0.22);
        if out {
            pos + dir * reach
        } else {
            pos - dir * reach
        }
    }

    /// The selected curve with the in-progress drag applied (for the overlay only).
    fn curve_preview(&self, curve: &SplineCurve) -> SplineCurve {
        let mut out = curve.clone();
        if let Some(drag) = &self.spline_drag {
            if drag.moved && drag.point < out.points.len() {
                let delta = drag.current - drag.start_hit;
                let p = &mut out.points[drag.point];
                match drag.kind {
                    CurveDragKind::Point => {
                        p.pos = (drag.orig_pos + delta).to_array();
                    }
                    CurveDragKind::InHandle => {
                        p.in_handle = (drag.knob + delta - drag.orig_pos).to_array();
                    }
                    CurveDragKind::OutHandle => {
                        p.out_handle = (drag.knob + delta - drag.orig_pos).to_array();
                    }
                }
            }
        }
        out
    }

    fn curve_draw_click(&mut self, pos: Pos2, rect: Rect) {
        let Some(hit) = self.curve_hit(pos, rect) else {
            self.set_status(
                StatusKind::Warn,
                "No surface under the cursor. Click on the sculpt to place a curve point.",
            );
            return;
        };
        if self.curve_new || self.curve_index().is_none() {
            self.curve_draft.push(hit);
            if self.curve_draft.len() < 2 {
                self.set_status(
                    StatusKind::Info,
                    "Curve: first point placed. Click again on the surface for the second point.",
                );
            } else {
                let pts = std::mem::take(&mut self.curve_draft);
                if let Err(e) = self.do_add_curve_points(&pts) {
                    self.set_status(StatusKind::Error, format!("Cannot add curve: {e}"));
                }
            }
            self.viewport_dirty = true;
            return;
        }
        let Some(ci) = self.curve_index() else {
            return;
        };
        let Some(doc) = &mut self.doc else {
            return;
        };
        let len = doc.curves()[ci].points.len();
        let edit = CurveEdit {
            add_point: Some((len, hit.to_array())),
            ..CurveEdit::default()
        };
        match doc.edit_curve(ci, &edit) {
            Ok(info) => {
                self.curve_selected_point = Some(info.points.saturating_sub(1));
                self.set_status(
                    StatusKind::Info,
                    format!("Curve '{}': {} points.", info.name, info.points),
                );
            }
            Err(e) => self.set_status(StatusKind::Error, format!("Curve edit failed: {e}")),
        }
        self.viewport_dirty = true;
    }

    fn curve_edit_begin(&mut self, pos: Pos2, rect: Rect) {
        let Some(ci) = self.curve_index() else {
            self.set_status(
                StatusKind::Info,
                "No curve yet. Use Draw curve to place points first.",
            );
            return;
        };
        let Some(doc) = &self.doc else {
            return;
        };
        let curve = &doc.curves()[ci];
        let plane_n = -self.camera.forward();
        // Handle knobs of the selected point are hit first: they sit on top of the curve.
        if let Some(sp) = self.curve_selected_point {
            if sp < curve.points.len() {
                for (kind, world) in [
                    (
                        CurveDragKind::InHandle,
                        Self::curve_handle_knob(curve, sp, false),
                    ),
                    (
                        CurveDragKind::OutHandle,
                        Self::curve_handle_knob(curve, sp, true),
                    ),
                ] {
                    if let Some(pp) = self.project_world(world, rect) {
                        if pp.distance(pos) <= 11.0 {
                            let orig_pos = curve.points[sp].position();
                            let start_hit = self
                                .world_on_plane(pos, rect, world, plane_n)
                                .unwrap_or(world);
                            self.spline_drag = Some(CurveDrag {
                                curve: ci,
                                point: sp,
                                kind,
                                orig_pos,
                                knob: world,
                                start_hit,
                                current: start_hit,
                                plane_n,
                                moved: false,
                            });
                            return;
                        }
                    }
                }
            }
        }
        let mut best: Option<(usize, f32)> = None;
        for (i, p) in curve.points.iter().enumerate() {
            if let Some(pp) = self.project_world(p.position(), rect) {
                let d = pp.distance(pos);
                if d <= 12.0 && best.is_none_or(|(_, bd)| d < bd) {
                    best = Some((i, d));
                }
            }
        }
        if let Some((i, _)) = best {
            self.curve_selected_point = Some(i);
            let orig_pos = curve.points[i].position();
            let start_hit = self
                .world_on_plane(pos, rect, orig_pos, plane_n)
                .unwrap_or(orig_pos);
            self.spline_drag = Some(CurveDrag {
                curve: ci,
                point: i,
                kind: CurveDragKind::Point,
                orig_pos,
                knob: orig_pos,
                start_hit,
                current: start_hit,
                plane_n,
                moved: false,
            });
            self.viewport_dirty = true;
        }
    }

    fn curve_edit_update(&mut self, pos: Pos2, rect: Rect) {
        let Some(plane_n) = self.spline_drag.as_ref().map(|d| d.plane_n) else {
            return;
        };
        let Some(through) = self.spline_drag.as_ref().map(|d| d.knob) else {
            return;
        };
        let Some(world) = self.world_on_plane(pos, rect, through, plane_n) else {
            return;
        };
        if let Some(drag) = &mut self.spline_drag {
            drag.current = world;
            if (drag.current - drag.start_hit).length() > 0.002 {
                drag.moved = true;
            }
        }
        self.viewport_dirty = true;
    }

    fn curve_edit_end(&mut self) {
        let Some(drag) = self.spline_drag.take() else {
            return;
        };
        if !drag.moved {
            self.viewport_dirty = true;
            return;
        }
        let delta = drag.current - drag.start_hit;
        let (label, edit) = match drag.kind {
            CurveDragKind::Point => (
                format!("Moved curve point {}", drag.point + 1),
                CurveEdit {
                    point: Some(drag.point),
                    pos: Some((drag.orig_pos + delta).to_array()),
                    ..CurveEdit::default()
                },
            ),
            CurveDragKind::InHandle => (
                format!("Edited in-handle of point {}", drag.point + 1),
                CurveEdit {
                    point: Some(drag.point),
                    in_handle: Some((drag.knob + delta - drag.orig_pos).to_array()),
                    ..CurveEdit::default()
                },
            ),
            CurveDragKind::OutHandle => (
                format!("Edited out-handle of point {}", drag.point + 1),
                CurveEdit {
                    point: Some(drag.point),
                    out_handle: Some((drag.knob + delta - drag.orig_pos).to_array()),
                    ..CurveEdit::default()
                },
            ),
        };
        let Some(doc) = &mut self.doc else {
            return;
        };
        match doc.edit_curve(drag.curve, &edit) {
            Ok(info) => self.set_status(
                StatusKind::Info,
                format!(
                    "{label} on '{}'. Drag the handles to bend the curve.",
                    info.name
                ),
            ),
            Err(e) => self.set_status(StatusKind::Error, format!("Curve edit failed: {e}")),
        }
        self.viewport_dirty = true;
    }

    fn curve_edit_click(&mut self, pos: Pos2, rect: Rect) {
        let Some(ci) = self.curve_index() else {
            self.set_status(
                StatusKind::Info,
                "No curve yet. Use Draw curve to place points first.",
            );
            return;
        };
        let Some(doc) = &self.doc else {
            return;
        };
        let curve = &doc.curves()[ci];
        let mut best: Option<(usize, f32)> = None;
        for (i, p) in curve.points.iter().enumerate() {
            if let Some(pp) = self.project_world(p.position(), rect) {
                let d = pp.distance(pos);
                if d <= 12.0 && best.is_none_or(|(_, bd)| d < bd) {
                    best = Some((i, d));
                }
            }
        }
        match best {
            Some((i, _)) => {
                self.curve_selected_point = Some(i);
                self.set_status(
                    StatusKind::Info,
                    format!(
                        "Curve point {} selected. Drag the point or one of its two handle knobs.",
                        i + 1
                    ),
                );
            }
            None => self.curve_selected_point = None,
        }
        self.viewport_dirty = true;
    }

    /// Sculpt along the selected curve with the curve's own brush settings. One undo step.
    pub fn do_sculpt_curve(&mut self) {
        let Some(ci) = self.curve_index() else {
            self.set_status(
                StatusKind::Warn,
                "No curve to sculpt along. Draw a curve first.",
            );
            return;
        };
        let Some(doc) = &mut self.doc else {
            return;
        };
        let name = doc.curves()[ci].name.clone();
        match doc.apply_curve(ci) {
            Ok(stats) => {
                let mut msg = format!(
                    "Sculpted along curve '{}': {} dabs, {} blocks changed.",
                    name, stats.dabs, stats.blocks_changed
                );
                if stats.dyn_topo_steps > 0 {
                    if let Some(res) = stats.dyn_topo_res {
                        let steps = stats.dyn_topo_steps;
                        let prev = res / 2f32.powi(steps as i32);
                        let text = format!(
                            "res {:.0} -> {:.0}, {} step{}",
                            prev,
                            res,
                            steps,
                            if steps == 1 { "" } else { "s" }
                        );
                        msg.push_str(&format!(" Dynamic topology: {text}."));
                        self.last_refine = Some(text);
                    }
                }
                self.set_status(StatusKind::Info, msg);
                self.request_mesh();
            }
            Err(e) => self.set_status(StatusKind::Error, format!("Curve sculpt failed: {e}")),
        }
    }

    /// Remove the selected curve. Undoable.
    pub fn do_remove_curve(&mut self) {
        let Some(ci) = self.curve_index() else {
            self.set_status(StatusKind::Warn, "No curve to remove.");
            return;
        };
        let Some(doc) = &mut self.doc else {
            return;
        };
        match doc.remove_curve(ci) {
            Ok(info) => {
                let n = doc.curves().len();
                self.selected_curve = if n == 0 { 0 } else { ci.min(n - 1) };
                self.curve_selected_point = None;
                self.curve_draft.clear();
                self.spline_drag = None;
                if n == 0 {
                    self.curve_new = self.curve_tool == CurveTool::Draw;
                }
                self.set_status(StatusKind::Info, format!("Removed curve '{}'.", info.name));
            }
            Err(e) => self.set_status(StatusKind::Error, format!("Curve remove failed: {e}")),
        }
        self.viewport_dirty = true;
    }

    /// Open or close the selected curve (closed curves join the last point to the first).
    pub fn do_close_curve(&mut self, closed: bool) {
        let Some(ci) = self.curve_index() else {
            return;
        };
        let Some(doc) = &mut self.doc else {
            return;
        };
        let edit = CurveEdit {
            closed: Some(closed),
            ..CurveEdit::default()
        };
        match doc.edit_curve(ci, &edit) {
            Ok(info) => self.set_status(
                StatusKind::Info,
                format!(
                    "Curve '{}' is now {}.",
                    info.name,
                    if info.closed { "closed" } else { "open" }
                ),
            ),
            Err(e) => self.set_status(StatusKind::Error, format!("Curve edit failed: {e}")),
        }
        self.viewport_dirty = true;
    }

    /// Change the samples per segment of the selected curve (1 to 64).
    pub fn do_set_curve_samples(&mut self, samples: u32) {
        let Some(ci) = self.curve_index() else {
            return;
        };
        let Some(doc) = &mut self.doc else {
            return;
        };
        let edit = CurveEdit {
            samples: Some(samples.clamp(1, 64)),
            ..CurveEdit::default()
        };
        match doc.edit_curve(ci, &edit) {
            Ok(info) => self.set_status(
                StatusKind::Info,
                format!(
                    "Curve '{}': {} samples per segment ({} sampled points).",
                    info.name, info.samples, info.sample_points
                ),
            ),
            Err(e) => self.set_status(StatusKind::Error, format!("Curve edit failed: {e}")),
        }
    }

    /// Reset the in and out handles of the selected control point to automatic tangents.
    pub fn do_auto_handles(&mut self) {
        let Some(ci) = self.curve_index() else {
            return;
        };
        let Some(sp) = self.curve_selected_point else {
            self.set_status(StatusKind::Warn, "Select a control point first.");
            return;
        };
        let Some(doc) = &mut self.doc else {
            return;
        };
        let edit = CurveEdit {
            point: Some(sp),
            in_handle: Some([0.0, 0.0, 0.0]),
            out_handle: Some([0.0, 0.0, 0.0]),
            ..CurveEdit::default()
        };
        match doc.edit_curve(ci, &edit) {
            Ok(info) => self.set_status(
                StatusKind::Info,
                format!(
                    "Point {} of '{}' uses automatic handles.",
                    sp + 1,
                    info.name
                ),
            ),
            Err(e) => self.set_status(StatusKind::Error, format!("Curve edit failed: {e}")),
        }
        self.viewport_dirty = true;
    }

    /// Copy the active brush kind, radius, strength, falloff and spacing onto the selected curve.
    pub fn do_use_brush_for_curve(&mut self) {
        let Some(ci) = self.curve_index() else {
            return;
        };
        let brush = self.brush.name().to_owned();
        let radius = self.radius;
        let strength = self.strength;
        let falloff = self.falloff.name().to_owned();
        let spacing = self.spacing;
        let Some(doc) = &mut self.doc else {
            return;
        };
        let edit = CurveEdit {
            brush: Some(brush),
            radius: Some(radius),
            strength: Some(strength),
            falloff: Some(falloff),
            spacing: Some(spacing),
            ..CurveEdit::default()
        };
        match doc.edit_curve(ci, &edit) {
            Ok(info) => self.set_status(
                StatusKind::Info,
                format!(
                    "Curve '{}' now uses {} (radius {:.3}, strength {:.2}).",
                    info.name, info.brush, info.radius, info.strength
                ),
            ),
            Err(e) => self.set_status(StatusKind::Error, format!("Curve edit failed: {e}")),
        }
    }

    /// Last dynamic topology refinement text, e.g. "res 32 -> 128, 2 steps".
    pub fn last_refine_text(&self) -> Option<&str> {
        self.last_refine.as_deref()
    }

    /// Dynamic topology settings shown in the editor: (enabled, min_radius_voxels, max_res, max_steps).
    pub fn dynamic_topology_ui(&self) -> (bool, f32, f32, u32) {
        (
            self.dyn_topo_enabled,
            self.dyn_min_radius,
            self.dyn_max_res,
            self.dyn_max_steps,
        )
    }

    /// Enable or disable dynamic topology on the open document.
    pub fn set_dynamic_topology_enabled(&mut self, enabled: bool) -> bool {
        self.apply_dynamic_topology(
            enabled,
            self.dyn_min_radius,
            self.dyn_max_res,
            self.dyn_max_steps,
        )
    }

    /// Set every dynamic topology setting on the open document. Returns false on a rejected value.
    pub fn set_dynamic_topology(
        &mut self,
        enabled: bool,
        min_radius_voxels: f32,
        max_res: f32,
        max_steps: u32,
    ) -> bool {
        self.apply_dynamic_topology(enabled, min_radius_voxels, max_res, max_steps)
    }

    fn apply_dynamic_topology(
        &mut self,
        enabled: bool,
        min_radius_voxels: f32,
        max_res: f32,
        max_steps: u32,
    ) -> bool {
        let Some(doc) = &mut self.doc else {
            self.set_status(StatusKind::Warn, "Create a sculpt first.");
            return false;
        };
        let opts = DynamicTopology {
            enabled,
            min_radius_voxels,
            max_res,
            max_steps,
        };
        match doc.set_dynamic_topology(opts) {
            Ok(d) => {
                self.dyn_topo_enabled = d.enabled;
                self.dyn_min_radius = d.min_radius_voxels;
                self.dyn_max_res = d.max_res;
                self.dyn_max_steps = d.max_steps;
                self.set_status(
                    StatusKind::Info,
                    format!(
                        "Dynamic topology {}: refine when the brush radius covers fewer than {:.1} voxels (max res {:.0}, up to {} step{}).",
                        if d.enabled { "on" } else { "off" },
                        d.min_radius_voxels,
                        d.max_res,
                        d.max_steps,
                        if d.max_steps == 1 { "" } else { "s" }
                    ),
                );
                true
            }
            Err(e) => {
                self.refresh_dyn_topo_from_doc();
                self.set_status(StatusKind::Warn, format!("Dynamic topology: {e}"));
                false
            }
        }
    }

    /// Material preview settings: (on, cavity strength, curvature strength).
    pub fn preview_settings(&self) -> (bool, f32, f32) {
        (self.preview, self.preview_cavity, self.preview_curvature)
    }

    /// Turn the material preview on or off and set its cavity and curvature strength (0..=1).
    pub fn set_preview_settings(&mut self, on: bool, cavity: f32, curvature: f32) {
        self.preview = on;
        self.preview_cavity = cavity.clamp(0.0, 1.0);
        self.preview_curvature = curvature.clamp(0.0, 1.0);
        self.viewport_dirty = true;
    }

    /// Mask map export resolution in pixels.
    pub fn mask_res(&self) -> u32 {
        self.mask_res
    }

    /// Export the painted mask through the UV layout to `dir/mask.png` (8-bit greyscale, white =
    /// masked). Refused with a clear status when the active subtool has no UV layout.
    pub fn do_export_mask(&mut self, dir: &str, res: u32) {
        let dir_text = dir.trim().to_owned();
        let Some(doc) = &self.doc else {
            self.set_status(StatusKind::Warn, "Create a sculpt first.");
            return;
        };
        if doc.uv_layout().is_none() {
            self.set_status(
                StatusKind::Warn,
                "No UV layout. Run Unwrap in the UV tab first.",
            );
            return;
        }
        if dir_text.is_empty() {
            self.set_status(StatusKind::Warn, "Pass an output folder for the mask map.");
            return;
        }
        let uv = doc.uv_layout().expect("checked above").clone();
        let out_dir = PathBuf::from(&dir_text);
        let mesh = extract_doc_mesh(doc, false);
        let masked_blocks = doc.volume.stats().mask_blocks;
        let start = Instant::now();
        match export_mask_map(&doc.volume, &mesh, &uv, res) {
            Ok(png) => {
                if let Err(e) = std::fs::create_dir_all(&out_dir) {
                    self.set_status(
                        StatusKind::Error,
                        format!("Cannot create mask map folder: {e}"),
                    );
                    return;
                }
                let path = out_dir.join("mask.png");
                match std::fs::write(&path, &png) {
                    Ok(()) => {
                        let ms = start.elapsed().as_secs_f64() * 1000.0;
                        self.set_status(
                            StatusKind::Good,
                            format!(
                                "Exported mask map ({}x{}, {} B, {} mask blocks) in {:.0} ms -> {}",
                                res,
                                res,
                                png.len(),
                                masked_blocks,
                                ms,
                                path.display()
                            ),
                        );
                    }
                    Err(e) => self.set_status(
                        StatusKind::Error,
                        format!("Cannot write {}: {e}", path.display()),
                    ),
                }
            }
            Err(e) => self.set_status(StatusKind::Warn, format!("Mask export failed: {e}")),
        }
    }

    /// Import a painted mask PNG through the UV layout onto the active level's mask. Undoable.
    /// Returns true when mask cells were applied.
    pub fn do_import_mask(&mut self, path: &str) -> bool {
        let Some(doc) = &mut self.doc else {
            self.set_status(StatusKind::Warn, "Create a sculpt first.");
            return false;
        };
        if doc.uv_layout().is_none() {
            self.set_status(
                StatusKind::Warn,
                "No UV layout. Run Unwrap in the UV tab first.",
            );
            return false;
        }
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) => {
                self.set_status(
                    StatusKind::Error,
                    format!("Cannot read mask PNG {path}: {e}"),
                );
                return false;
            }
        };
        let uv = doc.uv_layout().expect("checked above").clone();
        let mesh = extract_doc_mesh(doc, false);
        let cells = match import_mask_map(&doc.volume, &mesh, &uv, &bytes) {
            Ok(c) => c,
            Err(e) => {
                self.set_status(StatusKind::Error, format!("Mask import failed: {e}"));
                return false;
            }
        };
        if cells.is_empty() {
            self.set_status(
                StatusKind::Warn,
                "Mask import found no pixels under the UV layout.",
            );
            return false;
        }
        match doc.paint_mask_cells(&cells) {
            Ok(stats) => {
                self.request_mesh();
                self.set_status(
                    StatusKind::Good,
                    format!(
                        "Imported mask from {}: {} cells, {} protected cells ({} mask blocks).",
                        std::path::Path::new(path)
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_else(|| path.to_owned()),
                        cells.len(),
                        stats.protected_cells,
                        stats.mask_blocks
                    ),
                );
                true
            }
            Err(e) => {
                self.set_status(StatusKind::Error, format!("Mask import failed: {e}"));
                false
            }
        }
    }

    // ---------------------------------------------------------------- UI

    pub fn ui(&mut self, ctx: &egui::Context) {
        self.poll_mesh();
        self.poll_bake(ctx);
        self.poll_unwrap(ctx);
        self.poll_turntable(ctx);
        self.curve_canvas_rect = None;
        self.bake_button_rect = None;
        if let Some(deadline) = self.smoke_deadline {
            // The countdown starts at the first frame so CI gets a real window to find.
            let deadline = if self.smoke_armed {
                deadline
            } else {
                self.smoke_armed = true;
                let d = Instant::now() + Duration::from_secs(6);
                self.smoke_deadline = Some(d);
                eprintln!("gouge-editor: window ready, closing in 6 s");
                d
            };
            if Instant::now() >= deadline {
                self.smoke_deadline = None;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else {
                ctx.request_repaint_after(Duration::from_millis(16));
            }
        }
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        if !dropped.is_empty() {
            self.handle_dropped(&dropped);
            self.poll_mesh();
        }
        if self.extracting.is_some() {
            ctx.request_repaint_after(Duration::from_millis(16));
        }
        self.shortcuts(ctx);
        self.top_bar(ctx);
        self.status_bar(ctx);
        self.left_rail(ctx);
        self.inspector(ctx);
        self.viewport_panel(ctx);
        self.dialog_window(ctx);
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        if self.curve_tool != CurveTool::None && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.set_curve_tool("none");
            self.set_status(StatusKind::Info, "Curve tool closed.");
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            if self.seam_tool {
                self.set_seam_tool(false);
                self.set_status(StatusKind::Info, "Seam tool closed.");
            }
            if self.seam_pick {
                self.set_seam_pick(false);
                self.set_status(StatusKind::Info, "Edge pick tool closed.");
            }
            if self.stitch_pick {
                self.stitch_pick = false;
                self.set_status(StatusKind::Info, "Stitch pick closed.");
            }
            if self.margin_tool != MarginTool::None {
                let _ = self.set_margin_brush("none", self.margin_value, self.margin_radius);
                self.set_status(StatusKind::Info, "Margin brush closed.");
            }
            if self.cage_mesh_push {
                self.set_cage_push(false);
                self.set_status(StatusKind::Info, "Cage push brush closed.");
            }
            if self.lasso_tool {
                self.set_lasso_tool(false);
                self.set_status(StatusKind::Info, "Lasso tool closed.");
            }
        }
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
            self.native_open_dialog();
        }
        if save {
            match self.path.clone() {
                Some(p) => {
                    let s = p.display().to_string();
                    self.save_document(&s);
                }
                None => self.native_save_dialog(),
            }
        }
        // Quick brush keys: [ and ] change the radius, , and . change the strength.
        if !ctx.wants_keyboard_input() {
            let (smaller, bigger, weaker, stronger) = ctx.input(|i| {
                let plain = !i.modifiers.command && !i.modifiers.ctrl && !i.modifiers.alt;
                (
                    plain && i.key_pressed(egui::Key::OpenBracket),
                    plain && i.key_pressed(egui::Key::CloseBracket),
                    plain && i.key_pressed(egui::Key::Comma),
                    plain && i.key_pressed(egui::Key::Period),
                )
            });
            if smaller {
                self.radius = (self.radius * 0.9).max(0.02);
            }
            if bigger {
                self.radius = (self.radius * 1.1).min(0.35);
            }
            if weaker {
                self.strength = (self.strength - 0.05).max(0.02);
            }
            if stronger {
                self.strength = (self.strength + 0.05).min(1.0);
            }
            if smaller || bigger || weaker || stronger {
                self.viewport_dirty = true;
            }
        }
    }

    fn top_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("topbar")
            .exact_height(52.0)
            .frame(
                egui::Frame::NONE
                    .fill(theme::surface())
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
                        theme::brand(),
                        theme::surface(),
                    );
                    ui.label(
                        RichText::new("Gouge")
                            .size(15.0)
                            .strong()
                            .color(theme::text()),
                    );
                    ui.add_space(6.0);
                    let (divider, _) = ui.allocate_exact_size(Vec2::new(1.0, 20.0), Sense::hover());
                    ui.painter().rect_filled(divider, 0.0, theme::line());
                    ui.add_space(4.0);
                    let doc_title = self
                        .doc
                        .as_ref()
                        .map(|d| d.name.clone())
                        .unwrap_or_else(|| "No sculpt".to_owned());
                    ui.label(RichText::new(doc_title).size(13.0).color(theme::muted()));
                    if let Some(path) = &self.path {
                        ui.label(
                            RichText::new(format!("·  {}", path.display()))
                                .size(11.5)
                                .color(theme::faint()),
                        );
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let dark = theme::mode() == theme::ThemeMode::Dark;
                        let theme_resp = theme::icon_button(
                            ui,
                            if dark { "sun" } else { "moon" },
                            if dark {
                                "Switch to the light Primer theme"
                            } else {
                                "Switch to the dark Primer theme"
                            },
                            false,
                            true,
                        );
                        self.control_rects.insert("theme_toggle", theme_resp.rect);
                        if theme_resp.clicked() {
                            theme::toggle();
                            theme::apply(ctx);
                            self.uv_canvas.invalidate();
                            self.viewport_dirty = true;
                        }
                        ui.add_space(4.0);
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
                            self.native_export_dialog("ply");
                        }
                        if theme::action_button(ui, "download", "Export", false, has_doc)
                            .on_hover_text("Export OBJ mesh")
                            .clicked()
                        {
                            self.native_export_dialog("obj");
                        }
                        if theme::action_button(ui, "upload", "Import", false, true)
                            .on_hover_text("Import an OBJ mesh and voxelize it")
                            .clicked()
                        {
                            self.native_import_dialog();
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
                                None => self.native_save_dialog(),
                            }
                        }
                        if theme::action_button(ui, "folder-open", "Open", false, true)
                            .on_hover_text("Open a .gouge document (Ctrl+O). You can also drop a file on the window.")
                            .clicked()
                        {
                            self.native_open_dialog();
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
                    .fill(theme::surface())
                    .inner_margin(Margin::symmetric(14, 0)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    let color = match self.status_kind {
                        StatusKind::Info => theme::info(),
                        StatusKind::Good => theme::success(),
                        StatusKind::Warn => theme::warning(),
                        StatusKind::Error => theme::danger(),
                    };
                    let (dot, _) = ui.allocate_exact_size(Vec2::new(8.0, 8.0), Sense::hover());
                    ui.painter().circle_filled(dot.center(), 3.0, color);
                    if self.extracting.is_some() {
                        let t = ctx.input(|i| i.time);
                        let dots = ".".repeat(1 + (t * 3.0) as usize % 3);
                        ui.label(
                            RichText::new(format!("Extracting mesh{dots}"))
                                .size(11.5)
                                .color(theme::info()),
                        );
                    } else {
                        ui.label(RichText::new(&self.status).size(11.5).color(theme::muted()));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if let Some(adapter) = &self.adapter_desc {
                            let short = adapter.split(" (").next().unwrap_or(adapter);
                            ui.label(RichText::new(short).size(11.0).color(theme::faint()));
                        }
                        if let Some(doc) = &self.doc {
                            let stats = doc.volume.stats();
                            let tris = self.mesh.as_ref().map(|m| m.triangle_count()).unwrap_or(0);
                            let text = format!(
                                "RES {:.0}   ·   {} TRIS   ·   {}   ·   UNDO {}",
                                stats.res,
                                theme::fmt_count(tris),
                                theme::fmt_bytes(stats.memory_bytes),
                                theme::fmt_bytes(doc.history_bytes())
                            );
                            ui.label(
                                RichText::new(text)
                                    .size(11.0)
                                    .color(theme::muted())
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
                    .fill(theme::surface())
                    .inner_margin(Margin::symmetric(0, 12)),
            )
            .show(ctx, |ui| {
                self.brush_rects.clear();
                ui.vertical_centered(|ui| {
                    ui.add_space(2.0);
                    for (kind, icon, tip) in BRUSHES {
                        let active = self.brush == kind;
                        let response = theme::icon_button(ui, icon, tip, active, true);
                        self.brush_rects.push((kind, response.rect));
                        if response.clicked() {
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
                    .fill(theme::surface())
                    .inner_margin(Margin::symmetric(16, 14)),
            )
            .show(ctx, |ui| {
                self.ui_tabs(ui);
                ui.add_space(10.0);
                egui::ScrollArea::vertical().show(ui, |ui| match self.inspector_tab {
                    InspectorTab::Sculpt => {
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
                            theme::text(),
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
                                    .color(theme::faint()),
                            );
                        });
                    });
                    ui.label(
                        RichText::new(brush_hint(self.brush))
                            .size(11.5)
                            .color(theme::muted()),
                    );
                    ui.add_space(6.0);

                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Radius").size(12.0).color(theme::muted()));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("{:.3}", self.radius))
                                    .size(12.0)
                                    .color(theme::text())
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
                        ui.label(RichText::new("Strength").size(12.0).color(theme::muted()));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("{:.2}", self.strength))
                                    .size(12.0)
                                    .color(theme::text())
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
                        ui.label(RichText::new("Spacing").size(12.0).color(theme::muted()));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("{:.2} R", self.spacing))
                                    .size(12.0)
                                    .color(theme::text())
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

                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Falloff").size(12.0).color(theme::muted()));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let name = match self.falloff {
                                Falloff::Smooth => "Smooth",
                                Falloff::Linear => "Linear",
                                Falloff::Dome => "Dome",
                                Falloff::Sharp => "Sharp",
                                Falloff::Curve => "Custom curve",
                            };
                            ui.label(RichText::new(name).size(12.0).color(theme::text()));
                        });
                    });
                    ui.horizontal(|ui| {
                        for f in Falloff::ALL {
                            let selected = self.falloff == f;
                            let text = match f {
                                Falloff::Smooth => "Smooth",
                                Falloff::Linear => "Linear",
                                Falloff::Dome => "Dome",
                                Falloff::Sharp => "Sharp",
                                Falloff::Curve => "Curve",
                            };
                            if compact_segment_button(ui, text, selected)
                                .on_hover_text(match f {
                                    Falloff::Curve => "Custom curve: drag the points below to shape the brush weight.",
                                    _ => "Built-in falloff preset. Picking one resets the curve to this shape.",
                                })
                                .clicked()
                            {
                                self.select_falloff(f);
                            }
                        }
                    });
                    if self.brush == BrushKind::ClipCurve {
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Cut").size(12.0).color(theme::muted()));
                            for mode in ClipMode::ALL {
                                let r = compact_segment_button(ui, mode.name(), self.clip_mode == mode)
                                    .on_hover_text(match mode {
                                        ClipMode::Plane => {
                                            "Cut the whole solid along the plane fitted to the stroke path (one undo step)"
                                        }
                                        ClipMode::Stroke => {
                                            "Cut only inside each dab radius along the path; works with dynamic topology, symmetry and layers"
                                        }
                                    });
                                let key = match mode {
                                    ClipMode::Plane => "clip_mode_plane",
                                    ClipMode::Stroke => "clip_mode_stroke",
                                };
                                self.control_rects.insert(key, r.rect);
                                if r.clicked() {
                                    self.clip_mode = mode;
                                }
                            }
                        });
                    }
                    if self.falloff == Falloff::Curve {
                        ui.add_space(6.0);
                        self.ui_curve_editor(ui);
                    }
                    ui.add_space(8.0);

                    // ---- v1.4 Curves: draw a curve on the surface, edit its handles and sculpt along it.
                    theme::section_label(ui, "Curves");
                    ui.add_space(2.0);
                    let has_doc = self.doc.is_some();
                    let curve_sel = self.curve_index();
                    let curve_total = self.curve_count();
                    ui.horizontal(|ui| {
                        let r = theme::icon_button(
                            ui,
                            "pencil",
                            "Draw curve: click the surface to place control points",
                            self.curve_tool == CurveTool::Draw,
                            has_doc,
                        );
                        self.control_rects.insert("curve_draw_tool", r.rect);
                        if r.clicked() {
                            self.toggle_curve_tool(CurveTool::Draw);
                        }
                        let r = theme::icon_button(
                            ui,
                            "grabber",
                            "Edit handles: drag a control point, its in-handle or its out-handle",
                            self.curve_tool == CurveTool::Edit,
                            has_doc,
                        );
                        self.control_rects.insert("curve_edit_tool", r.rect);
                        if r.clicked() {
                            self.toggle_curve_tool(CurveTool::Edit);
                        }
                        let r = theme::icon_button(
                            ui,
                            "plus",
                            "New curve: the next two clicks start a new curve",
                            false,
                            has_doc,
                        );
                        self.control_rects.insert("curve_new", r.rect);
                        if r.clicked() && has_doc {
                            if self.curve_tool != CurveTool::Draw {
                                self.set_curve_tool("draw");
                            }
                            self.curve_new = true;
                            self.curve_draft.clear();
                            self.set_status(
                                StatusKind::Info,
                                "New curve: click the surface to place its first point.",
                            );
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if curve_total > 1 {
                                if theme::icon_button(ui, "arrow-down", "Next curve", false, true)
                                    .clicked()
                                {
                                    let i = (self.selected_curve_index() + 1) % curve_total;
                                    self.select_curve(i);
                                }
                                ui.label(
                                    RichText::new(format!(
                                        "{} / {}",
                                        self.selected_curve_index() + 1,
                                        curve_total
                                    ))
                                    .size(11.5)
                                    .color(theme::muted())
                                    .family(FontFamily::Monospace),
                                );
                                if theme::icon_button(ui, "arrow-up", "Previous curve", false, true)
                                    .clicked()
                                {
                                    let i = (self.selected_curve_index() + curve_total - 1)
                                        % curve_total;
                                    self.select_curve(i);
                                }
                            } else if curve_total == 1 {
                                ui.label(
                                    RichText::new("1 / 1")
                                        .size(11.5)
                                        .color(theme::muted())
                                        .family(FontFamily::Monospace),
                                );
                            }
                        });
                    });
                    let curve_info = self
                        .doc
                        .as_ref()
                        .and_then(|d| d.curves_info().ok())
                        .and_then(|v| curve_sel.and_then(|i| v.get(i).cloned()));
                    if let Some(info) = curve_info {
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(&info.name)
                                    .size(12.5)
                                    .strong()
                                    .color(theme::text()),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "{} pts · {:.2} units",
                                        info.points, info.length
                                    ))
                                    .size(11.0)
                                    .color(theme::muted())
                                    .family(FontFamily::Monospace),
                                );
                            });
                        });
                        ui.label(
                            RichText::new(format!(
                                "Brush {} · radius {:.3} · strength {:.2} · {} samples/segment",
                                info.brush, info.radius, info.strength, info.samples
                            ))
                            .size(11.0)
                            .color(theme::faint()),
                        );
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            let r = theme::action_button(
                                ui,
                                "pulse",
                                "Sculpt along curve",
                                false,
                                has_doc,
                            )
                            .on_hover_text(
                                "Apply the curve's brush along the whole sampled spline as one undo step",
                            );
                            self.control_rects.insert("curve_sculpt", r.rect);
                            if r.clicked() {
                                self.do_sculpt_curve();
                            }
                            let r = theme::icon_button(
                                ui,
                                "trash",
                                "Remove the selected curve (undoable)",
                                false,
                                has_doc,
                            );
                            self.control_rects.insert("curve_remove", r.rect);
                            if r.clicked() {
                                self.do_remove_curve();
                            }
                        });
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            let r = compact_segment_button(ui, "Closed", info.closed)
                                .on_hover_text("Join the last point back to the first");
                            self.control_rects.insert("curve_closed", r.rect);
                            if r.clicked() {
                                self.do_close_curve(!info.closed);
                            }
                            ui.label(RichText::new("Samples").size(12.0).color(theme::muted()));
                            let mut samples = info.samples;
                            if ui
                                .add(
                                    egui::DragValue::new(&mut samples)
                                        .range(1..=64)
                                        .speed(0.25),
                                )
                                .on_hover_text("Samples along each segment between two control points")
                                .changed()
                            {
                                self.do_set_curve_samples(samples);
                            }
                        });
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            let has_point = self.curve_selected_point.is_some();
                            let r = ui
                                .add_enabled(
                                    has_point,
                                    egui::Button::new(RichText::new("Auto handles").size(11.0)),
                                )
                                .on_hover_text(
                                    "Reset the selected point's in and out handles to automatic tangents",
                                );
                            self.control_rects.insert("curve_auto_handles", r.rect);
                            if r.clicked() {
                                self.do_auto_handles();
                            }
                            if self.curve_uses_other_brush() {
                                let r = ui
                                    .add(egui::Button::new(RichText::new("Use brush").size(11.0)))
                                    .on_hover_text(
                                        "Give the curve the active brush kind, radius, strength, falloff and spacing",
                                    );
                                self.control_rects.insert("curve_use_brush", r.rect);
                                if r.clicked() {
                                    self.do_use_brush_for_curve();
                                }
                            }
                        });
                        let note = match (self.curve_tool, self.curve_selected_point) {
                            (CurveTool::Edit, Some(i)) => format!(
                                "Point {} selected: drag the point or its two handle knobs in the viewport. Broken lines are auto handles, filled knobs are explicit handles.",
                                i + 1
                            ),
                            (CurveTool::Edit, None) => {
                                "Click a control point in the viewport to select it, then drag the point or its handles.".to_owned()
                            }
                            (CurveTool::Draw, _) => {
                                "Click the surface to add a point to this curve. Press Esc to leave the tool.".to_owned()
                            }
                            (CurveTool::None, _) => {
                                "Pick Draw curve or Edit handles above to work on the curve in the viewport.".to_owned()
                            }
                        };
                        ui.label(RichText::new(note).size(10.5).color(theme::faint()));
                    } else {
                        ui.add_space(2.0);
                        ui.label(
                            RichText::new(if has_doc {
                                "No curve yet. Pick Draw curve (pencil) and click the surface to place control points; the second click creates the curve."
                            } else {
                                "Create a sculpt to draw surface curves."
                            })
                            .size(11.0)
                            .color(theme::faint()),
                        );
                    }
                    ui.add_space(8.0);

                    // ---- v1.4 Dynamic topology: refine the active level in place when the brush is finer than the grid.
                    theme::section_label(ui, "Dynamic topology");
                    ui.add_space(2.0);
                    let mut dt_enabled = self.dyn_topo_enabled;
                    let toggle = ui
                        .checkbox(&mut dt_enabled, RichText::new("Refine on the fly").size(12.0))
                        .on_hover_text(
                            "Before a stroke, refine the active level in place while the brush radius covers fewer than the minimum number of voxels. Sculpt layers, masks, polygroups and paint resample onto the finer grid.",
                        );
                    self.control_rects.insert("dyn_topo_toggle", toggle.rect);
                    if toggle.changed() && !self.set_dynamic_topology_enabled(dt_enabled) {
                        dt_enabled = self.dyn_topo_enabled;
                        let _ = dt_enabled;
                    }
                    let dt_on = self.dyn_topo_enabled;
                    let mut min_r = self.dyn_min_radius;
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Min radius").size(12.0).color(theme::muted()));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("{:.1} voxels", min_r))
                                    .size(12.0)
                                    .color(theme::text())
                                    .family(FontFamily::Monospace),
                            );
                        });
                    });
                    ui.add_enabled(
                        has_doc,
                        egui::Slider::new(&mut min_r, 1.5..=12.0)
                            .show_value(false)
                            .trailing_fill(true),
                    )
                    .on_hover_text("A brush radius covering fewer voxels than this refines the grid before the stroke.");
                    if (min_r - self.dyn_min_radius).abs() > 1e-4 {
                        let _ = self.set_dynamic_topology(
                            self.dyn_topo_enabled,
                            min_r,
                            self.dyn_max_res,
                            self.dyn_max_steps,
                        );
                    }
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Max resolution").size(12.0).color(theme::muted()));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let mut max_res = self.dyn_max_res;
                            if ui
                                .add_enabled(
                                    has_doc,
                                    egui::DragValue::new(&mut max_res)
                                        .range(64.0..=2048.0)
                                        .speed(8.0)
                                        .suffix(" v/unit"),
                                )
                                .on_hover_text("Refinement stops at this resolution.")
                                .changed()
                            {
                                let _ = self.set_dynamic_topology(
                                    self.dyn_topo_enabled,
                                    self.dyn_min_radius,
                                    max_res,
                                    self.dyn_max_steps,
                                );
                            }
                        });
                    });
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Max steps").size(12.0).color(theme::muted()));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let mut steps = self.dyn_max_steps;
                            if ui
                                .add_enabled(
                                    has_doc,
                                    egui::DragValue::new(&mut steps).range(1..=4).speed(0.1),
                                )
                                .on_hover_text("Largest number of doublings one stroke may do.")
                                .changed()
                            {
                                let _ = self.set_dynamic_topology(
                                    self.dyn_topo_enabled,
                                    self.dyn_min_radius,
                                    self.dyn_max_res,
                                    steps,
                                );
                            }
                        });
                    });
                    if let Some(doc) = &self.doc {
                        let res = doc.volume.res;
                        theme::kv_row(
                            ui,
                            "Active grid",
                            &format!(
                                "{:.0} v/unit · {:.2} mm voxel",
                                res,
                                gouge_core::doc::voxel_mm_for_res(res)
                            ),
                        );
                    }
                    if let Some(text) = &self.last_refine {
                        theme::kv_row(ui, "Last refine", text);
                    }
                    ui.label(
                        RichText::new(if dt_on && has_doc {
                            "On: a brush that is finer than the grid doubles the resolution in place before the first dab. Layers stay on the active level; higher multires levels are removed (undo restores them)."
                        } else if has_doc {
                            "Off: brushes always work at the active grid resolution. Turn it on to add fine detail with small brushes without a manual subdivide."
                        } else {
                            "Create a sculpt to use dynamic topology."
                        })
                        .size(10.5)
                        .color(theme::faint()),
                    );
                    ui.add_space(10.0);
                    ui.separator();
                    ui.add_space(6.0);

                    // Symmetry: mirror planes X, Y and Z, and radial copies around the Y axis.
                    let enabled = self.doc.is_some();
                    let mut sym = self.symmetry().unwrap_or_default();
                    let mut sym_changed = false;
                    ui.label(
                        RichText::new("Symmetry")
                            .size(12.5)
                            .color(if enabled { theme::text() } else { theme::faint() }),
                    );
                    ui.horizontal(|ui| {
                        for (axis, on) in [
                            ("X", &mut sym.x),
                            ("Y", &mut sym.y),
                            ("Z", &mut sym.z),
                        ] {
                            let resp = segment_button(ui, axis, *on);
                            let key = match axis {
                                "X" => "sym_x",
                                "Y" => "sym_y",
                                _ => "sym_z",
                            };
                            self.control_rects.insert(key, resp.rect);
                            if resp.clicked() && enabled {
                                *on = !*on;
                                sym_changed = true;
                            }
                        }
                        ui.label(RichText::new("Radial").size(12.0).color(theme::muted()));
                        let mut radial = sym.radial;
                        if ui
                            .add_enabled(
                                enabled,
                                egui::DragValue::new(&mut radial).range(1..=16).speed(0.1),
                            )
                            .on_hover_text("Radial copies around the Y axis (1 = off)")
                            .changed()
                        {
                            sym.radial = radial.clamp(1, 16);
                            sym_changed = true;
                        }
                    });
                    if sym_changed {
                        if let Some(doc) = &mut self.doc {
                            doc.set_symmetry(sym);
                        }
                    }
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Lazy mouse").size(12.0).color(theme::muted()));
                        ui.add(
                            egui::Slider::new(&mut self.lazy, 0.0..=0.2)
                                .fixed_decimals(2)
                                .show_value(true),
                        )
                        .on_hover_text(
                            "The brush stays this far behind the cursor, so small jitter does not reach the surface",
                        );
                    });
                    ui.label(
                        RichText::new("Mirror across X, Y or Z = 0; radial repeats around Y. Lazy mouse smooths the stroke.")
                            .size(11.0)
                            .color(theme::faint()),
                    );
                    ui.add_space(8.0);
                    ui.separator();
                    ui.add_space(6.0);

                    // ---- Multires
                    theme::section_label(ui, "Multires");
                    ui.add_space(2.0);
                    let has_doc = self.doc.is_some();
                    let (active_level, level_count, level_res) = self
                        .doc
                        .as_ref()
                        .map(|d| (d.active_level(), d.level_count(), d.volume.res))
                        .unwrap_or((0, 1, 0.0));
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Level").size(12.0).color(theme::muted()));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let text = if has_doc {
                                format!(
                                    "{} / {}  ·  {:.0} v/unit",
                                    active_level,
                                    level_count - 1,
                                    level_res
                                )
                            } else {
                                "-".to_owned()
                            };
                            ui.label(
                                RichText::new(text)
                                    .size(12.0)
                                    .color(theme::text())
                                    .family(FontFamily::Monospace),
                            );
                        });
                    });
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if segment_button(ui, "Subdivide", false)
                            .on_hover_text("Add a higher level at twice the resolution (undoable).")
                            .clicked()
                        {
                            self.do_subdivide();
                        }
                        if segment_button(ui, "Up", false)
                            .on_hover_text("Make the next higher level active.")
                            .clicked()
                        {
                            self.step_level(1);
                        }
                        if segment_button(ui, "Down", false)
                            .on_hover_text("Make the next lower level active.")
                            .clicked()
                        {
                            self.step_level(-1);
                        }
                    });
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if segment_button(ui, "Delete higher", false)
                            .on_hover_text("Delete every level above the active one (undoable). A remesh also deletes higher levels.")
                            .clicked()
                        {
                            self.do_delete_higher();
                        }
                        if segment_button(ui, "Delete lower", false)
                            .on_hover_text("Delete every level below the active one: the active level becomes the new base (undoable).")
                            .clicked()
                        {
                            self.do_delete_lower();
                        }
                    });
                    ui.label(
                        RichText::new(
                            "Sculpt at each level; edits on a lower level move the higher levels with it and keep their detail.",
                        )
                        .size(11.0)
                        .color(theme::faint()),
                    );
                    ui.add_space(10.0);
                    ui.separator();
                    ui.add_space(6.0);

                    // ---- Remesh
                    theme::section_label(ui, "Remesh");
                    ui.add_space(2.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Unit").size(12.0).color(theme::muted()));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if segment_button(ui, "v / unit", !self.remesh_unit_mm).clicked() {
                                self.remesh_unit_mm = false;
                            }
                            if segment_button(ui, "mm", self.remesh_unit_mm).clicked() {
                                self.remesh_unit_mm = true;
                                self.remesh_mm = gouge_core::doc::voxel_mm_for_res(self.remesh_res);
                            }
                        });
                    });
                    ui.add_space(4.0);
                    if self.remesh_unit_mm {
                        let mut mm = self.remesh_mm.clamp(0.2, 5.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Voxel size").size(12.0).color(theme::muted()));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(
                                    RichText::new(format!("{:.3} mm", mm))
                                        .size(12.0)
                                        .color(theme::text())
                                        .family(FontFamily::Monospace),
                                );
                            });
                        });
                        if ui
                            .add(
                                egui::Slider::new(&mut mm, 0.2..=5.0)
                                    .logarithmic(true)
                                    .show_value(false)
                                    .trailing_fill(true),
                            )
                            .changed()
                        {
                            self.remesh_mm = mm;
                            self.remesh_res = gouge_core::doc::res_for_voxel_mm(mm);
                        }
                        ui.label(
                            RichText::new(format!(
                                "= {:.0} voxels per unit (1 unit = 100 mm)",
                                self.remesh_res
                            ))
                            .size(11.0)
                            .color(theme::faint()),
                        );
                    } else {
                        let mut res = self.remesh_res.clamp(20.0, 1024.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Resolution").size(12.0).color(theme::muted()));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(
                                    RichText::new(format!("{:.0} v/unit", res))
                                        .size(12.0)
                                        .color(theme::text())
                                        .family(FontFamily::Monospace),
                                );
                            });
                        });
                        if ui
                            .add(
                                egui::Slider::new(&mut res, 20.0..=1024.0)
                                    .logarithmic(true)
                                    .show_value(false)
                                    .trailing_fill(true),
                            )
                            .changed()
                        {
                            self.remesh_res = res;
                            self.remesh_mm = gouge_core::doc::voxel_mm_for_res(res);
                        }
                        ui.label(
                            RichText::new(format!(
                                "= voxel size {:.3} mm",
                                gouge_core::doc::voxel_mm_for_res(self.remesh_res)
                            ))
                            .size(11.0)
                            .color(theme::faint()),
                        );
                    }
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Smooth seams").size(12.0).color(theme::muted()));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("{} passes", self.remesh_smooth))
                                    .size(12.0)
                                    .color(theme::text())
                                    .family(FontFamily::Monospace),
                            );
                        });
                    });
                    ui.add(
                        egui::Slider::new(&mut self.remesh_smooth, 0..=3)
                            .show_value(false)
                            .trailing_fill(true),
                    );
                    ui.add_space(4.0);
                    ui.checkbox(
                        &mut self.remesh_snap_grid,
                        RichText::new("Snap to voxel grid").size(12.0),
                    )
                    .on_hover_text("Align the new grid origin to a whole new voxel; moves the shape by at most half a voxel.");
                    ui.checkbox(
                        &mut self.remesh_project,
                        RichText::new("Project detail").size(12.0),
                    )
                    .on_hover_text("Project new samples onto the old surface with Newton steps; cost is up to 4 extra field samples per new point.");
                    ui.checkbox(
                        &mut self.remesh_fill_holes,
                        RichText::new("Fill small holes").size(12.0),
                    )
                    .on_hover_text("Fill enclosed cavities of at most 64 blocks and mark them solid.");
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if theme::action_button(ui, "refresh-cw", "Remesh", false, has_doc)
                                .on_hover_text(
                                    "Resample the volume at the new voxel size. Undoable.",
                                )
                                .clicked()
                            {
                                self.do_remesh();
                            }
                        });
                    });
                    ui.label(
                        RichText::new(
                            "Re-samples the active level and removes higher levels. Detail below the new voxel size is lost.",
                        )
                        .size(11.0)
                        .color(theme::faint()),
                    );
                    if let Some(summary) = &self.last_remesh {
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(summary)
                                .size(11.0)
                                .color(theme::muted())
                                .family(FontFamily::Monospace),
                        );
                    }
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
                    // ---- v1.4 Material preview: cavity and curvature from the mesh.
                    let mut prev_on = self.preview;
                    let prev_resp = ui
                        .checkbox(&mut prev_on, RichText::new("Material preview").size(12.0))
                        .on_hover_text(
                            "Studio preview material that reacts to the sculpt: darkens cavity creases and highlights convex curvature, both measured from the mesh.",
                        );
                    self.control_rects.insert("preview_toggle", prev_resp.rect);
                    if prev_resp.changed() {
                        self.set_preview_settings(
                            prev_on,
                            self.preview_cavity,
                            self.preview_curvature,
                        );
                    }
                    let mut cav = self.preview_cavity;
                    let mut cur = self.preview_curvature;
                    let mut preview_changed = false;
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Cavity").size(12.0).color(theme::muted()));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("{:.2}", cav))
                                    .size(12.0)
                                    .color(theme::text())
                                    .family(FontFamily::Monospace),
                            );
                        });
                    });
                    if ui
                        .add_enabled(
                            self.preview,
                            egui::Slider::new(&mut cav, 0.0..=1.0)
                                .show_value(false)
                                .trailing_fill(true),
                        )
                        .on_hover_text("How strongly concave creases darken in the preview")
                        .changed()
                    {
                        preview_changed = true;
                    }
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Curvature").size(12.0).color(theme::muted()));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("{:.2}", cur))
                                    .size(12.0)
                                    .color(theme::text())
                                    .family(FontFamily::Monospace),
                            );
                        });
                    });
                    if ui
                        .add_enabled(
                            self.preview,
                            egui::Slider::new(&mut cur, 0.0..=1.0)
                                .show_value(false)
                                .trailing_fill(true),
                        )
                        .on_hover_text("How strongly convex ridges and edges catch the light in the preview")
                        .changed()
                    {
                        preview_changed = true;
                    }
                    if preview_changed {
                        self.set_preview_settings(self.preview, cav, cur);
                    }
                    ui.label(
                        RichText::new("Preview follows the sculpt: cavity and curvature are recomputed from the mesh on every extraction.")
                            .size(10.5)
                            .color(theme::faint()),
                    );
                    ui.add_space(4.0);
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
                    }
                    InspectorTab::Paint => {
                        self.ui_lasso(ui);
                        ui.add_space(10.0);
                        ui.separator();
                        ui.add_space(6.0);
                        self.ui_paint(ui);
                        ui.add_space(10.0);
                        ui.separator();
                        ui.add_space(6.0);
                        self.ui_insert(ui);
                        ui.add_space(10.0);
                        ui.separator();
                        ui.add_space(6.0);
                        self.ui_mask(ui);
                        ui.add_space(10.0);
                        ui.separator();
                        ui.add_space(6.0);
                        self.ui_mask_map(ui);
                    }
                    InspectorTab::Uv => {
                        self.ui_uv(ui);
                    }
                    InspectorTab::Topology => {
                        self.ui_retopo(ui);
                        ui.add_space(10.0);
                        ui.separator();
                        ui.add_space(6.0);
                        self.ui_polygroups(ui);
                    }
                    InspectorTab::Deform => {
                        self.ui_deform(ui);
                    }
                    InspectorTab::Shell => {
                        self.ui_shell(ui);
                    }
                    InspectorTab::Subtools => {
                        self.ui_subtools(ui);
                        ui.add_space(10.0);
                        ui.separator();
                        ui.add_space(6.0);
                        self.ui_layers(ui);
                        ui.add_space(10.0);
                        ui.separator();
                        ui.add_space(6.0);
                        self.ui_blockout(ui);
                    }
                    InspectorTab::Export => {
                    // Compact vertical rhythm so Turntable, Bake and the v1.10 controls stay
                    // inside the 900 px fold.
                    ui.spacing_mut().item_spacing.y = 1.0;
                    // ---- Turntable (top row so both Bake and Turntable stay inside the fold)
                    self.ui_turntable(ui);
                    ui.add_space(2.0);
                    ui.separator();
                    // ---- Bake maps
                    self.ui_bake(ui);
                    ui.add_space(10.0);
                    ui.separator();
                    ui.add_space(6.0);

                    theme::section_label(ui, "Export");
                    ui.add_space(2.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Decimate").size(12.0).color(theme::muted()));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let text = if self.export_decimate >= 0.999 {
                                "off".to_owned()
                            } else {
                                format!("{:.0}% tris", self.export_decimate * 100.0)
                            };
                            ui.label(
                                RichText::new(text)
                                    .size(12.0)
                                    .color(theme::text())
                                    .family(FontFamily::Monospace),
                            );
                        });
                    });
                    ui.add(
                        egui::Slider::new(&mut self.export_decimate, 0.05..=1.0)
                            .show_value(false)
                            .trailing_fill(true),
                    )
                    .on_hover_text("QEM decimation target ratio for OBJ, PLY and STL exports (boundary and seam aware). 100% = off.");
                    ui.checkbox(
                        &mut self.export_quads,
                        RichText::new("Quad-dominant (OBJ / PLY)").size(12.0),
                    )
                    .on_hover_text("Pairs triangles into quads where the pair is nearly planar: about 73% of faces become quads, the rest stay triangles. STL stays triangles.");
                    ui.label(
                        RichText::new("Applied to the PLY and Export buttons; STL uses no quads.")
                            .size(11.0)
                            .color(theme::faint()),
                    );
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
                        theme::kv_row(
                            ui,
                            "Multires",
                            &format!(
                                "level {} of {}",
                                doc.active_level(),
                                doc.level_count() - 1
                            ),
                        );
                        theme::kv_row(
                            ui,
                            "Voxel size",
                            &format!(
                                "{:.3} mm ({:.4} units)",
                                gouge_core::doc::voxel_mm_for_res(stats.res),
                                1.0 / stats.res.max(1.0)
                            ),
                        );
                        theme::kv_row(ui, "Triangles", &theme::fmt_count(tris));
                        theme::kv_row(ui, "Vertices", &theme::fmt_count(verts));
                        theme::kv_row(ui, "Active blocks", &theme::fmt_count(stats.active_blocks));
                        theme::kv_row(ui, "Solid blocks", &theme::fmt_count(stats.solid_blocks));
                        theme::kv_row(ui, "Volume memory", &theme::fmt_bytes(stats.memory_bytes));
                        theme::kv_row(ui, "Undo memory", &theme::fmt_bytes(doc.history_bytes()));
                        theme::kv_row(
                            ui,
                            "History",
                            &format!("{} / {} steps", doc.undo_depth(), doc.redo_depth()),
                        );
                        if let Some(ms) = self.last_extract_ms {
                            theme::kv_row(ui, "Last extract", &format!("{ms:.0} ms"));
                        }
                    } else {
                        ui.label(
                            RichText::new("No sculpt open.")
                                .size(12.0)
                                .color(theme::faint()),
                        );
                    }
                    }
                });
            });
    }

    /// Tab row at the top of the inspector. Cells have equal width so the controls stay
    /// reachable at 900 px height and headless tests can click them at known positions.
    fn ui_tabs(&mut self, ui: &mut Ui) {
        let width = ui.available_width();
        let cols = 4usize;
        let rows = InspectorTab::ALL.len().div_ceil(cols);
        let row_h = 28.0f32;
        let gap = 4.0f32;
        let (rect, _) = ui.allocate_exact_size(
            Vec2::new(width, rows as f32 * row_h + (rows as f32 - 1.0) * gap),
            Sense::hover(),
        );
        let cell_w = (width - gap * (cols as f32 - 1.0)) / cols as f32;
        for (i, tab) in InspectorTab::ALL.iter().enumerate() {
            let col = i % cols;
            let row = i / cols;
            let cell = Rect::from_min_size(
                Pos2::new(
                    rect.left() + (cell_w + gap) * col as f32,
                    rect.top() + (row_h + gap) * row as f32,
                ),
                Vec2::new(cell_w, row_h),
            );
            let resp = ui.interact(cell, ui.id().with(("tab", tab.name())), Sense::click());
            let key = match tab {
                InspectorTab::Sculpt => "tab_sculpt",
                InspectorTab::Paint => "tab_paint",
                InspectorTab::Uv => "tab_uv",
                InspectorTab::Topology => "tab_topology",
                InspectorTab::Deform => "tab_deform",
                InspectorTab::Shell => "tab_shell",
                InspectorTab::Subtools => "tab_subtools",
                InspectorTab::Export => "tab_export",
            };
            self.control_rects.insert(key, cell);
            let selected = self.inspector_tab == *tab;
            let fill = if selected {
                theme::surface_3()
            } else if resp.hovered() {
                theme::surface_2()
            } else {
                theme::surface()
            };
            ui.painter().rect_filled(cell, CornerRadius::same(6), fill);
            ui.painter().rect_stroke(
                cell,
                CornerRadius::same(6),
                Stroke::new(
                    1.0_f32,
                    if selected {
                        theme::brand()
                    } else {
                        theme::line()
                    },
                ),
                StrokeKind::Inside,
            );
            ui.painter().text(
                cell.center(),
                Align2::CENTER_CENTER,
                tab.label(),
                FontId::new(11.5, FontFamily::Proportional),
                if selected {
                    theme::text()
                } else {
                    theme::muted()
                },
            );
            if resp.clicked() {
                self.inspector_tab = *tab;
            }
        }
    }

    // ------------------------------------------------------- subtools / polygroups / retopo

    /// Switch the active subtool; the mesh and camera update from the new subtool.
    pub fn select_subtool(&mut self, index: usize) -> bool {
        let Some(doc) = &mut self.doc else {
            return false;
        };
        match doc.switch_subtool(index) {
            Ok(info) => {
                self.material =
                    Material::parse(&info.subtools[info.active].material).unwrap_or(self.material);
                let msg = format!(
                    "Active subtool {} '{}' ({:.0} v/unit).",
                    info.active, info.subtools[info.active].name, info.subtools[info.active].res
                );
                self.set_status(StatusKind::Info, msg);
                self.retopo_result = None;
                self.request_mesh();
                true
            }
            Err(e) => {
                self.set_status(StatusKind::Error, e);
                false
            }
        }
    }

    pub fn add_subtool(&mut self, shape: &str, res: f32) {
        let built = gouge_core::build_shape(shape, res);
        let Some(doc) = &mut self.doc else {
            self.set_status(StatusKind::Warn, "Create a sculpt first.");
            return;
        };
        let count = doc.subtools_info().count;
        let material = self.material.name().to_owned();
        match built {
            Ok(vol) => match doc.add_subtool(&format!("subtool {}", count + 1), vol, &material) {
                Ok(info) => {
                    let i = info.active;
                    self.set_status(
                        StatusKind::Good,
                        format!(
                            "Added subtool {} '{}' ({:.0} v/unit).",
                            i, info.subtools[i].name, info.subtools[i].res
                        ),
                    );
                    self.request_mesh();
                }
                Err(e) => self.set_status(StatusKind::Error, e),
            },
            Err(e) => self.set_status(StatusKind::Error, e),
        }
    }

    pub fn duplicate_subtool(&mut self) {
        let Some(doc) = &mut self.doc else { return };
        match doc.duplicate_subtool() {
            Ok(info) => {
                let i = info.active;
                self.set_status(
                    StatusKind::Good,
                    format!("Duplicated to subtool {} '{}'.", i, info.subtools[i].name),
                );
                self.request_mesh();
            }
            Err(e) => self.set_status(StatusKind::Error, e),
        }
    }

    pub fn rename_subtool(&mut self, name: &str) {
        let Some(doc) = &mut self.doc else { return };
        let i = doc.active_subtool();
        match doc.rename_subtool(i, name) {
            Ok(_) => self.set_status(
                StatusKind::Good,
                format!("Renamed subtool {i} to '{name}'."),
            ),
            Err(e) => self.set_status(StatusKind::Error, e),
        }
    }

    pub fn set_subtool_visible(&mut self, index: usize, visible: bool) {
        let Some(doc) = &mut self.doc else { return };
        match doc.set_subtool_visible(index, visible) {
            Ok(_) => self.set_status(
                StatusKind::Info,
                format!(
                    "Subtool {index} is now {}.",
                    if visible { "visible" } else { "hidden" }
                ),
            ),
            Err(e) => self.set_status(StatusKind::Error, e),
        }
    }

    pub fn remove_subtool(&mut self, index: usize) {
        let Some(doc) = &mut self.doc else { return };
        match doc.remove_subtool(index) {
            Ok(info) => {
                self.set_status(
                    StatusKind::Info,
                    format!("Removed subtool {index}; {} subtool(s) remain.", info.count),
                );
                self.retopo_result = None;
                self.request_mesh();
            }
            Err(e) => self.set_status(StatusKind::Error, e),
        }
    }

    /// Merge subtool `index` into the active subtool (boolean union on the active level).
    pub fn merge_subtool(&mut self, index: usize) {
        let Some(doc) = &mut self.doc else { return };
        match doc.merge_subtool(index) {
            Ok(st) => {
                self.set_status(
                    StatusKind::Good,
                    format!(
                        "Merged '{}' into '{}' ({} active blocks).",
                        st.source, st.target, st.merged_active_blocks
                    ),
                );
                self.retopo_result = None;
                self.request_mesh();
            }
            Err(e) => self.set_status(StatusKind::Error, e),
        }
    }

    /// Split polygroup `group` off the active subtool into a new subtool.
    pub fn split_subtool(&mut self, group: u8) {
        let Some(doc) = &mut self.doc else { return };
        match gouge_mesh::split_by_polygroup(doc, group) {
            Ok(res) => {
                self.set_status(
                    StatusKind::Good,
                    format!(
                        "Split polygroup {} into '{}' ({} triangles; {} remain; {} level(s), {} mask / {} group / {} colour blocks kept).",
                        group, res.new_subtool, res.new_triangles, res.remaining_triangles, res.levels, res.masks_kept, res.groups_kept, res.colors_kept
                    ),
                );
                self.retopo_result = None;
                self.request_mesh();
            }
            Err(e) => self.set_status(StatusKind::Error, e),
        }
    }

    /// Paint polygroup `group` at a world point (sphere of `radius`).
    pub fn paint_group_at(&mut self, world: Vec3, radius: f32, group: u8) {
        let Some(doc) = &mut self.doc else { return };
        match doc.paint_group(&[world], radius, group) {
            Ok(st) => {
                self.set_status(
                    StatusKind::Info,
                    format!("Painted polygroup {}: {} cells.", st.group, st.cells),
                );
                self.paint_count += 1;
            }
            Err(e) => self.set_status(StatusKind::Error, e),
        }
    }

    /// Fill polygroup `group` on the whole surface from a seed near the surface.
    pub fn fill_group_at(&mut self, seed: Vec3, group: u8) {
        let Some(doc) = &mut self.doc else { return };
        match doc.fill_group(seed, group) {
            Ok(st) => self.set_status(
                StatusKind::Info,
                format!("Filled polygroup {}: {} cells.", st.group, st.cells),
            ),
            Err(e) => self.set_status(StatusKind::Error, e),
        }
    }

    pub fn mask_by_group(&mut self, group: u8, invert: bool) {
        let Some(doc) = &mut self.doc else { return };
        match doc.mask_by_group(group, invert) {
            Ok(st) => {
                self.set_status(
                    StatusKind::Info,
                    format!(
                        "{}: {} protected cells, {} mask blocks.",
                        st.action, st.protected_cells, st.mask_blocks
                    ),
                );
                self.request_mesh();
            }
            Err(e) => self.set_status(StatusKind::Error, e),
        }
    }

    pub fn grow_mask(&mut self, steps: usize) {
        let Some(doc) = &mut self.doc else { return };
        match doc.grow_mask(steps) {
            Ok(st) => {
                self.set_status(
                    StatusKind::Info,
                    format!(
                        "Grow mask: {} protected cells, {} mask blocks.",
                        st.protected_cells, st.mask_blocks
                    ),
                );
                self.request_mesh();
            }
            Err(e) => self.set_status(StatusKind::Error, e),
        }
    }

    pub fn shrink_mask(&mut self, steps: usize) {
        let Some(doc) = &mut self.doc else { return };
        match doc.shrink_mask(steps) {
            Ok(st) => {
                self.set_status(
                    StatusKind::Info,
                    format!(
                        "Shrink mask: {} protected cells, {} mask blocks.",
                        st.protected_cells, st.mask_blocks
                    ),
                );
                self.request_mesh();
            }
            Err(e) => self.set_status(StatusKind::Error, e),
        }
    }

    pub fn invert_mask(&mut self) {
        let Some(doc) = &mut self.doc else { return };
        match doc.invert_mask() {
            Ok(st) => {
                self.set_status(
                    StatusKind::Info,
                    format!("Invert mask: {} protected cells.", st.protected_cells),
                );
                self.request_mesh();
            }
            Err(e) => self.set_status(StatusKind::Error, e),
        }
    }

    pub fn clear_mask(&mut self) {
        let Some(doc) = &mut self.doc else { return };
        match doc.clear_mask() {
            Ok(st) => {
                self.set_status(
                    StatusKind::Info,
                    format!("Clear mask: {} protected cells.", st.protected_cells),
                );
                self.request_mesh();
            }
            Err(e) => self.set_status(StatusKind::Error, e),
        }
    }

    /// Blur the protection mask with a box filter so its edge fades.
    pub fn blur_mask(&mut self, steps: usize) {
        let Some(doc) = &mut self.doc else { return };
        match doc.blur_mask(steps) {
            Ok(st) => {
                self.set_status(
                    StatusKind::Info,
                    format!(
                        "Blur mask ({} pass(es)): {} protected cells, {} mask blocks.",
                        steps, st.protected_cells, st.mask_blocks
                    ),
                );
                self.request_mesh();
            }
            Err(e) => self.set_status(StatusKind::Error, e),
        }
    }

    /// Mask every surface cell of the active level.
    pub fn mask_all(&mut self) {
        let Some(doc) = &mut self.doc else { return };
        match doc.mask_all() {
            Ok(st) => {
                self.set_status(
                    StatusKind::Info,
                    format!(
                        "Mask all: {} protected cells, {} mask blocks.",
                        st.protected_cells, st.mask_blocks
                    ),
                );
                self.request_mesh();
            }
            Err(e) => self.set_status(StatusKind::Error, e),
        }
    }

    pub fn clear_groups(&mut self) {
        let Some(doc) = &mut self.doc else { return };
        match doc.clear_groups() {
            Ok(st) => {
                self.set_status(
                    StatusKind::Info,
                    format!("Cleared polygroups: {} blocks changed.", st.blocks_changed),
                );
                self.paint_count += 1;
            }
            Err(e) => self.set_status(StatusKind::Error, e),
        }
    }

    // ---------------- Morph layers ----------------

    fn layer_refresh(&mut self) {
        self.retopo_result = None;
        self.request_mesh();
    }

    /// Add a morph layer on the active level, select it and start recording strokes into it.
    pub fn add_layer(&mut self, name: &str) {
        let Some(doc) = &mut self.doc else { return };
        match doc.add_layer(name) {
            Ok(info) => {
                let l = info.layers.last();
                self.set_status(
                    StatusKind::Good,
                    format!(
                        "Added layer '{}' on level {} and selected it: strokes now record into this layer.",
                        l.map(|l| l.name.as_str()).unwrap_or(""),
                        info.active_level
                    ),
                );
            }
            Err(e) => self.set_status(StatusKind::Error, e),
        }
    }

    /// Select layer `index` of the active subtool for stroke recording, or `None` for the base.
    pub fn select_layer(&mut self, index: Option<usize>) {
        let Some(doc) = &mut self.doc else { return };
        match doc.select_layer(index) {
            Ok(info) => {
                let msg = match index {
                    Some(i) => format!(
                        "Selected layer {} '{}' (level {}).",
                        i,
                        info.layers.get(i).map(|l| l.name.as_str()).unwrap_or(""),
                        info.layers.get(i).map(|l| l.level).unwrap_or(0)
                    ),
                    None => "Selected no layer: strokes edit the base field.".to_owned(),
                };
                self.set_status(StatusKind::Info, msg);
            }
            Err(e) => self.set_status(StatusKind::Error, e),
        }
    }

    pub fn set_layer_strength(&mut self, index: usize, strength: f32) {
        let Some(doc) = &mut self.doc else { return };
        match doc.set_layer_strength(index, strength) {
            Ok(_) => {
                self.set_status(
                    StatusKind::Good,
                    format!("Layer {index} strength = {strength:.2}."),
                );
                self.layer_refresh();
            }
            Err(e) => self.set_status(StatusKind::Error, e),
        }
    }

    pub fn set_layer_muted(&mut self, index: usize, muted: bool) {
        let Some(doc) = &mut self.doc else { return };
        match doc.set_layer_muted(index, muted) {
            Ok(_) => {
                self.set_status(
                    StatusKind::Info,
                    format!("Layer {index} {}.", if muted { "muted" } else { "unmuted" }),
                );
                self.layer_refresh();
            }
            Err(e) => self.set_status(StatusKind::Error, e),
        }
    }

    pub fn remove_layer(&mut self, index: usize) {
        let Some(doc) = &mut self.doc else { return };
        match doc.remove_layer(index) {
            Ok(_) => {
                self.set_status(
                    StatusKind::Info,
                    format!("Removed layer {index} and took its effect out of the level."),
                );
                self.layer_refresh();
            }
            Err(e) => self.set_status(StatusKind::Error, e),
        }
    }

    pub fn bake_layer(&mut self, index: usize) {
        let Some(doc) = &mut self.doc else { return };
        match doc.bake_layer(index) {
            Ok(_) => {
                self.set_status(
                    StatusKind::Good,
                    format!("Baked layer {index} into the base field."),
                );
                self.layer_refresh();
            }
            Err(e) => self.set_status(StatusKind::Error, e),
        }
    }

    /// Layer summary of the active subtool (for tests and status).
    /// Move a sculpt layer to a new position in the stack (undoable).
    pub fn move_layer(&mut self, from: usize, to: usize) {
        let Some(doc) = &mut self.doc else { return };
        match doc.move_layer(from, to) {
            Ok(_) => {
                self.set_status(
                    StatusKind::Info,
                    format!("Moved layer {from} to position {to}."),
                );
                self.request_mesh();
            }
            Err(e) => self.set_status(StatusKind::Error, e),
        }
    }

    /// Rename a sculpt layer (undoable).
    pub fn rename_layer(&mut self, index: usize, name: &str) {
        let Some(doc) = &mut self.doc else { return };
        match doc.rename_layer(index, name) {
            Ok(_) => self.set_status(
                StatusKind::Info,
                format!("Renamed layer {index} to '{name}'."),
            ),
            Err(e) => self.set_status(StatusKind::Error, e),
        }
    }

    pub fn layers_info(&self) -> Option<gouge_core::doc::LayersInfo> {
        self.doc.as_ref().map(|d| d.layers_info())
    }

    /// Number of morph layers on the active subtool.
    pub fn layer_count(&self) -> usize {
        self.doc
            .as_ref()
            .map(|d| d.layers_info().layers.len())
            .unwrap_or(0)
    }

    pub fn set_retopo_target(&mut self, target_quads: u32, curvature: f32) {
        self.retopo_target = target_quads.clamp(50, 500_000);
        self.retopo_curvature = curvature.clamp(0.0, 1.0);
    }

    pub fn set_guide_mode(&mut self, on: bool) {
        self.guide_mode = on;
        self.set_status(
            StatusKind::Info,
            if on {
                "Guide tool on: drag on the surface to draw a guide stroke for retopology."
            } else {
                "Guide tool off."
            },
        );
    }

    pub fn guide_count(&self) -> usize {
        self.guides.len()
    }

    pub fn subtool_count(&self) -> usize {
        self.doc
            .as_ref()
            .map(|d| d.subtool_meta().len())
            .unwrap_or(0)
    }

    pub fn clear_guides(&mut self) {
        self.guides.clear();
    }

    /// Run retopology on the active level and keep the result for stats and export.
    pub fn run_retopo(&mut self) {
        if self.extracting.is_some() {
            self.wait_for_mesh();
        }
        let Some(doc) = &self.doc else {
            self.set_status(StatusKind::Warn, "Create a sculpt first.");
            return;
        };
        let opts = gouge_mesh::RetopoOptions {
            target_quads: self.retopo_target as usize,
            guides: self.guides.clone(),
            curvature: self.retopo_curvature,
            loops: true,
        };
        match gouge_mesh::retopo_volume(&doc.volume, &opts) {
            Ok(res) => {
                let st = res.stats.clone();
                self.retopo_result = Some(res);
                self.retopo_path = None;
                self.set_status(
                    StatusKind::Good,
                    format!(
                        "Retopo: {} quads + {} triangles ({:.1}% quads; {:.1}% with plain pairing), {} loops (mean {:.1} quads, {:.1}% of quads on loops of 4+), surface distance before {:.5}/{:.5} after {:.5}/{:.5}, {} boundary edges.",
                        st.quads, st.triangles, st.quad_percent, st.quad_percent_baseline, st.loops, st.mean_loop_length, st.loop_quad_percent, st.mean_surface_distance_before, st.max_surface_distance_before, st.mean_surface_distance, st.max_surface_distance, st.boundary_edges
                    ),
                );
            }
            Err(e) => {
                self.retopo_result = None;
                self.set_status(StatusKind::Error, e);
            }
        }
    }

    pub fn retopo_stats(&self) -> Option<gouge_mesh::RetopoStats> {
        self.retopo_result.as_ref().map(|r| r.stats.clone())
    }

    /// Write the last retopology result as quad-dominant OBJ or PLY (format from extension).
    pub fn export_retopo(&mut self, path: &str) -> bool {
        let Some(res) = &self.retopo_result else {
            self.set_status(StatusKind::Warn, "Run retopology first.");
            return false;
        };
        let p = std::path::Path::new(path);
        let fmt = p
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        let result = match fmt.as_str() {
            "obj" => gouge_mesh::write_obj_faces(p, &res.mesh, true, &res.faces),
            "ply" => gouge_mesh::write_ply_faces(p, &res.mesh, &res.faces),
            _ => Err("retopo export path must end in .obj or .ply".to_owned()),
        };
        match result {
            Ok(bytes) => {
                self.retopo_path = Some(p.to_path_buf());
                self.set_status(
                    StatusKind::Good,
                    format!("Exported retopology mesh to {path} ({fmt}, {bytes} bytes)."),
                );
                true
            }
            Err(e) => {
                self.set_status(StatusKind::Error, e);
                false
            }
        }
    }

    fn guide_begin(&mut self, pos: Pos2, rect: Rect) {
        let u = ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
        let v = ((pos.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
        let aspect = rect.width() / rect.height().max(1.0);
        let (origin, dir) = self.camera.ray(u, v, aspect);
        let hit = self
            .doc
            .as_ref()
            .and_then(|d| d.volume.raycast(origin, dir, 200.0));
        match hit {
            Some((_, p, _)) => {
                let pts = vec![p.to_array()];
                self.guides.push(pts.clone());
                self.guide_drag = Some(pts);
                self.set_status(StatusKind::Info, "Drawing guide stroke for retopology.");
            }
            None => self.set_status(StatusKind::Warn, "No surface under the cursor."),
        }
    }

    fn guide_update(&mut self, pos: Pos2, rect: Rect) {
        if self.guide_drag.is_none() {
            return;
        }
        let u = ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
        let v = ((pos.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
        let aspect = rect.width() / rect.height().max(1.0);
        let (origin, dir) = self.camera.ray(u, v, aspect);
        let hit = self
            .doc
            .as_ref()
            .and_then(|d| d.volume.raycast(origin, dir, 200.0));
        if let Some((_, p, _)) = hit {
            if let Some(drag) = &mut self.guide_drag {
                let last = Vec3::from_array(*drag.last().unwrap());
                if (p - last).length() > 0.01 {
                    drag.push(p.to_array());
                }
            }
        }
    }

    fn guide_end(&mut self) {
        let Some(pts) = self.guide_drag.take() else {
            return;
        };
        if pts.len() < 2 {
            self.guides.pop();
            self.set_status(
                StatusKind::Warn,
                "Guide stroke too short; drag across the surface.",
            );
            return;
        }
        let n = pts.len();
        let total = self.guides.len();
        self.set_status(
            StatusKind::Info,
            format!(
                "Guide stroke with {n} points added ({total} guide(s)). Run retopology to use it."
            ),
        );
    }

    // ------------------------------------------------------ blockout

    pub fn set_blockout_prompt(&mut self, prompt: &str) {
        self.blockout_prompt = prompt.to_owned();
    }

    pub fn set_blockout_image(&mut self, path: &str) {
        self.blockout_image = path.to_owned();
    }

    pub fn set_blockout_seed(&mut self, seed: u64) {
        self.blockout_seed = seed;
    }

    pub fn set_blockout_res(&mut self, res: f32) {
        self.blockout_res = res;
    }

    pub fn set_blockout_smooth(&mut self, passes: u32) {
        self.blockout_smooth = passes;
    }

    pub fn set_blockout_mirror(&mut self, on: bool) {
        self.blockout_mirror = on;
    }

    pub fn set_blockout_hosted(&mut self, on: bool) {
        self.blockout_hosted = on;
    }

    /// Result line of the last blockout run (stats or error text).
    pub fn blockout_result(&self) -> Option<&str> {
        self.blockout_result.as_deref()
    }

    /// Run the blockout with the current Blockout tab fields. With a document open the result is
    /// added as a new active subtool (one undo step); with no document it starts a new one.
    pub fn run_blockout(&mut self) {
        let started = Instant::now();
        let prompt = self.blockout_prompt.trim().to_owned();
        let image = self.blockout_image.trim().to_owned();
        let res = self.blockout_res;
        let smooth = self.blockout_smooth.min(4);
        let seed = self.blockout_seed;
        let built = if self.blockout_hosted {
            if !image.is_empty() {
                Err("hosted provider is only for text prompts; clear the image path for offline image blockout".to_owned())
            } else {
                gouge_core::provider_blockout(
                    &prompt,
                    seed,
                    res,
                    smooth,
                    0.45,
                    self.blockout_mirror,
                )
                .map(|(vol, info, _img)| (vol, info))
            }
        } else if !image.is_empty() {
            gouge_core::load_blockout_image(std::path::Path::new(&image)).and_then(|img| {
                gouge_core::image_blockout(&img, res, 0.45, smooth, self.blockout_mirror)
            })
        } else {
            gouge_core::prompt_blockout(&prompt, seed, res, smooth)
        };
        let (vol, info) = match built {
            Ok(v) => v,
            Err(e) => {
                let msg = format!("Blockout failed: {e}");
                self.blockout_result = Some(msg.clone());
                self.set_status(StatusKind::Error, msg);
                return;
            }
        };
        let name = match info.method.as_str() {
            "prompt" => info.preset.clone(),
            "provider" => "hosted blockout".to_owned(),
            _ => "image blockout".to_owned(),
        };
        let added = self.doc.is_some();
        if added {
            let material = self.material.name().to_owned();
            let Some(doc) = self.doc.as_mut() else {
                return;
            };
            if let Err(e) = doc.add_subtool(&name, vol, &material) {
                let msg = format!("Blockout failed: {e}");
                self.blockout_result = Some(msg.clone());
                self.set_status(StatusKind::Error, msg);
                return;
            }
            self.request_mesh();
        } else {
            let doc = SculptDoc::new(name.clone(), vol);
            self.set_document(
                doc,
                None,
                &format!("New {} blockout at {:.0} voxels per unit.", name, res),
            );
        }
        let tris = self
            .doc
            .as_ref()
            .map(|d| gouge_mesh::extract_mesh(&d.volume).triangle_count())
            .unwrap_or(0);
        let ms = started.elapsed().as_secs_f64() * 1000.0;
        let mn = info.bounds_min.unwrap_or([0.0; 3]);
        let mx = info.bounds_max.unwrap_or([0.0; 3]);
        let stats = format!(
            "{} ({}) added as {} in {:.0} ms: bounds [{:.2}, {:.2}, {:.2}] to [{:.2}, {:.2}, {:.2}]; {} active blocks, {} cells, {} triangles",
            name,
            info.preset,
            if added { "active subtool (one undo step)" } else { "new document" },
            ms,
            mn[0], mn[1], mn[2], mx[0], mx[1], mx[2],
            info.active_blocks,
            info.cells(),
            tris
        );
        self.blockout_result = Some(stats);
        self.set_status(
            StatusKind::Good,
            format!("Blockout ready: {} ({} triangles).", name, tris),
        );
    }

    // ------------------------------------------------------ paint, masks, insert mesh

    /// Switch the inspector tab by name ("sculpt", "paint", "topology", "subtools", "export").
    pub fn set_inspector_tab(&mut self, tab: &str) -> bool {
        match InspectorTab::parse(tab) {
            Some(t) => {
                self.inspector_tab = t;
                true
            }
            None => false,
        }
    }

    /// Name of the visible inspector tab.
    pub fn inspector_tab(&self) -> &'static str {
        self.inspector_tab.name()
    }

    /// Switch the viewport view mode: clay, painted, mask, polygroup or select.
    pub fn set_view_mode(&mut self, mode: &str) -> bool {
        let m = mode.to_ascii_lowercase();
        if !gouge_mesh::VIEW_MODES.contains(&m.as_str()) && m != "select" {
            self.set_status(
                StatusKind::Warn,
                format!("Unknown view mode '{mode}' (clay, painted, mask, polygroup or select)."),
            );
            return false;
        }
        self.view_mode = m;
        self.viewport_dirty = true;
        true
    }

    pub fn view_mode(&self) -> &str {
        &self.view_mode
    }

    /// Turn the colour brush on or off. With it on, a left drag paints the current colour on
    /// the surface instead of sculpting.
    pub fn set_colour_mode(&mut self, on: bool) {
        self.colour_mode = on;
        self.colour_drag = None;
        self.set_status(
            StatusKind::Info,
            if on {
                "Colour brush on: drag on the surface to paint. Masked cells are skipped."
            } else {
                "Colour brush off."
            },
        );
    }

    pub fn set_paint_color(&mut self, color: [f32; 3]) {
        self.paint_color = [
            color[0].clamp(0.0, 1.0),
            color[1].clamp(0.0, 1.0),
            color[2].clamp(0.0, 1.0),
        ];
    }

    /// Number of cells with stored polypaint on the active level.
    pub fn painted_cells(&self) -> usize {
        self.doc
            .as_ref()
            .map(|d| d.color_info().painted_cells)
            .unwrap_or(0)
    }

    /// True when the installed mesh carries per-vertex polypaint colours.
    pub fn has_painted_mesh(&self) -> bool {
        self.mesh.as_ref().and_then(|m| m.colors.as_ref()).is_some()
    }

    fn hex(rgb: [f32; 3]) -> String {
        format!(
            "#{:02x}{:02x}{:02x}",
            (rgb[0].clamp(0.0, 1.0) * 255.0).round() as u8,
            (rgb[1].clamp(0.0, 1.0) * 255.0).round() as u8,
            (rgb[2].clamp(0.0, 1.0) * 255.0).round() as u8
        )
    }

    pub fn fill_colour(&mut self) {
        let Some(doc) = &mut self.doc else {
            self.set_status(StatusKind::Warn, "Create a sculpt first.");
            return;
        };
        match doc.fill_color(self.paint_color) {
            Ok(st) => {
                let msg = format!(
                    "Filled colour {} on {} cells ({} colour blocks).",
                    Self::hex(st.color),
                    st.cells,
                    st.blocks_changed
                );
                self.set_status(StatusKind::Good, msg);
                self.request_mesh();
            }
            Err(e) => self.set_status(StatusKind::Error, e),
        }
    }

    pub fn fill_group_colour(&mut self, group: u8) {
        let Some(doc) = &mut self.doc else {
            self.set_status(StatusKind::Warn, "Create a sculpt first.");
            return;
        };
        match doc.fill_group_color(group, self.paint_color) {
            Ok(st) => {
                let msg = format!(
                    "Filled colour {} on polygroup {}: {} cells.",
                    Self::hex(st.color),
                    group,
                    st.cells
                );
                self.set_status(StatusKind::Good, msg);
                self.request_mesh();
            }
            Err(e) => self.set_status(StatusKind::Error, e),
        }
    }

    pub fn clear_colour(&mut self) {
        let Some(doc) = &mut self.doc else { return };
        match doc.clear_color() {
            Ok(st) => {
                let msg = format!(
                    "Cleared polypaint: {} colour blocks removed.",
                    st.blocks_changed
                );
                self.set_status(StatusKind::Info, msg);
                self.request_mesh();
            }
            Err(e) => self.set_status(StatusKind::Error, e),
        }
    }

    /// Pick the colour under the viewport cursor (surface point) into the paint colour.
    pub fn pick_colour_at_cursor(&mut self) {
        let Some(world) = self.cursor_world else {
            self.set_status(
                StatusKind::Warn,
                "Hover the viewport over the surface first.",
            );
            return;
        };
        let Some(doc) = &self.doc else { return };
        match doc.pick_color(world) {
            Ok((rgb, painted)) => {
                self.paint_color = rgb;
                self.set_status(
                    StatusKind::Info,
                    format!(
                        "Picked colour {} ({}).",
                        Self::hex(rgb),
                        if painted { "painted" } else { "clay base" }
                    ),
                );
            }
            Err(e) => self.set_status(StatusKind::Warn, e),
        }
    }

    /// Protect cells whose concave curvature is above `threshold` (inverse world units).
    pub fn mask_by_cavity(&mut self, threshold: f32) {
        let Some(doc) = &mut self.doc else { return };
        match doc.mask_by_cavity(threshold, false) {
            Ok(st) => {
                let msg = format!(
                    "Mask by cavity (threshold {:.2}): {} protected cells, {} mask blocks.",
                    threshold, st.protected_cells, st.mask_blocks
                );
                self.set_status(StatusKind::Info, msg);
                self.request_mesh();
            }
            Err(e) => self.set_status(StatusKind::Error, e),
        }
    }

    /// Insert a starter shape into the active level. See `SculptDoc::insert_volume`.
    pub fn insert_shape_at(
        &mut self,
        shape: &str,
        center: Vec3,
        size: Option<f32>,
        rotation_deg: [f32; 3],
        mirror_x: bool,
        remesh_join: bool,
    ) {
        let Some(doc) = &mut self.doc else {
            self.set_status(StatusKind::Warn, "Create a sculpt first.");
            return;
        };
        match doc.insert_shape(shape, center, size, rotation_deg, mirror_x, remesh_join) {
            Ok(st) => {
                let msg = format!(
                    "Inserted '{}' at ({:.2}, {:.2}, {:.2}), scale {:.2}{}{}.",
                    st.source,
                    center.x,
                    center.y,
                    center.z,
                    st.scale,
                    if st.mirrored { ", mirrored X" } else { "" },
                    if st.remesh.is_some() {
                        ", join remeshed"
                    } else {
                        ""
                    }
                );
                self.set_status(StatusKind::Good, msg);
                self.retopo_result = None;
                self.request_mesh();
            }
            Err(e) => self.set_status(StatusKind::Error, e),
        }
    }

    /// Voxelize a saved OBJ mesh and insert it into the active level.
    pub fn insert_obj_at(
        &mut self,
        path: &str,
        center: Vec3,
        size: Option<f32>,
        rotation_deg: [f32; 3],
        mirror_x: bool,
        remesh_join: bool,
    ) {
        let res = match &self.doc {
            Some(d) => d.volume.res,
            None => {
                self.set_status(StatusKind::Warn, "Create a sculpt first.");
                return;
            }
        };
        let mesh = match gouge_mesh::load_obj(std::path::Path::new(path)) {
            Ok(m) => m,
            Err(e) => {
                self.set_status(StatusKind::Error, e);
                return;
            }
        };
        let src = match voxelize_mesh(&mesh.positions, &mesh.indices, res.max(32.0)) {
            Ok(v) => v,
            Err(e) => {
                self.set_status(StatusKind::Error, e);
                return;
            }
        };
        let name = std::path::Path::new(path)
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "mesh".to_owned());
        let Some(doc) = &mut self.doc else { return };
        match doc.insert_volume(
            &src,
            &name,
            center,
            size,
            rotation_deg,
            mirror_x,
            remesh_join,
        ) {
            Ok(st) => {
                let msg = format!(
                    "Inserted '{}' at ({:.2}, {:.2}, {:.2}), scale {:.2}{}{}.",
                    st.source,
                    center.x,
                    center.y,
                    center.z,
                    st.scale,
                    if st.mirrored { ", mirrored X" } else { "" },
                    if st.remesh.is_some() {
                        ", join remeshed"
                    } else {
                        ""
                    }
                );
                self.set_status(StatusKind::Good, msg);
                self.retopo_result = None;
                self.request_mesh();
            }
            Err(e) => self.set_status(StatusKind::Error, e),
        }
    }

    fn colour_ray(&self, pos: Pos2, rect: Rect) -> Option<Vec3> {
        let u = ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
        let v = ((pos.y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
        let aspect = rect.width() / rect.height().max(1.0);
        let (origin, dir) = self.camera.ray(u, v, aspect);
        self.doc
            .as_ref()
            .and_then(|d| d.volume.raycast(origin, dir, 200.0))
            .map(|(_, hit, _)| hit)
    }

    fn colour_begin(&mut self, pos: Pos2, rect: Rect) {
        match self.colour_ray(pos, rect) {
            Some(hit) => {
                self.colour_drag = Some(vec![hit]);
                self.set_status(
                    StatusKind::Info,
                    format!(
                        "Painting colour {}: drag across the surface.",
                        Self::hex(self.paint_color)
                    ),
                );
            }
            None => self.set_status(StatusKind::Warn, "No surface under the cursor."),
        }
    }

    fn colour_update(&mut self, pos: Pos2, rect: Rect) {
        if self.colour_drag.is_none() {
            return;
        }
        if let Some(hit) = self.colour_ray(pos, rect) {
            if let Some(pts) = &mut self.colour_drag {
                let last = *pts.last().unwrap();
                if (hit - last).length() > self.radius * self.spacing.max(0.1) * 0.5 {
                    pts.push(hit);
                }
            }
        }
    }

    fn colour_end(&mut self) {
        let Some(pts) = self.colour_drag.take() else {
            return;
        };
        if pts.is_empty() {
            return;
        }
        let Some(doc) = &mut self.doc else { return };
        let color = self.paint_color;
        let strength = self.strength;
        let radius = self.radius;
        match doc.paint_color(&pts, radius, color, strength) {
            Ok(st) => {
                let msg = format!(
                    "Painted colour {}: {} cells ({} blocks).",
                    Self::hex(st.color),
                    st.cells,
                    st.blocks_changed
                );
                self.set_status(StatusKind::Info, msg);
                if self.view_mode != "painted" {
                    self.view_mode = "painted".to_owned();
                }
                self.request_mesh();
            }
            Err(e) => self.set_status(StatusKind::Error, e),
        }
    }

    /// Lasso and soft selection section at the top of the Paint tab (v1.7.0).
    fn ui_lasso(&mut self, ui: &mut Ui) {
        theme::section_label(ui, "Lasso selection");
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Mode").size(12.0).color(theme::muted()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                for (m, label, key, tip) in [
                    (
                        SelectMode::Subtract,
                        "Subtract",
                        "lasso_subtract",
                        "Remove the lasso region from the selection",
                    ),
                    (
                        SelectMode::Add,
                        "Add",
                        "lasso_add",
                        "Add the lasso region to the selection",
                    ),
                    (
                        SelectMode::Replace,
                        "Replace",
                        "lasso_replace",
                        "Replace the selection with the lasso region",
                    ),
                ] {
                    let r =
                        compact_segment_button(ui, label, self.lasso_mode == m).on_hover_text(tip);
                    self.control_rects.insert(key, r.rect);
                    if r.clicked() {
                        self.lasso_mode = m;
                    }
                }
            });
        });
        ui.horizontal(|ui| {
            let mut on = self.lasso_tool;
            let r = ui
                .checkbox(&mut on, RichText::new("Lasso tool").size(12.0))
                .on_hover_text(
                    "Drag a loop in the viewport; on release the surface cells inside it are selected",
                );
            self.control_rects.insert("lasso_tool", r.rect);
            if r.changed() {
                self.set_lasso_tool(on);
            }
            ui.label(RichText::new("Feather").size(12.0).color(theme::muted()));
            let r = ui
                .add(
                    egui::DragValue::new(&mut self.lasso_feather)
                        .range(0.0..=1.0)
                        .speed(0.01)
                        .suffix(" u")
                        .fixed_decimals(2),
                )
                .on_hover_text(
                    "Soft edge ramp from the lasso boundary inward, in world units (0 = hard edge)",
                );
            self.control_rects.insert("lasso_feather", r.rect);
        });
        ui.horizontal(|ui| {
            let has = self.doc.is_some();
            for (label, key, tip) in [
                (
                    "Select all",
                    "lasso_all",
                    "Select every surface-band cell with the full weight",
                ),
                ("Clear", "lasso_clear", "Clear the lasso selection"),
                (
                    "To mask",
                    "lasso_to_mask",
                    "Copy the selection into the protection mask",
                ),
                (
                    "From mask",
                    "lasso_from_mask",
                    "Copy the protection mask into the selection",
                ),
            ] {
                let r = ui
                    .add_enabled(has, egui::Button::new(RichText::new(label).size(11.5)))
                    .on_hover_text(tip);
                self.control_rects.insert(key, r.rect);
                if r.clicked() {
                    match key {
                        "lasso_all" => {
                            self.do_select_all();
                        }
                        "lasso_clear" => {
                            self.do_clear_selection();
                        }
                        "lasso_to_mask" => {
                            self.do_selection_to_mask();
                        }
                        _ => {
                            self.do_mask_to_selection();
                        }
                    }
                }
            }
        });
        if let Some(doc) = &self.doc {
            let info = doc.selection_info();
            theme::kv_row(
                ui,
                "Selected",
                &format!(
                    "{} / {} cells  ·  {} blk",
                    info.selected_cells, info.band_cells, info.selection_blocks
                ),
            );
        }
        ui.label(
            RichText::new("The lasso loop is projected onto its fitted plane and selects the surface cells inside it. Use Select in the View row to see the weights.")
                .size(10.5)
                .color(theme::faint()),
        );
    }

    fn ui_paint(&mut self, ui: &mut Ui) {
        theme::section_label(ui, "Paint");
        ui.add_space(2.0);
        ui.label(RichText::new("View").size(12.0).color(theme::muted()));
        ui.horizontal(|ui| {
            for (mode, label) in [
                ("clay", "Clay"),
                ("painted", "Painted"),
                ("mask", "Mask"),
                ("polygroup", "Groups"),
                ("select", "Select"),
            ] {
                if compact_segment_button(ui, label, self.view_mode == mode).clicked() {
                    self.set_view_mode(mode);
                }
            }
        });
        ui.add_space(6.0);
        ui.label(RichText::new("Colour").size(12.0).color(theme::muted()));
        ui.horizontal(|ui| {
            for swatch in PAINT_PALETTE {
                let selected = self.paint_color == swatch;
                let (rect, resp) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
                ui.painter().rect_filled(
                    rect,
                    CornerRadius::same(4),
                    Color32::from_rgb(
                        (swatch[0] * 255.0).round() as u8,
                        (swatch[1] * 255.0).round() as u8,
                        (swatch[2] * 255.0).round() as u8,
                    ),
                );
                if selected || resp.hovered() {
                    ui.painter().rect_stroke(
                        rect,
                        CornerRadius::same(4),
                        Stroke::new(
                            if selected { 2.0_f32 } else { 1.0_f32 },
                            if selected {
                                theme::text()
                            } else {
                                theme::line_strong()
                            },
                        ),
                        StrokeKind::Inside,
                    );
                }
                if resp.clicked() {
                    self.paint_color = swatch;
                }
            }
        });
        ui.horizontal(|ui| {
            ui.color_edit_button_rgb(&mut self.paint_color);
            ui.label(
                RichText::new(Self::hex(self.paint_color))
                    .size(12.0)
                    .color(theme::text())
                    .family(FontFamily::Monospace),
            );
            if ui
                .small_button("Pick")
                .on_hover_text("Pick the colour under the viewport cursor")
                .clicked()
            {
                self.pick_colour_at_cursor();
            }
        });
        ui.checkbox(
            &mut self.colour_mode,
            RichText::new("Colour brush (left drag)").size(12.0),
        )
        .on_hover_text(
            "Drag on the surface to paint the current colour. Masked cells are skipped.",
        );
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if ui.small_button("Fill").clicked() {
                self.fill_colour();
            }
            if ui
                .small_button("Fill group")
                .on_hover_text("Fill the selected polygroup with the current colour")
                .clicked()
            {
                let g = self.group_id;
                self.fill_group_colour(g);
            }
            if ui.small_button("Clear paint").clicked() {
                self.clear_colour();
            }
        });
        if let Some(doc) = &self.doc {
            let info = doc.color_info();
            theme::kv_row(
                ui,
                "Painted cells",
                &format!("{} ({} blocks)", info.painted_cells, info.color_blocks),
            );
        }
        ui.label(
            RichText::new("Colour is stored per grid cell and saved in the .gouge file. OBJ and PLY export carry it; STL has no colour.")
                .size(10.5)
                .color(theme::faint()),
        );
        ui.add_space(10.0);
        ui.separator();
        ui.add_space(6.0);
        theme::section_label(ui, "Colour map");
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Resolution").size(12.0).color(theme::muted()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                for (res, label) in [(2048u32, "2048"), (1024, "1024"), (512, "512")] {
                    if segment_button(ui, label, self.color_res == res).clicked() {
                        self.color_res = res;
                    }
                }
            });
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("Folder").size(12.0).color(theme::muted()));
            ui.add(
                egui::TextEdit::singleline(&mut self.color_dir)
                    .desired_width(200.0)
                    .font(egui::TextStyle::Monospace),
            );
            if theme::icon_button(
                ui,
                "folder-open",
                "Pick the output folder for color.png",
                false,
                true,
            )
            .clicked()
            {
                if let Some(dir) = rfd::FileDialog::new()
                    .set_title("Colour map output folder")
                    .pick_folder()
                {
                    self.color_dir = dir.display().to_string();
                }
            }
        });
        let has_uv = self.has_uv();
        let can_export = self.doc.is_some() && has_uv && !self.bake_running;
        ui.horizontal(|ui| {
            if theme::action_button(ui, "download", "Export colour map", false, can_export)
                .on_hover_text("Bake the polypaint through the UV layout to color.png")
                .clicked()
            {
                let dir = self.color_dir.clone();
                let res = self.color_res;
                self.export_color_map(&dir, res);
            }
        });
        if !has_uv {
            ui.label(
                RichText::new("Unwrap first in the UV tab to bake a colour map.")
                    .size(11.0)
                    .color(theme::warning()),
            );
        } else if self.bake_running {
            let p = self.bake_progress.load(Ordering::Relaxed) as f32 / 1000.0;
            ui.add(egui::ProgressBar::new(p).desired_height(10.0));
        }
        ui.label(
            RichText::new("Writes the painted surface colour as color.png (sRGB, 8-bit) through the UV layout.")
                .size(10.5)
                .color(theme::faint()),
        );
    }

    fn ui_blockout(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            theme::section_label(ui, "Blockout");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let run = ui.button("Run blockout");
                self.control_rects.insert("blockout_run", run.rect);
                if run.clicked() {
                    self.run_blockout();
                }
            });
        });
        ui.add_space(2.0);
        ui.label(
            RichText::new(
                "Offline prompt to coarse base volume. Shape grammar; deterministic for a seed.",
            )
            .size(10.5)
            .color(theme::faint()),
        );
        ui.label(RichText::new("Prompt").size(11.0).color(theme::muted()));
        let prompt_resp = ui.add(
            egui::TextEdit::singleline(&mut self.blockout_prompt)
                .desired_width(f32::INFINITY)
                .hint_text("mushroom house"),
        );
        self.control_rects
            .insert("blockout_prompt", prompt_resp.rect);
        ui.label(
            RichText::new("Image file (optional; PNG, PGM or BMP; overrides prompt)")
                .size(11.0)
                .color(theme::muted()),
        );
        ui.add(
            egui::TextEdit::singleline(&mut self.blockout_image)
                .desired_width(f32::INFINITY)
                .hint_text("path/to/sketch.png"),
        );
        ui.horizontal(|ui| {
            ui.label(RichText::new("Seed").size(11.0).color(theme::muted()));
            ui.add(egui::DragValue::new(&mut self.blockout_seed).speed(1.0));
            ui.label(RichText::new("Res").size(11.0).color(theme::muted()));
            ui.add(
                egui::DragValue::new(&mut self.blockout_res)
                    .range(8.0..=256.0)
                    .speed(1.0)
                    .fixed_decimals(0),
            );
            ui.label(RichText::new("Smooth").size(11.0).color(theme::muted()));
            ui.add(
                egui::DragValue::new(&mut self.blockout_smooth)
                    .range(0..=4)
                    .speed(0.1),
            );
        });
        ui.horizontal(|ui| {
            ui.checkbox(
                &mut self.blockout_mirror,
                RichText::new("Mirror X").size(12.0),
            )
            .on_hover_text("Mirror the image blockout across X = 0.");
            ui.checkbox(
                &mut self.blockout_hosted,
                RichText::new("Hosted (Stability)").size(12.0),
            )
            .on_hover_text("Optional hosted provider for text prompts; needs GOUGE_STABILITY_KEY. Off = offline.");
        });
        ui.label(
            RichText::new(format!(
                "Presets: {}",
                gouge_core::PROMPT_PRESETS
                    .iter()
                    .map(|(_, p)| *p)
                    .collect::<Vec<_>>()
                    .join(", ")
            ))
            .size(10.5)
            .color(theme::faint()),
        );
        ui.label(
            RichText::new("Adds a new active subtool when a document is open (one undo step), or starts a new document.")
                .size(10.5)
                .color(theme::faint()),
        );
        if let Some(result) = &self.blockout_result {
            ui.add_space(4.0);
            ui.label(RichText::new(result).size(11.0).color(theme::text()));
        }
    }

    fn ui_insert(&mut self, ui: &mut Ui) {
        theme::section_label(ui, "Insert mesh");
        ui.add_space(2.0);
        let idx = self.insert_shape_idx.min(SHAPE_NAMES.len() - 1);
        egui::ComboBox::from_id_salt("insert_shape")
            .selected_text(capitalize(SHAPE_NAMES[idx]))
            .width(150.0)
            .show_ui(ui, |ui| {
                for (i, shape) in SHAPE_NAMES.iter().enumerate() {
                    ui.selectable_value(&mut self.insert_shape_idx, i, capitalize(shape));
                }
            });
        ui.label(
            RichText::new("Inserts at the viewport cursor, or at (0.7, 0, 0) when the cursor is off the surface.")
                .size(10.5)
                .color(theme::faint()),
        );
        ui.checkbox(
            &mut self.insert_use_size,
            RichText::new("Set size (largest side)").size(12.0),
        );
        if self.insert_use_size {
            ui.add(
                egui::DragValue::new(&mut self.insert_size)
                    .range(0.05..=2.0)
                    .speed(0.005)
                    .fixed_decimals(2)
                    .prefix("size "),
            );
        }
        let mut rot = self.insert_rot;
        ui.horizontal(|ui| {
            for i in 0..3 {
                let label = ["X", "Y", "Z"][i];
                ui.label(
                    RichText::new(format!("{label} deg"))
                        .size(11.0)
                        .color(theme::muted()),
                );
                ui.add(
                    egui::DragValue::new(&mut rot[i])
                        .range(-180.0..=180.0)
                        .speed(0.5)
                        .fixed_decimals(0),
                );
            }
        });
        self.insert_rot = rot;
        ui.checkbox(
            &mut self.insert_mirror,
            RichText::new("Mirror X").size(12.0),
        );
        ui.checkbox(
            &mut self.insert_remesh,
            RichText::new("Remesh join").size(12.0),
        )
        .on_hover_text("Resample the union at the same resolution with detail projection. Adds a second undo step and drops masks, polygroups and paint on the active level.");
        ui.add(
            egui::TextEdit::singleline(&mut self.insert_path)
                .desired_width(180.0)
                .hint_text("optional .obj path"),
        );
        let has_doc = self.doc.is_some();
        if ui
            .add_enabled(has_doc, egui::Button::new("Insert"))
            .clicked()
        {
            let center = self.cursor_world.unwrap_or(Vec3::new(0.7, 0.0, 0.0));
            let size = if self.insert_use_size {
                Some(self.insert_size)
            } else {
                None
            };
            let rot = self.insert_rot;
            let mirror = self.insert_mirror;
            let remesh = self.insert_remesh;
            let path = self.insert_path.trim().to_owned();
            if !path.is_empty() {
                self.insert_obj_at(&path, center, size, rot, mirror, remesh);
            } else {
                let shape = SHAPE_NAMES[self.insert_shape_idx.min(SHAPE_NAMES.len() - 1)];
                self.insert_shape_at(shape, center, size, rot, mirror, remesh);
            }
        }
    }

    /// Pick a falloff preset or the custom curve. A preset resets the curve points to its shape;
    /// picking Curve keeps the points from the last preset or edit.
    pub fn select_falloff(&mut self, f: Falloff) {
        if f == Falloff::Curve {
            if self.curve_points.len() < 2 {
                self.curve_points = preset_curve_points(Falloff::Smooth);
            }
        } else {
            self.curve_points = preset_curve_points(f);
        }
        self.falloff = f;
        self.curve_drag = None;
    }

    /// Falloff curve editor: a plot of the current weight curve with draggable control points.
    /// Click empty space to add a point (up to 16), drag a point to move it, double-click an
    /// interior point to remove it. Endpoints stay at x = 0 and x = 1 and move in y only.
    fn ui_curve_editor(&mut self, ui: &mut Ui) {
        let width = ui.available_width();
        let height = 78.0;
        let (rect, response) =
            ui.allocate_exact_size(Vec2::new(width, height), Sense::click_and_drag());
        self.curve_canvas_rect = Some(rect);
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, CornerRadius::same(6), theme::surface_2());
        painter.rect_stroke(
            rect,
            CornerRadius::same(6),
            Stroke::new(1.0_f32, theme::line()),
            StrokeKind::Inside,
        );
        let pad = 9.0;
        let plot = Rect::from_min_max(rect.min + Vec2::splat(pad), rect.max - Vec2::splat(pad));
        for i in 1..4 {
            let x = plot.left() + plot.width() * i as f32 / 4.0;
            painter.line_segment(
                [Pos2::new(x, plot.top()), Pos2::new(x, plot.bottom())],
                Stroke::new(1.0_f32, theme::line()),
            );
        }
        painter.line_segment(
            [
                Pos2::new(plot.left(), plot.center().y),
                Pos2::new(plot.right(), plot.center().y),
            ],
            Stroke::new(1.0_f32, theme::line()),
        );
        let to_screen = |x: f32, y: f32| {
            Pos2::new(
                plot.left() + x * plot.width(),
                plot.bottom() - y * plot.height(),
            )
        };
        let curve = self.curve();
        let n = 56usize;
        let mut pts = Vec::with_capacity(n + 1);
        for i in 0..=n {
            let t = i as f32 / n as f32;
            pts.push(to_screen(t, curve.eval(t)));
        }
        for i in 0..n {
            let x0 = pts[i].x;
            let x1 = pts[i + 1].x;
            let top = pts[i].y.min(pts[i + 1].y);
            painter.rect_filled(
                Rect::from_min_max(Pos2::new(x0, top), Pos2::new(x1 + 0.5, plot.bottom())),
                0,
                theme::alpha(theme::info(), 38),
            );
        }
        painter.add(egui::Shape::line(pts, Stroke::new(1.75_f32, theme::info())));

        let from_screen = |pos: Pos2| -> (f32, f32) {
            (
                ((pos.x - plot.left()) / plot.width()).clamp(0.0, 1.0),
                ((plot.bottom() - pos.y) / plot.height()).clamp(0.0, 1.0),
            )
        };
        let hover_pos = response.hover_pos();
        let nearest = |pos: Pos2| -> Option<usize> {
            let mut best = 14.0f32;
            let mut idx = None;
            for (i, p) in self.curve_points.iter().enumerate() {
                let d = (to_screen(p[0], p[1]) - pos).length();
                if d < best {
                    best = d;
                    idx = Some(i);
                }
            }
            idx
        };
        let hover_idx = hover_pos.and_then(nearest);
        if response.drag_started() {
            if let Some(pos) = response.interact_pointer_pos() {
                let idx = match hover_idx {
                    Some(i) => Some(i),
                    None => {
                        let (x, y) = from_screen(pos);
                        insert_curve_point(&mut self.curve_points, x, y)
                    }
                };
                self.curve_drag = idx;
            }
        }
        if response.clicked() {
            if let Some(pos) = response.interact_pointer_pos() {
                if response.double_clicked() {
                    if let Some(i) = hover_idx {
                        if i > 0 && i + 1 < self.curve_points.len() {
                            self.curve_points.remove(i);
                        }
                    }
                } else if hover_idx.is_none() {
                    let (x, y) = from_screen(pos);
                    let _ = insert_curve_point(&mut self.curve_points, x, y);
                }
            }
        }
        if response.dragged() {
            if let (Some(i), Some(pos)) = (self.curve_drag, response.interact_pointer_pos()) {
                let (x_raw, y) = from_screen(pos);
                let len = self.curve_points.len();
                if i == 0 {
                    self.curve_points[0] = [0.0, y];
                } else if i + 1 >= len {
                    self.curve_points[len - 1] = [1.0, y];
                } else {
                    let lo = self.curve_points[i - 1][0] + 0.01;
                    let hi = self.curve_points[i + 1][0] - 0.01;
                    let x = x_raw.clamp(lo.min(hi), hi.max(lo)).clamp(0.01, 0.99);
                    self.curve_points[i] = [x, y];
                }
            }
        }
        if response.drag_stopped() {
            self.curve_drag = None;
        }
        for (i, p) in self.curve_points.iter().enumerate() {
            let sp = to_screen(p[0], p[1]);
            let hot = self.curve_drag == Some(i) || hover_idx == Some(i);
            let r = if hot { 5.0 } else { 4.0 };
            painter.circle_filled(
                sp,
                r,
                if self.curve_drag == Some(i) {
                    theme::text()
                } else {
                    theme::info()
                },
            );
            painter.circle_stroke(sp, r, Stroke::new(1.5_f32, theme::surface_2()));
        }
        if response.hovered() && hover_idx.is_some() || response.dragged() {
            ui.ctx().set_cursor_icon(if response.dragged() {
                CursorIcon::Grabbing
            } else {
                CursorIcon::Grab
            });
        }
        ui.label(
            RichText::new(format!(
                "{} points · drag points to shape the weight.\nClick empty space to add a point; double-click one to remove.",
                self.curve_points.len()
            ))
            .size(10.5)
            .color(theme::faint()),
        );
    }

    /// Bake maps panel in the Export tab: resolution, view, maps, output folder, progress and
    /// the files from the last bake.
    /// Bake panel entry: mode row (field resample or cage high-to-low) and the active mode.
    fn ui_bake(&mut self, ui: &mut Ui) {
        theme::section_label(ui, "Bake maps");
        ui.horizontal(|ui| {
            ui.label(RichText::new("Mode").size(12.0).color(theme::muted()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let r = compact_segment_button(ui, "Cage high-to-low", self.bake_mode == BakeMode::Cage)
                    .on_hover_text(
                        "Cast from a cage around the low mesh (active level) inward to the high multires level and bake normal, AO and curvature into the low mesh's UV layout",
                    );
                self.control_rects.insert("bake_mode_cage", r.rect);
                if r.clicked() {
                    self.bake_mode = BakeMode::Cage;
                }
                let r = compact_segment_button(ui, "Field resample", self.bake_mode == BakeMode::Field)
                    .on_hover_text(
                        "Bake the active level's field through the UV layout (or one orthographic world view); the existing v1.3-v1.6 bake",
                    );
                self.control_rects.insert("bake_mode_field", r.rect);
                if r.clicked() {
                    self.bake_mode = BakeMode::Field;
                }
            });
        });
        ui.add_space(1.0);
        if self.bake_mode == BakeMode::Cage {
            self.ui_bake_cage(ui);
        } else {
            self.ui_bake_field(ui);
        }
    }

    /// Cone AO controls shared by the UV and cage bake panels: cone toggle, sample preset
    /// (Default 32 / Quality 64 / High 128), half-angle, denoise passes and the denoise filter
    /// (Blur or Bilateral, v1.9.0).
    fn ui_cone_ao(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let r = ui
                .checkbox(&mut self.ao_cone, RichText::new("Cone AO").size(12.0).color(theme::text()))
                .on_hover_text(
                    "Multi-ray cone-traced ambient occlusion from each texel around its normal, with a denoise pass (AO map only)",
                );
            self.control_rects.insert("ao_cone_toggle", r.rect);
            ui.label(RichText::new("Samples").size(12.0).color(theme::muted()));
            for (preset, key) in [
                (AoQualityPreset::Default, "ao_preset_32"),
                (AoQualityPreset::Quality, "ao_preset_64"),
                (AoQualityPreset::High, "ao_preset_128"),
            ] {
                let selected = self.ao_samples == preset.samples();
                let r = ui
                    .add_enabled_ui(self.ao_cone, |ui| {
                        compact_segment_button(ui, &preset.samples().to_string(), selected)
                    })
                    .inner
                    .on_hover_text(format!(
                        "{}: {} cone AO rays per texel{}",
                        preset.label(),
                        preset.samples(),
                        if preset == AoQualityPreset::Default {
                            " (default: the measured AO mean gain of 64 over 32 was small, 157.00 -> 158.00, so the cost is not worth the default)"
                        } else {
                            "; quality preset"
                        }
                    ));
                self.control_rects.insert(key, r.rect);
                if selected {
                    self.control_rects.insert("ao_samples", r.rect);
                }
                if r.clicked() {
                    self.ao_samples = preset.samples();
                }
            }
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("Cone").size(12.0).color(theme::muted()));
            let r = ui
                .add_enabled(
                    self.ao_cone,
                    egui::DragValue::new(&mut self.ao_cone_deg)
                        .range(0.0..=90.0)
                        .speed(1.0)
                        .suffix(" deg")
                        .max_decimals(0),
                )
                .on_hover_text(
                    "Half-angle of the AO cone around the surface normal (0 to 90 degrees; 60 is the default)",
                );
            self.control_rects.insert("ao_cone_deg", r.rect);
            ui.label(RichText::new("Denoise").size(12.0).color(theme::muted()));
            let r = ui
                .add_enabled(
                    self.ao_cone,
                    egui::DragValue::new(&mut self.ao_denoise)
                        .range(0..=4)
                        .speed(0.25)
                        .suffix(" p")
                        .max_decimals(0),
                )
                .on_hover_text("Denoise passes over the cone AO map (0 to 4; 1 is the default)");
            self.control_rects.insert("ao_denoise", r.rect);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let r = ui
                    .add_enabled_ui(self.ao_cone, |ui| {
                        compact_segment_button(
                            ui,
                            "Bilateral",
                            self.ao_denoise_mode == AoDenoiseMode::Bilateral,
                        )
                    })
                    .inner
                    .on_hover_text(
                        "Bilateral: 5 x 5 range-weighted filter (spatial sigma 1.5 px, range sigma 0.08) that keeps AO edges crisp (default)",
                    );
                self.control_rects.insert("ao_denoise_bilateral", r.rect);
                if r.clicked() {
                    self.ao_denoise_mode = AoDenoiseMode::Bilateral;
                }
                let r = ui
                    .add_enabled_ui(self.ao_cone, |ui| {
                        compact_segment_button(
                            ui,
                            "Blur",
                            self.ao_denoise_mode == AoDenoiseMode::Blur,
                        )
                    })
                    .inner
                    .on_hover_text(
                        "Blur: the v1.8.0 3 x 3 weighted average over covered neighbours (centre 4, edges 2, corners 1)",
                    );
                self.control_rects.insert("ao_denoise_blur", r.rect);
                if r.clicked() {
                    self.ao_denoise_mode = AoDenoiseMode::Blur;
                }
            });
        });
    }

    /// Cage high-to-low bake controls: projection mode, envelope, margin, high source, maps,
    /// resolution and preview.
    fn ui_bake_cage(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Projection").size(12.0).color(theme::muted()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let r = compact_segment_button(ui, "Offset shell", self.cage_mode == CageMode::Offset)
                    .on_hover_text(
                        "Offset-shell cage: the low mesh is pushed out by envelope + fallback margin and, where painted, the per-vertex margin (outer) and pulled in to margin - envelope (inner); rays inside a cone project each low point along its normal through the high surface",
                    );
                self.control_rects.insert("cage_mode_offset", r.rect);
                if r.clicked() {
                    self.cage_mode = CageMode::Offset;
                    self.cage_mesh_push = false;
                    self.viewport_dirty = true;
                }
                let r = compact_segment_button(ui, "Cage mesh", self.cage_mode == CageMode::Mesh)
                    .on_hover_text(
                        "Cage mesh: rays start at the interpolated position of the editable cage mesh, which is initialised from the auto offset shell and can be pushed, smoothed, inflated, deflated or reset; the high hit nearest to the low point wins",
                    );
                self.control_rects.insert("cage_mode_mesh", r.rect);
                if r.clicked() {
                    self.cage_mode = CageMode::Mesh;
                    if self.doc.is_some() {
                        self.ensure_cage_mesh();
                    }
                    self.viewport_dirty = true;
                }
                let r = compact_segment_button(ui, "Cage ray", self.cage_mode == CageMode::Ray)
                    .on_hover_text(
                        "Cage ray: one inward ray per texel from low point + normal * envelope (the v1.7.0 cage, unchanged)",
                    );
                self.control_rects.insert("cage_mode_ray", r.rect);
                if r.clicked() {
                    self.cage_mode = CageMode::Ray;
                    self.cage_mesh_push = false;
                    self.viewport_dirty = true;
                }
            });
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("Envelope").size(12.0).color(theme::muted()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let r = ui
                    .add(
                        egui::DragValue::new(&mut self.cage_envelope)
                            .range(0.0..=2.0)
                            .speed(0.01)
                            .suffix(" units")
                            .fixed_decimals(2),
                    )
                    .on_hover_text(
                        "Cage envelope in world units: rays start at low point + normal * envelope and march inward to the high surface",
                    );
                self.control_rects.insert("cage_envelope", r.rect);
                if r.changed() {
                    self.viewport_dirty = true;
                }
            });
        });
        let (painted_count, margin_verts) = self
            .doc
            .as_ref()
            .map(|d| {
                let info = d.bake_margin_info(self.bake_margin);
                (info.painted, info.vertices)
            })
            .unwrap_or((0, 0));
        ui.horizontal(|ui| {
            ui.label(RichText::new("Margin").size(12.0).color(theme::muted()));
            let r = ui
                .add(
                    egui::DragValue::new(&mut self.bake_margin)
                        .range(-0.5..=0.5)
                        .speed(0.01)
                        .fixed_decimals(2),
                )
                .on_hover_text(
                    "Fallback per-vertex bake margin in world units (-0.5 to 0.5) for unpainted vertices and the auto cage: the outer shell sits at envelope + margin, the inner bound at margin - envelope; painted vertex margins override it per vertex",
                );
            self.control_rects.insert("cage_margin", r.rect);
            let r = ui
                .label(
                    RichText::new(if margin_verts > 0 {
                        format!("{painted_count}/{margin_verts} painted")
                    } else {
                        "no paint".to_owned()
                    })
                    .size(10.5)
                    .color(theme::faint()),
                )
                .on_hover_text(
                    "Painted per-vertex bake margins of the active subtool; unpainted vertices use the fallback margin",
                );
            self.control_rects.insert("margin_painted", r.rect);
            let r = ui
                .add_enabled(
                    painted_count > 0,
                    egui::Button::new(RichText::new("Clear").size(11.0)),
                )
                .on_hover_text("Erase every painted bake margin of the active subtool (undoable)");
            self.control_rects.insert("margin_clear", r.rect);
            if r.clicked() {
                self.do_clear_bake_margins();
            }
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("Brush").size(12.0).color(theme::muted()));
            let r = compact_segment_button(ui, "Paint", self.margin_tool == MarginTool::Paint)
                .on_hover_text(
                    "Paint margin brush: turn on, then drag across the surface in the viewport to paint the per-vertex bake margin (one undo step per stroke)",
                );
            self.control_rects.insert("margin_brush_paint", r.rect);
            if r.clicked() {
                let tool = if self.margin_tool == MarginTool::Paint {
                    "none"
                } else {
                    "paint"
                };
                let _ = self.set_margin_brush(tool, self.margin_value, self.margin_radius);
            }
            let r = compact_segment_button(ui, "Erase", self.margin_tool == MarginTool::Erase)
                .on_hover_text(
                    "Erase margin brush: turn on, then drag across the surface in the viewport to erase painted margins back to the fallback margin",
                );
            self.control_rects.insert("margin_brush_erase", r.rect);
            if r.clicked() {
                let tool = if self.margin_tool == MarginTool::Erase {
                    "none"
                } else {
                    "erase"
                };
                let _ = self.set_margin_brush(tool, self.margin_value, self.margin_radius);
            }
            let r = ui
                .add(
                    egui::DragValue::new(&mut self.margin_value)
                        .range(-0.5..=0.5)
                        .speed(0.01)
                        .prefix("v ")
                        .fixed_decimals(2),
                )
                .on_hover_text("Painted bake margin value in world units (-0.5 to 0.5)");
            self.control_rects.insert("margin_value", r.rect);
            let r = ui
                .add(
                    egui::DragValue::new(&mut self.margin_radius)
                        .range(0.01..=1.0)
                        .speed(0.01)
                        .prefix("r ")
                        .fixed_decimals(2),
                )
                .on_hover_text("Margin brush radius in world units (0.01 to 1)");
            self.control_rects.insert("margin_radius", r.rect);
        });
        if self.cage_mode == CageMode::Mesh {
            let cage_on = self.doc.as_ref().is_some_and(|d| !d.cage_mesh().is_empty());
            let cage_verts = self.doc.as_ref().map(|d| d.cage_mesh().len()).unwrap_or(0);
            ui.horizontal(|ui| {
                let r = compact_segment_button(ui, "Push", self.cage_mesh_push)
                    .on_hover_text(
                        "Push cage brush: turn on, then drag across the surface to push the cage mesh along the low normals by the delta inside the brush radius (one undo step per stroke)",
                    );
                self.control_rects.insert("cage_push_toggle", r.rect);
                if r.clicked() {
                    self.set_cage_push(!self.cage_mesh_push);
                }
                let r = compact_segment_button(ui, "Smooth", false)
                    .on_hover_text(
                        "Laplacian smooth the cage mesh over the low mesh adjacency (8 passes, factor 0.5; undoable)",
                    );
                self.control_rects.insert("cage_smooth", r.rect);
                if r.clicked() {
                    self.do_cage_op("smooth");
                }
                let r = compact_segment_button(ui, "Inflate", false)
                    .on_hover_text("Inflate the cage mesh along the low normals by the delta (undoable)");
                self.control_rects.insert("cage_inflate", r.rect);
                if r.clicked() {
                    self.do_cage_op("inflate");
                }
                let r = compact_segment_button(ui, "Deflate", false)
                    .on_hover_text("Deflate the cage mesh along the low normals by the delta (undoable)");
                self.control_rects.insert("cage_deflate", r.rect);
                if r.clicked() {
                    self.do_cage_op("deflate");
                }
                let r = compact_segment_button(ui, "Reset", false)
                    .on_hover_text("Reset the cage mesh to the auto offset shell (undoable)");
                self.control_rects.insert("cage_reset", r.rect);
                if r.clicked() {
                    self.do_cage_op("reset");
                }
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new("Delta").size(12.0).color(theme::muted()));
                let r = ui
                    .add(
                        egui::DragValue::new(&mut self.cage_delta)
                            .range(0.001..=0.5)
                            .speed(0.002)
                            .fixed_decimals(3),
                    )
                    .on_hover_text(
                        "Distance in world units pushed per cage stroke and per Inflate or Deflate click (0.001 to 0.5)",
                    );
                self.control_rects.insert("cage_delta", r.rect);
                let r = ui.label(
                    RichText::new(if cage_on {
                        format!("Cage mesh: edited ({cage_verts} verts)")
                    } else {
                        "Cage mesh: auto offset shell".to_owned()
                    })
                    .size(10.5)
                    .color(if cage_on {
                        theme::success()
                    } else {
                        theme::faint()
                    }),
                );
                self.control_rects.insert("cage_status", r.rect);
            });
        }
        if self.cage_mode != CageMode::Ray {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Rays").size(12.0).color(theme::muted()));
                let r = ui
                    .add(
                        egui::DragValue::new(&mut self.cage_rays)
                            .range(1..=9)
                            .speed(1)
                            .max_decimals(0),
                    )
                    .on_hover_text("Rays per texel inside the cone of the offset shell (1 to 9)");
                self.control_rects.insert("cage_rays", r.rect);
                ui.label(RichText::new("Cone").size(12.0).color(theme::muted()));
                let r = ui
                    .add(
                        egui::DragValue::new(&mut self.cage_cone)
                            .range(0.0..=60.0)
                            .speed(1.0)
                            .suffix(" deg")
                            .max_decimals(0),
                    )
                    .on_hover_text(
                        "Half-angle of the ray cone around the low point normal (0 to 60 degrees)",
                    );
                self.control_rects.insert("cage_cone", r.rect);
            });
        }
        self.ui_cone_ao(ui);
        let (top_level, top_res) = self
            .doc
            .as_ref()
            .map(|d| {
                let top = d.level_count().saturating_sub(1);
                (top, d.levels().get(top).map(|v| v.res).unwrap_or(0.0))
            })
            .unwrap_or((0, 0.0));
        let has_high = self
            .doc
            .as_ref()
            .is_some_and(|d| d.level_count() > d.active_level() + 1);
        if has_high {
            theme::kv_row(
                ui,
                "High source",
                &format!("Level {top_level}  ·  {top_res:.0} v/unit"),
            );
        } else {
            ui.label(
                RichText::new(
                    "Needs a higher multires level: Subdivide in Sculpt, then step down to a lower Level.",
                )
                .size(11.0)
                .color(theme::warning()),
            );
        }
        ui.horizontal(|ui| {
            ui.label(RichText::new("Format").size(12.0).color(theme::muted()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                for (fmt, label, key) in [
                    (BakeFormat::Exr32, "EXR 32", "bake_fmt_exr32"),
                    (BakeFormat::Exr, "EXR 16", "bake_fmt_exr"),
                    (BakeFormat::Png16, "PNG 16", "bake_fmt_png16"),
                    (BakeFormat::Png8, "PNG 8", "bake_fmt_png8"),
                ] {
                    let r = compact_segment_button(ui, label, self.bake_format == fmt)
                        .on_hover_text(match fmt {
                            BakeFormat::Exr32 => {
                                "32-bit float OpenEXR (unclamped AO and curvature)"
                            }
                            BakeFormat::Exr => "16-bit half-float OpenEXR",
                            BakeFormat::Png16 => "16-bit greyscale PNG",
                            BakeFormat::Png8 => "8-bit PNG",
                        });
                    self.control_rects.insert(key, r.rect);
                    if r.clicked() {
                        self.bake_format = fmt;
                    }
                }
            });
        });
        self.ui_exr_row(ui);
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.cage_normal, RichText::new("Normal").size(12.0))
                .on_hover_text(
                    "High normal in the low mesh's smoothed vertex tangent frame (tangent space)",
                );
            ui.checkbox(&mut self.cage_ao, RichText::new("AO").size(12.0))
                .on_hover_text("Ambient occlusion measured on the high field at the ray hit");
            ui.checkbox(
                &mut self.cage_curvature,
                RichText::new("Curvature").size(12.0),
            )
            .on_hover_text("Mean curvature measured on the high field at the ray hit (0.5 = flat)");
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("Resolution").size(12.0).color(theme::muted()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                for (res, label) in [(1024u32, "1024"), (512, "512")] {
                    if segment_button(ui, label, self.bake_res == res).clicked() {
                        self.bake_res = res;
                    }
                }
                ui.add(
                    egui::DragValue::new(&mut self.bake_res)
                        .range(16..=4096)
                        .speed(16)
                        .max_decimals(0),
                )
                .on_hover_text("Output size in pixels per side (16 to 4096)");
            });
        });
        self.ui_tile_res_row(ui);
        ui.horizontal(|ui| {
            let r = ui
                .checkbox(&mut self.bake_select_only, RichText::new("Selected only").size(12.0))
                .on_hover_text(
                    "Bake AO and curvature only inside the lasso selection (soft weights blend toward open AO and flat curvature)",
                );
            self.control_rects.insert("bake_select", r.rect);
            let r = ui
                .checkbox(&mut self.cage_preview, RichText::new("Cage preview").size(12.0))
                .on_hover_text("Draw the cage wireframe (low mesh pushed out by the envelope) in the viewport");
            self.control_rects.insert("cage_preview", r.rect);
            if r.changed() {
                self.viewport_dirty = true;
            }
        });
        ui.horizontal(|ui| {
            let r = ui
                .checkbox(
                    &mut self.bake_material_on,
                    RichText::new("Material names").size(12.0).color(theme::text()),
                )
                .on_hover_text(
                    "Per-material output names: normal_<material>_<tile>.png (single-tile layouts use normal_<material>_1001.png); off keeps normal_1001.png style names",
                );
            self.control_rects.insert("bake_material_on", r.rect);
            let r = ui
                .add_enabled(
                    self.bake_material_on,
                    egui::TextEdit::singleline(&mut self.bake_material_name)
                        .desired_width(110.0)
                        .font(egui::TextStyle::Monospace),
                )
                .on_hover_text(
                    "Material name for the baked file names: lower-case, spaces become _ (for example Skin -> normal_skin_1001.png)",
                );
            self.control_rects.insert("bake_material_name", r.rect);
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("Folder").size(12.0).color(theme::muted()));
            ui.add(
                egui::TextEdit::singleline(&mut self.bake_dir)
                    .desired_width(160.0)
                    .font(egui::TextStyle::Monospace),
            );
            if theme::icon_button(
                ui,
                "folder-open",
                "Pick the output folder for the baked maps",
                false,
                true,
            )
            .clicked()
            {
                if let Some(dir) = rfd::FileDialog::new()
                    .set_title("Bake output folder")
                    .pick_folder()
                {
                    self.bake_dir = dir.display().to_string();
                }
            }
        });
        ui.add_space(2.0);
        let any_map = self.cage_normal || self.cage_ao || self.cage_curvature;
        let has_uv = self.has_uv();
        if !has_uv {
            ui.label(
                RichText::new("No UV layout yet. Run Unwrap in the UV tab first (the cage bake writes into the active UV set).")
                    .size(11.0)
                    .color(theme::warning()),
            );
        }
        let can_bake = self.doc.is_some() && !self.bake_running && any_map && has_high && has_uv;
        self.bake_action_row(ui, can_bake);
        self.bake_result_rows(ui);
        let cage_help = "Cage high-to-low: normal, AO and curvature are transferred from the top multires level down to the active level's mesh and active UV set. Cage ray marches one ray inward from low point + normal * envelope; Offset shell and Cage mesh cast inside a cone from the offset shell or the edited cage mesh, with the fallback and painted per-vertex bake margins. AO denoise: Blur or edge-preserving Bilateral; EXR 32: none, ZIP or ZIPS with optional tiles. Default AO is 32 samples (measured gain of 64 over 32 was small).";
        ui.add(
            egui::Label::new(RichText::new(cage_help).size(11.0).color(theme::faint())).truncate(),
        )
        .on_hover_text(cage_help);
    }

    /// Shared Bake button, progress, status and file list for both bake modes.
    fn bake_action_row(&mut self, ui: &mut Ui, can_bake: bool) {
        ui.horizontal(|ui| {
            let bake_button = theme::action_button(ui, "download", "Bake maps", true, can_bake);
            self.bake_button_rect = Some(bake_button.rect);
            self.control_rects.insert("bake_run", bake_button.rect);
            if bake_button.clicked() {
                self.do_bake();
            }
            if self.bake_running {
                let p = self.bake_progress.load(Ordering::Relaxed) as f32 / 1000.0;
                ui.label(
                    RichText::new(format!("{:.0}%", p * 100.0))
                        .size(12.0)
                        .color(theme::text())
                        .family(FontFamily::Monospace),
                );
            }
        });
        if self.bake_running {
            let p = self.bake_progress.load(Ordering::Relaxed) as f32 / 1000.0;
            ui.add(egui::ProgressBar::new(p).desired_height(12.0));
            ui.label(
                RichText::new(&self.bake_status)
                    .size(11.0)
                    .color(theme::muted()),
            );
        } else if !self.bake_status.is_empty() {
            let color = match self.bake_status_kind {
                StatusKind::Good => theme::success(),
                StatusKind::Warn | StatusKind::Error => theme::danger(),
                StatusKind::Info => theme::muted(),
            };
            ui.add(
                egui::Label::new(RichText::new(&self.bake_status).size(11.0).color(color)).wrap(),
            );
        }
    }

    fn bake_result_rows(&mut self, ui: &mut Ui) {
        if let Some(ms) = self.bake_last_ms {
            theme::kv_row(ui, "Last bake", &format!("{ms:.0} ms"));
            for (i, (name, bytes)) in self.bake_files.iter().enumerate() {
                let value = match self.bake_coverage.get(i) {
                    Some((_map, tile, cov)) => {
                        if *tile == 0 {
                            format!("{bytes} B · {:.1}%", cov * 100.0)
                        } else {
                            format!(
                                "{bytes} B · {:.1}% · UDIM {}",
                                cov * 100.0,
                                udim_label(*tile)
                            )
                        }
                    }
                    None => format!("{bytes} B"),
                };
                theme::kv_row(ui, name, &value);
            }
        }
        if let Some(m) = &self.bake_mirror {
            if m.enabled {
                let r = ui
                    .scope(|ui| {
                        theme::kv_row(
                            ui,
                            "Mirror",
                            &format!(
                                "{} pair · {} tris · {} tex",
                                m.pairs, m.reused_triangles, m.reused_texels
                            ),
                        );
                    })
                    .response
                    .on_hover_text(format!(
                        "Mirrored-island bake reuse: {} pair(s), reused islands {:?}, {} triangles, {} texels copied from the source islands.\n{}",
                        m.pairs,
                        m.reused_islands,
                        m.reused_triangles,
                        m.reused_texels,
                        if m.pair_info.is_empty() {
                            "no mirrored island pairs in this layout".to_owned()
                        } else {
                            m.pair_info.join("\n")
                        }
                    ));
                self.control_rects.insert("bake_mirror_report", r.rect);
            }
        }
    }

    /// Turntable export row in the Export tab: frames, axis, resolution and export.
    fn ui_turntable(&mut self, ui: &mut Ui) {
        theme::section_label(ui, "Turntable");
        ui.horizontal(|ui| {
            ui.label(RichText::new("Frames").size(12.0).color(theme::muted()));
            let r = ui
                .add(
                    egui::DragValue::new(&mut self.turntable_frames)
                        .range(4..=120)
                        .speed(1)
                        .max_decimals(0),
                )
                .on_hover_text("Number of turntable frames (4 to 120); the GIF loops at 25 fps");
            self.control_rects.insert("turntable_frames", r.rect);
            ui.label(RichText::new("Axis").size(12.0).color(theme::muted()));
            for axis in ["x", "y", "z"] {
                let r =
                    compact_segment_button(ui, &axis.to_uppercase(), self.turntable_axis == axis)
                        .on_hover_text(match axis {
                            "x" => "Rotate around the X axis",
                            "y" => "Rotate around the Y axis (vertical turntable)",
                            _ => "Rotate around the Z axis",
                        });
                let key = match axis {
                    "x" => "tt_axis_x",
                    "y" => "tt_axis_y",
                    _ => "tt_axis_z",
                };
                self.control_rects.insert(key, r.rect);
                if r.clicked() {
                    self.turntable_axis = axis.to_owned();
                }
            }
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("Path").size(12.0).color(theme::muted()));
            for (path, label, key, tip) in [
                (
                    "spin",
                    "Spin",
                    "tt_path_spin",
                    "Fixed spin: the mesh rotates around the chosen axis at a fixed elevation",
                ),
                (
                    "orbit",
                    "Orbit",
                    "tt_path_orbit",
                    "Camera orbit: the camera moves around the mesh from angle 0 to the end angle at the chosen elevation and radius",
                ),
            ] {
                let r = compact_segment_button(ui, label, self.turntable_path == path)
                    .on_hover_text(tip);
                self.control_rects.insert(key, r.rect);
                if r.clicked() {
                    self.turntable_path = path.to_owned();
                }
            }
            ui.label(RichText::new("GIF").size(12.0).color(theme::muted()));
            for (pal, label, key, tip) in [
                (
                    "global",
                    "Global",
                    "tt_palette_global",
                    "One GIF palette shared by every frame (smaller file)",
                ),
                (
                    "frame",
                    "Frame",
                    "tt_palette_frame",
                    "Per-frame GIF palette: each frame gets its own 256-colour palette (finer colour on moving highlights)",
                ),
            ] {
                let r = compact_segment_button(ui, label, self.turntable_palette == pal)
                    .on_hover_text(tip);
                self.control_rects.insert(key, r.rect);
                if r.clicked() {
                    self.turntable_palette = pal.to_owned();
                }
            }
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("WebP").size(12.0).color(theme::muted()));
            let r = ui
                .checkbox(
                    &mut self.tt_webp_lossy,
                    RichText::new("Lossy").size(12.0).color(theme::text()),
                )
                .on_hover_text(
                    "Also write turntable_lossy.webp: an animated VP8 lossy WebP next to the lossless turntable.webp (lossless stays the default)",
                );
            self.control_rects.insert("tt_webp_lossy", r.rect);
            ui.spacing_mut().slider_width = 62.0;
            let r = ui
                .add(
                    egui::Slider::new(
                        &mut self.tt_webp_quality,
                        WEBP_QUALITY_MIN..=WEBP_QUALITY_MAX,
                    )
                    .show_value(true),
                )
                .on_hover_text(
                    "Lossy VP8 quality from 50 to 95: higher keeps more detail and makes a larger file",
                );
            self.control_rects.insert("tt_webp_quality", r.rect);
        });
        if self.turntable_path == "orbit" {
            ui.horizontal(|ui| {
                ui.label(RichText::new("End").size(12.0).color(theme::muted()));
                let r = ui
                    .add(
                        egui::DragValue::new(&mut self.turntable_end)
                            .range(-720.0..=720.0)
                            .speed(1.0)
                            .suffix(" deg")
                            .max_decimals(0),
                    )
                    .on_hover_text(
                        "Orbit end azimuth in degrees: the camera sweeps from 0 to this angle over the frames, inclusive",
                    );
                self.control_rects.insert("tt_end", r.rect);
                ui.label(RichText::new("Elev").size(12.0).color(theme::muted()));
                let r = ui
                    .add(
                        egui::DragValue::new(&mut self.turntable_elevation)
                            .range(-89.0..=89.0)
                            .speed(0.5)
                            .suffix(" deg")
                            .max_decimals(0),
                    )
                    .on_hover_text("Orbit camera elevation above the horizon in degrees (-89 to 89)");
                self.control_rects.insert("tt_elevation", r.rect);
                ui.label(RichText::new("Rad").size(12.0).color(theme::muted()));
                let r = ui
                    .add(
                        egui::DragValue::new(&mut self.turntable_radius)
                            .range(0.0..=100.0)
                            .speed(0.05)
                            .max_decimals(2),
                    )
                    .on_hover_text(
                        "Orbit camera distance in world units (0 = fitted to the sculpt)",
                    );
                self.control_rects.insert("tt_radius", r.rect);
            });
        }
        ui.horizontal(|ui| {
            ui.label(RichText::new("Res").size(12.0).color(theme::muted()));
            for res in [512u32, 1024] {
                let r = compact_segment_button(ui, &res.to_string(), self.turntable_res == res)
                    .on_hover_text("Square frame size in pixels (PNG frames and GIF)");
                self.control_rects.insert(
                    if res == 512 {
                        "tt_res_512"
                    } else {
                        "tt_res_1024"
                    },
                    r.rect,
                );
                if r.clicked() {
                    self.turntable_res = res;
                }
            }
            ui.add_space(2.0);
            for (preset, label, key, tip) in [
                (
                    WebpPreset::Small,
                    "Small",
                    "tt_webp_small",
                    "Lossy WebP preset for the Lossy toggle: Small = quality 50 (smallest lossy file)",
                ),
                (
                    WebpPreset::Web,
                    "Web",
                    "tt_webp_web",
                    "Lossy WebP preset for the Lossy toggle: Web = quality 75 (balanced)",
                ),
                (
                    WebpPreset::Quality,
                    "Quality",
                    "tt_webp_quality_preset",
                    "Lossy WebP preset for the Lossy toggle: Quality = quality 90 (closest to lossless, largest lossy file)",
                ),
            ] {
                let selected = self.tt_webp_quality == preset.quality();
                let r = compact_segment_button(ui, label, selected).on_hover_text(tip);
                self.control_rects.insert(key, r.rect);
                if r.clicked() {
                    self.tt_webp_quality = preset.quality();
                }
            }
        });
        ui.horizontal(|ui| {
            let can = self.doc.is_some() && !self.turntable_running;
            let r = theme::action_button(ui, "download", "Export turntable", false, can)
                .on_hover_text(
                    "Render the active level to <bake folder>/turntable: turntable_000.png..., turntable.gif and turntable.webp",
                );
            self.control_rects.insert("turntable_export", r.rect);
            if r.clicked() {
                self.do_turntable();
            }
            if self.turntable_running {
                ui.add(egui::Spinner::new());
            }
        });
        if !self.turntable_status.is_empty() {
            let color = match self.turntable_status_kind {
                StatusKind::Good => theme::success(),
                StatusKind::Warn | StatusKind::Error => theme::danger(),
                StatusKind::Info => theme::muted(),
            };
            ui.add(
                egui::Label::new(
                    RichText::new(&self.turntable_status)
                        .size(11.0)
                        .color(color),
                )
                .wrap(),
            );
        }
        if !self.turntable_files.is_empty() {
            let pngs = self
                .turntable_files
                .iter()
                .filter(|(n, _)| n.ends_with(".png"))
                .count();
            let gif = self
                .turntable_files
                .iter()
                .find(|(n, _)| n.ends_with(".gif"))
                .map(|(_, b)| *b)
                .unwrap_or(0);
            let webp = self
                .turntable_files
                .iter()
                .find(|(n, _)| n.ends_with(".webp"))
                .map(|(_, b)| *b)
                .unwrap_or(0);
            let r = ui
                .scope(|ui| {
                    theme::kv_row(
                        ui,
                        "Files",
                        &format!(
                            "{pngs} PNG · GIF {:.1} KB · WebP {:.1} KB",
                            gif as f64 / 1024.0,
                            webp as f64 / 1024.0
                        ),
                    );
                })
                .response;
            self.control_rects.insert("tt_files", r.rect);
        }
        if let Some(rep) = self.turntable_webp {
            let gif = rep.gif.max(1) as f64;
            let r = ui
                .scope(|ui| {
                    theme::kv_row(ui, "GIF", &format!("{:.1} KB", rep.gif as f64 / 1024.0));
                })
                .response;
            self.control_rects.insert("tt_report_gif", r.rect);
            let r = ui
                .scope(|ui| {
                    theme::kv_row(
                        ui,
                        "Lossless",
                        &format!(
                            "{:.1} KB · {:.2}x GIF",
                            rep.lossless as f64 / 1024.0,
                            rep.lossless as f64 / gif
                        ),
                    );
                })
                .response
                .on_hover_text("Animated lossless WebP (turntable.webp): the default WebP export");
            self.control_rects.insert("tt_report_lossless", r.rect);
            let r = ui
                .scope(|ui| {
                    theme::kv_row(
                        ui,
                        "Lossy",
                        &format!(
                            "50 {:.1} · 75 {:.1} · 90 {:.1} KB",
                            rep.lossy_small as f64 / 1024.0,
                            rep.lossy_web as f64 / 1024.0,
                            rep.lossy_quality as f64 / 1024.0
                        ),
                    );
                })
                .response
                .on_hover_text(
                    "Animated lossy VP8 WebP bytes at quality 50 (Small), 75 (Web) and 90 (Quality), encoded from the same rendered frames",
                );
            self.control_rects.insert("tt_report_lossy", r.rect);
            let r = ui
                .scope(|ui| {
                    theme::kv_row(
                        ui,
                        "vs GIF",
                        &format!(
                            "50 {:.2}x · 75 {:.2}x · 90 {:.2}x",
                            rep.lossy_small as f64 / gif,
                            rep.lossy_web as f64 / gif,
                            rep.lossy_quality as f64 / gif
                        ),
                    );
                })
                .response
                .on_hover_text(
                    "Lossy WebP size divided by the GIF size at each preset (below 1.00x = smaller than GIF)",
                );
            self.control_rects.insert("tt_report_ratio", r.rect);
        }
    }

    /// EXR writer row (format EXR 32 only): compression None / ZIP / ZIPS and an optional
    /// square tile edge (0 = scanline blocks).
    fn ui_exr_row(&mut self, ui: &mut Ui) {
        if self.bake_format != BakeFormat::Exr32 {
            return;
        }
        ui.horizontal(|ui| {
            ui.label(RichText::new("EXR").size(12.0).color(theme::muted()));
            for (c, label, key, tip) in [
                (
                    ExrCompression::None,
                    "None",
                    "exr_none",
                    "Uncompressed 32-bit float EXR (scanline or tiled blocks)",
                ),
                (
                    ExrCompression::Zip,
                    "ZIP",
                    "exr_zip",
                    "ZIP compression: zlib over 16-scanline blocks (or one whole tile); a real compressed EXR that Blender and Nuke open",
                ),
                (
                    ExrCompression::Zips,
                    "ZIPS",
                    "exr_zips",
                    "ZIPS compression: zlib over each single scanline (or one whole tile)",
                ),
            ] {
                let r = compact_segment_button(ui, label, self.exr_compression == c)
                    .on_hover_text(tip);
                self.control_rects.insert(key, r.rect);
                if r.clicked() {
                    self.exr_compression = c;
                }
            }
            let mut tiles = self.exr_tiles.unwrap_or(0);
            let r = ui
                .add(
                    egui::DragValue::new(&mut tiles)
                        .range(0..=4096)
                        .speed(8)
                        .prefix("tile ")
                        .max_decimals(0),
                )
                .on_hover_text(
                    "Square EXR tile edge in pixels (16 to 256 typical; 0 = scanline blocks); tiled files store one compressed block per tile",
                );
            self.control_rects.insert("exr_tiles", r.rect);
            if r.changed() {
                self.exr_tiles = if tiles == 0 {
                    None
                } else {
                    Some(tiles.clamp(1, 4096))
                };
            }
        });
    }

    /// Per-tile resolution row for multi-tile layouts (v1.9.0): one resolution override per
    /// used UDIM tile (0 = bake default).
    fn ui_tile_res_row(&mut self, ui: &mut Ui) {
        let Some(layout) = self.uv_layout().cloned() else {
            return;
        };
        let tiles = layout.tiles_used();
        if tiles.is_empty() {
            return;
        }
        let mut changes: Vec<(u32, u32)> = Vec::new();
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Tile res").size(12.0).color(theme::muted()));
            for (i, &tile) in tiles.iter().take(4).enumerate() {
                let udim = udim_label(tile);
                let mut res = self
                    .tile_res
                    .iter()
                    .find(|(t, _)| *t == tile)
                    .map(|(_, r)| *r)
                    .unwrap_or(0);
                ui.label(
                    RichText::new(udim.to_string())
                        .size(11.0)
                        .color(theme::muted()),
                );
                let r = ui
                    .add(
                        egui::DragValue::new(&mut res)
                            .range(0..=4096)
                            .speed(32)
                            .max_decimals(0),
                    )
                    .on_hover_text(format!(
                        "Output resolution of UDIM {udim} in pixels, overriding the default and per-map resolutions for every map of this tile (0 = use the default)"
                    ));
                let key = ["tile_res_0", "tile_res_1", "tile_res_2", "tile_res_3"][i];
                self.control_rects.insert(key, r.rect);
                if r.changed() {
                    changes.push((tile, res));
                }
            }
        });
        for (tile, res) in changes {
            let _ = self.set_tile_res(tile, res);
        }
    }

    fn ui_bake_field(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Space").size(12.0).color(theme::muted()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                for (space, label) in [(BakeSpace::Uv, "UV"), (BakeSpace::World, "World")] {
                    if segment_button(ui, label, self.bake_space == space).clicked() {
                        self.bake_space = space;
                    }
                }
            });
        });
        let uv = self.bake_space == BakeSpace::Uv;
        let has_uv = self.has_uv();
        if uv {
            if !has_uv {
                ui.label(
                    RichText::new("No UV layout yet. Run Unwrap in the UV tab first.")
                        .size(11.0)
                        .color(theme::warning()),
                );
            }
            ui.horizontal(|ui| {
                ui.label(RichText::new("Format").size(12.0).color(theme::muted()));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    for (fmt, label, key) in [
                        (BakeFormat::Exr32, "EXR 32", "bake_fmt_exr32"),
                        (BakeFormat::Exr, "EXR 16", "bake_fmt_exr"),
                        (BakeFormat::Png16, "PNG 16", "bake_fmt_png16"),
                        (BakeFormat::Png8, "PNG 8", "bake_fmt_png8"),
                    ] {
                        let r = compact_segment_button(ui, label, self.bake_format == fmt)
                            .on_hover_text(match fmt {
                                BakeFormat::Exr32 => {
                                    "32-bit float OpenEXR (unclamped AO and curvature)"
                                }
                                BakeFormat::Exr => "16-bit half-float OpenEXR",
                                BakeFormat::Png16 => "16-bit greyscale PNG",
                                BakeFormat::Png8 => "8-bit PNG",
                            });
                        self.control_rects.insert(key, r.rect);
                        if r.clicked() {
                            self.bake_format = fmt;
                        }
                    }
                });
            });
            self.ui_exr_row(ui);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Normals").size(12.0).color(theme::muted()));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    for (space, label) in [
                        (NormalSpace::Tangent, "Tangent"),
                        (NormalSpace::Object, "Object"),
                    ] {
                        if segment_button(ui, label, self.bake_normal_space == space).clicked() {
                            self.bake_normal_space = space;
                        }
                    }
                });
            });
            ui.horizontal(|ui| {
                let r = ui
                    .checkbox(
                        &mut self.bake_material_on,
                        RichText::new("Material names").size(12.0).color(theme::text()),
                    )
                    .on_hover_text(
                        "Per-material output names: normal_<material>_<tile>.png (single-tile layouts use normal_<material>_1001.png); off keeps normal_1001.png style names",
                    );
                self.control_rects.insert("bake_material_on", r.rect);
                let r = ui
                    .add_enabled(
                        self.bake_material_on,
                        egui::TextEdit::singleline(&mut self.bake_material_name)
                            .desired_width(66.0)
                            .font(egui::TextStyle::Monospace),
                    )
                    .on_hover_text(
                        "Material name for the baked file names: lower-case, spaces become _ (for example Skin -> normal_skin_1001.png)",
                    );
                self.control_rects.insert("bake_material_name", r.rect);
                let r = ui
                    .checkbox(
                        &mut self.bake_mirror_reuse,
                        RichText::new("Mirror").size(12.0).color(theme::text()),
                    )
                    .on_hover_text(
                        "Reuse mirrored islands: detect mirrored UV islands, bake the source island once and copy its texels onto the mirror; tangent normals flip X for a U mirror and Y for a V mirror, object normals flip the mirrored world axis, all other maps copy (lossless for colour, AO, cavity, curvature and thickness)",
                    );
                self.control_rects.insert("bake_mirror_reuse", r.rect);
            });
        } else {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 3.0;
                for view in [
                    BakeView::Front,
                    BakeView::Back,
                    BakeView::Right,
                    BakeView::Left,
                    BakeView::Top,
                    BakeView::Bottom,
                ] {
                    let label = match view {
                        BakeView::Front => "Front",
                        BakeView::Back => "Back",
                        BakeView::Right => "Right",
                        BakeView::Left => "Left",
                        BakeView::Top => "Top",
                        BakeView::Bottom => "Bottom",
                    };
                    if compact_segment_button(ui, label, self.bake_view == view)
                        .on_hover_text(format!("Bake from the {label} orthographic view"))
                        .clicked()
                    {
                        self.bake_view = view;
                    }
                }
            });
        }
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.bake_normal, RichText::new("Normal").size(12.0));
            ui.checkbox(&mut self.bake_ao, RichText::new("AO").size(12.0));
            ui.checkbox(&mut self.bake_cavity, RichText::new("Cavity").size(12.0));
        });
        if uv {
            ui.horizontal(|ui| {
                ui.checkbox(
                    &mut self.bake_curvature,
                    RichText::new("Curvature").size(12.0),
                )
                .on_hover_text("Signed mean curvature from the field Laplacian (0.5 = flat)");
                ui.checkbox(
                    &mut self.bake_thickness,
                    RichText::new("Thickness").size(12.0),
                )
                .on_hover_text("Distance through the solid inward along the normal");
                ui.checkbox(&mut self.bake_color, RichText::new("Colour").size(12.0))
                    .on_hover_text("Polypaint colour through the UV layout");
            });
            ui.horizontal(|ui| {
                let r = ui
                    .checkbox(&mut self.bake_ao_wide, RichText::new("AO wide").size(12.0))
                    .on_hover_text(
                        "Multi-scale AO: a second AO map `ao_wide.png` with a 64-voxel trace radius (the base AO uses 16)",
                    );
                self.control_rects.insert("bake_ao_wide", r.rect);
                let r = ui
                    .checkbox(
                        &mut self.bake_curvature_wide,
                        RichText::new("Curv wide").size(12.0),
                    )
                    .on_hover_text(
                        "Multi-scale curvature: `curvature_wide.png` with a 16-voxel Laplacian radius (the base curvature uses 4)",
                    );
                self.control_rects.insert("bake_curvature_wide", r.rect);
                let r = ui
                    .checkbox(&mut self.bake_select_only, RichText::new("Selected only").size(12.0))
                    .on_hover_text(
                        "Bake AO, cavity and curvature only inside the lasso selection (soft weights blend toward open AO and flat curvature); normal, thickness and colour are not affected",
                    );
                self.control_rects.insert("bake_select", r.rect);
            });
            self.ui_cone_ao(ui);
        }
        ui.horizontal(|ui| {
            ui.label(RichText::new("Resolution").size(12.0).color(theme::muted()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                for (res, label) in [(1024u32, "1024"), (512, "512")] {
                    if segment_button(ui, label, self.bake_res == res).clicked() {
                        self.bake_res = res;
                    }
                }
                ui.add(
                    egui::DragValue::new(&mut self.bake_res)
                        .range(16..=4096)
                        .speed(16)
                        .max_decimals(0),
                )
                .on_hover_text("Output size in pixels per side (16 to 4096)");
            });
        });
        if uv {
            self.ui_tile_res_row(ui);
            let enabled: Vec<&str> = UV_MAP_NAMES
                .iter()
                .copied()
                .filter(|m| match *m {
                    "normal" => self.bake_normal,
                    "ao" => self.bake_ao,
                    "cavity" => self.bake_cavity,
                    "curvature" => self.bake_curvature,
                    "thickness" => self.bake_thickness,
                    "color" => self.bake_color,
                    "ao_wide" => self.bake_ao_wide,
                    "curvature_wide" => self.bake_curvature_wide,
                    _ => false,
                })
                .collect();
            if !enabled.is_empty() {
                let mut map_res = self.bake_map_res;
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new("Per-map res (0 = default)")
                            .size(11.5)
                            .color(theme::muted()),
                    )
                    .on_hover_text("Per-map resolution override; 0 uses the bake resolution");
                    for name in &enabled {
                        let i = UV_MAP_NAMES.iter().position(|m| m == name).unwrap_or(0);
                        let label = match *name {
                            "normal" => "Norm",
                            "ao" => "AO",
                            "cavity" => "Cav",
                            "curvature" => "Curv",
                            "thickness" => "Thick",
                            "color" => "Col",
                            "ao_wide" => "AOw",
                            "curvature_wide" => "CurvW",
                            _ => name,
                        };
                        ui.label(RichText::new(label).size(11.5).color(theme::muted()));
                        ui.add(
                            egui::DragValue::new(&mut map_res[i])
                                .range(0..=4096)
                                .speed(16)
                                .max_decimals(0),
                        )
                        .on_hover_text(format!("{name}: resolution override (0 = default)"));
                        ui.add_space(4.0);
                    }
                });
                self.bake_map_res = map_res;
            }
        }
        ui.horizontal(|ui| {
            ui.label(RichText::new("Folder").size(12.0).color(theme::muted()));
            ui.add(
                egui::TextEdit::singleline(&mut self.bake_dir)
                    .desired_width(160.0)
                    .font(egui::TextStyle::Monospace),
            );
            if theme::icon_button(
                ui,
                "folder-open",
                "Pick the output folder for the baked maps",
                false,
                true,
            )
            .clicked()
            {
                if let Some(dir) = rfd::FileDialog::new()
                    .set_title("Bake output folder")
                    .pick_folder()
                {
                    self.bake_dir = dir.display().to_string();
                }
            }
        });
        let any_map = self.bake_normal
            || self.bake_ao
            || self.bake_cavity
            || (uv
                && (self.bake_curvature
                    || self.bake_thickness
                    || self.bake_color
                    || self.bake_ao_wide
                    || self.bake_curvature_wide));
        let can_bake = self.doc.is_some() && !self.bake_running && any_map && (!uv || has_uv);
        self.bake_action_row(ui, can_bake);
        self.bake_result_rows(ui);
        let field_help = if uv {
            "Field resample through the active UV set: normal (tangent or object, smoothed vertex tangents), AO, cavity, curvature, thickness, colour, plus AO wide and curvature wide. PNG 8/16-bit or EXR."
        } else {
            "Normal, AO and cavity PNG maps from the active level in one orthographic view. World-space normals; AO and cavity are 8-bit grey."
        };
        ui.add(
            egui::Label::new(RichText::new(field_help).size(11.0).color(theme::faint())).truncate(),
        )
        .on_hover_text(field_help);
    }

    fn ui_uv(&mut self, ui: &mut Ui) {
        // Compact vertical rhythm so every UV control stays inside the 900 px fold.
        ui.spacing_mut().item_spacing.y = 1.0;
        // ---- UV sets card (v1.7.0): several sets per subtool, one active set for export/bake.
        theme::section_label(ui, "UV sets");
        ui.add_space(2.0);
        let (set_count, active_set) = self
            .doc
            .as_ref()
            .map(|d| (d.uv_set_count(), d.active_uv_set()))
            .unwrap_or((0, 0));
        let has_any_uv = self.has_uv();
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(if set_count > 0 {
                    format!("Set {} of {}", active_set + 1, set_count)
                } else {
                    "No UV set yet".to_owned()
                })
                .size(12.0)
                .color(theme::text())
                .family(FontFamily::Monospace),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let r = ui
                    .add_enabled(
                        has_any_uv && set_count > 1,
                        egui::Button::new(RichText::new("Remove").size(11.5)),
                    )
                    .on_hover_text("Remove the active UV set (undoable)");
                self.control_rects.insert("uv_set_remove", r.rect);
                if r.clicked() {
                    self.do_remove_uv_set(active_set);
                }
                let r = ui
                    .add_enabled(
                        has_any_uv && set_count > 1,
                        egui::Button::new(RichText::new("Next").size(11.5)),
                    )
                    .on_hover_text("Activate the next UV set (export and baking use the active set)");
                self.control_rects.insert("uv_set_next", r.rect);
                if r.clicked() {
                    self.do_activate_uv_set((active_set + 1) % set_count.max(1));
                }
                let r = ui
                    .add_enabled(
                        has_any_uv && set_count > 1,
                        egui::Button::new(RichText::new("Prev").size(11.5)),
                    )
                    .on_hover_text("Activate the previous UV set");
                self.control_rects.insert("uv_set_prev", r.rect);
                if r.clicked() {
                    self.do_activate_uv_set((active_set + set_count - 1) % set_count.max(1));
                }
                let r = ui
                    .add_enabled(
                        has_any_uv && !self.unwrap_running,
                        egui::Button::new(RichText::new("New set").size(11.5)),
                    )
                    .on_hover_text(
                        "Add a new UV set as a copy of the active layout; Unwrap replaces the active set",
                    );
                self.control_rects.insert("uv_set_new", r.rect);
                if r.clicked() {
                    self.do_new_uv_set();
                }
            });
        });
        ui.add_space(3.0);
        ui.separator();
        ui.add_space(2.0);

        // ---- Painted seams card.
        theme::section_label(ui, "Seams");
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            let mut on = self.seam_tool;
            let r = ui
                .checkbox(&mut on, RichText::new("Paint seams").size(12.0).color(theme::text()))
                .on_hover_text(
                    "Drag on the surface in the viewport to paint seam edges; Unwrap cuts along them",
                );
            self.control_rects.insert("seam_paint_toggle", r.rect);
            if r.changed() {
                self.set_seam_tool(on);
            }
            let mut pick = self.seam_pick;
            let r = ui
                .checkbox(&mut pick, RichText::new("Pick edge").size(12.0).color(theme::text()))
                .on_hover_text(
                    "Click a mesh edge in the viewport to add it as a seam edge; Unwrap cuts along seams",
                );
            self.control_rects.insert("seam_pick_toggle", r.rect);
            if r.changed() {
                self.set_seam_pick(pick);
            }
            let r = ui
                .add_enabled(
                    self.seam_count() > 0,
                    egui::Button::new(RichText::new("Clear").size(11.5)),
                )
                .on_hover_text("Remove every painted seam of the active subtool (undoable)");
            self.control_rects.insert("seam_clear", r.rect);
            if r.clicked() {
                self.do_clear_seams();
            }
        });
        if let Some(info) = self.doc.as_ref().map(|d| d.seams_info()) {
            if info.segments > 0 {
                theme::kv_row(
                    ui,
                    "Seams",
                    &format!("{} seg  ·  {:.2} u", info.segments, info.total_length),
                );
            }
        }
        ui.add_space(3.0);
        ui.separator();
        ui.add_space(2.0);

        // ---- Automatic unwrap settings.
        theme::section_label(ui, "UV unwrap");
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Angle").size(12.0).color(theme::muted()));
            ui.add(
                egui::DragValue::new(&mut self.uv_angle)
                    .range(15.0..=170.0)
                    .speed(1.0)
                    .suffix(" deg")
                    .max_decimals(0),
            )
            .on_hover_text("Edges with a dihedral angle above this become seams");
            ui.label(RichText::new("Pad").size(12.0).color(theme::muted()));
            ui.add(
                egui::DragValue::new(&mut self.uv_padding)
                    .range(0.0..=32.0)
                    .speed(0.5)
                    .suffix(" px")
                    .max_decimals(1),
            )
            .on_hover_text("Gap between islands in atlas pixels");
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("Atlas").size(12.0).color(theme::muted()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                for (a, label) in [(2048u32, "2048"), (1024, "1024"), (512, "512")] {
                    if segment_button(ui, label, self.uv_atlas == a).clicked() {
                        self.uv_atlas = a;
                    }
                }
            });
        });
        ui.add_space(2.0);
        let has_doc = self.doc.is_some();
        let has_uv = has_any_uv;
        ui.horizontal(|ui| {
            let r = ui
                .checkbox(
                    &mut self.uv_rotate_to_fit,
                    RichText::new("Rotate to fit").size(12.0).color(theme::text()),
                )
                .on_hover_text(
                    "Let the packer rotate islands by 0 or 90 degrees to fit the atlas (Unwrap and Pack)",
                );
            self.control_rects.insert("uv_rotate_to_fit", r.rect);
            let can_unwrap = has_doc && !self.unwrap_running;
            let r = theme::action_button(ui, "unwrap", "Unwrap", true, can_unwrap)
                .on_hover_text(
                    "Angle seams plus painted seams, conformal islands and a packed atlas; replaces the active UV set",
                );
            self.control_rects.insert("uv_unwrap", r.rect);
            if r.clicked() {
                self.do_unwrap();
            }
            let can_clear = has_uv && !self.unwrap_running;
            let r = theme::action_button(ui, "trash", "Clear", false, can_clear)
                .on_hover_text("Remove every UV set of the active subtool");
            self.control_rects.insert("uv_clear", r.rect);
            if r.clicked() {
                self.clear_uvs();
            }
            if self.unwrap_running {
                ui.add(egui::Spinner::new());
            }
        });
        if self.unwrap_running {
            ui.add(
                egui::ProgressBar::new(0.0)
                    .animate(true)
                    .desired_height(8.0),
            );
            ui.label(
                RichText::new("Unwrapping on the worker thread...")
                    .size(11.0)
                    .color(theme::muted()),
            );
        } else if !self.unwrap_status.is_empty() {
            let color = match self.unwrap_status_kind {
                StatusKind::Good => theme::success(),
                StatusKind::Warn | StatusKind::Error => theme::danger(),
                StatusKind::Info => theme::muted(),
            };
            let w = (ui.available_width() - 8.0).max(60.0);
            ui.allocate_ui_with_layout(
                egui::vec2(w, 16.0),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.set_max_width(w);
                    ui.add(
                        egui::Label::new(
                            RichText::new(&self.unwrap_status).size(11.0).color(color),
                        )
                        .truncate(),
                    )
                    .on_hover_text(&self.unwrap_status);
                },
            );
        }
        // ---- Hand UV editing (v1.8): island select, move/rotate/scale with snapping.
        let layout_now = self.uv_layout().cloned();
        let island_count = layout_now.as_ref().map_or(0, |l| l.islands.len());
        if island_count > 0 && self.uv_selected_island >= island_count {
            self.uv_selected_island = island_count - 1;
        }
        theme::section_label(ui, "Islands");
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Island").size(12.0).color(theme::muted()));
            let r = ui
                .add_enabled(
                    island_count > 0,
                    egui::DragValue::new(&mut self.uv_selected_island)
                        .range(0..=island_count.saturating_sub(1))
                        .speed(0.25)
                        .max_decimals(0),
                )
                .on_hover_text(
                    "Island to move, rotate, scale or assign to a UDIM tile (drag or type the index)",
                );
            self.control_rects.insert("uv_island", r.rect);
            let over = island_count > UV_ISLAND_LIMIT;
            let r = ui
                .label(
                    RichText::new(format!("of {island_count} / {UV_ISLAND_LIMIT}"))
                        .size(11.0)
                        .color(if over { theme::danger() } else { theme::faint() }),
                )
                .on_hover_text(format!(
                    "{island_count} UV island(s) (charts) of the {UV_ISLAND_LIMIT}-island limit: merge or stitch charts to stay under it"
                ));
            self.control_rects.insert("uv_charts_count", r.rect);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let r = ui
                    .add(
                        egui::DragValue::new(&mut self.uv_snap)
                            .range(0.0..=0.5)
                            .speed(0.005)
                            .suffix(" u")
                            .max_decimals(3),
                    )
                    .on_hover_text(
                        "UV snap grid step: edits snap the island bbox minimum to the nearest multiple (0 = off)",
                    );
                self.control_rects.insert("uv_snap", r.rect);
                ui.label(RichText::new("Snap").size(12.0).color(theme::muted()));
            });
        });
        if island_count > 0 && self.uv_island_b >= island_count {
            self.uv_island_b = if island_count > 1 {
                (self.uv_selected_island.min(island_count - 1) + 1) % island_count
            } else {
                0
            };
        }
        ui.horizontal(|ui| {
            let r = ui
                .add_enabled(
                    island_count > 1,
                    egui::DragValue::new(&mut self.uv_island_b)
                        .range(0..=island_count.saturating_sub(1))
                        .speed(0.25)
                        .prefix("B ")
                        .max_decimals(0),
                )
                .on_hover_text(
                    "Second island (B) for Merge: island A is the Island field above; Merge needs the two islands to share a 3D mesh edge",
                );
            self.control_rects.insert("uv_island_b", r.rect);
            let r = ui
                .add_enabled(
                    has_uv && island_count > 1,
                    egui::Button::new(RichText::new("Merge").size(11.5)),
                )
                .on_hover_text(
                    "Merge islands A and B into one chart along their shared mesh edge (undoable); reports the island count before and after",
                );
            self.control_rects.insert("uv_merge_apply", r.rect);
            if r.clicked() {
                self.do_merge_islands();
            }
            let r = compact_segment_button(ui, "Stitch", self.stitch_pick)
                .on_hover_text(
                    "Stitch: pick two mesh edges across two islands in the viewport (or the UV view), then click Join",
                );
            self.control_rects.insert("uv_stitch_toggle", r.rect);
            if r.clicked() {
                self.set_stitch_pick(!self.stitch_pick);
            }
            let picks = self.stitch_picks.len();
            let r = ui
                .add_enabled(
                    has_uv && picks == 2,
                    egui::Button::new(RichText::new("Join").size(11.5)),
                )
                .on_hover_text(
                    "Join the two picked edges into one chart with a similarity transform (undoable); reports the island count before and after",
                );
            self.control_rects.insert("uv_stitch_apply", r.rect);
            if r.clicked() {
                self.do_stitch_edges();
            }
            if picks > 0 {
                let r = ui
                    .add_enabled(
                        true,
                        egui::Button::new(RichText::new(format!("Clr {picks}")).size(11.0)),
                    )
                    .on_hover_text("Clear the picked stitch edges");
                self.control_rects.insert("uv_stitch_clear", r.rect);
                if r.clicked() {
                    self.do_clear_stitch_picks();
                }
            }
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("Move").size(12.0).color(theme::muted()));
            let r = ui
                .add_enabled(
                    has_uv,
                    egui::DragValue::new(&mut self.uv_edit_du)
                        .range(-1.0..=1.0)
                        .speed(0.005)
                        .prefix("u ")
                        .max_decimals(3),
                )
                .on_hover_text("Move offset along U in UV units");
            self.control_rects.insert("uv_move_du", r.rect);
            let r = ui
                .add_enabled(
                    has_uv,
                    egui::DragValue::new(&mut self.uv_edit_dv)
                        .range(-1.0..=1.0)
                        .speed(0.005)
                        .prefix("v ")
                        .max_decimals(3),
                )
                .on_hover_text("Move offset along V in UV units");
            self.control_rects.insert("uv_move_dv", r.rect);
            let r = ui
                .add_enabled(
                    has_uv && island_count > 0,
                    egui::Button::new(RichText::new("Move").size(11.5)),
                )
                .on_hover_text(
                    "Move the selected island by (du, dv) around its bbox centre (undoable, snapped to the Snap grid)",
                );
            self.control_rects.insert("uv_move_apply", r.rect);
            if r.clicked() {
                let (du, dv) = (self.uv_edit_du, self.uv_edit_dv);
                self.do_edit_island(IslandEdit::Move { du, dv });
            }
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("Rotate").size(12.0).color(theme::muted()));
            let r = ui
                .add_enabled(
                    has_uv,
                    egui::DragValue::new(&mut self.uv_edit_deg)
                        .range(-360.0..=360.0)
                        .speed(1.0)
                        .suffix(" deg")
                        .max_decimals(0),
                )
                .on_hover_text("Rotation around the island centre in degrees (counter-clockwise)");
            self.control_rects.insert("uv_rotate_deg", r.rect);
            let r = ui
                .add_enabled(
                    has_uv && island_count > 0,
                    egui::Button::new(RichText::new("Rotate").size(11.5)),
                )
                .on_hover_text(
                    "Rotate the selected island around its bbox centre (undoable, snapped to the Snap grid)",
                );
            self.control_rects.insert("uv_rotate_apply", r.rect);
            if r.clicked() {
                let deg = self.uv_edit_deg;
                self.do_edit_island(IslandEdit::Rotate { deg });
            }
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("Scale").size(12.0).color(theme::muted()));
            let r = ui
                .add_enabled(
                    has_uv,
                    egui::DragValue::new(&mut self.uv_edit_scale)
                        .range(0.1..=10.0)
                        .speed(0.02)
                        .suffix(" x")
                        .max_decimals(3),
                )
                .on_hover_text("Scale factor around the island centre (1.0 = unchanged)");
            self.control_rects.insert("uv_scale_factor", r.rect);
            let r = ui
                .add_enabled(
                    has_uv && island_count > 0,
                    egui::Button::new(RichText::new("Scale").size(11.5)),
                )
                .on_hover_text(
                    "Scale the selected island around its bbox centre (undoable, snapped to the Snap grid)",
                );
            self.control_rects.insert("uv_scale_apply", r.rect);
            if r.clicked() {
                let factor = self.uv_edit_scale;
                self.do_edit_island(IslandEdit::Scale { factor });
            }
        });
        ui.add_space(2.0);

        // ---- Packing controls: margin, rotate-to-fit and fill ratio.
        theme::section_label(ui, "Packing");
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Margin").size(12.0).color(theme::muted()));
            let r = ui
                .add_enabled(
                    has_uv,
                    egui::DragValue::new(&mut self.uv_pack_margin)
                        .range(0.0..=32.0)
                        .speed(0.25)
                        .suffix(" px")
                        .max_decimals(1),
                )
                .on_hover_text("Gap between islands in atlas pixels when packing (0 to 32)");
            self.control_rects.insert("uv_pack_margin", r.rect);
            let r = ui
                .checkbox(&mut self.uv_pack_rotate, RichText::new("Rot").size(12.0).color(theme::text()))
                .on_hover_text("Rotate islands by 0 or 90 degrees to fit the atlas when packing");
            self.control_rects.insert("uv_pack_rotate", r.rect);
            let r = ui
                .checkbox(&mut self.uv_cross_tile, RichText::new("Cross").size(12.0).color(theme::text()))
                .on_hover_text(
                    "Cross-tile packing: pack every island across the used tile grid as one rectangle, so islands may span tile borders; never over the outer grid border and never over another island",
                );
            self.control_rects.insert("uv_cross_tile", r.rect);
            let r = ui
                .add_enabled(
                    has_uv,
                    egui::Button::new(RichText::new("Pack").size(11.5)),
                )
                .on_hover_text(
                    "Repack every island of every used tile with this margin and rotation setting (undoable); reports the fill ratio",
                );
            self.control_rects.insert("uv_pack_apply", r.rect);
            if r.clicked() {
                self.do_pack_uv();
            }
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("Packer").size(12.0).color(theme::muted()));
            let r = compact_segment_button(ui, "Shelf", !self.uv_pack_strong)
                .on_hover_text(
                    "Shelf packer (v1.9.0): per-tile shelf rows, cross-tile when Cross is on",
                );
            self.control_rects.insert("uv_pack_shelf", r.rect);
            if r.clicked() {
                self.uv_pack_strong = false;
            }
            let r = compact_segment_button(ui, "Strong", self.uv_pack_strong)
                .on_hover_text(
                    "Strong packer: MaxRects over five island orderings and a binary-search scale, choosing the best cost on fill, distortion and seam length; supports 1, 2, 4 and 8 tiles",
                );
            self.control_rects.insert("uv_pack_strong", r.rect);
            if r.clicked() {
                self.uv_pack_strong = true;
            }
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("Tiles").size(12.0).color(theme::muted()));
            for (tiles, label, key) in [
                (0u32, "1", "uv_pack_tiles_1"),
                (2, "2", "uv_pack_tiles_2"),
                (4, "4", "uv_pack_tiles_4"),
                (8, "8", "uv_pack_tiles_8"),
            ] {
                let r = compact_segment_button(ui, label, self.uv_pack_tiles == tiles)
                    .on_hover_text(match tiles {
                        0 => "Strong packer: keep the single tile (or the used tile rectangle)",
                        2 => "Strong packer: fit the islands into 2 UDIM tiles (2 x 1)",
                        4 => "Strong packer: fit the islands into 4 UDIM tiles (2 x 2)",
                        _ => "Strong packer: fit the islands into 8 UDIM tiles (4 x 2)",
                    });
                self.control_rects.insert(key, r.rect);
                if r.clicked() {
                    self.uv_pack_tiles = tiles;
                }
            }
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("Fill").size(12.0).color(theme::muted()));
            ui.label(
                RichText::new(match (self.uv_fill_ratio, layout_now.as_ref()) {
                    (Some(fill), Some(l)) => format!(
                        "{:.1}% · {} island(s) · {} tile(s)",
                        fill * 100.0,
                        l.islands.len(),
                        l.tiles_used().len()
                    ),
                    _ => "pack to report the fill ratio".to_owned(),
                })
                .size(11.5)
                .color(theme::text())
                .family(FontFamily::Monospace),
            );
        });
        if let Some(c) = self.uv_pack_cost {
            let r = ui
                .label(
                    RichText::new(format!(
                        "Cost {:.3} · fill {:.2} · dist {:.3}",
                        c.total,
                        c.fill_ratio,
                        c.distortion
                    ))
                    .size(10.5)
                    .color(theme::text())
                    .family(FontFamily::Monospace),
                )
                .on_hover_text(format!(
                    "Strong pack cost: {:.3} total = {:.2} x (1 - fill {:.3}) + {:.2} x distortion {:.3} + {:.2} x seam ratio {:.1}% (seam length {:.2} UV units on tile borders)",
                    c.total,
                    c.weight_fill,
                    c.fill_ratio,
                    c.weight_distortion,
                    c.distortion,
                    c.weight_seam,
                    c.seam_ratio * 100.0,
                    c.seam_length
                ));
            self.control_rects.insert("uv_pack_cost", r.rect);
            let r = ui
                .label(
                    RichText::new(format!(
                        "seam {:.2} u · {:.1}% · w {:.2}/{:.2}/{:.2}",
                        c.seam_length,
                        c.seam_ratio * 100.0,
                        c.weight_fill,
                        c.weight_distortion,
                        c.weight_seam
                    ))
                    .size(10.5)
                    .color(theme::muted())
                    .family(FontFamily::Monospace),
                )
                .on_hover_text("Seam length (UV units along tile borders), seam ratio and the fill / distortion / seam weights");
            self.control_rects.insert("uv_pack_cost_seam", r.rect);
        }
        ui.add_space(2.0);

        // ---- Distortion (v1.10.0): per-island and total angle / area distortion, auto re-solve.
        theme::section_label(ui, "Distortion");
        ui.add_space(2.0);
        let dist = if has_uv {
            self.current_uv_distortion()
        } else {
            None
        };
        ui.horizontal(|ui| {
            ui.label(RichText::new("Auto").size(12.0).color(theme::muted()));
            let r = ui
                .checkbox(
                    &mut self.uv_auto_resolve,
                    RichText::new("Re-solve").size(12.0).color(theme::text()),
                )
                .on_hover_text(
                    "Auto re-solve after Merge or Join (stitch): re-solve the merged chart with LSCM and show before/after numbers; Revert restores the layout from before the merge",
                );
            self.control_rects.insert("uv_auto_resolve_2", r.rect);
            if let Some(d) = &dist {
                let r = ui
                    .label(
                        RichText::new(format!(
                            "A {:.3} · Ar {:.3}",
                            d.total_angle_mean, d.total_area_mean
                        ))
                        .size(11.0)
                        .color(theme::text())
                        .family(FontFamily::Monospace),
                    )
                    .on_hover_text(format!(
                        "Total distortion over {} island(s): angle mean {:.3} (max {:.3}), area mean {:.3} (max {:.3}); world area {:.2}, UV area {:.4}",
                        d.islands.len(),
                        d.total_angle_mean,
                        d.total_angle_max,
                        d.total_area_mean,
                        d.total_area_max,
                        d.world_area,
                        d.uv_area
                    ));
                self.control_rects.insert("uv_distortion_total", r.rect);
            } else {
                ui.label(
                    RichText::new("no UV layout")
                        .size(11.0)
                        .color(theme::faint()),
                );
            }
        });
        if let Some(d) = &dist {
            let shown = d.islands.len().min(4);
            let mut parts: Vec<String> = d.islands[..shown]
                .iter()
                .map(|i| format!("{}: {:.2}/{:.2}", i.island, i.angle_mean, i.area_mean))
                .collect();
            if d.islands.len() > shown {
                parts.push(format!("+{}", d.islands.len() - shown));
            }
            let full = d
                .islands
                .iter()
                .map(|i| {
                    format!(
                        "island {}: {} tris, angle mean {:.4} max {:.4}, area mean {:.4} max {:.4}",
                        i.island, i.triangles, i.angle_mean, i.angle_max, i.area_mean, i.area_max
                    )
                })
                .collect::<Vec<_>>()
                .join("\n");
            let w = (ui.available_width() - 8.0).max(120.0);
            let r = ui
                .allocate_ui_with_layout(
                    egui::vec2(w, 16.0),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.set_max_width(w);
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!("island A/Ar: {}", parts.join("  ")))
                                    .size(10.5)
                                    .color(theme::muted())
                                    .family(FontFamily::Monospace),
                            )
                            .truncate(),
                        )
                        .on_hover_text(format!(
                            "Angle/area distortion per island (first {shown} shown, full list here)\n{full}"
                        ))
                    },
                )
                .inner;
            self.control_rects.insert("uv_distortion_islands", r.rect);
        }
        if let Some(st) = self.uv_resolve.clone() {
            let kind = if self.uv_resolve_kind.is_empty() {
                "re-solve".to_owned()
            } else {
                self.uv_resolve_kind.clone()
            };
            let solved_note = if st.solved { "" } else { " (kept old)" };
            ui.horizontal(|ui| {
                let r = ui
                    .label(
                        RichText::new(format!(
                            "i{} A {:.3}->{:.3} Ar {:.3}->{:.3}{}",
                            st.island,
                            st.angle_before,
                            st.angle_after,
                            st.area_before,
                            st.area_after,
                            solved_note
                        ))
                        .size(10.5)
                        .color(theme::text())
                        .family(FontFamily::Monospace),
                    )
                    .on_hover_text(format!(
                        "Auto re-solve after {kind}: island {} ({} triangles), angle mean {:.4} -> {:.4}, area mean {:.4} -> {:.4}, fit scale {:.3}, rotation {:+.1} deg",
                        st.island,
                        st.triangles,
                        st.angle_before,
                        st.angle_after,
                        st.area_before,
                        st.area_after,
                        st.uv_scale,
                        st.uv_rotation_deg
                    ));
                self.control_rects.insert("uv_resolve_island", r.rect);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let r = ui
                        .add_enabled(
                            self.uv_revert_snapshot.is_some(),
                            egui::Button::new(RichText::new("Revert").size(11.5)),
                        )
                        .on_hover_text(
                            "Revert the merge/stitch and its auto re-solve: restore the UV layout from before the merge (undoable)",
                        );
                    self.control_rects.insert("uv_revert", r.rect);
                    if r.clicked() {
                        self.uv_revert_resolve();
                    }
                });
            });
            let r = ui
                .label(
                    RichText::new(format!(
                        "Total A {:.3}->{:.3} · Ar {:.3}->{:.3}",
                        st.total_angle_before,
                        st.total_angle_after,
                        st.total_area_before,
                        st.total_area_after
                    ))
                    .size(10.5)
                    .color(theme::muted())
                    .family(FontFamily::Monospace),
                )
                .on_hover_text(format!(
                    "Layout totals before -> after the auto re-solve after {kind}: angle mean {:.4} -> {:.4}, area mean {:.4} -> {:.4}",
                    st.total_angle_before,
                    st.total_angle_after,
                    st.total_area_before,
                    st.total_area_after
                ));
            self.control_rects.insert("uv_resolve_total", r.rect);
        }
        ui.add_space(2.0);

        // ---- UDIM tiles: active tile selector and per-island tile assignment.
        theme::section_label(ui, "UDIM tiles");
        ui.add_space(2.0);
        let active_udim = layout_now
            .as_ref()
            .map_or(1001, |l| udim_label(l.active_tile));
        let mut active_edit = active_udim;
        ui.horizontal(|ui| {
            ui.label(RichText::new("Active").size(12.0).color(theme::muted()));
            let r = ui
                .add_enabled(
                    has_uv,
                    egui::DragValue::new(&mut active_edit)
                        .range(1001..=1100)
                        .speed(1)
                        .max_decimals(0),
                )
                .on_hover_text(
                    "Active UDIM tile (1001 to 1100): the tile shown in the UV view and targeted by tile edits",
                );
            self.control_rects.insert("uv_active_tile", r.rect);
            if r.changed() {
                self.do_activate_uv_tile(active_edit);
            }
            let tiles_text = match layout_now.as_ref() {
                Some(l) => {
                    let t: Vec<String> = l
                        .tiles_used()
                        .into_iter()
                        .map(|t| udim_label(t).to_string())
                        .collect();
                    if t.len() > 1 {
                        format!("used: {}", t.join(", "))
                    } else {
                        "single tile".to_owned()
                    }
                }
                None => "no tiles".to_owned(),
            };
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(tiles_text).size(10.5).color(theme::faint()));
            });
        });
        let island_udim = layout_now.as_ref().map_or(1001, |l| {
            udim_label(l.islands.get(self.uv_selected_island).map_or(0, |i| i.tile))
        });
        let mut island_edit = island_udim;
        ui.horizontal(|ui| {
            ui.label(RichText::new("Island tile").size(12.0).color(theme::muted()));
            let r = ui
                .add_enabled(
                    has_uv,
                    egui::DragValue::new(&mut island_edit)
                        .range(1001..=1100)
                        .speed(1)
                        .max_decimals(0),
                )
                .on_hover_text(
                    "Move the selected island's global UVs to this UDIM tile (1001 to 1100); an island may span tiles and bake and export honour every tile it touches",
                );
            self.control_rects.insert("uv_island_tile", r.rect);
            if r.changed() {
                self.do_set_island_tile(island_edit);
            }
        });
        ui.add_space(2.0);

        if let Some(layout) = layout_now {
            theme::kv_row(
                ui,
                "Charts",
                &format!(
                    "{}/{} · {} fb · {} tris",
                    layout.islands.len(),
                    UV_ISLAND_LIMIT,
                    layout.fallback_islands,
                    theme::fmt_count(layout.triangles)
                ),
            );
            theme::kv_row(
                ui,
                "Fit",
                &format!(
                    "{:.3}/{:.3} · {:.1} px/u · {:.1}%",
                    layout.angle_distortion,
                    layout.max_angle_distortion,
                    layout.texel_density,
                    layout.coverage * 100.0
                ),
            );
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                let tex = self.uv_canvas.texture(ui.ctx(), &layout);
                let side = 68.0f32;
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(side), Sense::hover());
                ui.painter().rect_filled(
                    rect.expand(1.0),
                    CornerRadius::same(6),
                    theme::line_strong(),
                );
                ui.painter().image(
                    tex.id(),
                    rect,
                    Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("UV · {}", udim_label(layout.active_tile)))
                                .size(11.5)
                                .color(theme::text()),
                        );
                        let r = theme::action_button(
                            ui,
                            "download",
                            "Export OBJ",
                            false,
                            has_doc && !self.unwrap_running,
                        )
                        .on_hover_text(
                            "Write the mesh with the active UV set in OBJ (vt and f v/vt/vn); island UVs are offset by their UDIM tile",
                        );
                        self.control_rects.insert("uv_export_obj", r.rect);
                        if r.clicked() {
                            self.native_export_dialog("obj");
                        }
                    });
                    ui.label(
                        RichText::new(if layout.is_udim() {
                            "Active tile tinted; blue lines are seams."
                        } else {
                            "Islands tinted; blue lines are seams."
                        })
                        .size(10.0)
                        .color(theme::faint()),
                    );
                });
            });
        } else {
            ui.add_space(6.0);
            ui.label(
                RichText::new(
                    "No UV layout yet. Unwrap builds seams by dihedral angle (plus painted seams), flattens each island with a conformal solve, packs the atlas and stores the UVs in the .gouge project.",
                )
                .size(11.0)
                .color(theme::faint()),
            );
        }
    }

    fn ui_mask(&mut self, ui: &mut Ui) {
        theme::section_label(ui, "Mask");
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Cavity threshold")
                    .size(12.0)
                    .color(theme::muted()),
            );
            ui.add(
                egui::DragValue::new(&mut self.cavity_threshold)
                    .range(0.05..=20.0)
                    .speed(0.05)
                    .fixed_decimals(2),
            );
        });
        ui.label(
            RichText::new("Higher values protect only sharper concave creases. The Mask brush in the left rail paints a mask by hand; masked areas resist sculpt and colour brushes.")
                .size(10.5)
                .color(theme::faint()),
        );
        ui.horizontal(|ui| {
            if ui.small_button("Mask cavity").clicked() {
                let t = self.cavity_threshold;
                self.mask_by_cavity(t);
            }
            if ui.small_button("Grow").clicked() {
                self.grow_mask(1);
            }
            if ui.small_button("Shrink").clicked() {
                self.shrink_mask(1);
            }
            if ui.small_button("Blur").clicked() {
                self.blur_mask(1);
            }
        });
        ui.horizontal(|ui| {
            if ui.small_button("Invert").clicked() {
                self.invert_mask();
            }
            if ui.small_button("Clear").clicked() {
                self.clear_mask();
            }
            if ui.small_button("Mask all").clicked() {
                self.mask_all();
            }
        });
        if let Some(doc) = &self.doc {
            let stats = doc.volume.stats();
            theme::kv_row(
                ui,
                "Mask blocks",
                &format!(
                    "{}  ·  colour blocks {}",
                    stats.mask_blocks, stats.color_blocks
                ),
            );
        }
    }

    /// Mask map panel in the Paint tab: export the painted mask to mask.png through the UV
    /// layout and import a painted mask PNG back onto the surface.
    fn ui_mask_map(&mut self, ui: &mut Ui) {
        theme::section_label(ui, "Mask map");
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Resolution").size(12.0).color(theme::muted()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                for (res, label) in [(2048u32, "2048"), (1024, "1024"), (512, "512")] {
                    if compact_segment_button(ui, label, self.mask_res == res).clicked() {
                        self.mask_res = res;
                    }
                }
            });
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new("Folder").size(12.0).color(theme::muted()));
            ui.add(
                egui::TextEdit::singleline(&mut self.mask_dir)
                    .desired_width(200.0)
                    .font(egui::TextStyle::Monospace),
            );
            if theme::icon_button(
                ui,
                "folder-open",
                "Pick the output folder for mask.png",
                false,
                true,
            )
            .clicked()
            {
                if let Some(dir) = rfd::FileDialog::new()
                    .set_title("Mask map output folder")
                    .pick_folder()
                {
                    self.mask_dir = dir.display().to_string();
                }
            }
        });
        let has_uv = self.has_uv();
        let has_doc = self.doc.is_some();
        let can_export = has_doc && has_uv;
        ui.horizontal(|ui| {
            let r = theme::action_button(ui, "download", "Export mask", false, can_export)
                .on_hover_text(
                    "Write the painted mask as mask.png (8-bit greyscale, white = masked) through the UV layout",
                );
            self.control_rects.insert("mask_export", r.rect);
            if r.clicked() {
                let dir = self.mask_dir.clone();
                let res = self.mask_res;
                self.do_export_mask(&dir, res);
            }
            let r = theme::action_button(ui, "upload", "Import mask", false, can_export)
                .on_hover_text(
                    "Read a painted mask PNG through the UV layout onto the surface (undoable)",
                );
            self.control_rects.insert("mask_import", r.rect);
            if r.clicked() {
                if let Some(path) = rfd::FileDialog::new()
                    .set_title("Painted mask PNG")
                    .add_filter("PNG image", &["png"])
                    .pick_file()
                {
                    self.do_import_mask(&path.display().to_string());
                }
            }
        });
        if !has_doc {
            ui.label(
                RichText::new("Create a sculpt first.")
                    .size(11.0)
                    .color(theme::warning()),
            );
        } else if !has_uv {
            ui.label(
                RichText::new("Unwrap first in the UV tab to map a mask to and from a PNG.")
                    .size(11.0)
                    .color(theme::warning()),
            );
        }
        ui.label(
            RichText::new("mask.png is 8-bit greyscale through the UV layout: white protects a cell, black leaves it free. Import sets the mask of the active level and is undoable.")
                .size(10.5)
                .color(theme::faint()),
        );
    }

    fn ui_subtools(&mut self, ui: &mut Ui) {
        theme::section_label(ui, "Subtools");
        ui.add_space(2.0);
        let list = match &mut self.doc {
            Some(d) => d.subtools_info(),
            None => {
                ui.label(
                    RichText::new("No sculpt open.")
                        .size(12.0)
                        .color(theme::faint()),
                );
                return;
            }
        };
        let mut select: Option<usize> = None;
        let mut toggle: Option<(usize, bool)> = None;
        let mut merge: Option<usize> = None;
        let mut remove: Option<usize> = None;
        for st in &list.subtools {
            ui.horizontal(|ui| {
                let mut vis = st.visible;
                if ui
                    .checkbox(&mut vis, "")
                    .on_hover_text("Show or hide this subtool")
                    .changed()
                {
                    toggle = Some((st.index, vis));
                }
                let label = if st.active {
                    format!("{}  {:.0} v/u  *", st.name, st.res)
                } else {
                    format!("{}  {:.0} v/u", st.name, st.res)
                };
                let btn =
                    ui.add(egui::Button::new(RichText::new(label).size(12.0)).selected(st.active));
                if btn.clicked() && !st.active {
                    select = Some(st.index);
                }
                if !st.active {
                    if ui
                        .small_button("Merge")
                        .on_hover_text("Merge this subtool into the active one (boolean union)")
                        .clicked()
                    {
                        merge = Some(st.index);
                    }
                    if ui
                        .small_button("x")
                        .on_hover_text("Remove this subtool")
                        .clicked()
                    {
                        remove = Some(st.index);
                    }
                }
            });
        }
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if ui.small_button("Add sphere").clicked() {
                self.add_subtool("sphere", 48.0);
            }
            if ui.small_button("Duplicate").clicked() {
                self.duplicate_subtool();
            }
            if ui
                .small_button("Split group")
                .on_hover_text(
                    "Split the chosen polygroup off the active subtool into a new subtool",
                )
                .clicked()
            {
                let g = self.group_id;
                self.split_subtool(g);
            }
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let active_name = list
                .subtools
                .get(list.active)
                .map(|s| s.name.clone())
                .unwrap_or_default();
            if self.subtool_name.is_empty()
                && !active_name.is_empty()
                && !ui.memory(|m| m.has_focus(egui::Id::new("subtool_name")))
            {
                self.subtool_name = active_name;
            }
            ui.add(
                egui::TextEdit::singleline(&mut self.subtool_name)
                    .desired_width(170.0)
                    .id(egui::Id::new("subtool_name")),
            );
            if ui.small_button("Rename").clicked() {
                let n = self.subtool_name.trim().to_owned();
                if !n.is_empty() {
                    self.rename_subtool(&n);
                }
            }
        });
        ui.label(
            RichText::new("Viewport shows the active subtool. Merge is a boolean union on the active level; split keeps only the active level.")
                .size(10.5)
                .color(theme::faint()),
        );
        if let Some(i) = select {
            self.subtool_name.clear();
            self.select_subtool(i);
        }
        if let Some((i, v)) = toggle {
            self.set_subtool_visible(i, v);
        }
        if let Some(i) = merge {
            self.merge_subtool(i);
        }
        if let Some(i) = remove {
            self.remove_subtool(i);
        }
    }

    /// Morph layer controls: one row per layer (select, mute, strength, bake, remove) and an
    /// Add layer button. Compact enough to stay inside the Subtools tab at 900 px height.
    fn ui_layers(&mut self, ui: &mut Ui) {
        theme::section_label(ui, "Sculpt layers");
        ui.add_space(2.0);
        let info = match &self.doc {
            Some(d) => d.layers_info(),
            None => {
                ui.label(
                    RichText::new("No sculpt open.")
                        .size(12.0)
                        .color(theme::faint()),
                );
                return;
            }
        };
        let mut select: Option<Option<usize>> = None;
        let mut mute: Option<(usize, bool)> = None;
        let mut strength: Option<(usize, f32)> = None;
        let mut bake: Option<usize> = None;
        let mut remove: Option<usize> = None;
        let mut rename: Option<(usize, String)> = None;
        let mut mov: Option<(usize, usize)> = None;
        let n = info.layers.len();
        for l in &info.layers {
            let border = if l.selected {
                theme::brand()
            } else {
                theme::line()
            };
            egui::Frame::NONE
                .fill(theme::surface_2())
                .corner_radius(CornerRadius::same(6))
                .stroke(Stroke::new(1.0_f32, border))
                .inner_margin(Margin::same(8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let sel = ui
                            .add(
                                egui::Button::new(
                                    RichText::new(format!("#{}", l.index + 1)).size(11.0),
                                )
                                .selected(l.selected)
                                .min_size(Vec2::new(30.0, 20.0)),
                            )
                            .on_hover_text("Select this layer to record strokes into it (click again to edit the base field)");
                        if sel.clicked() {
                            select = Some(if l.selected { None } else { Some(l.index) });
                        }
                        if theme::icon_button(
                            ui,
                            if l.muted { "circle-slash" } else { "circle" },
                            if l.muted {
                                "Unmute this layer"
                            } else {
                                "Mute this layer"
                            },
                            l.muted,
                            true,
                        )
                        .clicked()
                        {
                            mute = Some((l.index, !l.muted));
                        }
                        if theme::icon_button(
                            ui,
                            "arrow-up",
                            "Move this layer up",
                            false,
                            l.index > 0,
                        )
                        .clicked()
                        {
                            mov = Some((l.index, l.index - 1));
                        }
                        if theme::icon_button(
                            ui,
                            "arrow-down",
                            "Move this layer down",
                            false,
                            l.index + 1 < n,
                        )
                        .clicked()
                        {
                            mov = Some((l.index, l.index + 1));
                        }
                        if theme::icon_button(
                            ui,
                            "download",
                            "Bake this layer into the base field",
                            false,
                            true,
                        )
                        .clicked()
                        {
                            bake = Some(l.index);
                        }
                        if theme::icon_button(
                            ui,
                            "trash",
                            "Remove this layer and its effect",
                            false,
                            true,
                        )
                        .clicked()
                        {
                            remove = Some(l.index);
                        }
                    });
                    ui.horizontal(|ui| {
                        let mut name = l.name.clone();
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut name)
                                .desired_width(120.0)
                                .font(egui::TextStyle::Small),
                        );
                        if resp.lost_focus() && name.trim() != l.name {
                            rename = Some((l.index, name));
                        }
                        if !l.on_active_level {
                            ui.label(
                                RichText::new("*lvl")
                                    .size(10.5)
                                    .color(theme::warning()),
                            );
                        }
                        if l.muted {
                            ui.label(
                                RichText::new("muted")
                                    .size(10.5)
                                    .color(theme::faint()),
                            );
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Opacity")
                                .size(11.5)
                                .color(theme::muted()),
                        );
                        let mut s = l.strength.clamp(0.0, 1.0);
                        if ui
                            .add(
                                egui::Slider::new(&mut s, 0.0..=1.0)
                                    .show_value(true)
                                    .fixed_decimals(2),
                            )
                            .on_hover_text("Layer opacity: dial the sculpted detail down and up")
                            .changed()
                        {
                            strength = Some((l.index, s));
                        }
                    });
                });
            ui.add_space(4.0);
        }
        ui.horizontal(|ui| {
            let add = theme::action_button(ui, "stack-add", "Add layer", false, true);
            self.control_rects.insert("add_layer", add.rect);
            if add.clicked() {
                self.add_layer("");
            }
            if ui
                .small_button("Base")
                .on_hover_text("Select no layer: strokes edit the base field")
                .clicked()
            {
                self.select_layer(None);
            }
            if ui
                .small_button("Bake all")
                .on_hover_text("Bake every layer into the base field")
                .clicked()
            {
                let ids: Vec<usize> = (0..n).rev().collect();
                for i in ids {
                    self.bake_layer(i);
                }
            }
        });
        ui.label(
            RichText::new("Select a layer, then sculpt on its level: strokes are recorded into the layer at full opacity. Dial the opacity slider or mute it to compare with the base. Layers are saved in the .gouge project.")
                .size(10.5)
                .color(theme::faint()),
        );
        if let Some(i) = select {
            self.select_layer(i);
        }
        if let Some((i, m)) = mute {
            self.set_layer_muted(i, m);
        }
        if let Some((i, s)) = strength {
            self.set_layer_strength(i, s);
        }
        if let Some((i, name)) = rename {
            self.rename_layer(i, &name);
        }
        if let Some((from, to)) = mov {
            self.move_layer(from, to);
        }
        if let Some(i) = bake {
            self.bake_layer(i);
        }
        if let Some(i) = remove {
            self.remove_layer(i);
        }
    }

    fn ui_polygroups(&mut self, ui: &mut Ui) {
        theme::section_label(ui, "Polygroup & mask");
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Group").size(12.0).color(theme::muted()));
            ui.add(
                egui::DragValue::new(&mut self.group_id)
                    .range(1..=255)
                    .speed(0.1),
            );
            ui.label(RichText::new("Radius").size(12.0).color(theme::muted()));
            ui.add(
                egui::DragValue::new(&mut self.group_radius)
                    .range(0.02..=0.5)
                    .speed(0.005)
                    .fixed_decimals(2),
            );
        });
        let groups = self
            .doc
            .as_ref()
            .map(|d| d.groups_info())
            .unwrap_or_default();
        if groups.is_empty() {
            ui.label(
                RichText::new("No polygroups on the active level.")
                    .size(11.0)
                    .color(theme::faint()),
            );
        } else {
            let text = groups
                .iter()
                .map(|g| format!("{}:{} cells", g.group, g.cells))
                .collect::<Vec<_>>()
                .join("  ");
            ui.label(RichText::new(text).size(11.0).color(theme::muted()));
        }
        ui.horizontal(|ui| {
            if ui
                .small_button("Paint at cursor")
                .on_hover_text("Paint the group around the cursor (hover the viewport)")
                .clicked()
            {
                if let Some(w) = self.cursor_world {
                    let g = self.group_id;
                    let r = self.group_radius;
                    self.paint_group_at(w, r, g);
                } else {
                    self.set_status(
                        StatusKind::Warn,
                        "Hover the viewport over the surface first.",
                    );
                }
            }
            if ui
                .small_button("Fill surface")
                .on_hover_text("Fill the group on every surface cell from the cursor")
                .clicked()
            {
                if let Some(w) = self.cursor_world.or_else(|| {
                    self.mesh.as_ref().and_then(|m| {
                        m.bounds()
                            .map(|(lo, hi)| (Vec3::from_array(lo) + Vec3::from_array(hi)) * 0.5)
                    })
                }) {
                    let g = self.group_id;
                    self.fill_group_at(w, g);
                } else {
                    self.set_status(StatusKind::Warn, "No surface to fill.");
                }
            }
            if ui.small_button("Clear groups").clicked() {
                self.clear_groups();
            }
        });
        ui.horizontal(|ui| {
            if ui.small_button("Mask group").clicked() {
                let g = self.group_id;
                self.mask_by_group(g, false);
            }
            if ui.small_button("Mask inverse").clicked() {
                let g = self.group_id;
                self.mask_by_group(g, true);
            }
        });
        ui.horizontal(|ui| {
            if ui.small_button("Grow").clicked() {
                self.grow_mask(1);
            }
            if ui.small_button("Shrink").clicked() {
                self.shrink_mask(1);
            }
            if ui.small_button("Invert mask").clicked() {
                self.invert_mask();
            }
            if ui.small_button("Clear mask").clicked() {
                self.clear_mask();
            }
        });
        if let Some(doc) = &self.doc {
            theme::kv_row(
                ui,
                "Mask blocks",
                &theme::fmt_count(doc.volume.stats().mask_blocks),
            );
        }
    }

    fn ui_retopo(&mut self, ui: &mut Ui) {
        theme::section_label(ui, "Retopology");
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Target quads")
                    .size(12.0)
                    .color(theme::muted()),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("{}", self.retopo_target))
                        .size(12.0)
                        .color(theme::text())
                        .family(FontFamily::Monospace),
                );
            });
        });
        ui.add(
            egui::Slider::new(&mut self.retopo_target, 100..=20000)
                .logarithmic(true)
                .show_value(false)
                .trailing_fill(true),
        );
        ui.horizontal(|ui| {
            ui.label(RichText::new("Curvature").size(12.0).color(theme::muted()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("{:.2}", self.retopo_curvature))
                        .size(12.0)
                        .color(theme::text())
                        .family(FontFamily::Monospace),
                );
            });
        });
        ui.add(
            egui::Slider::new(&mut self.retopo_curvature, 0.0..=1.0)
                .show_value(false)
                .trailing_fill(true),
        );
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.guide_mode, RichText::new("Guide tool").size(12.0))
                .on_hover_text("Drag on the surface to add a guide polyline; guides keep vertices near them (density steer, no explicit edge loops).");
            if ui.small_button("Clear guides").clicked() {
                self.clear_guides();
            }
        });
        ui.label(
            RichText::new(format!("{} guide(s) drawn", self.guides.len()))
                .size(11.0)
                .color(theme::faint()),
        );
        ui.horizontal(|ui| {
            if ui.button("Run retopo").clicked() {
                self.run_retopo();
            }
            if ui
                .add_enabled(
                    self.retopo_result.is_some(),
                    egui::Button::new("Export OBJ"),
                )
                .clicked()
            {
                let base = self
                    .path
                    .as_ref()
                    .and_then(|p| p.parent().map(|d| d.to_path_buf()))
                    .unwrap_or_else(|| PathBuf::from("."));
                let stem = self
                    .doc
                    .as_ref()
                    .map(|d| d.name.replace(' ', "_"))
                    .unwrap_or_else(|| "retopo".to_owned());
                let out = base.join(format!("{stem}_retopo.obj"));
                let s = out.display().to_string();
                self.export_retopo(&s);
            }
        });
        if let Some(st) = self.retopo_stats() {
            theme::kv_row(
                ui,
                "Quads",
                &format!("{} ({:.1}%)", st.quads, st.quad_percent),
            );
            theme::kv_row(ui, "Triangles", &format!("{}", st.triangles));
            theme::kv_row(ui, "Faces", &format!("{}", st.faces));
            theme::kv_row(ui, "Vertices", &format!("{}", st.vertices));
            theme::kv_row(
                ui,
                "Mean distance",
                &format!("{:.6}", st.mean_surface_distance),
            );
            theme::kv_row(
                ui,
                "Max distance",
                &format!("{:.6}", st.max_surface_distance),
            );
            theme::kv_row(ui, "Boundary edges", &format!("{}", st.boundary_edges));
            theme::kv_row(ui, "Retopo res", &format!("{:.0} v/unit", st.retopo_res));
        } else {
            ui.label(
                RichText::new("No retopology mesh yet. Quad-dominant output; edge-loop flow is partial (density is steered by curvature and guides).")
                    .size(10.5)
                    .color(theme::faint()),
            );
        }
    }

    /// Draw the in-progress seam path (blue) and lasso loop (amber) over the viewport.
    fn paint_tool_overlays(&self, painter: &egui::Painter, rect: Rect) {
        let draw_path = |pts: &[Vec3], color: Color32, closed: bool| {
            let screen: Vec<Pos2> = pts
                .iter()
                .filter_map(|&w| self.project_world(w, rect))
                .collect();
            if screen.len() < 2 {
                return;
            }
            let mut pairs: Vec<(Pos2, Pos2)> = screen.windows(2).map(|w| (w[0], w[1])).collect();
            if closed {
                pairs.push((*screen.last().unwrap(), screen[0]));
            }
            for (a, b) in &pairs {
                painter.line_segment(
                    [*a, *b],
                    Stroke::new(5.0_f32, theme::alpha(theme::bg(), 170)),
                );
            }
            for (a, b) in &pairs {
                painter.line_segment([*a, *b], Stroke::new(2.25_f32, color));
            }
            for p in &screen {
                painter.circle_filled(*p, 2.2, color);
            }
        };
        if let Some(pts) = &self.seam_drag {
            draw_path(pts, Color32::from_rgb(0x38, 0x8B, 0xFD), false);
        }
        if let Some(pts) = &self.margin_drag {
            draw_path(
                pts,
                if self.margin_tool == MarginTool::Erase {
                    Color32::from_rgb(0xF8, 0x51, 0x49)
                } else {
                    Color32::from_rgb(0x3F, 0xB9, 0x50)
                },
                false,
            );
        }
        if let Some(pts) = &self.cage_drag {
            draw_path(pts, Color32::from_rgb(0xF5, 0x9E, 0x0B), false);
        }
        if let Some(pts) = &self.lasso_drag {
            draw_path(pts, Color32::from_rgb(0xF5, 0x9E, 0x0B), true);
        }
    }

    /// Draw the selected curve over the viewport: sampled spline, control points, draft
    /// points of a new curve and, in Edit handles mode, the selected point's handle knobs.
    fn paint_curve_overlay(&self, painter: &egui::Painter, rect: Rect) {
        let Some(doc) = &self.doc else {
            return;
        };
        if self.curve_tool == CurveTool::None {
            return;
        }
        // Draft points of a new curve.
        for &p in &self.curve_draft {
            if let Some(pp) = self.project_world(p, rect) {
                painter.circle_filled(pp, 5.5, theme::surface());
                painter.circle_stroke(pp, 5.5, Stroke::new(2.0_f32, theme::brand()));
            }
        }
        let Some(ci) = self.curve_index() else {
            return;
        };
        let curve = &doc.curves()[ci];
        let preview = self.curve_preview(curve);
        let sampled = sample_curve(&preview).unwrap_or_default();
        let screen: Vec<Option<Pos2>> = sampled
            .iter()
            .map(|&w| self.project_world(w, rect))
            .collect();
        // Dark halo first so the curve reads on light and dark surfaces.
        for pair in screen.windows(2) {
            if let (Some(a), Some(b)) = (pair[0], pair[1]) {
                painter.line_segment([a, b], Stroke::new(5.0_f32, theme::alpha(theme::bg(), 160)));
            }
        }
        for pair in screen.windows(2) {
            if let (Some(a), Some(b)) = (pair[0], pair[1]) {
                painter.line_segment([a, b], Stroke::new(2.25_f32, theme::brand()));
            }
        }
        // Control points.
        for (i, pt) in preview.points.iter().enumerate() {
            let Some(pp) = self.project_world(pt.position(), rect) else {
                continue;
            };
            let selected = self.curve_selected_point == Some(i);
            let half = if selected { 5.0 } else { 3.5 };
            let r = Rect::from_center_size(pp, Vec2::splat(half * 2.0));
            painter.rect_filled(
                r,
                CornerRadius::same(2),
                if selected {
                    theme::brand()
                } else {
                    theme::surface()
                },
            );
            painter.rect_stroke(
                r,
                CornerRadius::same(2),
                Stroke::new(1.5_f32, theme::brand()),
                StrokeKind::Inside,
            );
        }
        // Tangent handles of the selected point (Edit handles mode).
        if self.curve_tool == CurveTool::Edit {
            if let Some(sp) = self.curve_selected_point {
                if sp < preview.points.len() {
                    let base = preview.points[sp].position();
                    if let Some(pb) = self.project_world(base, rect) {
                        for (out, explicit) in [
                            (false, preview.points[sp].has_in()),
                            (true, preview.points[sp].has_out()),
                        ] {
                            let world = Self::curve_handle_knob(&preview, sp, out);
                            let Some(ph) = self.project_world(world, rect) else {
                                continue;
                            };
                            painter.line_segment(
                                [pb, ph],
                                Stroke::new(3.0_f32, theme::alpha(theme::bg(), 170)),
                            );
                            painter.line_segment([pb, ph], Stroke::new(1.25_f32, theme::text()));
                            if explicit {
                                painter.circle_filled(ph, 5.5, theme::brand());
                                painter.circle_stroke(ph, 5.5, Stroke::new(1.5_f32, theme::bg()));
                            } else {
                                painter.circle_filled(ph, 5.5, theme::bg());
                                painter.circle_stroke(
                                    ph,
                                    5.5,
                                    Stroke::new(1.75_f32, theme::brand()),
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    fn viewport_panel(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(theme::bg()).inner_margin(Margin::same(12)))
            .show(ctx, |ui| {
                let avail = ui.available_size();
                let (rect, response) = ui.allocate_exact_size(avail, Sense::click_and_drag());
                self.viewport_rect = Some(rect);
                let painter = ui.painter_at(rect);

                // Drop hint while files hover over the window.
                if ui.input(|i| !i.raw.hovered_files.is_empty()) {
                    painter.rect_filled(
                        rect,
                        CornerRadius::same(12),
                        theme::alpha(theme::surface(), 225),
                    );
                    painter.rect_stroke(
                        rect,
                        CornerRadius::same(12),
                        Stroke::new(1.5_f32, theme::brand()),
                        StrokeKind::Inside,
                    );
                    painter.text(
                        rect.center(),
                        Align2::CENTER_CENTER,
                        "Drop a .gouge document or an .obj mesh to open it",
                        FontId::new(15.0, FontFamily::Proportional),
                        theme::text(),
                    );
                }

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
                        if self.curve_tool == CurveTool::Edit {
                            // Hit test at the press origin: egui starts a drag only after the
                            // pointer has moved a few pixels past the press.
                            let press = ui
                                .ctx()
                                .input(|i| i.pointer.press_origin())
                                .unwrap_or(pos);
                            self.curve_edit_begin(press, rect);
                        } else if self.curve_tool == CurveTool::Draw {
                            // Drawing is click based; a drag in Draw mode does nothing.
                        } else if self.seam_tool {
                            self.seam_begin(pos, rect);
                        } else if self.seam_pick || self.stitch_pick {
                            // Edge picking works on clicks, not drags.
                        } else if self.margin_tool != MarginTool::None {
                            self.margin_begin(pos, rect);
                        } else if self.cage_mesh_push {
                            self.cage_begin(pos, rect);
                        } else if self.lasso_tool {
                            self.lasso_begin(pos, rect);
                        } else if self.guide_mode {
                            self.guide_begin(pos, rect);
                        } else if self.colour_mode {
                            self.colour_begin(pos, rect);
                        } else {
                            self.begin_stroke(pos, rect);
                        }
                    }
                } else if response.dragged_by(PointerButton::Primary)
                    && (self.spline_drag.is_some()
                        || self.drag.is_some()
                        || self.guide_drag.is_some()
                        || self.seam_drag.is_some()
                        || self.margin_drag.is_some()
                        || self.cage_drag.is_some()
                        || self.lasso_drag.is_some()
                        || self.colour_drag.is_some())
                {
                    if let Some(pos) = response.interact_pointer_pos() {
                        if self.spline_drag.is_some() {
                            self.curve_edit_update(pos, rect);
                        } else if self.seam_drag.is_some() {
                            self.seam_update(pos, rect);
                        } else if self.margin_drag.is_some() {
                            self.margin_update(pos, rect);
                        } else if self.cage_drag.is_some() {
                            self.cage_update(pos, rect);
                        } else if self.lasso_drag.is_some() {
                            self.lasso_update(pos, rect);
                        } else if self.guide_mode {
                            self.guide_update(pos, rect);
                        } else if self.colour_mode {
                            self.colour_update(pos, rect);
                        } else {
                            let world = self.drag_world(pos, rect);
                            self.update_stroke(world);
                        }
                    }
                }
                if response.drag_stopped() {
                    if self.spline_drag.is_some() {
                        self.curve_edit_end();
                    } else if self.seam_drag.is_some() {
                        self.seam_end();
                    } else if self.margin_drag.is_some() {
                        self.margin_end();
                    } else if self.cage_drag.is_some() {
                        self.cage_end();
                    } else if self.lasso_drag.is_some() {
                        self.lasso_end();
                    } else if self.guide_drag.is_some() {
                        self.guide_end();
                    } else if self.colour_drag.is_some() {
                        self.colour_end();
                    } else {
                        self.end_stroke();
                    }
                }
                // Curve tools work on plain clicks: Draw places a control point, Edit selects
                // the nearest control point of the selected curve.
                if response.clicked() {
                    if let Some(pos) = response.interact_pointer_pos() {
                        if self.stitch_pick {
                            self.stitch_pick_click(pos, rect);
                        } else if self.seam_pick {
                            self.pick_seam_click(pos, rect);
                        } else {
                            match self.curve_tool {
                                CurveTool::Draw => self.curve_draw_click(pos, rect),
                                CurveTool::Edit => self.curve_edit_click(pos, rect),
                                CurveTool::None => {}
                            }
                        }
                    }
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

                // Curve overlay: spline, control points and (in Edit handles mode) the tangent
                // handles of the selected point.
                self.paint_curve_overlay(&painter, rect);
                // Seam and lasso tool paths while a drag is in progress.
                self.paint_tool_overlays(&painter, rect);

                // Brush cursor ring (hidden while a curve, seam or lasso tool is active).
                if let (Some(pos), Some(world)) = (hover, self.cursor_world) {
                    if self.curve_tool == CurveTool::None
                        && !self.seam_tool
                        && !self.seam_pick
                        && !self.stitch_pick
                        && !self.lasso_tool
                        && (!dragging
                            || self.drag.is_some()
                            || self.margin_drag.is_some()
                            || self.cage_drag.is_some())
                    {
                        let eye = self.camera.eye();
                        let dist = (world - eye).length().max(0.05);
                        let px_per_unit = rect.height() * 0.5 / ((self.camera.fov_y * 0.5).tan() * dist);
                        let ring_world = if self.margin_tool != MarginTool::None {
                            self.margin_radius
                        } else {
                            self.radius
                        };
                        let r = (ring_world * px_per_unit).clamp(3.0, rect.width().max(rect.height()));
                        let col = if dragging { theme::brand() } else { theme::alpha(theme::text(), 150) };
                        painter.circle_stroke(pos, r, Stroke::new(1.25_f32, col));
                        painter.circle_filled(pos, 1.6, col);
                    }
                }

                // Corner hint, above the camera preset row along the bottom edge.
                let hint = if self.margin_tool == MarginTool::Paint {
                    "Margin paint  Drag across the surface to paint per-vertex bake margins     Esc  Close tool"
                } else if self.margin_tool == MarginTool::Erase {
                    "Margin erase  Drag across the surface to erase painted margins     Esc  Close tool"
                } else if self.cage_mesh_push {
                    "Cage push  Drag across the surface to push the cage mesh     Esc  Close tool"
                } else if self.stitch_pick {
                    "Stitch edge  Click an edge on the first island, then an edge on the second     Esc  Close tool"
                } else if self.seam_tool {
                    "Seam tool  Drag across the surface to paint seam edges     Esc  Close tool"
                } else if self.seam_pick {
                    "Pick edge  Click an edge to add it as a seam     Esc  Close tool"
                } else if self.lasso_tool {
                    "Lasso  Drag a loop around the region to select     Esc  Close tool"
                } else {
                    match self.curve_tool {
                    CurveTool::Draw => {
                        if !self.curve_draft.is_empty() {
                            "Draw curve  Click the surface to place the next point     Esc  Close tool"
                        } else if self.curve_new || self.curve_count() == 0 {
                            "Draw curve  Click the surface to place the first point     Esc  Close tool"
                        } else {
                            "Draw curve  Click the surface to add a point     Esc  Close tool"
                        }
                    }
                    CurveTool::Edit => {
                        "Edit handles  Drag a control point or a handle knob     Right drag  Orbit     Wheel  Zoom"
                    }
                    CurveTool::None => {
                        "Left drag  Sculpt     Right drag  Orbit     Shift + right / Middle  Pan     Wheel  Zoom"
                    }
                    }
                };
                let hint_pos = Pos2::new(rect.left() + 14.0, rect.bottom() - 46.0);
                painter.text(
                    hint_pos,
                    Align2::LEFT_BOTTOM,
                    hint,
                    FontId::new(11.0, FontFamily::Proportional),
                    theme::alpha(theme::muted(), 190),
                );
                // Top-left chip.
                let chip_rect = Rect::from_min_size(Pos2::new(rect.left() + 14.0, rect.top() + 14.0), Vec2::new(118.0, 24.0));
                painter.rect_filled(chip_rect, CornerRadius::same(12), theme::alpha(theme::surface(), 200));
                painter.rect_stroke(chip_rect, CornerRadius::same(12), Stroke::new(1.0_f32, theme::alpha(theme::line_strong(), 200)), StrokeKind::Inside);
                let (ico, _) = (Pos2::new(chip_rect.left() + 14.0, chip_rect.center().y), 0);
                draw_icon(&painter, Rect::from_center_size(ico, Vec2::splat(13.0)), brush_icon(self.brush), theme::text(), 1.5);
                painter.text(
                    Pos2::new(chip_rect.left() + 27.0, chip_rect.center().y),
                    Align2::LEFT_CENTER,
                    format!("{}  {:.2}", self.brush.name(), self.radius),
                    FontId::new(11.0, FontFamily::Proportional),
                    theme::text(),
                );

                // Busy state: extraction runs on a worker thread while the last mesh stays visible.
                if self.extracting.is_some() {
                    let t = ctx.input(|i| i.time);
                    let chip = Rect::from_min_size(
                        Pos2::new(rect.right() - 14.0 - 172.0, rect.top() + 14.0),
                        Vec2::new(172.0, 24.0),
                    );
                    painter.rect_filled(chip, CornerRadius::same(12), theme::alpha(theme::surface(), 215));
                    painter.rect_stroke(
                        chip,
                        CornerRadius::same(12),
                        Stroke::new(1.0_f32, theme::alpha(theme::info(), 170)),
                        StrokeKind::Inside,
                    );
                    let center = Pos2::new(chip.left() + 15.0, chip.center().y);
                    let a0 = ((t * 1.6) % 1.0) as f32 * std::f32::consts::TAU;
                    let arc: Vec<Pos2> = (0..=12)
                        .map(|k| {
                            let a = a0 + k as f32 / 12.0 * 2.2;
                            center + Vec2::new(a.cos(), a.sin()) * 5.0
                        })
                        .collect();
                    painter.add(egui::Shape::line(arc, Stroke::new(1.6_f32, theme::info())));
                    painter.text(
                        Pos2::new(chip.left() + 27.0, chip.center().y),
                        Align2::LEFT_CENTER,
                        "Extracting mesh",
                        FontId::new(11.0, FontFamily::Proportional),
                        theme::text(),
                    );
                }

                // Camera presets and the wireframe toggle along the bottom-left of the viewport.
                let btn_h = 24.0;
                let row_y = rect.bottom() - 14.0 - btn_h;
                let mut bx = rect.left() + 14.0;
                for (label, yaw, pitch) in [
                    ("Front", 0.0_f32, 0.0_f32),
                    ("3/4", 0.62, 0.20),
                    ("Side", std::f32::consts::FRAC_PI_2, 0.0),
                    ("Back", std::f32::consts::PI, 0.0),
                    ("Top", 0.0, 1.40),
                ] {
                    let w = 50.0;
                    let r = Rect::from_min_size(Pos2::new(bx, row_y), Vec2::new(w, btn_h));
                    let active = (self.camera.yaw - yaw).abs() < 0.01
                        && (self.camera.pitch - pitch).abs() < 0.01;
                    let resp = ui.put(
                        r,
                        egui::Button::new(
                            RichText::new(label)
                                .size(11.0)
                                .color(if active { theme::text() } else { theme::muted() }),
                        )
                        .fill(theme::alpha(theme::surface(), 205))
                        .corner_radius(CornerRadius::same(12))
                        .stroke(Stroke::new(
                            1.0_f32,
                            theme::alpha(
                                if active {
                                    theme::brand()
                                } else {
                                    theme::line_strong()
                                },
                                200,
                            ),
                        )),
                    );
                    if resp.clicked() {
                        self.camera.yaw = yaw;
                        self.camera.pitch = pitch;
                        self.viewport_dirty = true;
                    }
                    bx += w + 6.0;
                }
                {
                    let w = 58.0;
                    let r = Rect::from_min_size(Pos2::new(bx + 6.0, row_y), Vec2::new(w, btn_h));
                    let active = self.wireframe;
                    let resp = ui.put(
                        r,
                        egui::Button::new(
                            RichText::new("Wire")
                                .size(11.0)
                                .color(if active { theme::text() } else { theme::muted() }),
                        )
                        .fill(theme::alpha(theme::surface(), 205))
                        .corner_radius(CornerRadius::same(12))
                        .stroke(Stroke::new(
                            1.0_f32,
                            theme::alpha(
                                if active {
                                    theme::brand()
                                } else {
                                    theme::line_strong()
                                },
                                200,
                            ),
                        )),
                    )
                    .on_hover_text("Draw the triangle edges over the shaded mesh");
                    if resp.clicked() {
                        self.wireframe = !self.wireframe;
                        self.viewport_dirty = true;
                    }
                }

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
            theme::alpha(theme::text(), 220),
            theme::bg(),
        );
        painter.text(
            center + Vec2::new(0.0, -48.0),
            Align2::CENTER_CENTER,
            "Start a sculpt",
            FontId::new(20.0, FontFamily::Proportional),
            theme::text(),
        );
        painter.text(
            center + Vec2::new(0.0, -22.0),
            Align2::CENTER_CENTER,
            "Pick a starter shape, or open a .gouge document.",
            FontId::new(13.0, FontFamily::Proportional),
            theme::muted(),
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
                    theme::surface_3()
                } else {
                    theme::surface()
                },
            );
            painter.rect_stroke(
                r,
                CornerRadius::same(8),
                Stroke::new(
                    1.0_f32,
                    if hovered {
                        theme::line_strong()
                    } else {
                        theme::line()
                    },
                ),
                StrokeKind::Inside,
            );
            draw_icon(
                painter,
                Rect::from_center_size(Pos2::new(r.left() + 22.0, r.center().y), Vec2::splat(15.0)),
                icon,
                theme::text(),
                1.5,
            );
            painter.text(
                Pos2::new(r.left() + 38.0, r.center().y),
                Align2::LEFT_CENTER,
                label,
                FontId::new(13.0, FontFamily::Proportional),
                theme::text(),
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
            theme::text()
        } else {
            theme::muted()
        };
        painter.text(
            r.center(),
            Align2::CENTER_CENTER,
            "or open a .gouge file  (Ctrl+O), or drop one here",
            FontId::new(12.0, FontFamily::Proportional),
            col,
        );
        if response.clicked() {
            self.native_open_dialog();
        }
    }

    fn dialog_window(&mut self, ctx: &egui::Context) {
        let Some(dialog) = self.dialog else { return };
        let mut close = false;
        let mut confirm = false;
        egui::Window::new("New sculpt")
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .min_width(420.0)
            .max_width(420.0)
            .frame(
                egui::Frame::NONE
                    .fill(theme::surface())
                    .stroke(Stroke::new(1.0_f32, theme::line_strong()))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::same(18)),
            )
            .show(ctx, |ui| match dialog {
                Dialog::New => {
                    ui.label(
                        RichText::new("Starter shape")
                            .size(12.0)
                            .color(theme::muted()),
                    );
                    ui.horizontal_wrapped(|ui| {
                        for (i, shape) in SHAPE_NAMES.iter().enumerate() {
                            if segment_button(ui, &capitalize(shape), self.new_shape == i).clicked()
                            {
                                self.new_shape = i;
                            }
                        }
                    });
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Resolution").size(12.0).color(theme::muted()));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(format!("{:.0} voxels per unit", self.new_res))
                                    .size(12.0)
                                    .color(theme::text())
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
                        .color(theme::faint()),
                    );
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if theme::action_button(ui, "check", "Create", true, true).clicked() {
                                confirm = true;
                            }
                            if theme::action_button(ui, "x", "Cancel", false, true).clicked() {
                                close = true;
                            }
                        });
                    });
                }
            });
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            close = true;
        }
        if confirm {
            let shape = SHAPE_NAMES[self.new_shape.min(SHAPE_NAMES.len() - 1)];
            let res = self.new_res;
            self.create_document(shape, res);
            close = true;
        }
        if close {
            self.dialog = None;
        }
    }
}

/// Insert a control point at `(x, y)` into sorted curve points (max 16). Returns the index of
/// the new point, or the index of an endpoint when `x` lands on one. Points nearer than 0.02
/// in x to an existing point are not added.
fn insert_curve_point(points: &mut Vec<[f32; 2]>, x: f32, y: f32) -> Option<usize> {
    if points.len() < 2 {
        return None;
    }
    if x <= 0.02 {
        return Some(0);
    }
    if x >= 0.98 {
        return Some(points.len() - 1);
    }
    if points.iter().any(|p| (p[0] - x).abs() < 0.02) {
        return points.iter().position(|p| (p[0] - x).abs() < 0.02);
    }
    if points.len() >= CURVE_MAX_POINTS {
        return None;
    }
    let idx = points
        .iter()
        .position(|p| p[0] > x)
        .unwrap_or(points.len() - 1);
    points.insert(idx, [x, y.clamp(0.0, 1.0)]);
    Some(idx)
}

/// Five control points that reproduce a named falloff preset in the curve editor.
fn preset_curve_points(f: Falloff) -> Vec<[f32; 2]> {
    [0.0, 0.25, 0.5, 0.75, 1.0]
        .iter()
        .map(|&x| [x, f.weight(x)])
        .collect()
}

/// A tighter segment button for rows of five (for example the falloff presets) inside the
/// 268 px inspector column.
fn compact_segment_button(ui: &mut Ui, label: &str, selected: bool) -> egui::Response {
    let font = FontId::new(11.5, FontFamily::Proportional);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), theme::text());
    let width = (galley.size().x + 12.0).max(40.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 26.0), Sense::click());
    let fill = if selected || response.hovered() {
        theme::surface_3()
    } else {
        theme::surface_2()
    };
    ui.painter().rect_filled(rect, CornerRadius::same(8), fill);
    let stroke_col = if selected {
        theme::line_strong()
    } else {
        theme::line()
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
        if selected {
            theme::text()
        } else {
            theme::muted()
        },
    );
    response
}

fn segment_button(ui: &mut Ui, label: &str, selected: bool) -> egui::Response {
    let font = FontId::new(12.0, FontFamily::Proportional);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), theme::text());
    let width = (galley.size().x + 20.0).max(44.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 28.0), Sense::click());
    let fill = if selected || response.hovered() {
        theme::surface_3()
    } else {
        theme::surface_2()
    };
    ui.painter().rect_filled(rect, CornerRadius::same(8), fill);
    let stroke_col = if selected {
        theme::line_strong()
    } else {
        theme::line()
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
        if selected {
            theme::text()
        } else {
            theme::muted()
        },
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
