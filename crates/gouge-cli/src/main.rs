//! `gouge`: headless command-line interface for the Gouge sculpt engine.

use clap::{Args, Parser, Subcommand};
use glam::Vec3;
use gouge_core::bake::{AoDenoiseMode, AoQualityPreset, CageMode, DEFAULT_AO_SAMPLES};
use gouge_core::brush::BrushKind;
use gouge_core::doc::{DynamicTopology, RemeshOptions, SculptDoc, StrokeSpec};
use gouge_core::imageio::ExrCompression;
use gouge_core::uv::{parse_udim, udim_label, MAX_UDIM_TILES, UV_ISLAND_LIMIT};
use gouge_core::{
    bake_maps, build_shape, encode_gif_with, encode_webp_anim, encode_webp_anim_lossy,
    image_blockout, load_blockout_image, load_doc, prompt_blockout, provider_blockout, save_doc,
    voxelize_mesh, webp_preset, write_bake_files, BakeFormat, BakeOptions, BakeView, BlockoutInfo,
    BrushParams, CageBakeOptions, ClipMode, CurveEdit, CurvePoint, DeformAxis, DeformerKind,
    Falloff, FalloffCurve, NormalSpace, SelectMode, ShellOptions, ShellSource, SplineCurve,
    ThicknessOptions, UvBakeOptions, UvLayout, UvOptions, Volume, WebpPreset, CAGE_MAP_NAMES,
    CURVE_DEFAULT_SAMPLES, SHAPE_NAMES, UV_MAP_NAMES, WEBP_QUALITY_MAX, WEBP_QUALITY_MIN,
};
use gouge_mesh::{
    auto_cage, cage_inflate, cage_push, cage_smooth, edit_island, ensure_tri_island,
    measure_uv_distortion, merge_islands_resolved, pick_seam_edge, pick_seam_edge_in_view,
    repack_uv, set_island_tile, stitch_edges_resolved, strong_pack_uv, CageHigh, IslandEdit, Mesh,
    PackCost, PackCostWeights, ResolveStats, RetopoOptions, StrongPackOptions, UvDistortionReport,
    UvPackOptions,
};
use gouge_render::{
    render_orbit_frames, render_turntable_frames, turntable_axis_valid, Camera, LineSeg, Material,
    RenderSettings, Renderer, SceneMesh, TURNTABLE_AXES,
};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Instant;

#[derive(Parser, Debug)]
#[command(
    name = "gouge",
    version,
    about = "Gouge: headless sculpt engine for tens of millions of polygons",
    long_about = "Gouge sculpts a sparse voxel distance field, extracts a dual-contouring triangle mesh, and renders it with wgpu. Commands cover documents, brush strokes, remeshing, OBJ import/export, viewport renders, batch scripts and an MCP server."
)]
struct Cli {
    /// Worker threads for field edits, remesh and extraction (default: all cores, or GOUGE_THREADS)
    #[arg(long, global = true, value_name = "N")]
    threads: Option<usize>,
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Create a new document from a built-in starter shape
    New(NewArgs),
    /// Open a document and print its summary
    Open(OpenArgs),
    /// Report polygon count, bounds, resolution and memory use
    Info(InfoArgs),
    /// Apply sculpt brush strokes from a JSON spec or inline points
    Brush(BrushArgs),
    /// Resample the active level to a new resolution
    Remesh(RemeshArgs),
    /// Add a higher multires level at twice the top level resolution
    Subdivide(LevelReadArgs),
    /// Show the multires level stack and the active level
    Levels(LevelReadArgs),
    /// Switch the active multires level (0 = base)
    SetLevel(SetLevelArgs),
    /// Delete every multires level above the active one
    DeleteHigher(LevelReadArgs),
    /// Delete every multires level below the active one (the active level becomes the base)
    DeleteLower(LevelReadArgs),
    /// Show or change mirror symmetry planes and radial symmetry copies
    Symmetry(SymmetryArgs),
    /// List the morph layers of the active subtool
    Layers(JsonPathArgs),
    /// Add a morph layer on the active level and select it for stroke recording
    LayerAdd(LayerAddArgs),
    /// Select the layer that records strokes (omit --layer to select none)
    LayerSelect(LayerSelectArgs),
    /// Set a layer's strength (-1 to 1) and re-evaluate its level
    LayerStrength(LayerStrengthArgs),
    /// Mute or unmute a layer
    LayerMute(LayerMuteArgs),
    /// Remove a layer and take its effect out of the level
    LayerRemove(LayerIndexArgs),
    /// Bake a layer's current effect into the base field and remove the layer
    LayerBake(LayerIndexArgs),
    /// Move a sculpt layer to a new position in the layer stack
    LayerMove(LayerMoveArgs),
    /// Lasso select surface cells, copy selection to the mask or copy the mask to the selection
    Select(SelectArgs),
    /// Paint seam edges along a surface stroke, list or clear them
    Seam(SeamArgs),
    /// Unwrap the active level's mesh into UV islands and save the layout in the document
    Unwrap(UnwrapArgs),
    /// Show, list, activate or remove saved UV sets of the active subtool
    Uv(UvArgs),
    /// Merge two UV islands that share a mesh seam edge into one chart
    UvMerge(UvMergeArgs),
    /// Stitch two selected edges across two UV islands into one chart
    UvStitch(UvStitchArgs),
    /// Report per-island and total angle and area distortion of a saved UV set
    UvResolve(UvResolveArgs),
    /// Paint, erase, clear or report the per-vertex bake margins of the active subtool
    Margin(MarginArgs),
    /// Edit, reset or report the editable cage mesh of the active subtool
    Cage(CageArgs),
    /// List the subtools of a document
    Subtools(JsonPathArgs),
    /// Add a subtool from a built-in shape and make it active
    SubtoolAdd(SubtoolAddArgs),
    /// Switch the active subtool
    SubtoolSelect(IndexArgs),
    /// Rename a subtool
    SubtoolRename(RenameArgs),
    /// Set the material of a subtool
    SubtoolMaterial(SubtoolMaterialArgs),
    /// Show or hide a subtool
    SubtoolVisible(VisibleArgs),
    /// Duplicate the active subtool
    SubtoolDuplicate(JsonPathArgs),
    /// Remove a subtool
    SubtoolRemove(IndexArgs),
    /// Merge a subtool into the active subtool
    SubtoolMerge(IndexArgs),
    /// Split a polygroup off the active subtool into a new subtool
    SubtoolSplit(GroupArgs),
    /// Paint a polygroup into surface cells along points
    GroupPaint(GroupPaintArgs),
    /// Fill a polygroup on the whole connected surface of the active level
    GroupFill(GroupFillArgs),
    /// List polygroups on the active level
    Groups(JsonPathArgs),
    /// Remove all polygroup labels on the active level
    GroupClear(JsonPathArgs),
    /// Build the protection mask from a polygroup
    MaskGroup(MaskGroupArgs),
    /// Grow the protection mask by cell layers
    MaskGrow(StepsArgs),
    /// Shrink the protection mask by cell layers
    MaskShrink(StepsArgs),
    /// Blur the protection mask with a 6-neighbour box filter (soft edges)
    MaskBlur(StepsArgs),
    /// Mask every surface cell of the active level
    MaskAll(JsonPathArgs),
    /// Invert the protection mask
    MaskInvert(JsonPathArgs),
    /// Remove every mask block
    MaskClear(JsonPathArgs),
    /// Export the protection mask through the UV layout to an 8-bit grey PNG
    MaskExport(MaskExportArgs),
    /// Import a painted mask PNG through the UV layout into the protection mask
    MaskImport(MaskImportArgs),
    /// List, add, edit, remove or bake non-destructive deformers (bend, twist, taper, squash)
    Deform(DeformArgs),
    /// Extract a new shell subtool from a masked or painted region with thickness and smoothing
    ExtractShell(ExtractShellArgs),
    /// Check thickness and cavity on the active level and report thin regions
    ThicknessCheck(ThicknessCheckArgs),
    /// Add, list, edit, sculpt along or remove a surface spline curve
    Curve(CurveArgs),
    /// Show or change dynamic topology (automatic in-place refinement during strokes)
    DynTopo(DynTopoArgs),
    /// Paint polypaint colour on the surface along points
    Paint(PaintArgs),
    /// Fill the whole surface or one polygroup with a colour
    PaintFill(PaintFillArgs),
    /// Remove every polypaint colour block on the active level
    PaintClear(JsonPathArgs),
    /// Read the polypaint colour at a point on the surface
    PickColor(PickColorArgs),
    /// Mask surface cells with concave curvature above a threshold
    MaskCavity(MaskCavityArgs),
    /// Insert a starter shape or OBJ mesh into the active level
    InsertMesh(InsertMeshArgs),
    /// Build a coarse base volume from a text prompt or a sketch/image (offline; hosted optional)
    Blockout(BlockoutArgs),
    /// Build a curvature-driven quad-dominant retopology mesh from the active level
    Retopo(RetopoArgs),
    /// Voxelize an OBJ mesh into a new .gouge document
    Import(ImportArgs),
    /// Export the extracted mesh as OBJ, PLY or STL
    Export(ExportArgs),
    /// Render the sculpt to a PNG with the wgpu viewport renderer
    Render(RenderArgs),
    /// Render a rotating turntable as a PNG sequence and an animated GIF
    Turntable(TurntableArgs),
    /// Bake normal, ambient occlusion, cavity, curvature, thickness and colour maps from the
    /// active level: world projection or UV layout, 8/16-bit PNG or EXR
    Bake(BakeArgs),
    /// Run a JSON batch script of steps in one process
    Batch(BatchArgs),
    /// Run the built-in MCP server over stdio
    Mcp,
}

#[derive(Args, Debug)]
struct NewArgs {
    /// Output .gouge path
    path: PathBuf,
    /// Starter shape: sphere, cube, head or blob
    #[arg(long, default_value = "blob")]
    shape: String,
    /// Voxels per world unit
    #[arg(long, default_value_t = 128.0)]
    res: f32,
    /// Document name
    #[arg(long)]
    name: Option<String>,
    /// Overwrite an existing file
    #[arg(long)]
    force: bool,
    /// Enable X mirror symmetry
    #[arg(long)]
    symmetry_x: bool,
    /// Enable Y mirror symmetry
    #[arg(long)]
    symmetry_y: bool,
    /// Enable Z mirror symmetry
    #[arg(long)]
    symmetry_z: bool,
    /// Radial symmetry copies around the Y axis (1 = off, 2 to 32)
    #[arg(long, value_name = "N")]
    radial: Option<u32>,
}

#[derive(Args, Debug)]
struct OpenArgs {
    path: PathBuf,
}

#[derive(Args, Debug)]
struct InfoArgs {
    path: PathBuf,
    /// Print JSON instead of text
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct BrushArgs {
    path: PathBuf,
    /// Brush: draw, inflate, smooth, flatten, clay, trim, polish, pinch, grab, mask, unmask,
    /// hpolish, planar, trim-outer, trim-inner, clip-curve or flatten-plane
    #[arg(long, default_value = "draw")]
    brush: String,
    /// Stroke points as "x,y,z;x,y,z" in world space
    #[arg(long)]
    points: Option<String>,
    /// JSON stroke spec file (see docs/CLI.md)
    #[arg(long)]
    stroke: Option<PathBuf>,
    /// Brush radius in world units
    #[arg(long, default_value_t = 0.1)]
    radius: f32,
    /// Brush strength, -1 to 1 (negative carves with inflate, flatten, pinch and smooth)
    #[arg(long, default_value_t = 0.5)]
    strength: f32,
    /// Falloff: smooth, linear, dome, sharp or curve
    #[arg(long, default_value = "smooth")]
    falloff: String,
    /// Control points for --falloff curve as "x:y,x:y,..." (2 to 16 points, x from 0 to 1)
    #[arg(long, value_name = "POINTS", allow_hyphen_values = true)]
    falloff_curve: Option<String>,
    /// Dab spacing as a fraction of the radius
    #[arg(long, default_value_t = 0.25)]
    spacing: f32,
    /// Mirror the stroke across the X = 0 plane for this command
    #[arg(long)]
    symmetry_x: bool,
    /// Mirror the stroke across the Y = 0 plane for this command
    #[arg(long)]
    symmetry_y: bool,
    /// Mirror the stroke across the Z = 0 plane for this command
    #[arg(long)]
    symmetry_z: bool,
    /// Radial copies around the Y axis for this command (1 turns radial symmetry off)
    #[arg(long, value_name = "N")]
    radial: Option<u32>,
    /// Lazy mouse radius in world units: the brush stays this far behind the cursor (0 = off)
    #[arg(long, default_value_t = 0.0)]
    lazy: f32,
    /// Clip-curve mode for the clip-curve brush: plane (whole-solid half-space cut, default)
    /// or stroke (dabs along the path, works with dynamic topology, symmetry and layers)
    #[arg(long, value_name = "MODE")]
    clip_mode: Option<String>,
    /// Enable dynamic topology on the document before the stroke: the active level refines in
    /// place on the fly when the brush is finer than the voxel grid and keeps its sculpt layers
    #[arg(long)]
    dyn_topo: bool,
    /// Minimum voxels across the brush radius for --dyn-topo (1.5 to 32)
    #[arg(long, value_name = "F")]
    dyn_min_radius_voxels: Option<f32>,
    /// Highest resolution --dyn-topo may refine to, in voxels per world unit (16 to 8192)
    #[arg(long, value_name = "F")]
    dyn_max_res: Option<f32>,
    /// Disable the document X symmetry for this command
    #[arg(long, conflicts_with = "symmetry_x")]
    no_symmetry_x: bool,
    /// Print JSON instead of text
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct SymmetryArgs {
    path: PathBuf,
    /// Mirror across the X = 0 plane (true or false)
    #[arg(long, action = clap::ArgAction::Set)]
    x: Option<bool>,
    /// Mirror across the Y = 0 plane (true or false)
    #[arg(long, action = clap::ArgAction::Set)]
    y: Option<bool>,
    /// Mirror across the Z = 0 plane (true or false)
    #[arg(long, action = clap::ArgAction::Set)]
    z: Option<bool>,
    /// Radial copies around the Y axis (1 = off, 2 to 32)
    #[arg(long, value_name = "N")]
    radial: Option<u32>,
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct RemeshArgs {
    path: PathBuf,
    /// New resolution in voxels per world unit
    #[arg(long, conflicts_with = "voxel_size_mm")]
    res: Option<f32>,
    /// Target voxel size in millimetres (1 world unit = 100 mm)
    #[arg(long, value_name = "MM")]
    voxel_size_mm: Option<f32>,
    /// Light Laplacian smoothing passes after resampling, 0 to 4 (softens seams, softens detail)
    #[arg(long, default_value_t = 0)]
    smooth: u32,
    /// Snap the new grid origin to a whole new voxel (moves the shape by at most half a new voxel)
    #[arg(long)]
    snap_grid: bool,
    /// Project new samples onto the old surface with up to 4 Newton steps (keeps detail sharper;
    /// costs extra field samples per new grid point)
    #[arg(long)]
    project: bool,
    /// Fill small enclosed holes (at most --hole-limit blocks each) and mark them solid
    #[arg(long)]
    fill_holes: bool,
    /// Largest hole in blocks that --fill-holes fills (default 64)
    #[arg(long, value_name = "BLOCKS")]
    hole_limit: Option<usize>,
    /// Print JSON instead of text
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct LevelReadArgs {
    path: PathBuf,
    /// Print JSON instead of text
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct SetLevelArgs {
    path: PathBuf,
    /// Level index to make active (0 = base)
    #[arg(long, value_name = "N")]
    level: usize,
    /// Print JSON instead of text
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct JsonPathArgs {
    path: PathBuf,
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct LayerAddArgs {
    path: PathBuf,
    /// Layer name (default: "layer N")
    #[arg(long)]
    name: Option<String>,
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct LayerSelectArgs {
    path: PathBuf,
    /// Layer index to select and record strokes into
    #[arg(long, value_name = "N")]
    layer: Option<usize>,
    /// Select no layer: strokes edit the base field again
    #[arg(long)]
    none: bool,
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct LayerStrengthArgs {
    path: PathBuf,
    /// Layer index
    #[arg(long, value_name = "N")]
    layer: usize,
    /// Strength from -1.0 to 1.0
    #[arg(long, allow_hyphen_values = true)]
    strength: f32,
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct LayerMuteArgs {
    path: PathBuf,
    /// Layer index
    #[arg(long, value_name = "N")]
    layer: usize,
    /// True mutes the layer, false unmutes it
    #[arg(long, action = clap::ArgAction::Set)]
    muted: bool,
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct LayerIndexArgs {
    path: PathBuf,
    /// Layer index
    #[arg(long, value_name = "N")]
    layer: usize,
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct LayerMoveArgs {
    path: PathBuf,
    /// Layer index to move
    #[arg(long, value_name = "N")]
    from: usize,
    /// New position in the layer stack (0 = first layer)
    #[arg(long, value_name = "N")]
    to: usize,
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct SelectArgs {
    /// Input .gouge document
    path: PathBuf,
    /// Closed world-space lasso loop as "x,y,z;x,y,z;..." (at least three points)
    #[arg(long, allow_hyphen_values = true)]
    points: Option<String>,
    /// How the lasso combines with the selection: replace, add or subtract
    #[arg(long, default_value = "replace")]
    mode: String,
    /// Feather ramp width in world units from the lasso edge inward (0 = hard edge)
    #[arg(long, default_value_t = 0.0)]
    feather: f32,
    /// Select every surface cell of the active level
    #[arg(long)]
    all: bool,
    /// Clear the selection
    #[arg(long)]
    clear: bool,
    /// Copy the selection into the protection mask
    #[arg(long)]
    to_mask: bool,
    /// Copy the protection mask into the selection
    #[arg(long)]
    from_mask: bool,
    /// Print JSON instead of text
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct SeamArgs {
    /// Input .gouge document
    path: PathBuf,
    /// Surface stroke to paint seam edges along as "x,y,z;x,y,z;..."
    #[arg(long, allow_hyphen_values = true)]
    points: Option<String>,
    /// Paint radius in world units: mesh edges with both ends this close to the stroke become seams
    #[arg(long, default_value_t = 0.05)]
    radius: f32,
    /// Remove every painted seam of the active subtool
    #[arg(long)]
    clear: bool,
    /// List the painted seams of the active subtool
    #[arg(long)]
    list: bool,
    /// Pick the single mesh edge nearest to a ray (use with --origin and --direction)
    #[arg(long)]
    pick: bool,
    /// Ray origin "x,y,z" for --pick
    #[arg(long, value_name = "X,Y,Z", allow_hyphen_values = true)]
    origin: Option<String>,
    /// Ray direction "dx,dy,dz" for --pick
    #[arg(long, value_name = "DX,DY,DZ", allow_hyphen_values = true)]
    direction: Option<String>,
    /// Pick the edge nearest to a point in an orthographic view: front, back, left, right, top or bottom
    #[arg(long)]
    view: Option<String>,
    /// View coordinate for --view picking, 0 = left (1 = right)
    #[arg(long, default_value_t = 0.5, allow_hyphen_values = true)]
    u: f32,
    /// View coordinate for --view picking, 0 = top (1 = bottom)
    #[arg(long, default_value_t = 0.5, allow_hyphen_values = true)]
    v: f32,
    /// Print JSON instead of text
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct UnwrapArgs {
    path: PathBuf,
    /// Seam angle in degrees: an edge whose two faces differ by more than this becomes a seam (15 to 170)
    #[arg(long, default_value_t = 66.0)]
    angle: f32,
    /// Atlas size in pixels used for the texel-density readout (64 to 8192)
    #[arg(long, default_value_t = 1024)]
    atlas: u32,
    /// Island padding in atlas pixels (0 to 32)
    #[arg(long, default_value_t = 2.0)]
    padding: f32,
    /// Iteration cap of the conformal solve (50 to 20000)
    #[arg(long, default_value_t = 4000)]
    iterations: u32,
    /// Write the layout into this UV set (creates the set when it is the next free slot)
    #[arg(long, value_name = "N")]
    set: Option<usize>,
    /// Add the layout as a new UV set and make it active
    #[arg(long)]
    add_set: bool,
    /// Ignore painted seams and use only the automatic dihedral-angle seams
    #[arg(long)]
    no_seams: bool,
    /// Remove every stored UV set instead of unwrapping
    #[arg(long)]
    clear: bool,
    /// Keep islands in their solved orientation while packing (no minimum-area rotation or 90 degree turns)
    #[arg(long)]
    no_rotate: bool,
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct UvArgs {
    path: PathBuf,
    /// Show this UV set instead of the active one
    #[arg(long, value_name = "N")]
    set: Option<usize>,
    /// List every UV set of the active subtool
    #[arg(long)]
    list: bool,
    /// Make this UV set the active set (the set export and baking use by default)
    #[arg(long, value_name = "N")]
    activate: Option<usize>,
    /// Remove this UV set
    #[arg(long, value_name = "N")]
    remove: Option<usize>,
    /// List the islands of the active (or --set) UV set
    #[arg(long)]
    islands: bool,
    /// Move this UV island by --du and --dv (UV units inside its tile)
    #[arg(long = "move", value_name = "ISLAND")]
    move_island: Option<usize>,
    /// Rotate this UV island by --deg degrees around its centre (use with --rotate)
    #[arg(long = "rotate", value_name = "ISLAND")]
    rotate_island: Option<usize>,
    /// Scale this UV island by --factor around its centre (use with --scale)
    #[arg(long = "scale", value_name = "ISLAND")]
    scale_island: Option<usize>,
    /// Horizontal UV offset for --move
    #[arg(long, default_value_t = 0.0, allow_hyphen_values = true)]
    du: f32,
    /// Vertical UV offset for --move
    #[arg(long, default_value_t = 0.0, allow_hyphen_values = true)]
    dv: f32,
    /// Rotation angle in degrees, counter-clockwise, for --rotate
    #[arg(long, default_value_t = 0.0, allow_hyphen_values = true)]
    deg: f32,
    /// Scale factor for --scale (0.01 to 1000)
    #[arg(long, default_value_t = 1.0)]
    factor: f32,
    /// Snap grid step in UV units for --move, --rotate and --scale (0 = no snapping)
    #[arg(long, default_value_t = 0.0, allow_hyphen_values = true)]
    snap: f32,
    /// Repack the islands of the active set into their tiles (margin from --margin-px)
    #[arg(long)]
    pack: bool,
    /// Packing margin in atlas pixels for --pack (0 to 32)
    #[arg(long, default_value_t = 2.0)]
    margin_px: f32,
    /// Pack without rotating islands to their minimum-area rectangle (use with --pack)
    #[arg(long)]
    no_rotate: bool,
    /// Cross-tile pack (use with --pack): pack all islands across the whole used tile grid so islands may span tile borders
    #[arg(long)]
    cross_tile: bool,
    /// Pack with the strong cross-tile packer (use with --pack): cost on fill, distortion and seam length, best of several strategies
    #[arg(long)]
    strong: bool,
    /// Target tiles for --strong: 2, 4 or 8 UDIM tiles, or 0 for the tiles the layout already uses
    #[arg(long, value_name = "N")]
    tiles: Option<u32>,
    /// Assign a UV island to a UDIM tile: use with --tile ISLAND --udim N (1001 to 1100)
    #[arg(long = "tile", value_name = "ISLAND")]
    tile_island: Option<usize>,
    /// UDIM tile number (1001 to 1100) for --tile or --activate-tile
    #[arg(long, value_name = "N")]
    udim: Option<u32>,
    /// Select the active UDIM tile of the active UV set (1001 to 1100)
    #[arg(long, value_name = "N")]
    activate_tile: Option<u32>,
    /// Print JSON instead of text
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct UvMergeArgs {
    /// Input .gouge document
    path: PathBuf,
    /// First UV island of the pair to merge
    #[arg(long, value_name = "ISLAND")]
    island_a: usize,
    /// Second UV island of the pair to merge
    #[arg(long, value_name = "ISLAND")]
    island_b: usize,
    /// Skip the automatic distortion re-solve of the merged chart
    #[arg(long)]
    no_resolve: bool,
    /// Print JSON instead of text
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct UvStitchArgs {
    /// Input .gouge document
    path: PathBuf,
    /// First picked edge as TRI:SLOT (slot 0 = v0-v1, 1 = v1-v2, 2 = v2-v0)
    #[arg(long, value_name = "TRI:SLOT")]
    edge_a: String,
    /// Second picked edge as TRI:SLOT, from another island
    #[arg(long, value_name = "TRI:SLOT")]
    edge_b: String,
    /// Skip the automatic distortion re-solve of the stitched chart
    #[arg(long)]
    no_resolve: bool,
    /// Print JSON instead of text
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct UvResolveArgs {
    /// Input .gouge document
    path: PathBuf,
    /// UV set to report (default: the active set)
    #[arg(long, value_name = "N")]
    set: Option<usize>,
    /// Print JSON instead of text
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct MarginArgs {
    /// Input .gouge document
    path: PathBuf,
    /// Brush points as "x,y,z;x,y,z;..." (paint or erase when --erase is set)
    #[arg(long, allow_hyphen_values = true)]
    points: Option<String>,
    /// Brush radius in world units
    #[arg(long, default_value_t = 0.1)]
    radius: f32,
    /// Painted bake margin in world units, -0.5 to 0.5
    #[arg(long, default_value_t = 0.0, allow_hyphen_values = true)]
    value: f32,
    /// Erase painted margins inside the brush instead of painting
    #[arg(long)]
    erase: bool,
    /// Remove every painted bake margin
    #[arg(long)]
    clear: bool,
    /// Fallback bake margin used by unpainted vertices, -0.5 to 0.5
    #[arg(long, default_value_t = 0.0, allow_hyphen_values = true)]
    fallback: f32,
    /// Print JSON instead of text
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct CageArgs {
    /// Input .gouge document
    path: PathBuf,
    /// Push the cage along the low normals around --points
    #[arg(long)]
    push: bool,
    /// Laplacian smooth the cage
    #[arg(long)]
    smooth: bool,
    /// Inflate the cage along the low normals by --delta
    #[arg(long)]
    inflate: bool,
    /// Deflate the cage along the low normals by --delta
    #[arg(long)]
    deflate: bool,
    /// Reset the cage to the automatic offset shell
    #[arg(long)]
    reset: bool,
    /// Report the cage mesh state
    #[arg(long)]
    info: bool,
    /// Brush points as "x,y,z;x,y,z;..." for --push
    #[arg(long, allow_hyphen_values = true)]
    points: Option<String>,
    /// Brush radius in world units for --push
    #[arg(long, default_value_t = 0.1)]
    radius: f32,
    /// Offset in world units for --push, --inflate and --deflate
    #[arg(long, default_value_t = 0.02, allow_hyphen_values = true)]
    delta: f32,
    /// Smoothing passes for --smooth
    #[arg(long, default_value_t = 1)]
    iterations: u32,
    /// Laplacian factor for --smooth, 0 to 1
    #[arg(long, default_value_t = 0.5)]
    factor: f32,
    /// Cage envelope in world units used when the cage is initialised from the auto offset shell
    #[arg(long, default_value_t = 0.05)]
    envelope: f32,
    /// Fallback bake margin for unpainted vertices when building the auto cage, -0.5 to 0.5
    #[arg(long, default_value_t = 0.0, allow_hyphen_values = true)]
    fallback_margin: f32,
    /// Print JSON instead of text
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct IndexArgs {
    path: PathBuf,
    #[arg(long, value_name = "N")]
    index: usize,
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct DeformArgs {
    path: PathBuf,
    /// List the deformers of the active subtool
    #[arg(long)]
    list: bool,
    /// Add a deformer: bend, twist, taper or squash
    #[arg(long)]
    kind: Option<String>,
    /// Main axis of the deformer: x, y or z
    #[arg(long)]
    axis: Option<String>,
    /// Strength, -1 to 1 (0 is the identity)
    #[arg(long, allow_hyphen_values = true)]
    strength: Option<f32>,
    /// Change the deformer with this index (with --strength, --axis and/or --kind)
    #[arg(long, value_name = "INDEX")]
    set: Option<usize>,
    /// Remove the deformer with this index
    #[arg(long, value_name = "INDEX")]
    remove: Option<usize>,
    /// Remove every deformer from the active subtool
    #[arg(long)]
    clear: bool,
    /// Bake the deformers into the active and higher multires levels (keeps higher levels)
    #[arg(long)]
    bake: bool,
    /// Print JSON instead of text
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct ExtractShellArgs {
    path: PathBuf,
    /// Shell thickness in world units (1 unit = 100 mm)
    #[arg(long, default_value_t = 0.05)]
    thickness: f32,
    /// Laplacian smoothing passes on the new shell (0 to 4)
    #[arg(long, default_value_t = 1)]
    smooth: u32,
    /// Region source: mask, paint or any
    #[arg(long, default_value = "mask")]
    source: String,
    /// Do not copy the mask, colour, polygroups and active-level layers onto the shell
    #[arg(long)]
    no_copy: bool,
    /// Print JSON instead of text
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct ThicknessCheckArgs {
    path: PathBuf,
    /// Minimum thickness in world units (1 unit = 100 mm)
    #[arg(long, default_value_t = 0.04)]
    min_thickness: f32,
    /// Concave curvature threshold in inverse world units
    #[arg(long, default_value_t = 1.0)]
    cavity_threshold: f32,
    /// Largest thin regions to list
    #[arg(long, default_value_t = 16)]
    max_regions: usize,
    /// Rays cast per surface cell: 1 normal ray plus rays - 1 on a cone (1 to 9)
    #[arg(long, default_value_t = 5)]
    rays: u8,
    /// Half-angle of the ray cone in degrees (0 to 60; 0 = normal ray only)
    #[arg(long, default_value_t = 30.0)]
    cone_deg: f32,
    /// Paint the thin surface cells into the protection mask
    #[arg(long)]
    mark: bool,
    /// Print JSON instead of text
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct CurveArgs {
    path: PathBuf,
    /// Add a curve through these points as "x,y,z;x,y,z" in world space (2 to 64 points)
    #[arg(long, allow_hyphen_values = true)]
    points: Option<String>,
    /// Close the curve: the last point joins the first
    #[arg(long, value_name = "BOOL", num_args = 0..=1, default_missing_value = "true")]
    closed: Option<bool>,
    /// Brush used to sculpt along the curve: draw, inflate, smooth, flatten, clay, trim,
    /// polish, pinch or grab
    #[arg(long)]
    brush: Option<String>,
    /// Brush radius in world units (default 0.1)
    #[arg(long)]
    radius: Option<f32>,
    /// Brush strength, -1 to 1 (default 0.5)
    #[arg(long, allow_hyphen_values = true)]
    strength: Option<f32>,
    /// Falloff: smooth, linear, dome, sharp or curve (default smooth)
    #[arg(long)]
    falloff: Option<String>,
    /// Dab spacing as a fraction of the radius (default 0.25)
    #[arg(long)]
    spacing: Option<f32>,
    /// Samples along each segment between two control points, 1 to 64 (default 12)
    #[arg(long, value_name = "N")]
    samples: Option<u32>,
    /// Curve name
    #[arg(long)]
    name: Option<String>,
    /// Sculpt along a curve: no value (with --points) sculpts the curve added by this command,
    /// a number sculpts the existing curve at that index
    #[arg(long, num_args = 0..=1, default_missing_value = "new", value_name = "INDEX")]
    apply: Option<String>,
    /// List the curves of the active subtool
    #[arg(long)]
    list: bool,
    /// Edit the curve at this index (use with --point, --pos, --in, --out, --add-point,
    /// --remove-point, --closed, --name, --brush, --radius, --strength, --falloff, --spacing,
    /// --samples)
    #[arg(long, value_name = "INDEX")]
    edit: Option<usize>,
    /// Index of the control point that --pos, --in and --out apply to
    #[arg(long, value_name = "I")]
    point: Option<usize>,
    /// New position of the point as "x,y,z"
    #[arg(long, value_name = "X,Y,Z", allow_hyphen_values = true)]
    pos: Option<String>,
    /// New in-handle of the point as "dx,dy,dz" relative to the point position
    #[arg(long = "in", value_name = "DX,DY,DZ", allow_hyphen_values = true)]
    in_handle: Option<String>,
    /// New out-handle of the point as "dx,dy,dz" relative to the point position
    #[arg(long = "out", value_name = "DX,DY,DZ", allow_hyphen_values = true)]
    out_handle: Option<String>,
    /// Insert a control point before INDEX as "INDEX:x,y,z" (append when INDEX is past the end)
    #[arg(long, value_name = "INDEX:X,Y,Z", allow_hyphen_values = true)]
    add_point: Option<String>,
    /// Remove the control point at this index (at least two points must remain)
    #[arg(long, value_name = "I")]
    remove_point: Option<usize>,
    /// Remove the curve at this index
    #[arg(long, value_name = "INDEX")]
    remove: Option<usize>,
    /// Print JSON instead of text
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct DynTopoArgs {
    path: PathBuf,
    /// Turn dynamic topology on
    #[arg(long, conflicts_with = "disable")]
    enable: bool,
    /// Turn dynamic topology off
    #[arg(long)]
    disable: bool,
    /// Voxels required across the brush radius: a finer stroke refines the active level
    /// (1.5 to 32)
    #[arg(long, value_name = "F")]
    min_radius_voxels: Option<f32>,
    /// Highest resolution a stroke may refine to, in voxels per world unit (16 to 8192)
    #[arg(long, value_name = "F")]
    max_res: Option<f32>,
    /// Largest number of refinement steps (each doubles the resolution) per stroke (1 to 4)
    #[arg(long, value_name = "N")]
    max_steps: Option<u32>,
    /// Refine the active level in place once (keeps its sculpt layers)
    #[arg(long)]
    refine: bool,
    /// Print JSON instead of text
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct MaskExportArgs {
    path: PathBuf,
    /// Output directory for mask.png (created when missing)
    #[arg(long)]
    out: PathBuf,
    /// Square PNG size in pixels (16 to 4096)
    #[arg(long, default_value_t = 1024)]
    res: u32,
    /// Print JSON instead of text
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct MaskImportArgs {
    path: PathBuf,
    /// Mask PNG (8-bit grey or RGB; 255 = fully masked, 0 = free)
    #[arg(long)]
    png: PathBuf,
    /// Print JSON instead of text
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct SubtoolAddArgs {
    path: PathBuf,
    /// Starter shape: sphere, cube, head or blob
    #[arg(long, default_value = "sphere")]
    shape: String,
    #[arg(long, default_value_t = 64.0)]
    res: f32,
    #[arg(long)]
    name: Option<String>,
    #[arg(long, default_value = "clay")]
    material: String,
    /// Move the new subtool in world units: "x,y,z"
    #[arg(long, allow_hyphen_values = true)]
    offset: Option<String>,
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct SubtoolMaterialArgs {
    path: PathBuf,
    #[arg(long, value_name = "N")]
    index: usize,
    /// Material: clay, stone, terracotta or graphite
    #[arg(long)]
    material: String,
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct RenameArgs {
    path: PathBuf,
    #[arg(long, value_name = "N")]
    index: usize,
    #[arg(long)]
    name: String,
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct VisibleArgs {
    path: PathBuf,
    #[arg(long, value_name = "N")]
    index: usize,
    #[arg(long, action = clap::ArgAction::Set)]
    visible: bool,
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct GroupArgs {
    path: PathBuf,
    #[arg(long, value_name = "G")]
    group: u8,
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct GroupPaintArgs {
    path: PathBuf,
    #[arg(long, allow_hyphen_values = true)]
    points: String,
    #[arg(long, default_value_t = 0.1)]
    radius: f32,
    #[arg(long, value_name = "G")]
    group: u8,
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct GroupFillArgs {
    path: PathBuf,
    #[arg(long, allow_hyphen_values = true)]
    seed: String,
    #[arg(long, value_name = "G")]
    group: u8,
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct MaskGroupArgs {
    path: PathBuf,
    #[arg(long, value_name = "G")]
    group: u8,
    #[arg(long)]
    invert: bool,
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct StepsArgs {
    path: PathBuf,
    #[arg(long, default_value_t = 1)]
    steps: usize,
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct PaintArgs {
    path: PathBuf,
    /// Stroke points as "x,y,z;x,y,z" in world space
    #[arg(long, allow_hyphen_values = true)]
    points: String,
    /// Brush radius in world units
    #[arg(long, default_value_t = 0.1)]
    radius: f32,
    /// Colour as "#rrggbb" or "r,g,b" (0..1, or 0..255 when any value is above 1)
    #[arg(long)]
    color: String,
    /// Blend strength, 0 to 1
    #[arg(long, default_value_t = 1.0)]
    strength: f32,
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct PaintFillArgs {
    path: PathBuf,
    /// Colour as "#rrggbb" or "r,g,b" (0..1, or 0..255 when any value is above 1)
    #[arg(long)]
    color: String,
    /// Fill only cells of this polygroup (1..255) instead of the whole surface
    #[arg(long)]
    group: Option<u8>,
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct PickColorArgs {
    path: PathBuf,
    /// World point near the surface as "x,y,z"
    #[arg(long, allow_hyphen_values = true)]
    point: String,
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct MaskCavityArgs {
    path: PathBuf,
    /// Concave curvature threshold in inverse world units (1.0 = concave radius of 1 unit)
    #[arg(long, default_value_t = 1.0)]
    threshold: f32,
    /// Mask every other surface cell instead of the concave ones
    #[arg(long)]
    invert: bool,
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct BlockoutArgs {
    /// Output .gouge path; if it exists the blockout is added as a new active subtool
    path: PathBuf,
    /// Text prompt for the offline shape grammar (or the hosted provider)
    #[arg(long)]
    prompt: Option<String>,
    /// Sketch or image file (PNG, PGM or BMP silhouette or grey image)
    #[arg(long)]
    image: Option<PathBuf>,
    /// Hosted provider for a text prompt (only "stability"; needs GOUGE_STABILITY_KEY)
    #[arg(long, value_name = "NAME")]
    provider: Option<String>,
    /// Seed for prompt variation and hosted requests
    #[arg(long, default_value_t = 0)]
    seed: u64,
    /// Voxels per world unit
    #[arg(long, default_value_t = 96.0)]
    res: f32,
    /// Smoothing passes after building, 0 to 4
    #[arg(long, default_value_t = 1)]
    smooth: u32,
    /// Mirror the image blockout across X = 0
    #[arg(long)]
    mirror_x: bool,
    /// Full thickness at depth 1 as a fraction of the largest image side (image mode)
    #[arg(long, default_value_t = 0.45)]
    depth_scale: f32,
    /// Subtool name (default: preset name or "blockout")
    #[arg(long)]
    name: Option<String>,
    /// Print JSON instead of text
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct InsertMeshArgs {
    path: PathBuf,
    /// Starter shape: sphere, cube, cylinder, cone, torus, head or blob
    #[arg(long, conflicts_with = "file")]
    shape: Option<String>,
    /// Saved OBJ mesh to voxelize and insert
    #[arg(long, value_name = "OBJ", conflicts_with = "shape")]
    file: Option<PathBuf>,
    /// World position of the inserted shape "x,y,z"
    #[arg(long, default_value = "0,0,0", allow_hyphen_values = true)]
    at: String,
    /// Scale the largest source dimension to this many world units (default: keep size)
    #[arg(long)]
    size: Option<f32>,
    /// Rotation in degrees "rx,ry,rz" around X, Y and Z
    #[arg(long, default_value = "0,0,0", allow_hyphen_values = true)]
    rotation: String,
    /// Also insert a copy mirrored across X = 0
    #[arg(long)]
    mirror_x: bool,
    /// Skip the join remesh (render the boolean union as is)
    #[arg(long)]
    no_remesh: bool,
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct RetopoArgs {
    path: PathBuf,
    /// Target quad count (50 to 500000); the result is usually 80% to 100% of this
    #[arg(long, default_value_t = 2000)]
    target_quads: usize,
    /// Guide polyline "x,y,z;x,y,z" (repeatable). Guides keep vertices near them, they do not
    /// create edge loops
    #[arg(long, allow_hyphen_values = true)]
    guides: Vec<String>,
    /// Curvature weighting, 0 (uniform) to 1 (strong)
    #[arg(long, default_value_t = 0.5)]
    curvature: f32,
    /// Disable edge-loop guidance for quad pairing (plain greedy pairing)
    #[arg(long)]
    no_loops: bool,
    /// Write the quad-dominant mesh to this .obj or .ply file
    #[arg(long)]
    out: Option<PathBuf>,
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct ImportArgs {
    /// Input OBJ file
    input: PathBuf,
    /// Output .gouge path
    output: PathBuf,
    /// Voxels per world unit
    #[arg(long, default_value_t = 128.0)]
    res: f32,
    /// Overwrite an existing file
    #[arg(long)]
    force: bool,
    /// Print JSON instead of text
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct ExportArgs {
    /// Input .gouge document
    path: PathBuf,
    /// Output mesh path (.obj, .ply or .stl)
    output: PathBuf,
    /// Force a format instead of using the output extension
    #[arg(long)]
    format: Option<String>,
    /// Omit vertex normals from OBJ output
    #[arg(long)]
    no_normals: bool,
    /// QEM decimation target triangle ratio, 0.01 to 1 (for example 0.5 halves the triangles)
    #[arg(long, value_name = "RATIO")]
    decimate: Option<f32>,
    /// Write quad-dominant faces (OBJ and PLY only; about 73% to 89% of faces become quads, STL stays triangles)
    #[arg(long)]
    quads: bool,
    /// Export all visible subtools merged into one mesh instead of only the active subtool
    #[arg(long)]
    all: bool,
    /// Omit the saved UV layout from OBJ output
    #[arg(long)]
    no_uvs: bool,
    /// Print JSON instead of text
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct RenderArgs {
    /// Input .gouge document
    path: PathBuf,
    /// Output PNG path
    #[arg(long)]
    out: PathBuf,
    #[arg(long, default_value_t = 1024)]
    width: u32,
    #[arg(long, default_value_t = 1024)]
    height: u32,
    /// Camera yaw in radians
    #[arg(long)]
    yaw: Option<f32>,
    /// Camera pitch in radians
    #[arg(long)]
    pitch: Option<f32>,
    /// Camera distance in world units
    #[arg(long)]
    distance: Option<f32>,
    /// Material: clay, stone, terracotta or graphite
    #[arg(long, default_value = "clay")]
    material: String,
    /// Supersampling factor (1 to 3)
    #[arg(long, default_value_t = 2)]
    supersample: u32,
    /// Hide the studio floor grid
    #[arg(long)]
    no_floor: bool,
    /// Draw the triangle edges as bright wire lines over the shaded surface
    #[arg(long)]
    wireframe: bool,
    /// Render a retopology mesh of the active level with this target quad count instead of the voxel mesh
    #[arg(long, value_name = "QUADS")]
    retopo: Option<usize>,
    /// View mode: clay (material only), painted (polypaint), mask (mask overlay), polygroup
    /// (polygroup colours) or select (lasso selection overlay)
    #[arg(long, default_value = "clay")]
    view: String,
    /// Material preview: shade with mesh-derived cavity and curvature so the material reacts to
    /// sculpt detail
    #[arg(long)]
    preview: bool,
    /// Cavity darkening strength in material preview (0 to 1)
    #[arg(long, default_value_t = 0.7, allow_hyphen_values = true)]
    cavity: f32,
    /// Curvature ridge highlight strength in material preview (0 to 1)
    #[arg(long, default_value_t = 0.6, allow_hyphen_values = true)]
    curvature: f32,
    /// Draw the painted seam edges as blue overlay lines
    #[arg(long)]
    seams: bool,
    /// Draw the cage wireframe of the low mesh at this envelope (0 to 2 world units) as orange lines
    #[arg(long, value_name = "ENVELOPE")]
    cage: Option<f32>,
    /// Print JSON instead of text
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct TurntableArgs {
    /// Input .gouge document
    path: PathBuf,
    /// Output directory for turntable_000.png ..., turntable.gif and turntable.webp (created when missing)
    #[arg(long, value_name = "DIR")]
    out: PathBuf,
    /// Number of frames around the full turn (1 to 720)
    #[arg(long, default_value_t = 24)]
    frames: u32,
    /// Axis to rotate around: x, y or z
    #[arg(long, default_value = "y")]
    axis: String,
    /// Square frame size in pixels (64 to 2048)
    #[arg(long, default_value_t = 512)]
    res: u32,
    /// Frame width in pixels (overrides --res; default is square)
    #[arg(long)]
    width: Option<u32>,
    /// Frame height in pixels (overrides --res; default is square)
    #[arg(long)]
    height: Option<u32>,
    /// Animation speed in frames per second (1 to 60), used for the GIF frame delay
    #[arg(long, default_value_t = 25)]
    fps: u32,
    /// Start angle in degrees
    #[arg(long, default_value_t = 0.0, allow_hyphen_values = true)]
    start: f32,
    /// Turntable path: spin (the mesh rotates around --axis with a fixed camera) or orbit (the camera moves around the mesh)
    #[arg(long = "path", default_value = "spin")]
    orbit_path: String,
    /// End azimuth in degrees for --path orbit (default: start + 360)
    #[arg(long, allow_hyphen_values = true)]
    end: Option<f32>,
    /// Camera elevation in degrees for --path orbit, -89 to 89
    #[arg(long, default_value_t = 15.0, allow_hyphen_values = true)]
    elevation: f32,
    /// Camera distance from the mesh centre in world units for --path orbit (default: the fitted camera distance at --start)
    #[arg(long, allow_hyphen_values = true)]
    radius: Option<f32>,
    /// GIF palette: global (one palette for all frames) or frame (a 256 colour palette per frame)
    #[arg(long, default_value = "global")]
    gif_palette: String,
    /// Also write an animated lossy (VP8) WebP next to the lossless one as turntable_lossy.webp
    #[arg(long)]
    webp_lossy: bool,
    /// Lossy WebP quality, 50 to 95 (with --webp-lossy or --webp-report; default 75)
    #[arg(long, value_name = "Q")]
    webp_quality: Option<u8>,
    /// Lossy WebP preset: small (50), web (75) or quality (90)
    #[arg(long, value_name = "NAME")]
    webp_preset: Option<String>,
    /// Encode GIF, lossless WebP and lossy WebP at the Small, Web and Quality presets in one run and report the bytes
    #[arg(long)]
    webp_report: bool,
    /// Material: clay, stone, terracotta or graphite
    #[arg(long, default_value = "clay")]
    material: String,
    /// View mode: clay, painted, mask, polygroup or select
    #[arg(long, default_value = "clay")]
    view: String,
    /// Supersampling factor (1 to 3)
    #[arg(long, default_value_t = 1)]
    supersample: u32,
    /// Hide the studio floor grid
    #[arg(long)]
    no_floor: bool,
    /// Print JSON instead of text
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct BakeArgs {
    /// Input .gouge document
    path: PathBuf,
    /// Output directory for the baked maps (created when missing)
    #[arg(long, value_name = "DIR")]
    out: PathBuf,
    /// Bake space: world (orthographic projection, normal/ao/cavity), uv (into the active saved
    /// UV layout; run `gouge unwrap` first) or cage (high-to-low from the low mesh's cage to a
    /// higher multires level or `--high-mesh`; normal, ao, curvature)
    #[arg(long, default_value = "world")]
    space: String,
    /// Output size in pixels for maps without their own --map-res, 16 to 4096 (square)
    #[arg(long, default_value_t = 1024)]
    res: u32,
    /// Output format (UV and cage space): png (8-bit), png16 (16-bit), exr (half-float OpenEXR) or exr32 (32-bit float OpenEXR)
    #[arg(long, default_value = "png")]
    format: String,
    /// Cage projection mode: ray (one ray per texel, the v1.7.0 cage) or offset (offset-shell projection with several rays)
    #[arg(long, default_value = "ray")]
    cage_mode: String,
    /// Per-vertex bake margin in world units, -0.5 to 0.5 (offset-shell cage mode; positive pushes the shell out, negative pulls it in)
    #[arg(long, default_value_t = 0.0, allow_hyphen_values = true)]
    margin: f32,
    /// Rays cast from each offset-shell point, 1 to 9 (offset-shell cage mode)
    #[arg(long, default_value_t = 5)]
    cage_rays: u32,
    /// Half-angle of the offset-shell ray cone in degrees, 0 to 60 (offset-shell cage mode)
    #[arg(long, default_value_t = 20.0)]
    cage_cone: f32,
    /// Trace cone-traced ambient occlusion from --ao-samples rays inside a cone instead of the 12-direction horizon estimate
    #[arg(long)]
    ao_cone: bool,
    /// Named cone-traced AO quality preset: default (32 samples), quality (64) or high (128)
    #[arg(long, default_value = "default")]
    ao_preset: String,
    /// Rays traced per texel in cone-traced AO (1 to 256; default 32; overridden by --ao-preset quality/high)
    #[arg(long)]
    ao_samples: Option<u32>,
    /// Half-angle of the AO sample cone in degrees (0 to 90; 90 samples the full hemisphere)
    #[arg(long, default_value_t = 60.0)]
    ao_cone_deg: f32,
    /// Denoise passes over a cone-traced AO map (0 to 4)
    #[arg(long, default_value_t = 1)]
    ao_denoise: u32,
    /// AO denoise filter: blur (3 x 3 weighted average) or bilateral (5 x 5 edge-preserving filter)
    #[arg(long, default_value = "bilateral")]
    ao_denoise_mode: String,
    /// EXR compression for float EXR outputs: none, zip or zips
    #[arg(long, default_value = "none")]
    exr_compression: String,
    /// Write tiled EXR files with this square tile edge in pixels (16 to 4096; default scanlines)
    #[arg(long, value_name = "N")]
    exr_tiles: Option<u32>,
    /// Per-tile resolution override for multi-tile bakes as UDIM:RES, e.g. "1002=2048" (repeatable)
    #[arg(long, value_name = "UDIM=RES")]
    tile_res: Vec<String>,
    /// Normal map space (UV space): tangent or object
    #[arg(long, default_value = "tangent")]
    normal_space: String,
    /// Orthographic view (world space): front, back, right, left, top or bottom
    #[arg(long, default_value = "front")]
    view: String,
    /// Comma list of maps to bake. World: normal, ao, cavity, all (default normal,ao,cavity).
    /// UV: normal, ao, cavity, curvature, thickness, color, ao_wide, curvature_wide, all
    /// (default normal,ao,cavity,curvature,thickness). Cage: normal, ao, curvature, all
    /// (default all three)
    #[arg(long)]
    maps: Option<String>,
    /// Per-map resolution overrides for UV baking, e.g. "normal=2048,ao=1024"
    #[arg(long, value_name = "MAP=RES")]
    map_res: Option<String>,
    /// Edge bleed in pixels around UV islands (0 to 32)
    #[arg(long, default_value_t = 4)]
    padding: u32,
    /// Hemisphere directions sampled for ambient occlusion (1 to 64)
    #[arg(long, default_value_t = 12)]
    ao_directions: u32,
    /// Distance samples along each AO direction (1 to 16)
    #[arg(long, default_value_t = 6)]
    ao_steps: u32,
    /// AO trace length in voxels of the active level
    #[arg(long, default_value_t = 16.0)]
    ao_radius_voxels: f32,
    /// Sphere radius of the cavity and curvature Laplacian, in voxels
    #[arg(long, default_value_t = 4.0)]
    cavity_radius_voxels: f32,
    /// Steps of the inward thickness march in UV space (1 to 256)
    #[arg(long, default_value_t = 64)]
    thickness_steps: u32,
    /// March length of the thickness map in voxels of the active level
    #[arg(long, default_value_t = 48.0)]
    thickness_max: f32,
    /// UV set used for UV and cage baking (default: the active set)
    #[arg(long, value_name = "N")]
    uv_set: Option<usize>,
    /// Cage envelope in world units (cage space): the ray starts at surface + normal * envelope (0 to 2)
    #[arg(long, default_value_t = 0.05)]
    envelope: f32,
    /// High multires level for cage baking (default: the highest level)
    #[arg(long, value_name = "N")]
    high_level: Option<usize>,
    /// Separate high mesh (OBJ) for cage baking; supports the normal map only
    #[arg(long, value_name = "PATH")]
    high_mesh: Option<PathBuf>,
    /// Selective bake: AO, cavity and curvature only change texels inside the lasso selection
    #[arg(long)]
    select: bool,
    /// Also bake the wide-radius AO map `ao_wide` (UV space)
    #[arg(long)]
    ao_wide: bool,
    /// Also bake the wide-radius curvature map `curvature_wide` (UV space)
    #[arg(long)]
    curvature_wide: bool,
    /// AO trace length of the wide AO map in voxels of the active level
    #[arg(long, default_value_t = 64.0)]
    ao_wide_radius: f32,
    /// Laplacian radius of the wide curvature map in voxels of the active level
    #[arg(long, default_value_t = 16.0)]
    curvature_wide_radius: f32,
    /// Per-material output naming (UV and cage space): {map}_{material}_{udim}.{ext} (single-tile layouts use _1001)
    #[arg(long, value_name = "NAME")]
    material: Option<String>,
    /// UV space: shade every mirrored island pair directly instead of baking one side and reusing it
    #[arg(long)]
    no_mirror_reuse: bool,
    /// Print JSON instead of text
    #[arg(long)]
    json: bool,
}

#[derive(Args, Debug)]
struct BatchArgs {
    /// Batch script JSON file, or "-" for stdin
    script: String,
}

fn peak_rss_bytes() -> Option<u64> {
    let text = std::fs::read_to_string("/proc/self/status").ok()?;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("VmHWM:") {
            let kb: u64 = rest.split_whitespace().next()?.parse().ok()?;
            return Some(kb * 1024);
        }
    }
    None
}

fn parse_points(text: &str) -> Result<Vec<Vec3>, String> {
    let mut out = Vec::new();
    for chunk in text.split(';') {
        let chunk = chunk.trim();
        if chunk.is_empty() {
            continue;
        }
        let parts: Vec<&str> = chunk.split(',').collect();
        if parts.len() != 3 {
            return Err(format!("bad point '{chunk}' (expected x,y,z)"));
        }
        let mut v = [0.0f32; 3];
        for i in 0..3 {
            v[i] = parts[i]
                .trim()
                .parse::<f32>()
                .map_err(|_| format!("bad number '{}' in point '{chunk}'", parts[i]))?;
        }
        out.push(Vec3::from_array(v));
    }
    if out.is_empty() {
        return Err("no points given".to_owned());
    }
    Ok(out)
}

fn parse_exr_compression(s: &str) -> Result<ExrCompression, String> {
    match s.to_ascii_lowercase().as_str() {
        "none" => Ok(ExrCompression::None),
        "zip" => Ok(ExrCompression::Zip),
        "zips" => Ok(ExrCompression::Zips),
        other => Err(format!(
            "unknown EXR compression '{other}' (expected none, zip or zips)"
        )),
    }
}

/// Parse one `UDIM=RES` or `UDIM:RES` entry of `--tile-res` / `tile_res`. The tile can be
/// a UDIM label (1001 to 1100) or a tile index (0 to 99).
fn parse_tile_res_entry(s: &str) -> Result<(u32, u32), String> {
    let (tile_text, res_text) = s
        .split_once('=')
        .or_else(|| s.split_once(':'))
        .ok_or_else(|| format!("bad tile resolution '{s}' (expected UDIM=RES, e.g. 1002=2048)"))?;
    let n: u32 = tile_text
        .trim()
        .parse()
        .map_err(|_| format!("bad tile '{tile_text}' in '{s}'"))?;
    let tile = if n >= 1000 {
        parse_udim(n).ok_or_else(|| {
            format!(
                "tile UDIM {n} is outside 1001..={}",
                udim_label(MAX_UDIM_TILES - 1)
            )
        })?
    } else if n < MAX_UDIM_TILES {
        n
    } else {
        return Err(format!(
            "tile {n} is outside 0..{} (or use a UDIM label 1001 to 1100)",
            MAX_UDIM_TILES - 1
        ));
    };
    let res: u32 = res_text
        .trim()
        .parse()
        .map_err(|_| format!("bad resolution '{res_text}' in '{s}'"))?;
    Ok((tile, res))
}

fn parse_tile_res_list(list: &[String]) -> Result<Vec<(u32, u32)>, String> {
    list.iter().map(|s| parse_tile_res_entry(s)).collect()
}

/// Per-tile resolutions of a batch step or MCP argument: a comma string, an array of
/// `"UDIM=RES"` strings or `[UDIM, RES]` pairs, or an object `{ "1002": 2048 }`.
fn step_tile_res(step: &Value) -> Result<Vec<(u32, u32)>, String> {
    fn one_pair(pair: &[Value]) -> Result<(u32, u32), String> {
        let tile_n = pair[0]
            .as_u64()
            .ok_or_else(|| "tile_res tile must be an integer".to_owned())?
            as u32;
        let res = pair[1]
            .as_u64()
            .ok_or_else(|| "tile_res resolution must be an integer".to_owned())?
            as u32;
        let tile = if tile_n >= 1000 {
            parse_udim(tile_n).ok_or_else(|| {
                format!(
                    "tile_res UDIM {tile_n} is outside 1001..={}",
                    udim_label(MAX_UDIM_TILES - 1)
                )
            })?
        } else if tile_n < MAX_UDIM_TILES {
            tile_n
        } else {
            return Err(format!(
                "tile_res tile {tile_n} is outside 0..{}",
                MAX_UDIM_TILES - 1
            ));
        };
        Ok((tile, res))
    }
    match step.get("tile_res") {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::String(s)) => s
            .split(',')
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .map(parse_tile_res_entry)
            .collect(),
        Some(Value::Array(items)) => items
            .iter()
            .map(|v| match v {
                Value::String(s) => parse_tile_res_entry(s),
                Value::Array(a) if a.len() == 2 => one_pair(a),
                _ => Err("each tile_res entry must be \"UDIM=RES\" or [UDIM, RES]".to_owned()),
            })
            .collect(),
        Some(Value::Object(obj)) => obj
            .iter()
            .map(|(k, v)| {
                let n: u32 = k
                    .trim()
                    .parse()
                    .map_err(|_| format!("bad tile '{k}' in tile_res"))?;
                one_pair(&[json!(n), v.clone()])
            })
            .collect(),
        Some(_) => {
            Err("\"tile_res\" must be an object, an array or a \"UDIM=RES,...\" string".to_owned())
        }
    }
}

/// Cone AO samples of a batch step or MCP argument: `ao_preset` overrides `ao_samples` for
/// quality and high; otherwise `ao_samples` is used or `default` when absent.
fn step_ao_samples(step: &Value, default: u32) -> Result<u32, String> {
    let explicit = step
        .get("ao_samples")
        .and_then(Value::as_u64)
        .map(|v| v as u32);
    match step.get("ao_preset").and_then(Value::as_str) {
        Some(p) => resolve_ao_samples(p, explicit),
        None => Ok(explicit.unwrap_or(default)),
    }
}

/// Parse a `TRI:SLOT` picked-edge spec (slot 0 = v0-v1, 1 = v1-v2, 2 = v2-v0).
fn parse_step_ao_denoise(step: &Value) -> Result<AoDenoiseMode, String> {
    match step.get("ao_denoise_mode").and_then(Value::as_str) {
        Some(name) => AoDenoiseMode::parse(name).ok_or_else(|| {
            format!("unknown ao_denoise_mode '{name}' (expected blur or bilateral)")
        }),
        None => Ok(AoDenoiseMode::default()),
    }
}

fn parse_step_exr_compression(step: &Value) -> Result<ExrCompression, String> {
    match step.get("exr_compression").and_then(Value::as_str) {
        Some(name) => parse_exr_compression(name),
        None => Ok(ExrCompression::None),
    }
}

fn parse_edge_spec(s: &str) -> Result<(usize, usize), String> {
    let (tri_text, slot_text) = s
        .split_once(':')
        .ok_or_else(|| format!("bad edge '{s}' (expected TRI:SLOT, e.g. 12:1)"))?;
    let tri: usize = tri_text
        .trim()
        .parse()
        .map_err(|_| format!("bad triangle '{tri_text}' in edge '{s}'"))?;
    let slot: usize = slot_text
        .trim()
        .parse()
        .map_err(|_| format!("bad edge slot '{slot_text}' in edge '{s}'"))?;
    Ok((tri, slot))
}

/// Cone-traced AO samples from the named preset and an optional explicit sample count. The
/// default preset uses the explicit count (or 32); quality and high force 64 and 128.
fn resolve_ao_samples(preset: &str, explicit: Option<u32>) -> Result<u32, String> {
    let p = AoQualityPreset::parse(preset).ok_or_else(|| {
        format!("unknown AO preset '{preset}' (expected default, quality or high)")
    })?;
    Ok(match p {
        AoQualityPreset::Default => explicit.unwrap_or(p.samples()),
        _ => p.samples(),
    })
}

/// Painted per-vertex margins of the active subtool for a cage bake (None = all fallback).
fn doc_margin_values(doc: &SculptDoc) -> Option<Vec<f32>> {
    let margins = doc.bake_margins();
    if margins.is_empty() {
        None
    } else {
        Some(margins.to_vec())
    }
}

/// Edited cage mesh of the active subtool for a cage bake (None = auto offset shell).
fn doc_cage_values(doc: &SculptDoc) -> Option<Vec<[f32; 3]>> {
    let cage = doc.cage_mesh();
    if cage.is_empty() {
        None
    } else {
        Some(cage.to_vec())
    }
}

/// Cage the next edit starts from: the stored edited cage, or the auto offset shell built
/// from the envelope, painted margins and fallback margin.
fn current_cage_mesh(
    doc: &SculptDoc,
    low: &Mesh,
    envelope: f32,
    fallback_margin: f32,
) -> Vec<[f32; 3]> {
    if !doc.cage_mesh().is_empty() {
        doc.cage_mesh().to_vec()
    } else {
        let margins = doc_margin_values(doc);
        auto_cage(low, envelope, margins.as_deref(), fallback_margin)
    }
}

/// Points of a batch step: a "x,y,z;..." string or an array of [x, y, z] numbers.
fn step_points(step: &Value, key: &str) -> Result<Vec<Vec3>, String> {
    match step.get(key) {
        None | Some(Value::Null) => Err(format!("\"{key}\" (points) is required")),
        Some(Value::String(s)) => parse_points(s),
        Some(Value::Array(items)) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                let arr = item
                    .as_array()
                    .filter(|a| a.len() == 3)
                    .ok_or_else(|| format!("each point in \"{key}\" must be [x, y, z]"))?;
                let mut v = [0.0f32; 3];
                for (i, x) in arr.iter().enumerate() {
                    v[i] = x
                        .as_f64()
                        .ok_or_else(|| format!("each point in \"{key}\" must be numbers"))?
                        as f32;
                }
                out.push(Vec3::from_array(v));
            }
            if out.is_empty() {
                return Err(format!("\"{key}\" has no points"));
            }
            Ok(out)
        }
        Some(_) => Err(format!(
            "\"{key}\" must be a string \"x,y,z;...\" or an array of [x,y,z]"
        )),
    }
}

/// Map list of a batch bake step: a comma string or an array of names.
fn step_maps_text(step: &Value, default: &str) -> Result<String, String> {
    match step.get("maps") {
        None | Some(Value::Null) => Ok(default.to_owned()),
        Some(Value::String(s)) => Ok(s.clone()),
        Some(Value::Array(items)) => Ok(items
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(",")),
        Some(_) => Err("\"maps\" must be a string or array".to_owned()),
    }
}

/// Parse "#rrggbb" or "r,g,b" (0..1, or 0..255 when any component is above 1).
fn parse_color(text: &str) -> Result<[f32; 3], String> {
    let t = text.trim();
    let hex = t.strip_prefix('#').unwrap_or(t);
    if !t.contains(',') {
        if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(format!(
                "bad colour '{text}' (expected #rrggbb or r,g,b in 0..1)"
            ));
        }
        let mut out = [0.0f32; 3];
        for i in 0..3 {
            out[i] = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16)
                .map_err(|_| format!("bad colour '{text}'"))? as f32
                / 255.0;
        }
        return Ok(out);
    }
    let parts: Vec<&str> = t.split(',').collect();
    if parts.len() != 3 {
        return Err(format!("bad colour '{text}' (expected r,g,b)"));
    }
    let mut vals = [0.0f32; 3];
    for i in 0..3 {
        vals[i] = parts[i]
            .trim()
            .parse::<f32>()
            .map_err(|_| format!("bad colour component '{}'", parts[i]))?;
        if !vals[i].is_finite() || vals[i] < 0.0 {
            return Err(format!("bad colour component '{}'", parts[i]));
        }
    }
    let scale = if vals.iter().any(|&v| v > 1.0) {
        1.0 / 255.0
    } else {
        1.0
    };
    Ok([
        (vals[0] * scale).clamp(0.0, 1.0),
        (vals[1] * scale).clamp(0.0, 1.0),
        (vals[2] * scale).clamp(0.0, 1.0),
    ])
}

fn color_hex(c: [f32; 3]) -> String {
    format!(
        "#{:02x}{:02x}{:02x}",
        (c[0].clamp(0.0, 1.0) * 255.0).round() as u8,
        (c[1].clamp(0.0, 1.0) * 255.0).round() as u8,
        (c[2].clamp(0.0, 1.0) * 255.0).round() as u8
    )
}

fn parse_vec3(text: &str, what: &str) -> Result<Vec3, String> {
    let pts = parse_points(text).map_err(|e| format!("bad {what}: {e}"))?;
    if pts.len() != 1 {
        return Err(format!("{what} needs exactly one x,y,z point"));
    }
    Ok(pts[0])
}

fn parse_json_points_value(value: &Value) -> Result<Vec3, String> {
    let arr = value
        .as_array()
        .filter(|c| c.len() == 3)
        .ok_or_else(|| "expected [x, y, z]".to_owned())?;
    let mut v = [0.0f32; 3];
    for i in 0..3 {
        v[i] = arr[i]
            .as_f64()
            .ok_or_else(|| "coordinates must be numbers".to_owned())? as f32;
    }
    Ok(Vec3::from_array(v))
}

fn parse_json_points(value: &Value) -> Result<Vec<Vec3>, String> {
    let arr = value
        .as_array()
        .ok_or_else(|| "points must be an array of [x, y, z]".to_owned())?;
    if arr.is_empty() {
        return Err("points must not be empty".to_owned());
    }
    let mut out = Vec::with_capacity(arr.len());
    for p in arr {
        let c = p
            .as_array()
            .filter(|c| c.len() == 3)
            .ok_or_else(|| "each point must be [x, y, z]".to_owned())?;
        let mut v = [0.0f32; 3];
        for i in 0..3 {
            v[i] = c[i]
                .as_f64()
                .ok_or_else(|| "point coordinates must be numbers".to_owned())?
                as f32;
        }
        out.push(Vec3::from_array(v));
    }
    Ok(out)
}

fn mesh_info_json(doc: &mut SculptDoc, mesh: &Mesh, extraction_ms: f64, load_ms: f64) -> Value {
    let stats = doc.volume.stats();
    let subtools = doc.subtools_info();
    let groups = doc.groups_info();
    let paint = doc.color_info();
    let bounds = mesh
        .bounds()
        .map(|(lo, hi)| json!({"min": lo, "max": hi}))
        .unwrap_or(Value::Null);
    json!({
        "name": doc.name,
        "resolution": stats.res,
        "voxel_size": stats.voxel_size,
        "triangles": mesh.triangle_count(),
        "vertices": mesh.vertex_count(),
        "bounds": bounds,
        "voxel_size_mm": gouge_core::doc::voxel_mm_for_res(stats.res),
        "mm_per_unit": gouge_core::MM_PER_UNIT,
        "format_version": gouge_core::fileio::FORMAT_VERSION,
        "symmetry_x": doc.symmetry_x,
        "symmetry_y": doc.symmetry_y,
        "symmetry_z": doc.symmetry_z,
        "radial": doc.radial_count(),
        "active_level": doc.active_level(),
        "level_count": doc.level_count(),
        "deformers": doc.deformers(),
        "active_subtool": doc.active_subtool(),
        "subtools": subtools,
        "groups": groups,
        "paint": paint,
        "undo_depth": doc.undo_depth(),
        "redo_depth": doc.redo_depth(),
        "threads": gouge_core::threads::count(),
        "volume": {
            "active_blocks": stats.active_blocks,
            "solid_blocks": stats.solid_blocks,
            "mask_blocks": stats.mask_blocks,
            "group_blocks": stats.group_blocks,
            "color_blocks": stats.color_blocks,
            "memory_bytes": stats.memory_bytes
        },
        "history_bytes": doc.history_bytes(),
        "history_budget_bytes": doc.history_budget(),
        "extraction_ms": extraction_ms,
        "load_ms": load_ms,
        "peak_memory_bytes": peak_rss_bytes()
    })
}

fn print_info_text(info: &Value) {
    println!("name: {}", info["name"].as_str().unwrap_or(""));
    println!(
        "resolution: {} voxels/unit (voxel size {:.6} units, {:.3} mm)",
        info["resolution"],
        info["voxel_size"].as_f64().unwrap_or(0.0),
        info["voxel_size_mm"].as_f64().unwrap_or(0.0)
    );
    println!("triangles: {}", info["triangles"]);
    println!("vertices: {}", info["vertices"]);
    if let (Some(lo), Some(hi)) = (
        info["bounds"]["min"].as_array(),
        info["bounds"]["max"].as_array(),
    ) {
        println!(
            "bounds: [{:.4}, {:.4}, {:.4}] .. [{:.4}, {:.4}, {:.4}]",
            lo[0].as_f64().unwrap_or(0.0),
            lo[1].as_f64().unwrap_or(0.0),
            lo[2].as_f64().unwrap_or(0.0),
            hi[0].as_f64().unwrap_or(0.0),
            hi[1].as_f64().unwrap_or(0.0),
            hi[2].as_f64().unwrap_or(0.0)
        );
    }
    println!(
        "symmetry: x={} y={} z={} radial={}",
        info["symmetry_x"], info["symmetry_y"], info["symmetry_z"], info["radial"]
    );
    println!(
        "levels: {} (active {})",
        info["level_count"], info["active_level"]
    );
    println!(
        "subtools: {} (active {}: {})",
        info["subtools"]["count"],
        info["subtools"]["active"],
        info["subtools"]["subtools"][info["subtools"]["active"].as_u64().unwrap_or(0) as usize]
            ["name"]
            .as_str()
            .unwrap_or("")
    );
    if let Some(gs) = info["groups"].as_array() {
        if !gs.is_empty() {
            let parts: Vec<String> = gs
                .iter()
                .map(|g| format!("{}:{} cells", g["group"], g["cells"]))
                .collect();
            println!("polygroups: {}", parts.join(", "));
        }
    }
    if info["paint"]["painted"].as_bool().unwrap_or(false) {
        println!(
            "polypaint: {} painted cells, {} colour blocks",
            info["paint"]["painted_cells"], info["paint"]["color_blocks"]
        );
    }
    println!(
        "blocks: {} active, {} solid, {} mask",
        info["volume"]["active_blocks"],
        info["volume"]["solid_blocks"],
        info["volume"]["mask_blocks"]
    );
    println!(
        "volume_memory_bytes: {} ({:.1} MiB)",
        info["volume"]["memory_bytes"],
        info["volume"]["memory_bytes"].as_f64().unwrap_or(0.0) / (1024.0 * 1024.0)
    );
    println!(
        "history: {} undo, {} redo, {} bytes (budget {} bytes)",
        info["undo_depth"], info["redo_depth"], info["history_bytes"], info["history_budget_bytes"]
    );
    println!(
        "threads: {}   mm_per_unit: {}",
        info["threads"], info["mm_per_unit"]
    );
    println!(
        "extraction_ms: {:.1}",
        info["extraction_ms"].as_f64().unwrap_or(0.0)
    );
    println!("load_ms: {:.1}", info["load_ms"].as_f64().unwrap_or(0.0));
    if let Some(peak) = info["peak_memory_bytes"].as_u64() {
        println!(
            "peak_memory_bytes: {} ({:.1} MiB)",
            peak,
            peak as f64 / (1024.0 * 1024.0)
        );
    }
}

fn load_doc_timed(path: &Path) -> Result<(SculptDoc, f64), String> {
    let t = Instant::now();
    let doc = load_doc(path)?;
    Ok((doc, t.elapsed().as_secs_f64() * 1000.0))
}

fn cmd_new(args: NewArgs) -> Result<(), String> {
    if args.path.exists() && !args.force {
        return Err(format!(
            "{} already exists (pass --force to overwrite)",
            args.path.display()
        ));
    }
    let t = Instant::now();
    let volume = build_shape(&args.shape, args.res)?;
    let build_ms = t.elapsed().as_secs_f64() * 1000.0;
    let name = args.name.unwrap_or_else(|| {
        args.path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "Untitled".to_owned())
    });
    let mut doc = SculptDoc::new(name, volume);
    doc.symmetry_x = args.symmetry_x;
    doc.symmetry_y = args.symmetry_y;
    doc.symmetry_z = args.symmetry_z;
    if let Some(r) = args.radial {
        if !(1..=32).contains(&r) {
            return Err("radial must be 1 to 32 (1 turns radial symmetry off)".to_owned());
        }
        doc.radial = r;
    }
    let bytes = save_doc(&doc, &args.path)?;
    let stats = doc.volume.stats();
    println!("Created {}", args.path.display());
    println!("shape: {}", args.shape);
    println!("resolution: {} voxels/unit", stats.res);
    println!(
        "blocks: {} active, {} solid",
        stats.active_blocks, stats.solid_blocks
    );
    println!(
        "volume_memory_bytes: {} ({:.1} MiB)",
        stats.memory_bytes,
        stats.memory_bytes as f64 / (1024.0 * 1024.0)
    );
    println!("file_bytes: {bytes}");
    println!("build_ms: {:.1}", build_ms);
    Ok(())
}

fn cmd_info(args: InfoArgs) -> Result<(), String> {
    let (mut doc, load_ms) = load_doc_timed(&args.path)?;
    let t = Instant::now();
    let mesh = gouge_mesh::extract_doc_mesh(&doc, false);
    let extraction_ms = t.elapsed().as_secs_f64() * 1000.0;
    let info = mesh_info_json(&mut doc, &mesh, extraction_ms, load_ms);
    if args.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&info).map_err(|e| e.to_string())?
        );
    } else {
        print_info_text(&info);
    }
    Ok(())
}

/// Parse `x:y,x:y,...` falloff curve control points.
fn parse_curve_text(text: &str) -> Result<FalloffCurve, String> {
    let mut pts = Vec::new();
    for (i, part) in text.split(',').enumerate() {
        let part = part.trim();
        let (xs, ys) = part
            .split_once(':')
            .ok_or_else(|| format!("falloff curve point {} must be written x:y", i + 1))?;
        let x: f32 = xs
            .trim()
            .parse()
            .map_err(|_| format!("falloff curve point {} has an invalid x", i + 1))?;
        let y: f32 = ys
            .trim()
            .parse()
            .map_err(|_| format!("falloff curve point {} has an invalid y", i + 1))?;
        pts.push((x, y));
    }
    FalloffCurve::from_points(&pts)
}

/// Read a falloff curve from a JSON value: a string `"x:y,..."` or an array of `[x, y]` pairs.
fn curve_from_json(value: Option<&Value>) -> Result<FalloffCurve, String> {
    match value {
        None | Some(Value::Null) => Ok(FalloffCurve::default()),
        Some(Value::String(s)) if s.trim().is_empty() => Ok(FalloffCurve::default()),
        Some(Value::String(s)) => parse_curve_text(s),
        Some(Value::Array(items)) => {
            let mut pts = Vec::with_capacity(items.len());
            for (i, it) in items.iter().enumerate() {
                let pair = it
                    .as_array()
                    .filter(|a| a.len() == 2)
                    .ok_or_else(|| format!("falloff curve point {} must be [x, y]", i + 1))?;
                let x = pair[0]
                    .as_f64()
                    .ok_or_else(|| format!("falloff curve point {} x must be a number", i + 1))?
                    as f32;
                let y = pair[1]
                    .as_f64()
                    .ok_or_else(|| format!("falloff curve point {} y must be a number", i + 1))?
                    as f32;
                pts.push((x, y));
            }
            FalloffCurve::from_points(&pts)
        }
        Some(_) => {
            Err("falloff_curve must be \"x:y,x:y,...\" or an array of [x, y] points".to_owned())
        }
    }
}

fn apply_stroke_args(doc: &mut SculptDoc, args: &Value) -> Result<Value, String> {
    let pts = parse_json_points(args.get("points").ok_or("`points` is required")?)?;
    let brush = args.get("brush").and_then(Value::as_str).unwrap_or("draw");
    let kind = BrushKind::parse(brush).ok_or_else(|| format!("unknown brush '{brush}'"))?;
    let falloff_name = args
        .get("falloff")
        .and_then(Value::as_str)
        .unwrap_or("smooth");
    let falloff =
        Falloff::parse(falloff_name).ok_or_else(|| format!("unknown falloff '{falloff_name}'"))?;
    let curve = curve_from_json(args.get("falloff_curve"))?;
    if falloff == Falloff::Curve && args.get("falloff_curve").is_none_or(Value::is_null) {
        return Err(
            "falloff 'curve' needs falloff_curve points (\"x:y,...\" or [[x, y], ...])".to_owned(),
        );
    }
    let clip_mode = match args.get("clip_mode").and_then(Value::as_str) {
        Some(name) => ClipMode::parse(name)
            .ok_or_else(|| format!("unknown clip mode '{name}' (plane or stroke)"))?,
        None => ClipMode::Plane,
    };
    let sym = doc.symmetry();
    let params = BrushParams {
        kind,
        radius: args.get("radius").and_then(Value::as_f64).unwrap_or(0.1) as f32,
        strength: args.get("strength").and_then(Value::as_f64).unwrap_or(0.5) as f32,
        falloff,
        spacing: args.get("spacing").and_then(Value::as_f64).unwrap_or(0.25) as f32,
        symmetry_x: args
            .get("symmetry_x")
            .and_then(Value::as_bool)
            .unwrap_or(sym.x),
        symmetry_y: args
            .get("symmetry_y")
            .and_then(Value::as_bool)
            .unwrap_or(sym.y),
        symmetry_z: args
            .get("symmetry_z")
            .and_then(Value::as_bool)
            .unwrap_or(sym.z),
        radial: args
            .get("radial")
            .and_then(Value::as_u64)
            .map(|v| (v as u32).clamp(1, 32))
            .unwrap_or(sym.radial),
        lazy: args
            .get("lazy")
            .and_then(Value::as_f64)
            .unwrap_or(0.0)
            .max(0.0) as f32,
        curve,
        clip_mode,
    };
    let t = Instant::now();
    let stats = doc.apply_stroke(&params, &pts)?;
    let mut value = serde_json::to_value(&stats).map_err(|e| e.to_string())?;
    value["ms"] = json!(t.elapsed().as_secs_f64() * 1000.0);
    Ok(value)
}

fn cmd_brush(args: BrushArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    if args.dyn_topo || args.dyn_min_radius_voxels.is_some() || args.dyn_max_res.is_some() {
        let mut dt = doc.dynamic_topology().clone();
        if args.dyn_topo {
            dt.enabled = true;
        }
        if let Some(v) = args.dyn_min_radius_voxels {
            dt.min_radius_voxels = v;
        }
        if let Some(v) = args.dyn_max_res {
            dt.max_res = v;
        }
        doc.set_dynamic_topology(dt)?;
    }
    let mut results = Vec::new();
    if let Some(stroke) = &args.stroke {
        let text = std::fs::read_to_string(stroke)
            .map_err(|e| format!("cannot read {}: {e}", stroke.display()))?;
        let mut spec: StrokeSpec = serde_json::from_str(&text)
            .map_err(|e| format!("invalid stroke spec {}: {e}", stroke.display()))?;
        if let Some(mode) = &args.clip_mode {
            spec.clip_mode = Some(mode.clone());
        }
        if args.symmetry_x {
            doc.symmetry_x = true;
        }
        if args.symmetry_y {
            doc.symmetry_y = true;
        }
        if args.symmetry_z {
            doc.symmetry_z = true;
        }
        if let Some(r) = args.radial {
            doc.radial = r.clamp(1, 32);
        }
        for stats in doc.apply_spec(&spec)? {
            results.push(serde_json::to_value(stats).map_err(|e| e.to_string())?);
        }
    } else {
        let Some(points) = &args.points else {
            return Err("pass either --points \"x,y,z;...\" or --stroke spec.json".to_owned());
        };
        let pts = parse_points(points)?;
        let kind = BrushKind::parse(&args.brush)
            .ok_or_else(|| format!("unknown brush '{}'", args.brush))?;
        let falloff = Falloff::parse(&args.falloff)
            .ok_or_else(|| format!("unknown falloff '{}'", args.falloff))?;
        let curve = match &args.falloff_curve {
            Some(text) => parse_curve_text(text)?,
            None => FalloffCurve::default(),
        };
        let clip_mode = match &args.clip_mode {
            Some(name) => ClipMode::parse(name)
                .ok_or_else(|| format!("unknown clip mode '{name}' (plane or stroke)"))?,
            None => ClipMode::Plane,
        };
        if falloff == Falloff::Curve && args.falloff_curve.is_none() {
            return Err(
                "--falloff curve needs --falloff-curve \"x:y,x:y,...\" (2 to 16 points, x from 0 to 1)"
                    .to_owned(),
            );
        }
        let sym = doc.symmetry();
        let params = BrushParams {
            kind,
            radius: args.radius,
            strength: args.strength,
            falloff,
            curve,
            spacing: args.spacing,
            symmetry_x: if args.no_symmetry_x {
                false
            } else {
                args.symmetry_x || sym.x
            },
            symmetry_y: args.symmetry_y || sym.y,
            symmetry_z: args.symmetry_z || sym.z,
            radial: args.radial.map(|r| r.clamp(1, 32)).unwrap_or(sym.radial),
            lazy: args.lazy.max(0.0),
            clip_mode,
        };
        let t = Instant::now();
        let stats = doc.apply_stroke(&params, &pts)?;
        let mut value = serde_json::to_value(stats).map_err(|e| e.to_string())?;
        value["ms"] = json!(t.elapsed().as_secs_f64() * 1000.0);
        results.push(value);
    }
    let save_bytes = save_doc(&doc, &args.path)?;
    let t = Instant::now();
    let mesh = gouge_mesh::extract_doc_mesh(&doc, false);
    let extraction_ms = t.elapsed().as_secs_f64() * 1000.0;
    if args.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "strokes": results,
                "triangles": mesh.triangle_count(),
                "vertices": mesh.vertex_count(),
                "extraction_ms": extraction_ms,
                "saved_bytes": save_bytes,
                "undo_depth": doc.undo_depth(),
                "history_bytes": doc.history_bytes(),
                "history_budget_bytes": doc.history_budget(),
                "resolution": doc.volume.res,
                "threads": gouge_core::threads::count()
            }))
            .map_err(|e| e.to_string())?
        );
    } else {
        for r in &results {
            println!(
                "stroke: brush={} dabs={} blocks_changed={} ms={:.1}",
                r["brush"].as_str().unwrap_or(""),
                r["dabs"],
                r["blocks_changed"],
                r["ms"].as_f64().unwrap_or(0.0)
            );
            if r["dyn_topo_steps"].as_u64().unwrap_or(0) > 0 {
                println!(
                    "  dynamic topology: {} refinement step(s), resolution now {}",
                    r["dyn_topo_steps"], r["dyn_topo_res"]
                );
            }
        }
        println!("resolution: {} voxels/unit", doc.volume.res);
        println!(
            "triangles: {} (vertices {})",
            mesh.triangle_count(),
            mesh.vertex_count()
        );
        println!("extraction_ms: {:.1}", extraction_ms);
        println!(
            "undo_depth: {} (history {} bytes)",
            doc.undo_depth(),
            doc.history_bytes()
        );
        println!("Saved {}", args.path.display());
    }
    Ok(())
}

fn levels_json(doc: &SculptDoc) -> Value {
    serde_json::to_value(doc.levels_info()).unwrap_or(Value::Null)
}

fn print_levels_text(info: &Value) {
    println!(
        "levels: {} (active level {} of {}, max {})",
        info["count"],
        info["active_level"],
        info["count"].as_u64().unwrap_or(1).saturating_sub(1),
        info["max_levels"]
    );
    if let Some(levels) = info["levels"].as_array() {
        for l in levels {
            println!(
                "  level {}: {:.0} v/unit (voxel {:.3} mm), {} active blocks, {:.1} MiB{}",
                l["level"],
                l["res"].as_f64().unwrap_or(0.0),
                l["voxel_size_mm"].as_f64().unwrap_or(0.0),
                l["active_blocks"],
                l["memory_bytes"].as_f64().unwrap_or(0.0) / (1024.0 * 1024.0),
                if l["active"].as_bool().unwrap_or(false) {
                    "  <- active"
                } else {
                    ""
                }
            );
        }
    }
}

fn cmd_levels(args: LevelReadArgs) -> Result<(), String> {
    let doc = load_doc(&args.path)?;
    let info = levels_json(&doc);
    if args.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&info).map_err(|e| e.to_string())?
        );
    } else {
        print_levels_text(&info);
    }
    Ok(())
}

fn cmd_subdivide(args: LevelReadArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let t = Instant::now();
    let stats = doc.subdivide()?;
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    let bytes = save_doc(&doc, &args.path)?;
    let info = levels_json(&doc);
    if args.json {
        let mut v = serde_json::to_value(&stats).map_err(|e| e.to_string())?;
        v["ms"] = json!(ms);
        v["saved_bytes"] = json!(bytes);
        v["levels"] = info;
        println!(
            "{}",
            serde_json::to_string_pretty(&v).map_err(|e| e.to_string())?
        );
    } else {
        println!(
            "Subdivided level {} ({:.0} v/unit) -> level {} ({:.0} v/unit), {} active blocks, {:.1} MiB in {:.1} ms",
            stats.from_level,
            stats.from_res,
            stats.new_level,
            stats.new_res,
            stats.active_blocks,
            stats.memory_bytes as f64 / (1024.0 * 1024.0),
            ms
        );
        println!("active level: {}", doc.active_level());
        println!("Saved {}", args.path.display());
    }
    Ok(())
}

fn symmetry_value(doc: &SculptDoc) -> Value {
    json!({
        "symmetry_x": doc.symmetry_x,
        "symmetry_y": doc.symmetry_y,
        "symmetry_z": doc.symmetry_z,
        "radial": doc.radial_count()
    })
}

fn cmd_symmetry(args: SymmetryArgs) -> Result<(), String> {
    if args.x.is_none() && args.y.is_none() && args.z.is_none() && args.radial.is_none() {
        return Err("pass at least one of --x, --y, --z or --radial".to_owned());
    }
    if let Some(r) = args.radial {
        if !(1..=32).contains(&r) {
            return Err("radial must be 1 to 32 (1 turns radial symmetry off)".to_owned());
        }
    }
    let mut doc = load_doc(&args.path)?;
    if let Some(v) = args.x {
        doc.symmetry_x = v;
    }
    if let Some(v) = args.y {
        doc.symmetry_y = v;
    }
    if let Some(v) = args.z {
        doc.symmetry_z = v;
    }
    if let Some(r) = args.radial {
        doc.radial = r;
    }
    let bytes = save_after(&doc, &args.path)?;
    let mut v = symmetry_value(&doc);
    v["saved_bytes"] = json!(bytes);
    json_out(&v, args.json, || {
        println!(
            "symmetry: x={} y={} z={} radial={}",
            doc.symmetry_x,
            doc.symmetry_y,
            doc.symmetry_z,
            doc.radial_count()
        );
        println!("Saved {}", args.path.display());
    })
}

fn cmd_set_level(args: SetLevelArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let info = doc.set_level(args.level)?;
    let bytes = save_doc(&doc, &args.path)?;
    let value = levels_json(&doc);
    if args.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "levels": value,
                "triangles": gouge_mesh::extract_mesh(&doc.volume).triangle_count(),
                "saved_bytes": bytes
            }))
            .map_err(|e| e.to_string())?
        );
    } else {
        println!(
            "Active level: {} of {} ({:.0} v/unit)",
            info.active_level,
            info.count - 1,
            info.levels[info.active_level].res
        );
        println!("Saved {}", args.path.display());
    }
    Ok(())
}

fn cmd_delete_higher(args: LevelReadArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let info = doc.delete_higher_levels()?;
    let bytes = save_doc(&doc, &args.path)?;
    let value = levels_json(&doc);
    if args.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "levels": value,
                "saved_bytes": bytes
            }))
            .map_err(|e| e.to_string())?
        );
    } else {
        println!(
            "Deleted higher levels; {} level(s) remain, active level {}",
            info.count, info.active_level
        );
        println!("Saved {}", args.path.display());
    }
    Ok(())
}

fn cmd_delete_lower(args: LevelReadArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let info = doc.delete_lower_levels()?;
    let bytes = save_doc(&doc, &args.path)?;
    let value = levels_json(&doc);
    if args.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "levels": value,
                "saved_bytes": bytes
            }))
            .map_err(|e| e.to_string())?
        );
    } else {
        println!(
            "Deleted lower levels; active level 0 is now the base ({:.0} v/unit); {} level(s) remain",
            info.levels[0].res, info.count
        );
        println!("Saved {}", args.path.display());
    }
    Ok(())
}

fn cmd_mask_blur(args: StepsArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let stats = doc.blur_mask(args.steps)?;
    save_after(&doc, &args.path)?;
    let v = serde_json::to_value(&stats).map_err(|e| e.to_string())?;
    json_out(&v, args.json, || {
        println!(
            "blur mask ({} iterations): {} protected cells, {} mask blocks",
            args.steps, stats.protected_cells, stats.mask_blocks
        );
    })
}

fn cmd_mask_all(args: JsonPathArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let stats = doc.mask_all()?;
    save_after(&doc, &args.path)?;
    let v = serde_json::to_value(&stats).map_err(|e| e.to_string())?;
    json_out(&v, args.json, || {
        println!(
            "mask all: {} protected cells, {} mask blocks",
            stats.protected_cells, stats.mask_blocks
        );
    })
}

/// Parse a "--map-res normal=2048,ao=1024" list into the per-map resolution table.
fn parse_map_res(text: &str, map_res: &mut [u32; 8]) -> Result<(), String> {
    for part in text.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let (name, value) = part.split_once('=').ok_or_else(|| {
            format!("bad --map-res '{part}' (expected map=resolution, e.g. normal=2048)")
        })?;
        let name = name.trim();
        let idx = UvBakeOptions::map_index(name).ok_or_else(|| {
            format!(
                "unknown map '{name}' in --map-res (expected {})",
                UV_MAP_NAMES.join(", ")
            )
        })?;
        let res: u32 = value
            .trim()
            .parse()
            .map_err(|_| format!("bad resolution '{}' in --map-res", value.trim()))?;
        map_res[idx] = res;
    }
    Ok(())
}

/// Parse a "--map-res normal=2048,ao=1024" list for cage maps.
fn parse_cage_map_res(text: &str, map_res: &mut [u32; 3]) -> Result<(), String> {
    for part in text.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let (name, value) = part.split_once('=').ok_or_else(|| {
            format!("bad --map-res '{part}' (expected map=resolution, e.g. normal=2048)")
        })?;
        let name = name.trim();
        let idx = CageBakeOptions::map_index(name).ok_or_else(|| {
            format!(
                "unknown cage map '{name}' in --map-res (expected {})",
                CAGE_MAP_NAMES.join(", ")
            )
        })?;
        let res: u32 = value
            .trim()
            .parse()
            .map_err(|_| format!("bad resolution '{}' in --map-res", value.trim()))?;
        map_res[idx] = res;
    }
    Ok(())
}

/// Parse a comma list of UV-space map names (or "all") into the map selection flags.
fn parse_uv_map_selection(text: &str) -> Result<[bool; 8], String> {
    let mut sel = [false; 8];
    for name in text.split(',') {
        match name.trim() {
            "" => {}
            "all" => sel = [true; 8],
            other => {
                let idx = UvBakeOptions::map_index(other).ok_or_else(|| {
                    format!(
                        "unknown map '{other}' (expected {}, all)",
                        UV_MAP_NAMES.join(", ")
                    )
                })?;
                sel[idx] = true;
            }
        }
    }
    Ok(sel)
}

/// Pick the UV layout that a UV or cage bake uses: an explicit set, or the active set.
fn pick_uv_set(
    doc: &SculptDoc,
    set: Option<usize>,
) -> Result<(usize, &gouge_core::UvLayout), String> {
    let idx = match set {
        Some(i) => i,
        None => doc.active_uv_set(),
    };
    let uv = doc.uv_layout_at(idx).ok_or_else(|| match set {
        Some(i) => format!(
            "UV set {i} does not exist (the subtool has {} set(s))",
            doc.uv_set_count()
        ),
        None => "no UV layout: run `gouge unwrap` first".to_owned(),
    })?;
    Ok((idx, uv))
}

/// Print one line per output map with its surface coverage (and UDIM tile when tiled).
fn print_map_coverage(coverage: &[gouge_core::bake::MapCoverage], is_udim: bool) {
    if coverage.is_empty() {
        return;
    }
    println!("map coverage:");
    for entry in coverage {
        let udim = if is_udim || entry.tile != 0 {
            format!(" UDIM {}", udim_label(entry.tile))
        } else {
            String::new()
        };
        println!(
            "  {}{}: {:.1}% ({}/{})",
            entry.map,
            udim,
            entry.coverage * 100.0,
            entry.covered,
            entry.pixels
        );
    }
}

fn cmd_bake(args: BakeArgs) -> Result<(), String> {
    let (doc, load_ms) = load_doc_timed(&args.path)?;
    let space = args.space.to_ascii_lowercase();
    let format = BakeFormat::parse(&args.format).ok_or_else(|| {
        format!(
            "unknown format '{}' (expected png, png16, exr or exr32)",
            args.format
        )
    })?;
    let normal_space = NormalSpace::parse(&args.normal_space).ok_or_else(|| {
        format!(
            "unknown normal space '{}' (expected object or tangent)",
            args.normal_space
        )
    })?;
    match space.as_str() {
        "world" => cmd_bake_world(&doc, load_ms, &args, format, normal_space),
        "uv" => cmd_bake_uv(&doc, load_ms, &args, format, normal_space),
        "cage" => cmd_bake_cage(&doc, load_ms, &args, format, normal_space),
        other => Err(format!(
            "unknown bake space '{other}' (expected world, uv or cage)"
        )),
    }
}

fn cmd_bake_world(
    doc: &SculptDoc,
    load_ms: f64,
    args: &BakeArgs,
    format: BakeFormat,
    normal_space: NormalSpace,
) -> Result<(), String> {
    if format != BakeFormat::Png8 {
        return Err(format!(
            "--format {} is only supported with --space uv (the world-space bake writes 8-bit PNG)",
            format.label()
        ));
    }
    if normal_space != NormalSpace::Tangent {
        return Err("--normal-space is only supported with --space uv".to_owned());
    }
    if args.map_res.is_some() {
        return Err("--map-res is only supported with --space uv or cage".to_owned());
    }
    if args.select || args.ao_wide || args.curvature_wide {
        return Err(
            "--select, --ao-wide and --curvature-wide are only supported with --space uv or cage"
                .to_owned(),
        );
    }
    if args.uv_set.is_some() {
        return Err("--uv-set is only supported with --space uv or cage".to_owned());
    }
    if args.high_level.is_some() || args.high_mesh.is_some() {
        return Err("--high-level and --high-mesh are only supported with --space cage".to_owned());
    }
    let view = BakeView::parse(&args.view).ok_or_else(|| {
        format!(
            "unknown view '{}' (expected front, back, right, left, top or bottom)",
            args.view
        )
    })?;
    let mut opts = BakeOptions {
        resolution: args.res,
        view,
        normal: false,
        ao: false,
        cavity: false,
        ao_directions: args.ao_directions,
        ao_steps: args.ao_steps,
        ao_radius_voxels: args.ao_radius_voxels,
        cavity_radius_voxels: args.cavity_radius_voxels,
    };
    let maps_text = args
        .maps
        .clone()
        .unwrap_or_else(|| "normal,ao,cavity".to_owned());
    for name in maps_text.split(',') {
        let name = name.trim();
        if name.is_empty() {
            continue;
        }
        match name {
            "normal" => opts.normal = true,
            "ao" => opts.ao = true,
            "cavity" => opts.cavity = true,
            "all" => {
                opts.normal = true;
                opts.ao = true;
                opts.cavity = true;
            }
            "curvature" | "thickness" | "color" | "ao_wide" | "curvature_wide" => {
                return Err(format!(
                    "map '{name}' is only available in UV-space baking (run `gouge unwrap` and pass --space uv)"
                ))
            }
            other => {
                return Err(format!(
                    "unknown map '{other}' (expected normal, ao, cavity or all in world space)"
                ))
            }
        }
    }
    let result = bake_maps(&doc.volume, &opts, &|_| {})?;
    let paths = write_bake_files(&args.out, &result.files)?;
    if args.json {
        let files: Vec<Value> = result
            .files
            .iter()
            .zip(paths.iter())
            .map(|(f, p)| {
                json!({
                    "map": f.map,
                    "file": f.file_name,
                    "path": p.display().to_string(),
                    "width": f.width,
                    "height": f.height,
                    "bytes": f.bytes,
                    "format": f.format,
                    "ms": result.ms
                })
            })
            .collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "space": "world",
                "resolution": result.resolution,
                "view": result.view,
                "format": "png8",
                "normal_space": "object",
                "files": files,
                "hits": result.hits,
                "coverage": result.coverage,
                "bake_ms": result.ms,
                "out": args.out.display().to_string(),
                "load_ms": load_ms,
                "threads": gouge_core::threads::count()
            }))
            .map_err(|e| e.to_string())?
        );
    } else {
        println!(
            "Baked {} map(s) at {}x{} from view {} in {:.1} ms ({} hit pixels, {:.1}% coverage)",
            result.files.len(),
            result.resolution,
            result.resolution,
            result.view,
            result.ms,
            result.hits,
            result.coverage * 100.0
        );
        for (f, p) in result.files.iter().zip(paths.iter()) {
            println!(
                "  {}: {} ({} x {}, {} bytes, {})",
                f.map,
                p.display(),
                f.width,
                f.height,
                f.bytes,
                f.format
            );
        }
        println!("load_ms: {:.1}", load_ms);
    }
    Ok(())
}

fn cmd_bake_uv(
    doc: &SculptDoc,
    load_ms: f64,
    args: &BakeArgs,
    format: BakeFormat,
    normal_space: NormalSpace,
) -> Result<(), String> {
    if args.high_level.is_some() || args.high_mesh.is_some() {
        return Err("--high-level and --high-mesh are only supported with --space cage".to_owned());
    }
    let (uv_set, uv) = pick_uv_set(doc, args.uv_set)?;
    let mesh = gouge_mesh::extract_doc_mesh(doc, false);
    if !uv.matches_mesh(mesh.positions.len(), mesh.triangle_count()) {
        return Err(format!(
            "UV layout is out of date for this mesh ({} triangles; the layout was built for {}): run `gouge unwrap` again",
            mesh.triangle_count(),
            uv.triangles
        ));
    }
    let maps_text = args
        .maps
        .clone()
        .unwrap_or_else(|| "normal,ao,cavity,curvature,thickness".to_owned());
    let sel = parse_uv_map_selection(&maps_text)?;
    let mut map_res = [0u32; 8];
    if let Some(text) = &args.map_res {
        parse_map_res(text, &mut map_res)?;
    }
    let ao_samples = resolve_ao_samples(&args.ao_preset, args.ao_samples)?;
    let ao_denoise_mode = AoDenoiseMode::parse(&args.ao_denoise_mode).ok_or_else(|| {
        format!(
            "unknown AO denoise mode '{}' (expected blur or bilateral)",
            args.ao_denoise_mode
        )
    })?;
    let exr_compression = parse_exr_compression(&args.exr_compression)?;
    let tile_res = parse_tile_res_list(&args.tile_res)?;
    let opts = UvBakeOptions {
        resolution: args.res,
        map_res,
        normal: sel[0],
        ao: sel[1],
        cavity: sel[2],
        curvature: sel[3],
        thickness: sel[4],
        color: sel[5],
        ao_wide: sel[6] || args.ao_wide,
        curvature_wide: sel[7] || args.curvature_wide,
        ao_wide_radius_voxels: args.ao_wide_radius,
        curvature_wide_radius_voxels: args.curvature_wide_radius,
        select_only: args.select,
        format,
        normal_space,
        ao_directions: args.ao_directions,
        ao_steps: args.ao_steps,
        ao_radius_voxels: args.ao_radius_voxels,
        cavity_radius_voxels: args.cavity_radius_voxels,
        thickness_steps: args.thickness_steps,
        thickness_max_voxels: args.thickness_max,
        padding: args.padding,
        ao_cone: args.ao_cone,
        ao_samples,
        ao_cone_deg: args.ao_cone_deg,
        ao_denoise: args.ao_denoise,
        ao_denoise_mode,
        exr_compression,
        exr_tiles: args.exr_tiles,
        tile_res: tile_res.clone(),
        material: args.material.clone(),
        mirror_reuse: !args.no_mirror_reuse,
    };
    opts.validate()?;
    let is_udim = uv.is_udim();
    let tiles: Vec<u32> = uv.tiles_used().iter().map(|&t| udim_label(t)).collect();
    let result = gouge_mesh::bake_uv_maps(&doc.volume, &mesh, uv, &opts, &|_| {})?;
    let paths = write_bake_files(&args.out, &result.files)?;
    if args.json {
        let files: Vec<Value> = result
            .files
            .iter()
            .zip(paths.iter())
            .map(|(f, p)| {
                json!({
                    "map": f.map,
                    "file": f.file_name,
                    "path": p.display().to_string(),
                    "width": f.width,
                    "height": f.height,
                    "bytes": f.bytes,
                    "format": f.format,
                    "ms": result.ms
                })
            })
            .collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "space": "uv",
                "resolution": result.resolution,
                "normal_space": result.normal_space,
                "format": result.format,
                "islands": result.islands,
                "uv_set": uv_set,
                "select_only": opts.select_only,
                "ao_wide": opts.ao_wide,
                "curvature_wide": opts.curvature_wide,
                "ao_cone": opts.ao_cone,
                "ao_samples": opts.ao_samples,
                "ao_preset": AoQualityPreset::parse(&args.ao_preset)
                    .map(|p| p.name())
                    .unwrap_or("custom"),
                "ao_cone_deg": opts.ao_cone_deg,
                "ao_denoise": opts.ao_denoise,
                "ao_denoise_mode": opts.ao_denoise_mode.name(),
                "exr_compression": opts.exr_compression.as_str(),
                "exr_tiles": opts.exr_tiles,
                "tile_res": tile_res
                    .iter()
                    .map(|(t, r)| json!([udim_label(*t), r]))
                    .collect::<Vec<_>>(),
                "is_udim": is_udim,
                "tiles": tiles,
                "material": opts.material.clone(),
                "mirror_reuse": opts.mirror_reuse,
                "mirror": &result.mirror,
                "map_coverage": result.map_coverage,
                "files": files,
                "coverage": result.coverage,
                "bake_ms": result.ms,
                "out": args.out.display().to_string(),
                "load_ms": load_ms,
                "threads": gouge_core::threads::count()
            }))
            .map_err(|e| e.to_string())?
        );
    } else {
        println!(
            "Baked {} UV map(s) into {} island(s) in {:.1} ms ({:.1}% coverage, {} format, {} normals)",
            result.files.len(),
            result.islands,
            result.ms,
            result.coverage * 100.0,
            result.format,
            result.normal_space
        );
        if opts.ao_cone {
            println!(
                "  cone AO: {} sample(s), denoise {} pass(es) ({})",
                opts.ao_samples,
                opts.ao_denoise,
                opts.ao_denoise_mode.name()
            );
        }
        if opts.format == BakeFormat::Exr32 {
            println!(
                "  EXR: compression {}, tiles {}",
                opts.exr_compression.as_str(),
                opts.exr_tiles
                    .map(|t| format!("{t} px"))
                    .unwrap_or_else(|| "scanlines".to_owned())
            );
        }
        if let Some(m) = &opts.material {
            println!(
                "  material: {} (file names use '{}')",
                m,
                gouge_core::bake::material_slug(m)
            );
        }
        if result.mirror.enabled {
            if result.mirror.pairs > 0 {
                println!(
                    "  mirror reuse: {} pair(s), {} island(s), {} triangle(s), {} texel(s) reused",
                    result.mirror.pairs,
                    result.mirror.reused_islands.len(),
                    result.mirror.reused_triangles,
                    result.mirror.reused_texels
                );
                for info in &result.mirror.pair_info {
                    println!("    {info}");
                }
            } else {
                println!("  mirror reuse: on, no mirrored island pairs");
            }
        } else {
            println!("  mirror reuse: off");
        }
        for (f, p) in result.files.iter().zip(paths.iter()) {
            println!(
                "  {}: {} ({} x {}, {} bytes, {})",
                f.map,
                p.display(),
                f.width,
                f.height,
                f.bytes,
                f.format
            );
        }
        print_map_coverage(&result.map_coverage, is_udim);
        println!("load_ms: {:.1}", load_ms);
    }
    Ok(())
}

/// High-to-low cage bake: cast from a cage around the low mesh (the active level's mesh)
/// inward to a high multires level or a separate high mesh, writing normal, AO and
/// curvature maps.
fn cmd_bake_cage(
    doc: &SculptDoc,
    load_ms: f64,
    args: &BakeArgs,
    format: BakeFormat,
    normal_space: NormalSpace,
) -> Result<(), String> {
    if normal_space != NormalSpace::Tangent {
        return Err("--normal-space is only supported with --space uv".to_owned());
    }
    let (uv_set, uv) = pick_uv_set(doc, args.uv_set)?;
    let mesh = gouge_mesh::extract_doc_mesh(doc, false);
    if !uv.matches_mesh(mesh.positions.len(), mesh.triangle_count()) {
        return Err(format!(
            "UV layout is out of date for this mesh ({} triangles; the layout was built for {}): run `gouge unwrap` again",
            mesh.triangle_count(),
            uv.triangles
        ));
    }
    let mode = CageMode::parse(&args.cage_mode).ok_or_else(|| {
        format!(
            "unknown cage mode '{}' (expected ray, offset or mesh)",
            args.cage_mode
        )
    })?;
    let ao_samples = resolve_ao_samples(&args.ao_preset, args.ao_samples)?;
    let ao_denoise_mode = AoDenoiseMode::parse(&args.ao_denoise_mode).ok_or_else(|| {
        format!(
            "unknown AO denoise mode '{}' (expected blur or bilateral)",
            args.ao_denoise_mode
        )
    })?;
    let exr_compression = parse_exr_compression(&args.exr_compression)?;
    let tile_res = parse_tile_res_list(&args.tile_res)?;
    let maps_text = args
        .maps
        .clone()
        .unwrap_or_else(|| "normal,ao,curvature".to_owned());
    let mut opts = CageBakeOptions {
        resolution: args.res,
        envelope: args.envelope,
        format,
        ao_directions: args.ao_directions,
        ao_steps: args.ao_steps,
        ao_radius_voxels: args.ao_radius_voxels,
        curvature_radius_voxels: args.cavity_radius_voxels,
        padding: args.padding,
        select_only: args.select,
        normal: false,
        ao: false,
        curvature: false,
        map_res: [0; 3],
        mode,
        margin: args.margin,
        vertex_margin: doc_margin_values(doc),
        cage_mesh: doc_cage_values(doc),
        rays: args.cage_rays,
        cone_deg: args.cage_cone,
        ao_cone: args.ao_cone,
        ao_samples,
        ao_cone_deg: args.ao_cone_deg,
        ao_denoise: args.ao_denoise,
        ao_denoise_mode,
        exr_compression,
        exr_tiles: args.exr_tiles,
        tile_res: tile_res.clone(),
        material: args.material.clone(),
    };
    for name in maps_text.split(',') {
        let name = name.trim();
        if name.is_empty() {
            continue;
        }
        match name {
            "normal" => opts.normal = true,
            "ao" => opts.ao = true,
            "curvature" => opts.curvature = true,
            "all" => {
                opts.normal = true;
                opts.ao = true;
                opts.curvature = true;
            }
            "cavity" | "thickness" | "color" | "ao_wide" | "curvature_wide" => {
                return Err(format!(
                    "map '{name}' is only available with --space uv (cage space bakes normal, ao and curvature)"
                ))
            }
            other => {
                return Err(format!(
                    "unknown cage map '{other}' (expected normal, ao, curvature or all)"
                ))
            }
        }
    }
    if let Some(text) = &args.map_res {
        parse_cage_map_res(text, &mut opts.map_res)?;
    }
    opts.validate()?;
    let high_mesh: Option<Mesh> = match &args.high_mesh {
        Some(path) => Some(
            gouge_mesh::load_obj(path)
                .map_err(|e| format!("cannot load high mesh {}: {e}", path.display()))?,
        ),
        None => None,
    };
    let levels = doc.levels();
    let high_level: Option<usize> = if high_mesh.is_some() {
        None
    } else if let Some(i) = args.high_level {
        if i >= levels.len() {
            return Err(format!(
                "high level {i} is out of range (the subtool has {} level(s))",
                levels.len()
            ));
        }
        Some(i)
    } else if levels.len() < 2 {
        return Err(
            "cage bake needs a higher multires level (run `gouge subdivide`) or --high-mesh PATH"
                .to_owned(),
        );
    } else {
        Some(levels.len() - 1)
    };
    let high_label = match (&high_mesh, high_level) {
        (Some(_), _) => "mesh".to_owned(),
        (None, Some(i)) => format!("level {i} (res {})", levels[i].res),
        (None, None) => "mesh".to_owned(),
    };
    let high = match (&high_mesh, high_level) {
        (Some(m), _) => CageHigh::Mesh(m),
        (None, Some(i)) => CageHigh::Volume(&levels[i]),
        (None, None) => unreachable!("cage bake always has a high source"),
    };
    let is_udim = uv.is_udim();
    let tiles: Vec<u32> = uv.tiles_used().iter().map(|&t| udim_label(t)).collect();
    let result = gouge_mesh::bake_cage_maps(&mesh, uv, high, &opts, &|_| {})?;
    let paths = write_bake_files(&args.out, &result.files)?;
    if args.json {
        let files: Vec<Value> = result
            .files
            .iter()
            .zip(paths.iter())
            .map(|(f, p)| {
                json!({
                    "map": f.map,
                    "file": f.file_name,
                    "path": p.display().to_string(),
                    "width": f.width,
                    "height": f.height,
                    "bytes": f.bytes,
                    "format": f.format,
                    "ms": result.ms
                })
            })
            .collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "space": "cage",
                "resolution": result.resolution,
                "envelope": opts.envelope,
                "cage_mode": opts.mode.name(),
                "margin": opts.margin,
                "margin_source": if opts.vertex_margin.is_some() { "painted" } else { "fallback" },
                "painted_margins": opts
                    .vertex_margin
                    .as_ref()
                    .map(|m| m.iter().filter(|v| !v.is_nan()).count())
                    .unwrap_or(0),
                "cage_mesh_source": if opts.cage_mesh.is_some() {
                    "edited"
                } else {
                    "auto"
                },
                "cage_rays": opts.rays,
                "cage_cone": opts.cone_deg,
                "ao_cone": opts.ao_cone,
                "ao_samples": opts.ao_samples,
                "ao_preset": AoQualityPreset::parse(&args.ao_preset)
                    .map(|p| p.name())
                    .unwrap_or("custom"),
                "ao_cone_deg": opts.ao_cone_deg,
                "ao_denoise": opts.ao_denoise,
                "ao_denoise_mode": opts.ao_denoise_mode.name(),
                "exr_compression": opts.exr_compression.as_str(),
                "exr_tiles": opts.exr_tiles,
                "tile_res": tile_res
                    .iter()
                    .map(|(t, r)| json!([udim_label(*t), r]))
                    .collect::<Vec<_>>(),
                "high": high_label,
                "high_level": high_level,
                "uv_set": uv_set,
                "material": opts.material.clone(),
                "normal_space": result.normal_space,
                "format": result.format,
                "islands": result.islands,
                "select_only": opts.select_only,
                "is_udim": is_udim,
                "tiles": tiles,
                "map_coverage": result.map_coverage,
                "files": files,
                "coverage": result.coverage,
                "bake_ms": result.ms,
                "out": args.out.display().to_string(),
                "load_ms": load_ms,
                "threads": gouge_core::threads::count()
            }))
            .map_err(|e| e.to_string())?
        );
    } else {
        println!(
            "Baked {} cage map(s) from {} (mode {}, envelope {:.3}, margin {:+.3} {}, cage {}, UV set {}) in {:.1} ms ({:.1}% coverage, {} format)",
            result.files.len(),
            high_label,
            opts.mode.name(),
            opts.envelope,
            opts.margin,
            if opts.vertex_margin.is_some() {
                "painted"
            } else {
                "fallback"
            },
            if opts.cage_mesh.is_some() {
                "edited"
            } else {
                "auto"
            },
            uv_set,
            result.ms,
            result.coverage * 100.0,
            result.format
        );
        for (f, p) in result.files.iter().zip(paths.iter()) {
            println!(
                "  {}: {} ({} x {}, {} bytes, {})",
                f.map,
                p.display(),
                f.width,
                f.height,
                f.bytes,
                f.format
            );
        }
        print_map_coverage(&result.map_coverage, is_udim);
        println!("load_ms: {:.1}", load_ms);
    }
    Ok(())
}

/// UV layout statistics without the large corner coordinate array.
fn uv_stats_json(uv: &gouge_core::UvLayout) -> Value {
    let mut v = serde_json::to_value(uv).unwrap_or(Value::Null);
    if let Some(obj) = v.as_object_mut() {
        obj.remove("uvs");
        obj.insert("island_count".to_owned(), json!(uv.islands.len()));
        obj.insert("island_limit".to_owned(), json!(UV_ISLAND_LIMIT));
        obj.insert(
            "island_limit_exceeded".to_owned(),
            json!(uv.islands.len() > UV_ISLAND_LIMIT),
        );
    }
    v
}

fn print_uv_text(v: &Value) {
    let count = v["island_count"].as_u64().unwrap_or(0);
    println!(
        "UV layout: {} / {} island(s){}, {} vertices, {} triangles, atlas {} px, seam angle {:.1} deg, padding {:.1} px, solved in {:.1} ms",
        count,
        UV_ISLAND_LIMIT,
        if v["island_limit_exceeded"].as_bool().unwrap_or(false) {
            " (LIMIT EXCEEDED)"
        } else {
            ""
        },
        v["vertices"],
        v["triangles"],
        v["atlas_size"],
        v["angle_deg"].as_f64().unwrap_or(0.0),
        v["padding_px"].as_f64().unwrap_or(0.0),
        v["ms"].as_f64().unwrap_or(0.0)
    );
    println!(
        "  angle distortion: mean {:.4}, max {:.4}; texel density: mean {:.1}, min {:.1}, max {:.1} px per world unit; atlas coverage {:.1}%{}",
        v["angle_distortion"].as_f64().unwrap_or(0.0),
        v["max_angle_distortion"].as_f64().unwrap_or(0.0),
        v["texel_density"].as_f64().unwrap_or(0.0),
        v["texel_density_min"].as_f64().unwrap_or(0.0),
        v["texel_density_max"].as_f64().unwrap_or(0.0),
        v["coverage"].as_f64().unwrap_or(0.0) * 100.0,
        match v["fallback_islands"].as_u64().unwrap_or(0) {
            0 => String::new(),
            n => format!("; {n} island(s) used the planar fallback"),
        }
    );
    if let Some(list) = v["islands"].as_array() {
        for isl in list {
            println!(
                "  island {}: {} triangles, world area {:.4}, UV area {:.4}, bbox [{:.3},{:.3}]-[{:.3},{:.3}], angle distortion {:.4}, texel density {:.1}{}",
                isl["index"],
                isl["triangles"],
                isl["world_area"].as_f64().unwrap_or(0.0),
                isl["uv_area"].as_f64().unwrap_or(0.0),
                isl["bbox"][0].as_f64().unwrap_or(0.0),
                isl["bbox"][1].as_f64().unwrap_or(0.0),
                isl["bbox"][2].as_f64().unwrap_or(0.0),
                isl["bbox"][3].as_f64().unwrap_or(0.0),
                isl["angle_distortion"].as_f64().unwrap_or(0.0),
                isl["texel_density"].as_f64().unwrap_or(0.0),
                if isl["fallback"].as_bool().unwrap_or(false) {
                    " (planar fallback)"
                } else {
                    ""
                }
            );
        }
    }
}

fn cmd_select(args: SelectArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let ops = [
        args.points.is_some(),
        args.all,
        args.clear,
        args.to_mask,
        args.from_mask,
    ]
    .iter()
    .filter(|&&b| b)
    .count();
    if ops != 1 {
        return Err(
            "pass exactly one of --points, --all, --clear, --to-mask or --from-mask".to_owned(),
        );
    }
    let (action, result): (String, Value) = if let Some(points) = &args.points {
        let pts = parse_points(points)?;
        let mode = SelectMode::parse(&args.mode).ok_or_else(|| {
            format!(
                "unknown select mode '{}' (expected replace, add or subtract)",
                args.mode
            )
        })?;
        let stats = doc.lasso_select(&pts, mode, args.feather)?;
        (
            "lasso".to_owned(),
            serde_json::to_value(stats).map_err(|e| e.to_string())?,
        )
    } else if args.all {
        let info = doc.select_all()?;
        (
            "select_all".to_owned(),
            serde_json::to_value(info).map_err(|e| e.to_string())?,
        )
    } else if args.clear {
        let info = doc.clear_selection()?;
        (
            "clear".to_owned(),
            serde_json::to_value(info).map_err(|e| e.to_string())?,
        )
    } else if args.to_mask {
        let stats = doc.selection_to_mask()?;
        (
            "to_mask".to_owned(),
            serde_json::to_value(stats).map_err(|e| e.to_string())?,
        )
    } else {
        let stats = doc.mask_to_selection()?;
        (
            "from_mask".to_owned(),
            serde_json::to_value(stats).map_err(|e| e.to_string())?,
        )
    };
    let info = doc.selection_info();
    let bytes = save_after(&doc, &args.path)?;
    let v = json!({
        "path": args.path.display().to_string(),
        "action": action,
        "result": result,
        "selection": info,
        "undo_depth": doc.undo_depth(),
        "saved": true,
        "saved_bytes": bytes
    });
    json_out(&v, args.json, || {
        println!(
            "selection {action}: {} selected cell(s) ({} full), {} selection block(s)",
            info.selected_cells, info.full_cells, info.selection_blocks
        );
        println!("Saved {}", args.path.display());
    })
}

fn seam_pick_json(pick: &gouge_mesh::SeamPick) -> Value {
    json!({
        "triangle": pick.triangle,
        "edge": pick.edge,
        "edge_slot": pick.edge_slot,
        "points": pick.points,
        "midpoint": pick.midpoint,
        "length": pick.length
    })
}

fn cmd_seam(args: SeamArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let pick_view = args.view.is_some();
    let ops = [
        args.points.is_some(),
        args.clear,
        args.list,
        args.pick,
        pick_view,
    ]
    .iter()
    .filter(|&&b| b)
    .count();
    if ops != 1 {
        return Err("pass exactly one of --points, --clear, --list, --pick or --view".to_owned());
    }
    if pick_view || args.pick {
        let mesh = gouge_mesh::extract_doc_mesh(&doc, false);
        let picked = if let Some(view) = &args.view {
            let view = view.to_ascii_lowercase();
            if !matches!(
                view.as_str(),
                "front" | "back" | "left" | "right" | "top" | "bottom"
            ) {
                return Err(format!(
                    "unknown view '{view}' (expected front, back, left, right, top or bottom)"
                ));
            }
            if !(0.0..=1.0).contains(&args.u) || !(0.0..=1.0).contains(&args.v) {
                return Err("--u and --v must be in 0..=1".to_owned());
            }
            pick_seam_edge_in_view(&mesh, &view, args.u, args.v).ok_or_else(|| {
                format!(
                    "no mesh edge under the view point (u {}, v {})",
                    args.u, args.v
                )
            })?
        } else {
            let origin_text = args.origin.as_deref().ok_or_else(|| {
                "--pick needs --origin \"x,y,z\" and --direction \"dx,dy,dz\"".to_owned()
            })?;
            let dir_text = args.direction.as_deref().ok_or_else(|| {
                "--pick needs --origin \"x,y,z\" and --direction \"dx,dy,dz\"".to_owned()
            })?;
            let origin = parse_points(origin_text)?;
            let direction = parse_points(dir_text)?;
            if origin.len() != 1 || direction.len() != 1 {
                return Err("--origin and --direction each take one x,y,z triplet".to_owned());
            }
            let d = direction[0];
            if d.length() < 1e-9 {
                return Err("--direction must be non-zero".to_owned());
            }
            pick_seam_edge(&mesh, origin[0].to_array(), d.to_array())
                .ok_or_else(|| "no mesh edge under that ray".to_owned())?
        };
        let stats = doc.add_seams(&[picked.points])?;
        let bytes = save_after(&doc, &args.path)?;
        let v = json!({
            "path": args.path.display().to_string(),
            "action": "pick",
            "pick": seam_pick_json(&picked),
            "added": stats.added,
            "segments": stats.segments,
            "total_length": stats.total_length,
            "undo_depth": doc.undo_depth(),
            "saved": true,
            "saved_bytes": bytes
        });
        return json_out(&v, args.json, || {
            println!(
                "picked seam edge: triangle {} edge ({}, {}) length {:.3}, {} added, {} total (length {:.3}); saved {}",
                picked.triangle,
                picked.edge[0],
                picked.edge[1],
                picked.length,
                stats.added,
                stats.segments,
                stats.total_length,
                args.path.display()
            );
        });
    }
    if args.list {
        let info = doc.seams_info();
        let v = json!({
            "path": args.path.display().to_string(),
            "action": "list",
            "segments": info.segments,
            "total_length": info.total_length,
            "seams": doc.seams()
        });
        return json_out(&v, args.json, || {
            println!(
                "painted seams: {} segment(s), total length {:.3}",
                info.segments, info.total_length
            );
        });
    }
    if args.clear {
        let stats = doc.clear_seams()?;
        let bytes = save_after(&doc, &args.path)?;
        let v = json!({
            "path": args.path.display().to_string(),
            "action": stats.action,
            "segments": stats.segments,
            "removed": stats.added,
            "added": 0,
            "total_length": stats.total_length,
            "undo_depth": doc.undo_depth(),
            "saved": true,
            "saved_bytes": bytes
        });
        return json_out(&v, args.json, || {
            println!(
                "cleared {} seam segment(s); saved {}",
                stats.added,
                args.path.display()
            );
        });
    }
    let points_text = args.points.as_deref().ok_or_else(|| {
        "pass --points to paint seams, or --clear, --list, --pick or --view".to_owned()
    })?;
    let points = parse_points(points_text)?;
    if !(args.radius.is_finite() && args.radius > 0.0) {
        return Err("--radius must be positive".to_owned());
    }
    let snapped: Vec<Vec3> = points
        .iter()
        .map(|&p| doc.volume.snap_world(p).unwrap_or(p))
        .collect();
    let mesh = gouge_mesh::extract_doc_mesh(&doc, false);
    let picked = gouge_mesh::seam_segments(&mesh, &snapped, args.radius);
    let stats = doc.add_seams(&picked)?;
    let bytes = save_after(&doc, &args.path)?;
    let v = json!({
        "path": args.path.display().to_string(),
        "action": stats.action,
        "picked_edges": picked.len(),
        "added": stats.added,
        "segments": stats.segments,
        "total_length": stats.total_length,
        "radius": args.radius,
        "undo_depth": doc.undo_depth(),
        "saved": true,
        "saved_bytes": bytes
    });
    json_out(&v, args.json, || {
        println!(
            "painted seams: {} edge(s) picked, {} added, {} total (length {:.3}); saved {}",
            picked.len(),
            stats.added,
            stats.segments,
            stats.total_length,
            args.path.display()
        );
    })
}

fn cmd_unwrap(args: UnwrapArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    if args.clear {
        doc.clear_uv_layout()?;
        save_after(&doc, &args.path)?;
        let v = json!({
            "path": args.path.display().to_string(),
            "cleared": true,
            "has_uv": false,
            "uv_set_count": doc.uv_set_count(),
            "saved": true
        });
        return json_out(&v, args.json, || {
            println!("Cleared the UV layouts; saved {}", args.path.display());
        });
    }
    if args.add_set && args.set.is_some() {
        return Err("pass either --set N or --add-set, not both".to_owned());
    }
    let opts = UvOptions {
        angle_deg: args.angle,
        atlas_size: args.atlas,
        padding_px: args.padding,
        iterations: args.iterations,
        rotate_to_fit: !args.no_rotate,
    };
    opts.validate()?;
    let t = Instant::now();
    let mesh = gouge_mesh::extract_doc_mesh(&doc, false);
    let extract_ms = t.elapsed().as_secs_f64() * 1000.0;
    if mesh.triangle_count() == 0 {
        return Err("cannot unwrap: the active level has no surface".to_owned());
    }
    let painted = if args.no_seams { 0 } else { doc.seams().len() };
    let seams: &[[[f32; 3]; 2]] = if args.no_seams { &[] } else { doc.seams() };
    let layout = gouge_mesh::unwrap_mesh_with_seams(&mesh, &opts, seams)?;
    let mut v = uv_stats_json(&layout);
    let uv_set = if args.add_set {
        doc.add_uv_set(layout)?
    } else if let Some(set) = args.set {
        doc.set_uv_layout_at(set, layout)?;
        set
    } else {
        doc.set_uv_layout(layout)?;
        doc.active_uv_set()
    };
    let bytes = save_after(&doc, &args.path)?;
    v["has_uv"] = json!(true);
    v["path"] = json!(args.path.display().to_string());
    v["uv_set"] = json!(uv_set);
    v["uv_set_count"] = json!(doc.uv_set_count());
    v["painted_seams"] = json!(painted);
    v["saved"] = json!(true);
    v["saved_bytes"] = json!(bytes);
    v["extract_ms"] = json!(extract_ms);
    json_out(&v, args.json, || {
        print_uv_text(&v);
        println!(
            "UV set: {} of {} ({} painted seam segment(s) used)",
            uv_set,
            doc.uv_set_count(),
            painted
        );
        println!("extract_ms: {:.1}", extract_ms);
        println!("Saved {}", args.path.display());
    })
}

fn print_uv_sets_text(info: &gouge_core::UvSetsInfo) {
    println!("UV sets: {} total, set {} active", info.count, info.active);
    for set in &info.sets {
        println!(
            "  set {}: {} island(s), {} triangles, coverage {:.1}%, angle distortion {:.3}, texel density {:.1} px/unit{}",
            set.index,
            set.islands,
            set.triangles,
            set.coverage * 100.0,
            set.angle_distortion,
            set.texel_density,
            if set.active { " (active)" } else { "" }
        );
    }
}

fn islands_json(uv: &UvLayout) -> Value {
    let islands: Vec<Value> = uv
        .islands
        .iter()
        .map(|i| {
            json!({
                "index": i.index,
                "triangles": i.triangles,
                "tile": i.tile,
                "udim": udim_label(i.tile),
                "tiles": i.island_tiles().iter().map(|&t| udim_label(t)).collect::<Vec<_>>(),
                "spans_tiles": i.island_tiles().len() > 1,
                "bbox": i.bbox,
                "uv_area": i.uv_area,
                "world_area": i.world_area,
                "angle_distortion": i.angle_distortion,
                "texel_density": i.texel_density,
                "fallback": i.fallback
            })
        })
        .collect();
    json!({
        "count": uv.islands.len(),
        "island_limit": UV_ISLAND_LIMIT,
        "island_limit_exceeded": uv.islands.len() > UV_ISLAND_LIMIT,
        "islands": islands,
        "tiles": uv.tiles_used().iter().map(|&t| udim_label(t)).collect::<Vec<_>>(),
        "active_tile": uv.active_tile,
        "active_udim": udim_label(uv.active_tile),
        "is_udim": uv.is_udim()
    })
}

fn print_islands_text(uv: &UvLayout) {
    let tiles: Vec<u32> = uv.tiles_used().iter().map(|&t| udim_label(t)).collect();
    println!(
        "UV islands: {} / {} total{}, active tile {} (UDIM tiles: {})",
        uv.islands.len(),
        UV_ISLAND_LIMIT,
        if uv.islands.len() > UV_ISLAND_LIMIT {
            " (LIMIT EXCEEDED)"
        } else {
            ""
        },
        udim_label(uv.active_tile),
        tiles
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(", ")
    );
    for i in &uv.islands {
        let tiles: Vec<String> = i
            .island_tiles()
            .iter()
            .map(|&t| udim_label(t).to_string())
            .collect();
        println!(
            "  island {}: {} tri(s), tile {} (UDIM tiles {}), bbox [{:.3}, {:.3}, {:.3}, {:.3}], uv area {:.5}, density {:.1} px/unit",
            i.index,
            i.triangles,
            i.tile,
            tiles.join(","),
            i.bbox[0],
            i.bbox[1],
            i.bbox[2],
            i.bbox[3],
            i.uv_area,
            i.texel_density
        );
    }
}

/// Load the active UV set of `doc` for an edit: it must exist and match the active mesh.
fn active_uv_for_edit(doc: &SculptDoc) -> Result<(UvLayout, Mesh), String> {
    let uv = doc
        .uv_layout()
        .cloned()
        .ok_or_else(|| "no UV layout: run `gouge unwrap` first".to_owned())?;
    let mesh = gouge_mesh::extract_doc_mesh(doc, false);
    if !uv.matches_mesh(mesh.positions.len(), mesh.triangle_count()) {
        return Err(format!(
            "UV layout is out of date for this mesh ({} triangles; the layout was built for {}): run `gouge unwrap` again",
            mesh.triangle_count(),
            uv.triangles
        ));
    }
    Ok((uv, mesh))
}

fn cmd_uv(args: UvArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    if let Some(index) = args.activate {
        let previous = doc.activate_uv_set(index)?;
        let bytes = save_after(&doc, &args.path)?;
        let info = doc.uv_sets_info();
        let v = json!({
            "path": args.path.display().to_string(),
            "action": "activate",
            "previous": previous,
            "active": info.active,
            "uv_set": index,
            "uv_sets": info,
            "undo_depth": doc.undo_depth(),
            "saved": true,
            "saved_bytes": bytes
        });
        return json_out(&v, args.json, || {
            println!(
                "UV set {index} is now active (was {previous}); saved {}",
                args.path.display()
            );
        });
    }
    if let Some(index) = args.remove {
        doc.remove_uv_set(index)?;
        let bytes = save_after(&doc, &args.path)?;
        let info = doc.uv_sets_info();
        let v = json!({
            "path": args.path.display().to_string(),
            "action": "remove",
            "removed": index,
            "active": info.active,
            "uv_set_count": info.count,
            "uv_sets": info,
            "undo_depth": doc.undo_depth(),
            "saved": true,
            "saved_bytes": bytes
        });
        return json_out(&v, args.json, || {
            println!(
                "removed UV set {index}; {} set(s) remain; saved {}",
                doc.uv_set_count(),
                args.path.display()
            );
        });
    }
    if args.list {
        let info = doc.uv_sets_info();
        let v = json!({
            "path": args.path.display().to_string(),
            "has_uv": info.count > 0,
            "uv_set_count": info.count,
            "active": info.active,
            "uv_sets": info
        });
        return json_out(&v, args.json, || print_uv_sets_text(&info));
    }
    if args.islands {
        let mut uv = match args.set {
            Some(i) => doc.uv_layout_at(i).cloned().ok_or_else(|| {
                format!(
                    "UV set {i} does not exist (the subtool has {} set(s))",
                    doc.uv_set_count()
                )
            })?,
            None => doc
                .uv_layout()
                .cloned()
                .ok_or_else(|| "no UV layout: run `gouge unwrap` first".to_owned())?,
        };
        let mesh = gouge_mesh::extract_doc_mesh(&doc, false);
        if uv.matches_mesh(mesh.positions.len(), mesh.triangle_count()) {
            let _ = ensure_tri_island(&mesh, &mut uv);
        }
        let mut v = islands_json(&uv);
        v["path"] = json!(args.path.display().to_string());
        v["action"] = json!("islands");
        v["uv_set"] = json!(args.set.unwrap_or_else(|| doc.active_uv_set()));
        return json_out(&v, args.json, || print_islands_text(&uv));
    }
    let edits = [
        args.move_island.is_some(),
        args.rotate_island.is_some(),
        args.scale_island.is_some(),
        args.pack,
        args.tile_island.is_some(),
        args.activate_tile.is_some(),
    ]
    .iter()
    .filter(|&&b| b)
    .count();
    if edits > 1 {
        return Err(
            "pass only one UV edit: --move, --rotate, --scale, --pack, --tile or --activate-tile"
                .to_owned(),
        );
    }
    if edits == 1 {
        if args.set.is_some() {
            return Err(
                "--set only selects a set to show; edits apply to the active UV set (use `gouge uv --activate N` first)"
                    .to_owned(),
            );
        }
        if let Some(udim) = args.activate_tile {
            let tile = parse_udim(udim).ok_or_else(|| {
                format!(
                    "--activate-tile {udim} is outside 1001..={}",
                    udim_label(MAX_UDIM_TILES - 1)
                )
            })?;
            let previous = doc.activate_uv_tile(tile)?;
            let bytes = save_after(&doc, &args.path)?;
            let uv = doc.uv_layout().cloned();
            let tiles: Vec<u32> = uv
                .as_ref()
                .map(|u| u.tiles_used().iter().map(|&t| udim_label(t)).collect())
                .unwrap_or_default();
            let v = json!({
                "path": args.path.display().to_string(),
                "action": "activate_tile",
                "previous": previous,
                "previous_udim": udim_label(previous),
                "active_tile": tile,
                "active_udim": udim_label(tile),
                "tiles": tiles,
                "undo_depth": doc.undo_depth(),
                "saved": true,
                "saved_bytes": bytes
            });
            return json_out(&v, args.json, || {
                println!(
                    "active UV tile is now {} (UDIM {}); saved {}",
                    tile,
                    udim_label(tile),
                    args.path.display()
                );
            });
        }
        let (mut uv, mesh) = active_uv_for_edit(&doc)?;
        let ok = ensure_tri_island(&mesh, &mut uv);
        if !ok || !gouge_mesh::tri_island_valid(&uv) {
            return Err(
                "UV islands cannot be matched to the mesh: run `gouge unwrap` again".to_owned(),
            );
        }
        let finish = |doc: &mut SculptDoc, uv: UvLayout, label: &str| -> Result<u64, String> {
            doc.replace_active_uv_layout(uv, label)?;
            save_after(doc, &args.path)
        };
        if args.pack {
            if args.tiles.is_some() && !args.strong {
                return Err("--tiles is only valid with --strong".to_owned());
            }
            if args.strong {
                let tile_count = match args.tiles.unwrap_or(0) {
                    0 | 1 => 0,
                    n @ (2 | 4 | 8) => n,
                    other => {
                        return Err(format!(
                            "--tiles {other} is not supported (use 0, 2, 4 or 8)"
                        ))
                    }
                };
                let opts = StrongPackOptions {
                    margin_px: args.margin_px,
                    rotate_to_fit: !args.no_rotate,
                    tile_count,
                    weights: PackCostWeights::default(),
                };
                opts.validate()?;
                let stats = strong_pack_uv(&mesh, &mut uv, &opts)?;
                let tiles: Vec<u32> = stats.tiles.iter().map(|&t| udim_label(t)).collect();
                let coverage = uv.coverage;
                let active_tile = uv.active_tile;
                let cost = stats.cost;
                let bytes = finish(&mut doc, uv, "pack UV islands")?;
                let v = json!({
                    "path": args.path.display().to_string(),
                    "action": "pack",
                    "packer": "strong",
                    "strong": true,
                    "tiles": tiles,
                    "target_tiles": tile_count,
                    "islands": stats.islands,
                    "fill_ratio": stats.fill_ratio,
                    "coverage": coverage,
                    "atlas_size": stats.atlas_size,
                    "margin_px": opts.margin_px,
                    "rotate_to_fit": stats.rotate_to_fit,
                    "cross_tile": stats.cross_tile,
                    "cost": cost.as_ref().map(pack_cost_value),
                    "island_limit": UV_ISLAND_LIMIT,
                    "active_tile": active_tile,
                    "active_udim": udim_label(active_tile),
                    "undo_depth": doc.undo_depth(),
                    "saved": true,
                    "saved_bytes": bytes
                });
                return json_out(&v, args.json, || {
                    println!(
                        "packed {} island(s) into {} tile(s) with the strong packer (target {}), margin {:.1} px, rotate-to-fit {}: fill ratio {:.1}% (coverage {:.1}%); saved {}",
                        stats.islands,
                        tiles.len(),
                        tile_count,
                        opts.margin_px,
                        if stats.rotate_to_fit { "on" } else { "off" },
                        stats.fill_ratio * 100.0,
                        coverage * 100.0,
                        args.path.display()
                    );
                    if let Some(c) = &cost {
                        println!(
                            "  cost: total {:.4} = fill {:.2} x (1 - {:.4}) + distortion {:.2} x {:.4} + seam {:.2} x {:.4} (seam length {:.3})",
                            c.total,
                            c.weight_fill,
                            c.fill_ratio,
                            c.weight_distortion,
                            c.distortion,
                            c.weight_seam,
                            c.seam_ratio,
                            c.seam_length
                        );
                    }
                });
            }
            let opts = UvPackOptions {
                margin_px: args.margin_px,
                rotate_to_fit: !args.no_rotate,
                cross_tile: args.cross_tile,
            };
            opts.validate(uv.atlas_size)?;
            let stats = repack_uv(&mesh, &mut uv, &opts)?;
            let tiles: Vec<u32> = stats.tiles.iter().map(|&t| udim_label(t)).collect();
            let coverage = uv.coverage;
            let active_tile = uv.active_tile;
            let bytes = finish(&mut doc, uv, "pack UV islands")?;
            let v = json!({
                "path": args.path.display().to_string(),
                "action": "pack",
                "packer": "shelf",
                "strong": false,
                "tiles": tiles,
                "islands": stats.islands,
                "fill_ratio": stats.fill_ratio,
                "coverage": coverage,
                "atlas_size": stats.atlas_size,
                "margin_px": opts.margin_px,
                "rotate_to_fit": stats.rotate_to_fit,
                "cross_tile": stats.cross_tile,
                "cost": Value::Null,
                "island_limit": UV_ISLAND_LIMIT,
                "active_tile": active_tile,
                "active_udim": udim_label(active_tile),
                "undo_depth": doc.undo_depth(),
                "saved": true,
                "saved_bytes": bytes
            });
            return json_out(&v, args.json, || {
                println!(
                    "packed {} island(s) into {} tile(s), margin {:.1} px, rotate-to-fit {}, cross-tile {}: fill ratio {:.1}% (coverage {:.1}%); saved {}",
                    stats.islands,
                    tiles.len(),
                    opts.margin_px,
                    if stats.rotate_to_fit { "on" } else { "off" },
                    if stats.cross_tile { "on" } else { "off" },
                    stats.fill_ratio * 100.0,
                    coverage * 100.0,
                    args.path.display()
                );
            });
        }
        if let Some(island) = args.tile_island {
            let udim = args
                .udim
                .ok_or_else(|| "--tile needs --udim N (1001 to 1100)".to_owned())?;
            let tile = parse_udim(udim).ok_or_else(|| {
                format!(
                    "--udim {udim} is outside 1001..={}",
                    udim_label(MAX_UDIM_TILES - 1)
                )
            })?;
            set_island_tile(&mut uv, island, tile)?;
            let tiles: Vec<u32> = uv.tiles_used().iter().map(|&t| udim_label(t)).collect();
            let coverage = uv.coverage;
            let bytes = finish(&mut doc, uv, "assign UV tile")?;
            let v = json!({
                "path": args.path.display().to_string(),
                "action": "tile",
                "island": island,
                "tile": tile,
                "udim": udim_label(tile),
                "tiles": tiles,
                "coverage": coverage,
                "undo_depth": doc.undo_depth(),
                "saved": true,
                "saved_bytes": bytes
            });
            return json_out(&v, args.json, || {
                println!(
                    "island {island} is now in tile {tile} (UDIM {}); tiles: {:?}; saved {}",
                    udim_label(tile),
                    tiles,
                    args.path.display()
                );
            });
        }
        let (island, edit, label) = if let Some(i) = args.move_island {
            (
                i,
                IslandEdit::Move {
                    du: args.du,
                    dv: args.dv,
                },
                "edit UV island",
            )
        } else if let Some(i) = args.rotate_island {
            (i, IslandEdit::Rotate { deg: args.deg }, "edit UV island")
        } else {
            (
                args.scale_island.unwrap_or(0),
                IslandEdit::Scale {
                    factor: args.factor,
                },
                "edit UV island",
            )
        };
        let action = match edit {
            IslandEdit::Move { .. } => "move",
            IslandEdit::Rotate { .. } => "rotate",
            IslandEdit::Scale { .. } => "scale",
        };
        let res = edit_island(&mut uv, island, edit, args.snap)?;
        let tiles: Vec<u32> = uv.tiles_used().iter().map(|&t| udim_label(t)).collect();
        let coverage = uv.coverage;
        let active_tile = uv.active_tile;
        let bytes = finish(&mut doc, uv, label)?;
        let undo_depth = doc.undo_depth();
        let v = json!({
            "path": args.path.display().to_string(),
            "action": action,
            "island": island,
            "bbox_before": res.bbox_before,
            "bbox_after": res.bbox_after,
            "snapped": res.snapped,
            "snap": args.snap,
            "tiles": tiles,
            "active_tile": active_tile,
            "active_udim": udim_label(active_tile),
            "coverage": coverage,
            "undo_depth": undo_depth,
            "saved": true,
            "saved_bytes": bytes
        });
        return json_out(&v, args.json, || {
            println!(
                "{action} island {island}: bbox [{:.3}, {:.3}, {:.3}, {:.3}] -> [{:.3}, {:.3}, {:.3}, {:.3}]{}; saved {}",
                res.bbox_before[0],
                res.bbox_before[1],
                res.bbox_before[2],
                res.bbox_before[3],
                res.bbox_after[0],
                res.bbox_after[1],
                res.bbox_after[2],
                res.bbox_after[3],
                if res.snapped { " (snapped)" } else { "" },
                args.path.display()
            );
        });
    }
    let chosen = match args.set {
        Some(i) => doc.uv_layout_at(i),
        None => doc.uv_layout(),
    };
    match chosen {
        Some(uv) => {
            let mut v = uv_stats_json(uv);
            v["has_uv"] = json!(true);
            v["path"] = json!(args.path.display().to_string());
            v["uv_set"] = json!(args.set.unwrap_or_else(|| doc.active_uv_set()));
            v["uv_set_count"] = json!(doc.uv_set_count());
            v["tiles"] = json!(uv
                .tiles_used()
                .iter()
                .map(|&t| udim_label(t))
                .collect::<Vec<_>>());
            v["active_tile"] = json!(uv.active_tile);
            v["active_udim"] = json!(udim_label(uv.active_tile));
            v["is_udim"] = json!(uv.is_udim());
            json_out(&v, args.json, || {
                print_uv_text(&v);
                println!(
                    "  UDIM tiles: {:?} (active tile {} = UDIM {})",
                    v["tiles"],
                    uv.active_tile,
                    udim_label(uv.active_tile)
                );
            })
        }
        None => {
            if let Some(i) = args.set {
                return Err(format!(
                    "UV set {i} does not exist (the subtool has {} set(s))",
                    doc.uv_set_count()
                ));
            }
            let v = json!({
                "has_uv": false,
                "uv_set_count": doc.uv_set_count(),
                "path": args.path.display().to_string()
            });
            json_out(&v, args.json, || println!("no UV layout"))
        }
    }
}

fn cmd_uv_merge(args: UvMergeArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let (mut uv, mesh) = active_uv_for_edit(&doc)?;
    let ok = ensure_tri_island(&mesh, &mut uv);
    if !ok || !gouge_mesh::tri_island_valid(&uv) {
        return Err(
            "UV islands cannot be matched to the mesh: run `gouge unwrap` again".to_owned(),
        );
    }
    let auto_resolve = !args.no_resolve;
    let (res, resolve) =
        merge_islands_resolved(&mesh, &mut uv, args.island_a, args.island_b, auto_resolve)?;
    doc.replace_active_uv_layout(uv, "merge UV islands")?;
    let bytes = save_after(&doc, &args.path)?;
    let undo_depth = doc.undo_depth();
    let v = json!({
        "path": args.path.display().to_string(),
        "action": "merge",
        "island_a": args.island_a,
        "island_b": args.island_b,
        "island": res.island,
        "islands_before": res.islands_before,
        "islands_after": res.islands_after,
        "island_limit": UV_ISLAND_LIMIT,
        "triangles_merged": res.triangles_merged,
        "mesh_edge": res.mesh_edge,
        "uv_scale": res.uv_scale,
        "uv_rotation_deg": res.uv_rotation_deg,
        "auto_resolve": auto_resolve,
        "resolve": resolve.as_ref().map(resolve_value),
        "undo_depth": undo_depth,
        "saved": true,
        "saved_bytes": bytes
    });
    json_out(&v, args.json, || {
        println!(
            "merged islands {} and {} into island {}: {} -> {} / {} island(s), {} triangle(s), UV scale {:.3}, rotation {:.1} deg; saved {}",
            args.island_a,
            args.island_b,
            res.island,
            res.islands_before,
            res.islands_after,
            UV_ISLAND_LIMIT,
            res.triangles_merged,
            res.uv_scale,
            res.uv_rotation_deg,
            args.path.display()
        );
        print_resolve_text(&resolve, auto_resolve);
    })
}

/// Print the automatic distortion re-solve summary after a merge or stitch.
fn print_resolve_text(resolve: &Option<ResolveStats>, auto_resolve: bool) {
    if !auto_resolve {
        println!("  re-solve: skipped (--no-resolve)");
        return;
    }
    match resolve {
        Some(r) => println!(
            "  re-solve island {} ({} tri(s)): angle distortion {:.4} -> {:.4}, area distortion {:.4} -> {:.4}; total angle {:.4} -> {:.4}, total area {:.4} -> {:.4}; UV scale {:.3}, rotation {:.1} deg",
            r.island,
            r.triangles,
            r.angle_before,
            r.angle_after,
            r.area_before,
            r.area_after,
            r.total_angle_before,
            r.total_angle_after,
            r.total_area_before,
            r.total_area_after,
            r.uv_scale,
            r.uv_rotation_deg
        ),
        None => println!("  re-solve: solver failed, layout unchanged"),
    }
}

fn cmd_uv_stitch(args: UvStitchArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let (mut uv, mesh) = active_uv_for_edit(&doc)?;
    let ok = ensure_tri_island(&mesh, &mut uv);
    if !ok || !gouge_mesh::tri_island_valid(&uv) {
        return Err(
            "UV islands cannot be matched to the mesh: run `gouge unwrap` again".to_owned(),
        );
    }
    let edge_a = parse_edge_spec(&args.edge_a)?;
    let edge_b = parse_edge_spec(&args.edge_b)?;
    let auto_resolve = !args.no_resolve;
    let (res, resolve) = stitch_edges_resolved(&mesh, &mut uv, edge_a, edge_b, auto_resolve)?;
    doc.replace_active_uv_layout(uv, "stitch UV edges")?;
    let bytes = save_after(&doc, &args.path)?;
    let undo_depth = doc.undo_depth();
    let v = json!({
        "path": args.path.display().to_string(),
        "action": "stitch",
        "edge_a": [edge_a.0, edge_a.1],
        "edge_b": [edge_b.0, edge_b.1],
        "island": res.island,
        "islands_before": res.islands_before,
        "islands_after": res.islands_after,
        "island_limit": UV_ISLAND_LIMIT,
        "triangles_merged": res.triangles_merged,
        "mesh_edge": res.mesh_edge,
        "uv_scale": res.uv_scale,
        "uv_rotation_deg": res.uv_rotation_deg,
        "auto_resolve": auto_resolve,
        "resolve": resolve.as_ref().map(resolve_value),
        "undo_depth": undo_depth,
        "saved": true,
        "saved_bytes": bytes
    });
    json_out(&v, args.json, || {
        println!(
            "stitched edge {}:{} to {}:{} into island {}: {} -> {} / {} island(s), {} triangle(s), UV scale {:.3}, rotation {:.1} deg; saved {}",
            edge_a.0,
            edge_a.1,
            edge_b.0,
            edge_b.1,
            res.island,
            res.islands_before,
            res.islands_after,
            UV_ISLAND_LIMIT,
            res.triangles_merged,
            res.uv_scale,
            res.uv_rotation_deg,
            args.path.display()
        );
        print_resolve_text(&resolve, auto_resolve);
    })
}

fn cmd_uv_resolve(args: UvResolveArgs) -> Result<(), String> {
    let doc = load_doc(&args.path)?;
    let (uv, mesh) = match args.set {
        Some(i) => {
            let uv = doc.uv_layout_at(i).cloned().ok_or_else(|| {
                format!(
                    "UV set {i} does not exist (the subtool has {} set(s))",
                    doc.uv_set_count()
                )
            })?;
            (uv, gouge_mesh::extract_doc_mesh(&doc, false))
        }
        None => active_uv_for_edit(&doc)?,
    };
    if !uv.matches_mesh(mesh.positions.len(), mesh.triangle_count()) {
        return Err(format!(
            "UV layout is out of date for this mesh ({} triangles; the layout was built for {}): run `gouge unwrap` again",
            mesh.triangle_count(),
            uv.triangles
        ));
    }
    let uv_set = args.set.unwrap_or_else(|| doc.active_uv_set());
    let report = measure_uv_distortion(&mesh, &uv);
    let v = json!({
        "path": args.path.display().to_string(),
        "action": "uv-resolve",
        "uv_set": uv_set,
        "islands": uv.islands.len(),
        "island_limit": UV_ISLAND_LIMIT,
        "island_limit_exceeded": uv.islands.len() > UV_ISLAND_LIMIT,
        "distortion": distortion_value(&report)
    });
    json_out(&v, args.json, || {
        println!(
            "UV distortion of set {} ({} island(s), limit {}): total angle mean {:.4} (max {:.4}), total area mean {:.4} (max {:.4})",
            uv_set,
            uv.islands.len(),
            UV_ISLAND_LIMIT,
            report.total_angle_mean,
            report.total_angle_max,
            report.total_area_mean,
            report.total_area_max
        );
        for i in &report.islands {
            println!(
                "  island {}: {} tri(s), angle distortion mean {:.4} (max {:.4}), area distortion mean {:.4} (max {:.4})",
                i.island, i.triangles, i.angle_mean, i.angle_max, i.area_mean, i.area_max
            );
        }
    })
}

fn cmd_margin(args: MarginArgs) -> Result<(), String> {
    use gouge_mesh::extract_doc_mesh;
    let mut doc = load_doc(&args.path)?;
    if !(args.fallback.is_finite()
        && (gouge_core::bake::MIN_CAGE_MARGIN..=gouge_core::bake::MAX_CAGE_MARGIN)
            .contains(&args.fallback))
    {
        return Err(format!(
            "fallback bake margin {:.3} is outside {:.1}..={:.1}",
            args.fallback,
            gouge_core::bake::MIN_CAGE_MARGIN,
            gouge_core::bake::MAX_CAGE_MARGIN
        ));
    }
    let mesh = extract_doc_mesh(&doc, false);
    let (action, touched, erased, saved_bytes) = if args.clear {
        let st = doc.clear_bake_margins()?;
        let bytes = save_after(&doc, &args.path)?;
        (st.action, st.touched, st.erased, Some(bytes))
    } else if let Some(text) = &args.points {
        let pts: Vec<[f32; 3]> = parse_points(text)?
            .into_iter()
            .map(|p| p.to_array())
            .collect();
        let value = if args.erase { None } else { Some(args.value) };
        let st =
            doc.paint_bake_margins(&mesh.positions, &pts, args.radius, value, args.fallback)?;
        let bytes = save_after(&doc, &args.path)?;
        (st.action, st.touched, st.erased, Some(bytes))
    } else {
        ("info".to_owned(), 0, 0, None)
    };
    let info = doc.bake_margin_info(args.fallback);
    let mut v = serde_json::to_value(&info).map_err(|e| e.to_string())?;
    v["path"] = json!(args.path.display().to_string());
    v["action"] = json!(action);
    v["touched"] = json!(touched);
    v["erased"] = json!(erased);
    v["fallback"] = json!(args.fallback);
    v["undo_depth"] = json!(doc.undo_depth());
    if let Some(bytes) = saved_bytes {
        v["saved"] = json!(true);
        v["saved_bytes"] = json!(bytes);
    }
    json_out(&v, args.json, || {
        println!(
            "bake margins ({}): {} painted, {} unpainted of {} vertex slot(s); fallback {:+.3}; painted range {:+.3}..{:+.3}, mean {:+.3}",
            action, info.painted, info.unpainted, info.vertices, info.fallback, info.min, info.max, info.mean
        );
        if saved_bytes.is_some() {
            println!("Saved {}", args.path.display());
        }
    })
}

fn cmd_cage(args: CageArgs) -> Result<(), String> {
    use gouge_mesh::extract_doc_mesh;
    let mut doc = load_doc(&args.path)?;
    let mesh = extract_doc_mesh(&doc, false);
    let chosen = [
        args.push,
        args.smooth,
        args.inflate,
        args.deflate,
        args.reset,
        args.info,
    ]
    .iter()
    .filter(|&&b| b)
    .count();
    if chosen > 1 {
        return Err(
            "pass only one cage action: --push, --smooth, --inflate, --deflate, --reset or --info"
                .to_owned(),
        );
    }
    let mut action = "info";
    let mut moved = 0usize;
    let mut saved_bytes: Option<u64> = None;
    if args.reset {
        doc.clear_cage_mesh()?;
        saved_bytes = Some(save_after(&doc, &args.path)?);
        action = "reset";
    } else if args.push || args.smooth || args.inflate || args.deflate {
        if mesh.positions.is_empty() {
            return Err("the active level has no mesh to edit the cage on".to_owned());
        }
        let mut cage = current_cage_mesh(&doc, &mesh, args.envelope, args.fallback_margin);
        if cage.len() != mesh.positions.len() {
            return Err(format!(
                "the stored cage mesh has {} vertices for a mesh with {} vertices: run `gouge cage --reset` first",
                cage.len(),
                mesh.positions.len()
            ));
        }
        if args.push {
            let text = args
                .points
                .as_ref()
                .ok_or_else(|| "--push needs --points \"x,y,z;...\"".to_owned())?;
            let pts: Vec<[f32; 3]> = parse_points(text)?
                .into_iter()
                .map(|p| p.to_array())
                .collect();
            let (next, n) = cage_push(&cage, &mesh, &pts, args.radius, args.delta);
            cage = next;
            moved = n;
            action = "push";
        } else if args.smooth {
            cage = cage_smooth(&cage, &mesh, args.iterations, args.factor);
            action = "smooth";
        } else if args.inflate {
            cage = cage_inflate(&cage, &mesh, args.delta);
            action = "inflate";
        } else {
            cage = cage_inflate(&cage, &mesh, -args.delta);
            action = "deflate";
        }
        let label = format!("{action} cage mesh");
        doc.set_cage_mesh(cage, &label)?;
        saved_bytes = Some(save_after(&doc, &args.path)?);
    }
    let info = doc.cage_info();
    let v = json!({
        "path": args.path.display().to_string(),
        "action": action,
        "enabled": info.enabled,
        "vertices": info.vertices,
        "mesh_vertices": mesh.positions.len(),
        "moved": moved,
        "delta": args.delta,
        "radius": args.radius,
        "iterations": args.iterations,
        "factor": args.factor,
        "envelope": args.envelope,
        "undo_depth": doc.undo_depth(),
        "saved": saved_bytes.is_some(),
        "saved_bytes": saved_bytes
    });
    json_out(&v, args.json, || {
        println!(
            "cage mesh ({}): {} ({} stored vertex position(s), mesh has {}); saved {}",
            action,
            if info.enabled {
                "edited"
            } else {
                "auto offset shell"
            },
            info.vertices,
            mesh.positions.len(),
            if saved_bytes.is_some() { "yes" } else { "no" }
        );
    })
}

fn cmd_remesh(args: RemeshArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let opts = RemeshOptions {
        res: args.res,
        voxel_size_mm: args.voxel_size_mm,
        smooth: args.smooth,
        snap_grid: args.snap_grid,
        project: args.project,
        fill_holes: args.fill_holes,
        hole_limit_blocks: args.hole_limit.unwrap_or(0),
    };
    if opts.res.is_none() && opts.voxel_size_mm.is_none() {
        return Err("pass --res (voxels per unit) or --voxel-size-mm".to_owned());
    }
    let t = Instant::now();
    let stats = doc.remesh_with(&opts)?;
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    let bytes = save_doc(&doc, &args.path)?;
    let t = Instant::now();
    let mesh = gouge_mesh::extract_doc_mesh(&doc, false);
    let extraction_ms = t.elapsed().as_secs_f64() * 1000.0;
    if args.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "remesh": stats,
                "ms": ms,
                "threads": gouge_core::threads::count(),
                "history_bytes": doc.history_bytes(),
                "triangles": mesh.triangle_count(),
                "vertices": mesh.vertex_count(),
                "extraction_ms": extraction_ms,
                "saved_bytes": bytes
            }))
            .map_err(|e| e.to_string())?
        );
    } else {
        println!(
            "remeshed {} -> {} voxels/unit (voxel size {:.3} mm, {} smoothing passes) in {:.1} ms",
            stats.old_res, stats.new_res, stats.voxel_size_mm, stats.smooth_passes, ms
        );
        println!(
            "blocks: {} -> {} active, memory {:.1} MiB, undo memory {} bytes",
            stats.old_active_blocks,
            stats.new_active_blocks,
            stats.memory_bytes as f64 / (1024.0 * 1024.0),
            doc.history_bytes()
        );
        println!(
            "options: snap_grid={} project={} fill_holes={} (holes filled {}, blocks {}), higher levels removed {}",
            stats.snapped_grid,
            stats.projected,
            opts.fill_holes,
            stats.holes_filled,
            stats.hole_blocks_filled,
            stats.removed_higher_levels
        );
        println!(
            "triangles: {} (vertices {})",
            mesh.triangle_count(),
            mesh.vertex_count()
        );
        println!("extraction_ms: {:.1}", extraction_ms);
        println!("Saved {}", args.path.display());
    }
    Ok(())
}

fn cmd_import(args: ImportArgs) -> Result<(), String> {
    if args.output.exists() && !args.force {
        return Err(format!(
            "{} already exists (pass --force to overwrite)",
            args.output.display()
        ));
    }
    let mesh = gouge_mesh::load_obj(&args.input)?;
    let t = Instant::now();
    let volume = voxelize_mesh(&mesh.positions, &mesh.indices, args.res)?;
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    let name = args
        .input
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "Imported".to_owned());
    let doc = SculptDoc::new(name, volume);
    let bytes = save_doc(&doc, &args.output)?;
    let stats = doc.volume.stats();
    let out = json!({
        "input": args.input.display().to_string(),
        "output": args.output.display().to_string(),
        "input_triangles": mesh.triangle_count(),
        "resolution": stats.res,
        "active_blocks": stats.active_blocks,
        "solid_blocks": stats.solid_blocks,
        "volume_memory_bytes": stats.memory_bytes,
        "file_bytes": bytes,
        "ms": ms
    });
    if args.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?
        );
    } else {
        println!(
            "Imported {} triangles from {} at {} voxels/unit",
            mesh.triangle_count(),
            args.input.display(),
            stats.res
        );
        println!(
            "blocks: {} active, {} solid",
            stats.active_blocks, stats.solid_blocks
        );
        println!(
            "Saved {} ({bytes} bytes) in {:.1} ms",
            args.output.display(),
            ms
        );
    }
    Ok(())
}

fn cmd_export(args: ExportArgs) -> Result<(), String> {
    let doc = load_doc(&args.path)?;
    let t = Instant::now();
    let mesh = gouge_mesh::extract_doc_mesh(&doc, args.all);
    let extraction_ms = t.elapsed().as_secs_f64() * 1000.0;
    let format = match args.format {
        Some(f) => f.to_ascii_lowercase(),
        None => args
            .output
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default(),
    };
    // UV layout: OBJ export carries it automatically when it matches the extracted mesh.
    let mut uvs: Option<Vec<[f32; 2]>> = None;
    let mut uv_note: Option<String> = None;
    let mut uv_tiles: Vec<u32> = Vec::new();
    let mut uv_udim = false;
    if format == "obj" && !args.no_uvs && !args.all {
        match doc.uv_layout() {
            Some(uv) if uv.matches_mesh(mesh.positions.len(), mesh.triangle_count()) => {
                if args.quads {
                    uv_note = Some(
                        "quad-dominant faces carry no UVs; UVs were not written (drop --quads to export UVs)"
                            .to_owned(),
                    );
                } else if args.decimate.is_some() {
                    uv_note = Some(
                        "decimation changes the mesh topology; UVs were not written (drop --decimate to export UVs)"
                            .to_owned(),
                    );
                } else {
                    // OBJ vt are written in global UDIM coordinates: tile 0 adds nothing and
                    // islands in tile 1 or later get their 10 x 10 grid offset.
                    let mut layout = uv.clone();
                    let _ = ensure_tri_island(&mesh, &mut layout);
                    uvs = Some((0..layout.uvs.len()).map(|c| layout.udim_uv(c)).collect());
                    uv_udim = layout.is_udim();
                    uv_tiles = layout.tiles_used().iter().map(|&t| udim_label(t)).collect();
                }
            }
            Some(uv) => {
                let note = format!(
                    "UV layout is out of date for this mesh ({} triangles; the layout was built for {}): re-run `gouge unwrap`; exported without UVs",
                    mesh.triangle_count(),
                    uv.triangles
                );
                eprintln!("warning: {note}");
                uv_note = Some(note);
            }
            None => {}
        }
    }
    let t = Instant::now();
    let export_opts = gouge_mcp::ExportOptions {
        normals: !args.no_normals,
        decimate: args.decimate,
        quads: args.quads,
        uvs,
    };
    let outcome = gouge_mcp::export_with_options(&args.output, &mesh, &format, &export_opts)?;
    let write_ms = t.elapsed().as_secs_f64() * 1000.0;
    let mut out = json!({
        "output": args.output.display().to_string(),
        "format": format,
        "bytes": outcome.bytes,
        "triangles": outcome.triangles_after,
        "triangles_before": outcome.triangles_before,
        "vertices": outcome.vertices,
        "quads": outcome.quads,
        "uvs": outcome.uvs,
        "uv_udim": uv_udim,
        "uv_tiles": uv_tiles,
        "decimate": args.decimate,
        "all_subtools": args.all,
        "color": if format == "stl" {
            if mesh.colors.is_some() { "unsupported" } else { "none" }
        } else if mesh.colors.is_some() {
            "vertex"
        } else {
            "none"
        },
        "extraction_ms": extraction_ms,
        "write_ms": write_ms
    });
    if let Some(note) = &uv_note {
        out["uv_note"] = json!(note);
    }
    if args.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?
        );
    } else {
        println!(
            "Exported {} triangles and {} vertices to {} ({format}, {} bytes)",
            outcome.triangles_after,
            outcome.vertices,
            args.output.display(),
            outcome.bytes
        );
        if outcome.triangles_before != outcome.triangles_after {
            println!(
                "decimated: {} -> {} triangles (ratio {})",
                outcome.triangles_before,
                outcome.triangles_after,
                args.decimate.unwrap_or(1.0)
            );
        }
        if outcome.quads > 0 {
            println!(
                "quad-dominant faces written: {} (the other faces stay triangles)",
                outcome.quads
            );
        }
        if outcome.uvs {
            println!(
                "UVs: {} corner coordinates written as OBJ vt (OBJ v = 1 - uv.y)",
                mesh.triangle_count() * 3
            );
            if uv_udim {
                println!("UDIM tiles: {uv_tiles:?} (island UVs offset into the 10 x 10 UDIM grid)");
            }
        } else if let Some(note) = &uv_note {
            println!("UVs: {note}");
        }
        match out["color"].as_str().unwrap_or("none") {
            "vertex" => {
                println!("polypaint: written as vertex colour (PLY uchar RGB; OBJ v x y z r g b)")
            }
            "unsupported" => {
                println!("polypaint: STL has no colour field, so colours are not written")
            }
            _ => {}
        }
        println!(
            "extraction_ms: {:.1}, write_ms: {:.1}",
            extraction_ms, write_ms
        );
    }
    Ok(())
}

fn json_out(v: &Value, json: bool, text: impl FnOnce()) -> Result<(), String> {
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(v).map_err(|e| e.to_string())?
        );
    } else {
        text();
    }
    Ok(())
}

fn subtools_value(doc: &mut SculptDoc) -> Value {
    serde_json::to_value(doc.subtools_info()).unwrap_or(Value::Null)
}

fn print_subtools_text(v: &Value) {
    println!("subtools: {} (active {})", v["count"], v["active"]);
    if let Some(list) = v["subtools"].as_array() {
        for st in list {
            println!(
                "  [{}] {}  res={} levels={} (active {}) visible={} material={} blocks={} memory={:.1} MiB{}",
                st["index"],
                st["name"].as_str().unwrap_or(""),
                st["res"],
                st["level_count"],
                st["active_level"],
                st["visible"],
                st["material"].as_str().unwrap_or(""),
                st["active_blocks"],
                st["memory_bytes"].as_f64().unwrap_or(0.0) / (1024.0 * 1024.0),
                if st["active"].as_bool().unwrap_or(false) { "  <- active" } else { "" }
            );
        }
    }
}

fn save_after(doc: &SculptDoc, path: &Path) -> Result<u64, String> {
    save_doc(doc, path)
}

fn cmd_subtools(args: JsonPathArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let v = subtools_value(&mut doc);
    json_out(&v, args.json, || print_subtools_text(&v))
}

fn cmd_subtool_add(args: SubtoolAddArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let mut vol = build_shape(&args.shape, args.res)?;
    if let Some(off) = &args.offset {
        let o = parse_points(off)?;
        let o = *o.first().ok_or("offset is missing")?;
        vol.origin -= o;
    }
    let name = args
        .name
        .unwrap_or_else(|| format!("subtool {}", doc.subtools_info().count));
    let info = doc.add_subtool(&name, vol, &args.material)?;
    save_after(&doc, &args.path)?;
    let v = serde_json::to_value(info).map_err(|e| e.to_string())?;
    json_out(&v, args.json, || {
        println!(
            "Added subtool '{}' at {} voxels/unit and made it active",
            name, args.res
        );
        print_subtools_text(&v);
    })
}

fn cmd_subtool_select(args: IndexArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let info = doc.switch_subtool(args.index)?;
    save_after(&doc, &args.path)?;
    let v = serde_json::to_value(info).map_err(|e| e.to_string())?;
    json_out(&v, args.json, || print_subtools_text(&v))
}

fn cmd_subtool_rename(args: RenameArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let info = doc.rename_subtool(args.index, &args.name)?;
    save_after(&doc, &args.path)?;
    let v = serde_json::to_value(info).map_err(|e| e.to_string())?;
    json_out(&v, args.json, || print_subtools_text(&v))
}

fn cmd_subtool_material(args: SubtoolMaterialArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let info = doc.set_subtool_material(args.index, &args.material)?;
    save_after(&doc, &args.path)?;
    let v = serde_json::to_value(info).map_err(|e| e.to_string())?;
    json_out(&v, args.json, || print_subtools_text(&v))
}

fn cmd_subtool_visible(args: VisibleArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let info = doc.set_subtool_visible(args.index, args.visible)?;
    save_after(&doc, &args.path)?;
    let v = serde_json::to_value(info).map_err(|e| e.to_string())?;
    json_out(&v, args.json, || print_subtools_text(&v))
}

fn cmd_subtool_duplicate(args: JsonPathArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let info = doc.duplicate_subtool()?;
    save_after(&doc, &args.path)?;
    let v = serde_json::to_value(info).map_err(|e| e.to_string())?;
    json_out(&v, args.json, || print_subtools_text(&v))
}

fn cmd_subtool_remove(args: IndexArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let info = doc.remove_subtool(args.index)?;
    save_after(&doc, &args.path)?;
    let v = serde_json::to_value(info).map_err(|e| e.to_string())?;
    json_out(&v, args.json, || print_subtools_text(&v))
}

fn cmd_subtool_merge(args: IndexArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let stats = doc.merge_subtool(args.index)?;
    save_after(&doc, &args.path)?;
    let mut v = serde_json::to_value(&stats).map_err(|e| e.to_string())?;
    v["subtools"] = subtools_value(&mut doc);
    json_out(&v, args.json, || {
        println!(
            "Merged '{}' into '{}': res {:.0} v/unit (source resampled: {}), {} active blocks, {:.1} MiB",
            stats.source,
            stats.target,
            stats.target_res,
            stats.source_resampled,
            stats.merged_active_blocks,
            stats.memory_bytes as f64 / (1024.0 * 1024.0)
        );
        print_subtools_text(&v["subtools"]);
    })
}

fn cmd_subtool_split(args: GroupArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let res = gouge_mesh::split_by_polygroup(&mut doc, args.group)?;
    save_after(&doc, &args.path)?;
    let mut v = json!({
        "group": res.group,
        "new_subtool": res.new_subtool,
        "new_triangles": res.new_triangles,
        "remaining_triangles": res.remaining_triangles,
        "levels": res.levels,
        "masks_kept": res.masks_kept,
        "groups_kept": res.groups_kept,
        "colors_kept": res.colors_kept
    });
    v["subtools"] = subtools_value(&mut doc);
    json_out(&v, args.json, || {
        println!(
            "Split polygroup {} into '{}': {} triangles split off, {} triangles remain in the source; {} level(s), {} mask / {} group / {} colour blocks kept on each part",
            res.group, res.new_subtool, res.new_triangles, res.remaining_triangles,
            res.levels, res.masks_kept, res.groups_kept, res.colors_kept
        );
        print_subtools_text(&v["subtools"]);
    })
}

fn print_layers_text(v: &Value) {
    let list = v["layers"].as_array().cloned().unwrap_or_default();
    if list.is_empty() {
        println!("no morph layers on the active subtool");
    }
    let active = match v["active_layer"].as_u64() {
        Some(i) => i.to_string(),
        None => "none".to_owned(),
    };
    println!(
        "layers: {} on level {} (selected: {})",
        list.len(),
        v["active_level"],
        active
    );
    for l in list {
        let flags = format!(
            "{}{}{}",
            if l["selected"].as_bool().unwrap_or(false) {
                " selected"
            } else {
                ""
            },
            if l["recording"].as_bool().unwrap_or(false) {
                " recording"
            } else {
                ""
            },
            if l["on_active_level"].as_bool().unwrap_or(false) {
                ""
            } else {
                " other-level"
            }
        );
        println!(
            "  layer {}: '{}' level={} strength={:.2} muted={} blocks={}{}",
            l["index"], l["name"], l["level"], l["strength"], l["muted"], l["blocks"], flags
        );
    }
}

fn layers_json(info: &gouge_core::doc::LayersInfo) -> Value {
    serde_json::to_value(info).unwrap_or(Value::Null)
}

fn cmd_layers(args: JsonPathArgs) -> Result<(), String> {
    let doc = load_doc(&args.path)?;
    let v = layers_json(&doc.layers_info());
    json_out(&v, args.json, || print_layers_text(&v))
}

fn cmd_layer_add(args: LayerAddArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let name = args.name.clone().unwrap_or_default();
    let info = doc.add_layer(&name)?;
    save_after(&doc, &args.path)?;
    let v = layers_json(&info);
    json_out(&v, args.json, || {
        println!("added morph layer and selected it");
        print_layers_text(&v);
    })
}

fn cmd_layer_select(args: LayerSelectArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let index = if args.none { None } else { args.layer };
    let info = doc.select_layer(index)?;
    save_after(&doc, &args.path)?;
    let v = layers_json(&info);
    json_out(&v, args.json, || {
        match index {
            Some(i) => println!("selected layer {i}"),
            None => println!("selected no layer: strokes edit the base field"),
        }
        print_layers_text(&v);
    })
}

fn cmd_layer_strength(args: LayerStrengthArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let info = doc.set_layer_strength(args.layer, args.strength)?;
    save_after(&doc, &args.path)?;
    let v = layers_json(&info);
    json_out(&v, args.json, || {
        println!("layer {} strength = {:.2}", args.layer, args.strength);
        print_layers_text(&v);
    })
}

fn cmd_layer_mute(args: LayerMuteArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let info = doc.set_layer_muted(args.layer, args.muted)?;
    save_after(&doc, &args.path)?;
    let v = layers_json(&info);
    json_out(&v, args.json, || {
        println!(
            "layer {} {}",
            args.layer,
            if args.muted { "muted" } else { "unmuted" }
        );
        print_layers_text(&v);
    })
}

fn cmd_layer_remove(args: LayerIndexArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let info = doc.remove_layer(args.layer)?;
    save_after(&doc, &args.path)?;
    let v = layers_json(&info);
    json_out(&v, args.json, || {
        println!(
            "removed layer {} and took its effect out of the level",
            args.layer
        );
        print_layers_text(&v);
    })
}

fn cmd_layer_bake(args: LayerIndexArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let info = doc.bake_layer(args.layer)?;
    save_after(&doc, &args.path)?;
    let v = layers_json(&info);
    json_out(&v, args.json, || {
        println!("baked layer {} into the base field", args.layer);
        print_layers_text(&v);
    })
}

fn cmd_layer_move(args: LayerMoveArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let info = doc.move_layer(args.from, args.to)?;
    save_after(&doc, &args.path)?;
    let v = layers_json(&info);
    json_out(&v, args.json, || {
        println!("moved layer {} to position {}", args.from, args.to);
        print_layers_text(&v);
    })
}

fn cmd_group_paint(args: GroupPaintArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let pts = parse_points(&args.points)?;
    let stats = doc.paint_group(&pts, args.radius, args.group)?;
    save_after(&doc, &args.path)?;
    let v = serde_json::to_value(&stats).map_err(|e| e.to_string())?;
    json_out(&v, args.json, || {
        println!(
            "Painted polygroup {}: {} cells, {} blocks changed",
            stats.group, stats.cells, stats.blocks_changed
        );
    })
}

fn cmd_group_fill(args: GroupFillArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let pts = parse_points(&args.seed)?;
    let seed = *pts.first().ok_or("seed point is missing")?;
    let stats = doc.fill_group(seed, args.group)?;
    save_after(&doc, &args.path)?;
    let v = serde_json::to_value(&stats).map_err(|e| e.to_string())?;
    json_out(&v, args.json, || {
        println!(
            "Filled polygroup {}: {} cells, {} blocks changed",
            stats.group, stats.cells, stats.blocks_changed
        );
    })
}

fn cmd_groups(args: JsonPathArgs) -> Result<(), String> {
    let doc = load_doc(&args.path)?;
    let v = json!({ "groups": doc.groups_info(), "active_level": doc.active_level() });
    json_out(&v, args.json, || {
        let list = v["groups"].as_array().cloned().unwrap_or_default();
        if list.is_empty() {
            println!("no polygroups on the active level");
        }
        for g in list {
            println!(
                "  polygroup {}: {} cells in {} blocks",
                g["group"], g["cells"], g["blocks"]
            );
        }
    })
}

fn cmd_group_clear(args: JsonPathArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let stats = doc.clear_groups()?;
    save_after(&doc, &args.path)?;
    let v = serde_json::to_value(&stats).map_err(|e| e.to_string())?;
    json_out(&v, args.json, || {
        println!(
            "Cleared polygroups: {} blocks changed",
            stats.blocks_changed
        );
    })
}

fn cmd_mask_group(args: MaskGroupArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let stats = doc.mask_by_group(args.group, args.invert)?;
    save_after(&doc, &args.path)?;
    let v = serde_json::to_value(&stats).map_err(|e| e.to_string())?;
    json_out(&v, args.json, || {
        println!(
            "{}: {} protected cells, {} mask blocks",
            stats.action, stats.protected_cells, stats.mask_blocks
        );
    })
}

fn cmd_mask_grow(args: StepsArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let stats = doc.grow_mask(args.steps)?;
    save_after(&doc, &args.path)?;
    let v = serde_json::to_value(&stats).map_err(|e| e.to_string())?;
    json_out(&v, args.json, || {
        println!(
            "grow mask ({} steps): {} protected cells, {} mask blocks",
            args.steps, stats.protected_cells, stats.mask_blocks
        );
    })
}

fn cmd_mask_shrink(args: StepsArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let stats = doc.shrink_mask(args.steps)?;
    save_after(&doc, &args.path)?;
    let v = serde_json::to_value(&stats).map_err(|e| e.to_string())?;
    json_out(&v, args.json, || {
        println!(
            "shrink mask ({} steps): {} protected cells, {} mask blocks",
            args.steps, stats.protected_cells, stats.mask_blocks
        );
    })
}

fn cmd_mask_invert(args: JsonPathArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let stats = doc.invert_mask()?;
    save_after(&doc, &args.path)?;
    let v = serde_json::to_value(&stats).map_err(|e| e.to_string())?;
    json_out(&v, args.json, || {
        println!(
            "invert mask: {} protected cells, {} mask blocks",
            stats.protected_cells, stats.mask_blocks
        );
    })
}

fn cmd_mask_clear(args: JsonPathArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let stats = doc.clear_mask()?;
    save_after(&doc, &args.path)?;
    let v = serde_json::to_value(&stats).map_err(|e| e.to_string())?;
    json_out(&v, args.json, || {
        println!(
            "clear mask: {} protected cells, {} mask blocks",
            stats.protected_cells, stats.mask_blocks
        );
    })
}

fn cmd_paint(args: PaintArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let pts = parse_points(&args.points)?;
    let color = parse_color(&args.color)?;
    let t = Instant::now();
    let stats = doc.paint_color(&pts, args.radius, color, args.strength)?;
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    save_after(&doc, &args.path)?;
    let mut v = serde_json::to_value(&stats).map_err(|e| e.to_string())?;
    v["ms"] = json!(ms);
    v["hex"] = json!(color_hex(stats.color));
    json_out(&v, args.json, || {
        println!(
            "paint: {} cells in {} blocks changed, colour {} in {:.1} ms",
            stats.cells,
            stats.blocks_changed,
            v["hex"].as_str().unwrap_or(""),
            ms
        );
    })
}

fn cmd_paint_fill(args: PaintFillArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let color = parse_color(&args.color)?;
    let t = Instant::now();
    let stats = match args.group {
        Some(g) => doc.fill_group_color(g, color)?,
        None => doc.fill_color(color)?,
    };
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    save_after(&doc, &args.path)?;
    let mut v = serde_json::to_value(&stats).map_err(|e| e.to_string())?;
    v["ms"] = json!(ms);
    v["hex"] = json!(color_hex(stats.color));
    json_out(&v, args.json, || {
        println!(
            "{}: {} cells in {} blocks changed, colour {}, {:.1} ms",
            stats.action,
            stats.cells,
            stats.blocks_changed,
            v["hex"].as_str().unwrap_or(""),
            ms
        );
    })
}

fn cmd_paint_clear(args: JsonPathArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let t = Instant::now();
    let stats = doc.clear_color()?;
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    save_after(&doc, &args.path)?;
    let mut v = serde_json::to_value(&stats).map_err(|e| e.to_string())?;
    v["ms"] = json!(ms);
    v["paint"] = serde_json::to_value(doc.color_info()).map_err(|e| e.to_string())?;
    json_out(&v, args.json, || {
        println!(
            "clear colour: {} blocks changed, {:.1} ms; {} painted cells remain",
            stats.blocks_changed,
            ms,
            doc.color_info().painted_cells
        );
    })
}

fn cmd_pick_color(args: PickColorArgs) -> Result<(), String> {
    let doc = load_doc(&args.path)?;
    let p = parse_vec3(&args.point, "point")?;
    let (rgb, painted) = doc.pick_color(p)?;
    let v = json!({
        "rgb": rgb,
        "hex": color_hex(rgb),
        "painted": painted
    });
    json_out(&v, args.json, || {
        println!(
            "colour at point: {} ({}{})",
            v["hex"].as_str().unwrap_or(""),
            if painted {
                "painted"
            } else {
                "unpainted clay base"
            },
            if painted {
                ""
            } else {
                "; rgb 0.70, 0.65, 0.57"
            }
        );
    })
}

fn cmd_mask_cavity(args: MaskCavityArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let t = Instant::now();
    let stats = doc.mask_by_cavity(args.threshold, args.invert)?;
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    save_after(&doc, &args.path)?;
    let mut v = serde_json::to_value(&stats).map_err(|e| e.to_string())?;
    v["ms"] = json!(ms);
    v["threshold"] = json!(args.threshold);
    json_out(&v, args.json, || {
        println!(
            "mask by cavity (threshold {}): {} protected cells, {} mask blocks, {:.1} ms",
            args.threshold, stats.protected_cells, stats.mask_blocks, ms
        );
    })
}

struct BlockoutSpec {
    prompt: Option<String>,
    image: Option<PathBuf>,
    provider: Option<String>,
    seed: u64,
    res: f32,
    smooth: u32,
    mirror_x: bool,
    depth_scale: f32,
}

fn build_blockout_volume(spec: &BlockoutSpec) -> Result<(Volume, BlockoutInfo, f64), String> {
    if !(spec.res.is_finite() && (8.0..=512.0).contains(&spec.res)) {
        return Err("blockout: --res must be between 8 and 512 voxels per unit".to_owned());
    }
    if spec.smooth > 4 {
        return Err("blockout: --smooth must be 0 to 4 passes".to_owned());
    }
    let t = Instant::now();
    let (vol, info) = if let Some(provider) = &spec.provider {
        if !provider.eq_ignore_ascii_case("stability") {
            return Err(format!(
                "blockout: unknown provider '{provider}' (supported: stability)"
            ));
        }
        if spec.image.is_some() {
            return Err(
                "blockout: --provider is only for text prompts; local image blockout is offline"
                    .to_owned(),
            );
        }
        let prompt = spec
            .prompt
            .as_deref()
            .ok_or_else(|| "blockout: --provider needs --prompt".to_owned())?;
        let (vol, info, _img) = provider_blockout(
            prompt,
            spec.seed,
            spec.res,
            spec.smooth,
            spec.depth_scale,
            spec.mirror_x,
        )?;
        (vol, info)
    } else {
        match (&spec.prompt, &spec.image) {
            (Some(prompt), None) => prompt_blockout(prompt, spec.seed, spec.res, spec.smooth)?,
            (None, Some(image)) => {
                let img = load_blockout_image(image)
                    .map_err(|e| format!("blockout: {e}"))?;
                image_blockout(
                    &img,
                    spec.res,
                    spec.depth_scale,
                    spec.smooth,
                    spec.mirror_x,
                )?
            }
            (Some(_), Some(_)) => {
                return Err("blockout: pass exactly one of --prompt or --image".to_owned())
            }
            (None, None) => {
                return Err(
                    "blockout: pass --prompt <text>, --image <file> or --provider stability --prompt <text>"
                        .to_owned(),
                )
            }
        }
    };
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    Ok((vol, info, ms))
}

fn default_blockout_name(info: &BlockoutInfo, explicit: Option<&str>) -> String {
    if let Some(n) = explicit {
        return n.to_owned();
    }
    match info.method.as_str() {
        "prompt" => info.preset.clone(),
        "provider" => "hosted blockout".to_owned(),
        _ => "image blockout".to_owned(),
    }
}

fn blockout_json(
    info: &BlockoutInfo,
    triangles: usize,
    added_subtool: bool,
    blockout_ms: f64,
    extract_ms: f64,
    total_ms: f64,
    path: &Path,
) -> Value {
    json!({
        "path": path.display().to_string(),
        "method": info.method,
        "preset": info.preset,
        "prompt": info.prompt,
        "seed": info.seed,
        "res": info.res,
        "smooth": info.smooth,
        "mirrored": info.mirrored,
        "depth_scale": info.depth_scale,
        "image_width": info.image_width,
        "image_height": info.image_height,
        "bounds_min": info.bounds_min,
        "bounds_max": info.bounds_max,
        "bounds_size": info.bounds_size,
        "active_blocks": info.active_blocks,
        "solid_blocks": info.solid_blocks,
        "blocks": info.active_blocks + info.solid_blocks,
        "cells": info.cells(),
        "memory_bytes": info.memory_bytes,
        "triangles": triangles,
        "added_subtool": added_subtool,
        "blockout_ms": blockout_ms,
        "extract_ms": extract_ms,
        "total_ms": total_ms,
        "ms": blockout_ms,
    })
}

fn cmd_blockout(args: BlockoutArgs) -> Result<(), String> {
    let total = Instant::now();
    let spec = BlockoutSpec {
        prompt: args.prompt.clone(),
        image: args.image.clone(),
        provider: args.provider.clone(),
        seed: args.seed,
        res: args.res,
        smooth: args.smooth,
        mirror_x: args.mirror_x,
        depth_scale: args.depth_scale,
    };
    let (vol, info, blockout_ms) = build_blockout_volume(&spec)?;
    let existed = args.path.exists();
    let default_name = default_blockout_name(&info, args.name.as_deref());
    let doc_name = if existed {
        String::new()
    } else if let Some(n) = args.name.clone() {
        n
    } else {
        args.path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| default_name.clone())
    };
    let mut doc = if existed {
        load_doc(&args.path)?
    } else {
        SculptDoc::new(doc_name, vol.clone())
    };
    if existed {
        doc.add_subtool(&default_name, vol, "clay")?;
    }
    let te = Instant::now();
    let mesh = gouge_mesh::extract_mesh(&doc.volume);
    let triangles = mesh.triangle_count();
    let extract_ms = te.elapsed().as_secs_f64() * 1000.0;
    save_doc(&doc, &args.path)?;
    let total_ms = total.elapsed().as_secs_f64() * 1000.0;
    let v = blockout_json(
        &info,
        triangles,
        existed,
        blockout_ms,
        extract_ms,
        total_ms,
        &args.path,
    );
    json_out(&v, args.json, || {
        println!(
            "blockout from {} ({}) -> {}: {}",
            info.method,
            info.preset,
            args.path.display(),
            if existed {
                "added as new active subtool"
            } else {
                "new document"
            }
        );
        if let Some(p) = &info.prompt {
            println!("prompt: {p} (seed {})", info.seed);
        }
        if let (Some(w), Some(h)) = (info.image_width, info.image_height) {
            println!(
                "image: {w} x {h} px, depth_scale {:.2}, mirrored {}{}",
                info.depth_scale,
                info.mirrored,
                if info.method == "provider" {
                    " (hosted provider)"
                } else {
                    ""
                }
            );
        }
        println!(
            "bounds: [{:.3}, {:.3}, {:.3}] to [{:.3}, {:.3}, {:.3}] size [{:.3}, {:.3}, {:.3}]",
            info.bounds_min.unwrap_or([0.0; 3])[0],
            info.bounds_min.unwrap_or([0.0; 3])[1],
            info.bounds_min.unwrap_or([0.0; 3])[2],
            info.bounds_max.unwrap_or([0.0; 3])[0],
            info.bounds_max.unwrap_or([0.0; 3])[1],
            info.bounds_max.unwrap_or([0.0; 3])[2],
            info.bounds_size[0],
            info.bounds_size[1],
            info.bounds_size[2]
        );
        println!(
            "res: {} voxels/unit, smooth {}; {} active blocks, {} solid blocks, {} cells",
            info.res,
            info.smooth,
            info.active_blocks,
            info.solid_blocks,
            info.cells()
        );
        println!(
            "triangles: {triangles}; blockout {:.1} ms, extract {:.1} ms, total {:.1} ms",
            blockout_ms, extract_ms, total_ms
        );
    })
}

fn cmd_insert_mesh(args: InsertMeshArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let at = parse_vec3(&args.at, "at")?;
    let rot = parse_vec3(&args.rotation, "rotation")?;
    let rotation_deg = [rot.x, rot.y, rot.z];
    let remesh = !args.no_remesh;
    let t = Instant::now();
    let stats = match (&args.shape, &args.file) {
        (Some(shape), None) => {
            doc.insert_shape(shape, at, args.size, rotation_deg, args.mirror_x, remesh)?
        }
        (None, Some(file)) => {
            let mesh = gouge_mesh::load_obj(file)?;
            let res = doc.volume.res;
            let vol = voxelize_mesh(&mesh.positions, &mesh.indices, res)?;
            let name = file
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "obj".to_owned());
            doc.insert_volume(
                &vol,
                &name,
                at,
                args.size,
                rotation_deg,
                args.mirror_x,
                remesh,
            )?
        }
        _ => return Err("pass exactly one of --shape or --file".to_owned()),
    };
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    save_after(&doc, &args.path)?;
    let tris = gouge_mesh::extract_mesh(&doc.volume).triangle_count();
    let mut v = serde_json::to_value(&stats).map_err(|e| e.to_string())?;
    v["ms"] = json!(ms);
    v["triangles"] = json!(tris);
    v["active_blocks"] = json!(doc.volume.stats().active_blocks);
    json_out(&v, args.json, || {
        println!(
            "inserted '{}' at [{:.3}, {:.3}, {:.3}], scale {:.3}, mirror_x {}, remesh join {}; {} triangles, {} active blocks, {:.1} ms",
            stats.source, at.x, at.y, at.z, stats.scale, stats.mirrored, remesh, tris, v["active_blocks"], ms
        );
    })
}

fn parse_guides(list: &[String]) -> Result<Vec<Vec<[f32; 3]>>, String> {
    let mut out = Vec::new();
    for text in list {
        let pts = parse_points(text)?;
        if pts.len() >= 2 {
            out.push(pts.iter().map(|p| p.to_array()).collect());
        }
    }
    Ok(out)
}

/// Run retopology on the active level and return the JSON stats and mesh.
fn run_retopo(
    doc: &SculptDoc,
    opts: &RetopoOptions,
) -> Result<(gouge_mesh::RetopoResult, f64), String> {
    let t = Instant::now();
    let res = gouge_mesh::retopo_volume(&doc.volume, opts)?;
    Ok((res, t.elapsed().as_secs_f64() * 1000.0))
}

fn retopo_json(res: &gouge_mesh::RetopoResult, ms: f64, out: Option<&Path>) -> Value {
    let st = &res.stats;
    json!({
        "target_quads": st.target_quads,
        "quads": st.quads,
        "triangles": st.triangles,
        "faces": st.faces,
        "quad_percent": st.quad_percent,
        "quad_percent_baseline": st.quad_percent_baseline,
        "vertices": st.vertices,
        "source_res": st.source_res,
        "retopo_res": st.retopo_res,
        "extracted_triangles": st.extracted_triangles,
        "mean_surface_distance": st.mean_surface_distance,
        "max_surface_distance": st.max_surface_distance,
        "mean_surface_distance_before": st.mean_surface_distance_before,
        "max_surface_distance_before": st.max_surface_distance_before,
        "boundary_edges": st.boundary_edges,
        "guides": st.guides,
        "curvature": st.curvature,
        "edge_loops": st.edge_loops,
        "loops": st.loops,
        "mean_loop_length": st.mean_loop_length,
        "loop_quad_percent": st.loop_quad_percent,
        "ms": ms,
        "output": out.map(|p| p.display().to_string())
    })
}

fn cmd_retopo(args: RetopoArgs) -> Result<(), String> {
    let (doc, load_ms) = load_doc_timed(&args.path)?;
    let opts = RetopoOptions {
        target_quads: args.target_quads,
        guides: parse_guides(&args.guides)?,
        curvature: args.curvature,
        loops: !args.no_loops,
    };
    let (res, ms) = run_retopo(&doc, &opts)?;
    if let Some(out) = &args.out {
        let fmt = out
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        match fmt.as_str() {
            "obj" => {
                gouge_mesh::write_obj_faces(out, &res.mesh, true, &res.faces)?;
            }
            "ply" => {
                gouge_mesh::write_ply_faces(out, &res.mesh, &res.faces)?;
            }
            _ => return Err("retopo --out must end in .obj or .ply".to_owned()),
        }
    }
    let mut v = retopo_json(&res, ms, args.out.as_deref());
    v["load_ms"] = json!(load_ms);
    json_out(&v, args.json, || {
        println!(
            "retopo: {} quads + {} triangles = {} faces ({:.1}% quads, {:.1}% with plain pairing), {} vertices, target {} quads",
            v["quads"], v["triangles"], v["faces"], v["quad_percent"].as_f64().unwrap_or(0.0), v["quad_percent_baseline"].as_f64().unwrap_or(0.0), v["vertices"], v["target_quads"]
        );
        println!(
            "edge loops: {} (mean {:.1} quads, {:.1}% of quads on loops of 4+); guides {}",
            v["loops"],
            v["mean_loop_length"].as_f64().unwrap_or(0.0),
            v["loop_quad_percent"].as_f64().unwrap_or(0.0),
            v["guides"]
        );
        println!(
            "surface distance to active level before retopo: mean {:.6}, max {:.6}; after: mean {:.6}, max {:.6} world units; boundary edges {}",
            v["mean_surface_distance_before"].as_f64().unwrap_or(0.0),
            v["max_surface_distance_before"].as_f64().unwrap_or(0.0),
            v["mean_surface_distance"].as_f64().unwrap_or(0.0),
            v["max_surface_distance"].as_f64().unwrap_or(0.0),
            v["boundary_edges"]
        );
        println!(
            "resolution {:.0} -> retopo {:.0} v/unit, extracted {} triangles, {} ms",
            v["source_res"].as_f64().unwrap_or(0.0),
            v["retopo_res"].as_f64().unwrap_or(0.0),
            v["extracted_triangles"],
            v["ms"].as_f64().unwrap_or(0.0)
        );
        if let Some(out) = &args.out {
            println!(
                "wrote {} ({})",
                out.display(),
                v["output"].as_str().unwrap_or("")
            );
        }
    })
}

struct RenderOutcome {
    json: Value,
}

fn run_render(doc: &SculptDoc, args: &RenderArgs) -> Result<RenderOutcome, String> {
    let material = Material::parse(&args.material)
        .ok_or_else(|| format!("unknown material '{}'", args.material))?;
    if !(args.cavity.is_finite() && (0.0..=1.0).contains(&args.cavity)) {
        return Err(format!(
            "--cavity must be between 0 and 1 (got {})",
            args.cavity
        ));
    }
    if !(args.curvature.is_finite() && (0.0..=1.0).contains(&args.curvature)) {
        return Err(format!(
            "--curvature must be between 0 and 1 (got {})",
            args.curvature
        ));
    }
    let t = Instant::now();
    let (mesh, material_slots) = if let Some(target) = args.retopo {
        let mesh = gouge_mesh::retopo_volume(
            &doc.volume,
            &RetopoOptions {
                target_quads: target,
                guides: Vec::new(),
                curvature: 0.5,
                loops: true,
            },
        )?
        .mesh;
        (mesh, None)
    } else {
        let (mesh, slots) = gouge_mesh::extract_doc_mesh_materials(doc);
        (mesh, Some(slots))
    };
    let extraction_ms = t.elapsed().as_secs_f64() * 1000.0;
    let mut settings = RenderSettings {
        width: args.width,
        height: args.height,
        material,
        show_floor: !args.no_floor,
        supersample: args.supersample.clamp(1, 3),
        wireframe: args.wireframe,
        preview: args.preview,
        cavity: args.cavity,
        curvature: args.curvature,
        ..RenderSettings::default()
    };
    let mut camera = Camera::default();
    if let Some((lo, hi)) = mesh.bounds() {
        camera.fit_bounds(lo, hi, args.width as f32 / args.height.max(1) as f32);
    }
    if let Some(yaw) = args.yaw {
        camera.yaw = yaw;
    }
    if let Some(pitch) = args.pitch {
        camera.pitch = pitch;
    }
    if let Some(distance) = args.distance {
        camera.distance = distance;
    }
    settings.camera = camera;
    let view = args.view.to_ascii_lowercase();
    let colors = if args.retopo.is_some() && view == "clay" {
        None
    } else if view == "select" && args.retopo.is_none() {
        Some(gouge_mesh::selection_colors(&doc.volume, &mesh))
    } else {
        gouge_mesh::view_colors(&mesh, &view)?
    };
    // Overlay lines: painted seams in blue and the cage wireframe in orange.
    let mut lines: Vec<LineSeg> = Vec::new();
    if args.seams {
        for seg in doc.seams() {
            lines.push(LineSeg {
                a: seg[0],
                b: seg[1],
                color: [0.24, 0.52, 0.95],
            });
        }
    }
    if let Some(env) = args.cage {
        if !(env.is_finite() && (0.0..=2.0).contains(&env)) {
            return Err(format!(
                "--cage must be between 0 and 2 world units (got {env})"
            ));
        }
        for seg in gouge_mesh::cage_wire(&mesh, env) {
            lines.push(LineSeg {
                a: seg[0],
                b: seg[1],
                color: [1.0, 0.55, 0.15],
            });
        }
    }
    let t = Instant::now();
    let mut renderer = Renderer::new()?;
    let scene = SceneMesh {
        key: 1,
        positions: &mesh.positions,
        normals: &mesh.normals,
        colors: colors.as_deref(),
        materials: material_slots.as_deref(),
        indices: &mesh.indices,
        lines: if lines.is_empty() {
            None
        } else {
            Some(lines.as_slice())
        },
    };
    let rgba = renderer.render_rgba(Some(scene), &settings)?;
    let bytes = gouge_render::write_png(&args.out, settings.width, settings.height, &rgba)?;
    let render_ms = t.elapsed().as_secs_f64() * 1000.0;
    let adapter = renderer.adapter_description();
    let peak = peak_rss_bytes();
    Ok(RenderOutcome {
        json: json!({
            "output": args.out.display().to_string(),
            "width": settings.width,
            "height": settings.height,
            "supersample": settings.supersample,
            "wireframe": settings.wireframe,
            "material": material.name(),
            "preview": settings.preview,
            "cavity": ((settings.cavity as f64) * 1000.0).round() / 1000.0,
            "curvature": ((settings.curvature as f64) * 1000.0).round() / 1000.0,
            "view": view,
            "seams": args.seams,
            "cage": args.cage,
            "overlay_lines": lines.len(),
            "vertex_color": colors.is_some(),
            "subtool_materials": material_slots.is_some(),
            "triangles": mesh.triangle_count(),
            "vertices": mesh.vertex_count(),
            "bytes": bytes,
            "adapter": adapter,
            "extraction_ms": extraction_ms,
            "render_ms": render_ms,
            "peak_memory_bytes": peak
        }),
    })
}

fn cmd_render(args: RenderArgs) -> Result<(), String> {
    let (doc, load_ms) = load_doc_timed(&args.path)?;
    let outcome = run_render(&doc, &args)?;
    let mut out = outcome.json;
    out["load_ms"] = json!(load_ms);
    if args.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?
        );
    } else {
        println!(
            "Rendered {} triangles to {} ({} x {}, {}x supersample, {}, view {})",
            out["triangles"],
            out["output"].as_str().unwrap_or(""),
            out["width"],
            out["height"],
            out["supersample"],
            out["material"].as_str().unwrap_or(""),
            out["view"].as_str().unwrap_or("clay")
        );
        println!("adapter: {}", out["adapter"].as_str().unwrap_or(""));
        println!(
            "load_ms: {:.1}, extraction_ms: {:.1}, render_ms: {:.1}",
            load_ms,
            out["extraction_ms"].as_f64().unwrap_or(0.0),
            out["render_ms"].as_f64().unwrap_or(0.0)
        );
        println!("png_bytes: {}", out["bytes"]);
        if let Some(peak) = out["peak_memory_bytes"].as_u64() {
            println!(
                "peak_memory_bytes: {} ({:.1} MiB)",
                peak,
                peak as f64 / (1024.0 * 1024.0)
            );
        }
    }
    Ok(())
}

/// Render a turntable: PNG frames, one looping GIF and one animated WebP in `args.out`.
/// `spin` rotates the mesh around `axis` under a fixed camera; `orbit` moves the camera around
/// the mesh from `start` to `end` azimuth at a fixed `elevation` and `radius`. Returns the JSON
/// summary.
fn run_turntable(doc: &SculptDoc, args: &TurntableArgs) -> Result<Value, String> {
    let material = Material::parse(&args.material)
        .ok_or_else(|| format!("unknown material '{}'", args.material))?;
    if !(1..=720).contains(&args.frames) {
        return Err(format!(
            "turntable frames {} are outside 1..=720",
            args.frames
        ));
    }
    let path_mode = args.orbit_path.to_ascii_lowercase();
    if !matches!(path_mode.as_str(), "spin" | "orbit") {
        return Err(format!(
            "unknown turntable path '{}' (expected spin or orbit)",
            args.orbit_path
        ));
    }
    let axis = args.axis.to_ascii_lowercase();
    if !turntable_axis_valid(&axis) {
        return Err(format!(
            "unknown axis '{}' (expected {})",
            args.axis,
            TURNTABLE_AXES.join(", ")
        ));
    }
    let gif_palette = args.gif_palette.to_ascii_lowercase();
    if !matches!(gif_palette.as_str(), "global" | "frame") {
        return Err(format!(
            "unknown GIF palette '{}' (expected global or frame)",
            args.gif_palette
        ));
    }
    if !(1..=60).contains(&args.fps) {
        return Err(format!("turntable fps {} is outside 1..=60", args.fps));
    }
    if !(1..=3).contains(&args.supersample) {
        return Err(format!(
            "turntable supersample {} is outside 1..=3",
            args.supersample
        ));
    }
    if !(args.start.is_finite()) {
        return Err("turntable start angle must be a number".to_owned());
    }
    if let Some(end) = args.end {
        if !end.is_finite() {
            return Err("turntable end angle must be a number".to_owned());
        }
    }
    if !(args.elevation.is_finite() && (-89.0..=89.0).contains(&args.elevation)) {
        return Err(format!(
            "turntable elevation {} is outside -89..=89 degrees",
            args.elevation
        ));
    }
    if let Some(radius) = args.radius {
        if !(radius.is_finite() && radius > 0.0) {
            return Err(format!(
                "turntable radius {radius} must be a positive number of world units"
            ));
        }
    }
    let (width, height) = match (args.width, args.height) {
        (Some(w), Some(h)) => (w, h),
        (Some(w), None) => (w, w),
        (None, Some(h)) => (h, h),
        (None, None) => {
            if !(64..=2048).contains(&args.res) {
                return Err(format!(
                    "turntable resolution {} is outside 64..=2048",
                    args.res
                ));
            }
            (args.res, args.res)
        }
    };
    if width == 0 || height == 0 || width > 4096 || height > 4096 {
        return Err(format!(
            "turntable frame size {width} x {height} is outside 1..=4096"
        ));
    }
    let view = args.view.to_ascii_lowercase();
    let t = Instant::now();
    let (mesh, material_slots) = gouge_mesh::extract_doc_mesh_materials(doc);
    let colors = if view == "select" {
        Some(gouge_mesh::selection_colors(&doc.volume, &mesh))
    } else {
        gouge_mesh::view_colors(&mesh, &view)?
    };
    let mut settings = RenderSettings {
        width,
        height,
        material,
        show_floor: !args.no_floor,
        supersample: args.supersample,
        ..RenderSettings::default()
    };
    let mut camera = Camera::default();
    if let Some((lo, hi)) = mesh.bounds() {
        camera.fit_bounds(lo, hi, width as f32 / height.max(1) as f32);
    }
    settings.camera = camera;
    let mut renderer = Renderer::new()?;
    let (frames, end_deg, elevation_deg, radius) = if path_mode == "orbit" {
        let end = args.end.unwrap_or(args.start + 360.0);
        let radius = args.radius.unwrap_or(camera.distance);
        if !(radius.is_finite() && radius > 0.0) {
            return Err(format!(
                "turntable radius {radius} must be a positive number of world units"
            ));
        }
        let frames = render_orbit_frames(
            &mut renderer,
            &mesh,
            colors.as_deref(),
            Some(material_slots.as_slice()),
            &settings,
            args.frames,
            args.start,
            end,
            args.elevation,
            radius,
        )?;
        (frames, Some(end), Some(args.elevation), Some(radius))
    } else {
        let frames = render_turntable_frames(
            &mut renderer,
            &mesh,
            colors.as_deref(),
            Some(material_slots.as_slice()),
            &settings,
            args.frames,
            &axis,
            args.start,
        )?;
        (frames, None, None, None)
    };
    std::fs::create_dir_all(&args.out)
        .map_err(|e| format!("cannot create {}: {e}", args.out.display()))?;
    let digits = (args.frames.saturating_sub(1)).to_string().len().max(3);
    let mut png_bytes = 0u64;
    for (i, rgba) in frames.iter().enumerate() {
        let path = args.out.join(format!("turntable_{i:0digits$}.png"));
        png_bytes += gouge_render::write_png(&path, width, height, rgba)?;
    }
    let delay_cs = ((100.0f32 / args.fps as f32).round() as u16).max(1);
    let gif = encode_gif_with(width, height, &frames, delay_cs, gif_palette == "frame")?;
    let gif_path = args.out.join("turntable.gif");
    std::fs::write(&gif_path, &gif)
        .map_err(|e| format!("cannot write {}: {e}", gif_path.display()))?;
    let delay_ms = ((1000.0f32 / args.fps as f32).round() as u32).max(1);
    let webp = encode_webp_anim(width, height, &frames, delay_ms, 0)?;
    let webp_path = args.out.join("turntable.webp");
    std::fs::write(&webp_path, &webp)
        .map_err(|e| format!("cannot write {}: {e}", webp_path.display()))?;
    let (lossy_q, lossy_preset) =
        webp_quality_option(args.webp_quality, args.webp_preset.as_deref())?;
    let mut lossy_value: Option<Value> = None;
    if args.webp_lossy {
        let rgb = rgba_frames_to_rgb(&frames);
        let lossy = encode_webp_anim_lossy(width, height, &rgb, delay_ms, lossy_q)?;
        let lossy_path = args.out.join("turntable_lossy.webp");
        std::fs::write(&lossy_path, &lossy)
            .map_err(|e| format!("cannot write {}: {e}", lossy_path.display()))?;
        lossy_value = Some(json!({
            "file": lossy_path.display().to_string(),
            "bytes": lossy.len(),
            "quality": lossy_q,
            "preset": lossy_preset.map(|p| p.name()),
            "vs_gif": lossy.len() as f64 / gif.len().max(1) as f64,
            "vs_lossless": lossy.len() as f64 / webp.len().max(1) as f64,
        }));
    }
    let mut report_value: Option<Value> = None;
    if args.webp_report {
        let rgb = rgba_frames_to_rgb(&frames);
        let mut entries: Vec<Value> = Vec::new();
        for preset in [WebpPreset::Small, WebpPreset::Web, WebpPreset::Quality] {
            let q = preset.quality();
            let lossy = encode_webp_anim_lossy(width, height, &rgb, delay_ms, q)?;
            let path = args
                .out
                .join(format!("turntable_lossy_{}.webp", preset.name()));
            std::fs::write(&path, &lossy)
                .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
            entries.push(json!({
                "preset": preset.name(),
                "quality": q,
                "file": path.display().to_string(),
                "bytes": lossy.len(),
                "vs_gif": lossy.len() as f64 / gif.len().max(1) as f64,
                "vs_lossless": lossy.len() as f64 / webp.len().max(1) as f64,
            }));
        }
        report_value = Some(json!({
            "gif_bytes": gif.len(),
            "lossless_webp_bytes": webp.len(),
            "presets": entries,
        }));
    }
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    let adapter = renderer.adapter_description();
    Ok(json!({
        "out": args.out.display().to_string(),
        "frames": args.frames,
        "path": path_mode,
        "axis": axis,
        "width": width,
        "height": height,
        "fps": args.fps,
        "delay_cs": delay_cs,
        "delay_ms": delay_ms,
        "start_deg": args.start,
        "end_deg": end_deg,
        "elevation_deg": elevation_deg,
        "radius": radius,
        "gif_palette": gif_palette,
        "material": material.name(),
        "view": view,
        "gif": gif_path.display().to_string(),
        "gif_bytes": gif.len(),
        "webp": webp_path.display().to_string(),
        "webp_bytes": webp.len(),
        "webp_lossy": lossy_value,
        "webp_report": report_value,
        "png_count": frames.len(),
        "png_bytes": png_bytes,
        "triangles": mesh.triangle_count(),
        "vertices": mesh.vertex_count(),
        "adapter": adapter,
        "ms": ms
    }))
}

fn cmd_turntable(args: TurntableArgs) -> Result<(), String> {
    let (doc, load_ms) = load_doc_timed(&args.path)?;
    let mut out = run_turntable(&doc, &args)?;
    out["load_ms"] = json!(load_ms);
    if args.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?
        );
    } else {
        println!(
            "Rendered a {} frame turntable around {} at {} x {} ({} fps) to {} in {:.1} ms",
            out["frames"],
            out["axis"].as_str().unwrap_or("y"),
            out["width"],
            out["height"],
            out["fps"],
            out["out"].as_str().unwrap_or(""),
            out["ms"].as_f64().unwrap_or(0.0)
        );
        println!(
            "  PNG frames: {} ({} bytes total)",
            out["png_count"], out["png_bytes"]
        );
        println!(
            "  GIF: {} ({} bytes, {} palette)",
            out["gif"].as_str().unwrap_or(""),
            out["gif_bytes"],
            out["gif_palette"].as_str().unwrap_or("global")
        );
        println!(
            "  WebP: {} ({} bytes)",
            out["webp"].as_str().unwrap_or(""),
            out["webp_bytes"]
        );
        if let Some(entry) = out.get("webp_lossy").filter(|v| !v.is_null()) {
            println!(
                "  lossy WebP: {} ({} bytes, quality {}, {})",
                entry["file"].as_str().unwrap_or(""),
                entry["bytes"],
                entry["quality"],
                entry["preset"]
                    .as_str()
                    .map(|p| format!("preset {p}"))
                    .unwrap_or_else(|| "custom".to_owned())
            );
        }
        if let Some(report) = out.get("webp_report").filter(|v| !v.is_null()) {
            println!(
                "  WebP report: GIF {} bytes, lossless WebP {} bytes",
                report["gif_bytes"], report["lossless_webp_bytes"]
            );
            if let Some(presets) = report["presets"].as_array() {
                for entry in presets {
                    println!(
                        "    {:<7} q{}: {} bytes ({:.2}x GIF, {:.2}x lossless) -> {}",
                        entry["preset"].as_str().unwrap_or(""),
                        entry["quality"],
                        entry["bytes"],
                        entry["vs_gif"].as_f64().unwrap_or(0.0),
                        entry["vs_lossless"].as_f64().unwrap_or(0.0),
                        entry["file"].as_str().unwrap_or("")
                    );
                }
            }
        }
        if out["path"] == "orbit" {
            println!(
                "  orbit: start {} deg, end {} deg, elevation {} deg, radius {}",
                out["start_deg"], out["end_deg"], out["elevation_deg"], out["radius"]
            );
        }
        println!("adapter: {}", out["adapter"].as_str().unwrap_or(""));
        println!("load_ms: {:.1}", load_ms);
    }
    Ok(())
}

/// Parse a batch script into steps and run them against one session.
fn run_batch(script: &Value, cwd: &Path) -> Result<(), String> {
    let steps = script
        .get("steps")
        .and_then(Value::as_array)
        .ok_or_else(|| "batch script needs a \"steps\" array".to_owned())?;
    let mut doc: Option<SculptDoc> = None;
    let mut path: Option<PathBuf> = None;
    let resolve = |p: &str| -> PathBuf {
        let pb = PathBuf::from(p);
        if pb.is_absolute() {
            pb
        } else {
            cwd.join(pb)
        }
    };
    let mut index = 0;
    for step in steps {
        index += 1;
        let cmd = step
            .get("cmd")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("step {index}: missing \"cmd\""))?;
        let step_no = |e: String| format!("step {index} ({cmd}): {e}");
        match cmd {
            "new" => {
                let shape = step.get("shape").and_then(Value::as_str).unwrap_or("blob");
                let res = step.get("res").and_then(Value::as_f64).unwrap_or(128.0) as f32;
                let volume = build_shape(shape, res).map_err(step_no)?;
                let name = step
                    .get("name")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .unwrap_or_else(|| "Untitled".to_owned());
                let mut d = SculptDoc::new(name, volume);
                d.symmetry_x = step
                    .get("symmetry_x")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                d.symmetry_y = step
                    .get("symmetry_y")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                d.symmetry_z = step
                    .get("symmetry_z")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                d.radial = step
                    .get("radial")
                    .and_then(Value::as_u64)
                    .map(|v| (v as u32).clamp(1, 32))
                    .unwrap_or(1);
                if let Some(p) = step.get("path").and_then(Value::as_str) {
                    save_doc(&d, &resolve(p)).map_err(step_no)?;
                    path = Some(resolve(p));
                } else {
                    path = None;
                }
                let stats = d.volume.stats();
                println!(
                    "[{index}] new shape={shape} res={} blocks={} memory={:.1} MiB",
                    stats.res,
                    stats.active_blocks,
                    stats.memory_bytes as f64 / (1024.0 * 1024.0)
                );
                doc = Some(d);
            }
            "open" => {
                let p = step
                    .get("path")
                    .and_then(Value::as_str)
                    .ok_or_else(|| step_no("\"path\" is required".to_owned()))?;
                let full = resolve(p);
                let d = load_doc(&full).map_err(step_no)?;
                println!("[{index}] open {} (res {})", full.display(), d.volume.res);
                doc = Some(d);
                path = Some(full);
            }
            "brush" => {
                let d = doc
                    .as_mut()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                apply_dyn_topo_args(d, step).map_err(step_no)?;
                let v = apply_stroke_args(d, step).map_err(step_no)?;
                if let Some(p) = &path {
                    save_doc(d, p).map_err(step_no)?;
                }
                println!(
                    "[{index}] brush {} dabs={} blocks_changed={} dyn_topo_steps={} res={} ms={:.1} history={} bytes",
                    v["brush"].as_str().unwrap_or(""),
                    v["dabs"],
                    v["blocks_changed"],
                    v["dyn_topo_steps"].as_u64().unwrap_or(0),
                    d.volume.res,
                    v["ms"].as_f64().unwrap_or(0.0),
                    d.history_bytes()
                );
            }
            "stroke" | "stroke_spec" => {
                let d = doc
                    .as_mut()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                let spec: StrokeSpec = if let Some(spec) = step.get("spec") {
                    serde_json::from_value(spec.clone())
                        .map_err(|e| step_no(format!("invalid spec: {e}")))?
                } else if let Some(file) = step.get("file").and_then(Value::as_str) {
                    let full = resolve(file);
                    let text = std::fs::read_to_string(&full)
                        .map_err(|e| step_no(format!("cannot read {}: {e}", full.display())))?;
                    serde_json::from_str(&text)
                        .map_err(|e| step_no(format!("invalid spec {}: {e}", full.display())))?
                } else {
                    return Err(step_no("pass \"file\" or \"spec\"".to_owned()));
                };
                let t = Instant::now();
                let stats = d.apply_spec(&spec).map_err(step_no)?;
                if let Some(p) = &path {
                    save_doc(d, p).map_err(step_no)?;
                }
                println!(
                    "[{index}] stroke {} paths={} blocks_changed={} ms={:.1}",
                    spec.brush,
                    stats.len(),
                    stats.iter().map(|s| s.blocks_changed).sum::<usize>(),
                    t.elapsed().as_secs_f64() * 1000.0
                );
            }
            "remesh" => {
                let d = doc
                    .as_mut()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                let opts = RemeshOptions {
                    res: step.get("res").and_then(Value::as_f64).map(|v| v as f32),
                    voxel_size_mm: step
                        .get("voxel_size_mm")
                        .and_then(Value::as_f64)
                        .map(|v| v as f32),
                    smooth: step.get("smooth").and_then(Value::as_u64).unwrap_or(0) as u32,
                    snap_grid: step
                        .get("snap_grid")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    project: step
                        .get("project")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    fill_holes: step
                        .get("fill_holes")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    hole_limit_blocks: step
                        .get("hole_limit_blocks")
                        .and_then(Value::as_u64)
                        .unwrap_or(0) as usize,
                };
                if opts.res.is_none() && opts.voxel_size_mm.is_none() {
                    return Err(step_no(
                        "pass \"res\" (voxels per unit) or \"voxel_size_mm\"".to_owned(),
                    ));
                }
                let t = Instant::now();
                let stats = d.remesh_with(&opts).map_err(step_no)?;
                if let Some(p) = &path {
                    save_doc(d, p).map_err(step_no)?;
                }
                println!(
                    "[{index}] remesh {} -> {} voxel={:.3}mm smooth={} active_blocks={} ms={:.1} history={} bytes",
                    stats.old_res,
                    stats.new_res,
                    stats.voxel_size_mm,
                    stats.smooth_passes,
                    stats.new_active_blocks,
                    t.elapsed().as_secs_f64() * 1000.0,
                    d.history_bytes()
                );
                if opts.snap_grid || opts.project || opts.fill_holes {
                    println!(
                        "[{index}] remesh options snap_grid={} project={} fill_holes={} holes_filled={} removed_higher_levels={}",
                        stats.snapped_grid,
                        stats.projected,
                        opts.fill_holes,
                        stats.holes_filled,
                        stats.removed_higher_levels
                    );
                }
            }
            "subdivide" => {
                let d = doc
                    .as_mut()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                let t = Instant::now();
                let stats = d.subdivide().map_err(step_no)?;
                if let Some(p) = &path {
                    save_doc(d, p).map_err(step_no)?;
                }
                println!(
                    "[{index}] subdivide {} -> {} new_level={} res={} active_blocks={} ms={:.1}",
                    stats.from_level,
                    stats.new_level,
                    stats.new_level,
                    stats.new_res,
                    stats.active_blocks,
                    t.elapsed().as_secs_f64() * 1000.0
                );
            }
            "set_level" => {
                let d = doc
                    .as_mut()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                let level = step
                    .get("level")
                    .and_then(Value::as_u64)
                    .ok_or_else(|| step_no("\"level\" is required".to_owned()))?
                    as usize;
                let info = d.set_level(level).map_err(step_no)?;
                if let Some(p) = &path {
                    save_doc(d, p).map_err(step_no)?;
                }
                println!(
                    "[{index}] set_level active={} res={}",
                    info.active_level, info.levels[info.active_level].res
                );
            }
            "delete_higher" | "delete_higher_levels" => {
                let d = doc
                    .as_mut()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                let info = d.delete_higher_levels().map_err(step_no)?;
                if let Some(p) = &path {
                    save_doc(d, p).map_err(step_no)?;
                }
                println!(
                    "[{index}] delete_higher levels={} active={}",
                    info.count, info.active_level
                );
            }
            "delete_lower" | "delete_lower_levels" => {
                let d = doc
                    .as_mut()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                let info = d.delete_lower_levels().map_err(step_no)?;
                if let Some(p) = &path {
                    save_doc(d, p).map_err(step_no)?;
                }
                println!(
                    "[{index}] delete_lower levels={} active={} res={}",
                    info.count, info.active_level, info.levels[0].res
                );
            }
            "levels" => {
                let d = doc
                    .as_ref()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                let info = d.levels_info();
                println!(
                    "[{index}] levels count={} active={} resolutions={:?}",
                    info.count,
                    info.active_level,
                    d.level_resolutions()
                );
            }
            "layers" | "layer_add" | "layer_select" | "layer_strength" | "layer_mute"
            | "layer_remove" | "layer_bake" | "layer_move" => {
                let d = doc
                    .as_mut()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                let info = match cmd {
                    "layers" => d.layers_info(),
                    "layer_add" => {
                        let name = step.get("name").and_then(Value::as_str).unwrap_or("");
                        d.add_layer(name).map_err(step_no)?
                    }
                    "layer_select" => {
                        let idx =
                            match step.get("layer") {
                                Some(v) => Some(v.as_u64().ok_or_else(|| {
                                    step_no("\"layer\" must be an integer".to_owned())
                                })? as usize),
                                None => None,
                            };
                        d.select_layer(idx).map_err(step_no)?
                    }
                    "layer_strength" => {
                        let idx = step
                            .get("layer")
                            .and_then(Value::as_u64)
                            .ok_or_else(|| step_no("\"layer\" is required".to_owned()))?
                            as usize;
                        let strength = step
                            .get("strength")
                            .and_then(Value::as_f64)
                            .ok_or_else(|| step_no("\"strength\" is required".to_owned()))?
                            as f32;
                        d.set_layer_strength(idx, strength).map_err(step_no)?
                    }
                    "layer_mute" => {
                        let idx = step
                            .get("layer")
                            .and_then(Value::as_u64)
                            .ok_or_else(|| step_no("\"layer\" is required".to_owned()))?
                            as usize;
                        let muted = step.get("muted").and_then(Value::as_bool).unwrap_or(true);
                        d.set_layer_muted(idx, muted).map_err(step_no)?
                    }
                    "layer_remove" => {
                        let idx = step
                            .get("layer")
                            .and_then(Value::as_u64)
                            .ok_or_else(|| step_no("\"layer\" is required".to_owned()))?
                            as usize;
                        d.remove_layer(idx).map_err(step_no)?
                    }
                    "layer_bake" => {
                        let idx = step
                            .get("layer")
                            .and_then(Value::as_u64)
                            .ok_or_else(|| step_no("\"layer\" is required".to_owned()))?
                            as usize;
                        d.bake_layer(idx).map_err(step_no)?
                    }
                    "layer_move" => {
                        let from = step
                            .get("from")
                            .and_then(Value::as_u64)
                            .ok_or_else(|| step_no("\"from\" is required".to_owned()))?
                            as usize;
                        let to = step
                            .get("to")
                            .and_then(Value::as_u64)
                            .ok_or_else(|| step_no("\"to\" is required".to_owned()))?
                            as usize;
                        d.move_layer(from, to).map_err(step_no)?
                    }
                    _ => unreachable!(),
                };
                if let Some(p) = &path {
                    save_doc(d, p).map_err(step_no)?;
                }
                println!(
                    "[{index}] {cmd} layers={} selected={:?}",
                    info.layers.len(),
                    info.active_layer
                );
            }
            "subtool_add" | "subtool_duplicate" | "subtool_remove" | "subtool_select"
            | "subtool_rename" | "subtool_visible" | "subtool_material" | "subtool_merge"
            | "subtool_split" | "group_paint" | "group_fill" | "group_clear" | "mask_group"
            | "mask_grow" | "mask_shrink" | "mask_blur" | "mask_all" | "mask_invert"
            | "mask_clear" | "retopo" => {
                let d = doc
                    .as_mut()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                let t = Instant::now();
                match cmd {
                    "subtool_add" => {
                        let shape = step
                            .get("shape")
                            .and_then(Value::as_str)
                            .unwrap_or("sphere");
                        let res = step.get("res").and_then(Value::as_f64).unwrap_or(64.0) as f32;
                        let mut vol = build_shape(shape, res).map_err(step_no)?;
                        if let Some(arr) = step.get("offset").and_then(Value::as_array) {
                            if arr.len() == 3 {
                                vol.origin -= Vec3::new(
                                    arr[0].as_f64().unwrap_or(0.0) as f32,
                                    arr[1].as_f64().unwrap_or(0.0) as f32,
                                    arr[2].as_f64().unwrap_or(0.0) as f32,
                                );
                            }
                        }
                        let name = step
                            .get("name")
                            .and_then(Value::as_str)
                            .map(str::to_owned)
                            .unwrap_or_else(|| format!("subtool {}", d.subtools_info().count));
                        let material = step
                            .get("material")
                            .and_then(Value::as_str)
                            .unwrap_or("clay");
                        d.add_subtool(&name, vol, material).map_err(step_no)?;
                        println!(
                            "[{index}] subtool_add shape={shape} res={res} name='{name}' active={} ms={:.1}",
                            d.active_subtool(),
                            t.elapsed().as_secs_f64() * 1000.0
                        );
                    }
                    "subtool_duplicate" => {
                        d.duplicate_subtool().map_err(step_no)?;
                        println!(
                            "[{index}] subtool_duplicate active={} ms={:.1}",
                            d.active_subtool(),
                            t.elapsed().as_secs_f64() * 1000.0
                        );
                    }
                    "subtool_remove" => {
                        let idx = step.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                        d.remove_subtool(idx).map_err(step_no)?;
                        println!(
                            "[{index}] subtool_remove index={idx} active={}",
                            d.active_subtool()
                        );
                    }
                    "subtool_select" => {
                        let idx = step.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                        d.switch_subtool(idx).map_err(step_no)?;
                        println!(
                            "[{index}] subtool_select index={idx} res={} ms={:.1}",
                            d.volume.res,
                            t.elapsed().as_secs_f64() * 1000.0
                        );
                    }
                    "subtool_rename" => {
                        let idx = step.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                        let name = step
                            .get("name")
                            .and_then(Value::as_str)
                            .ok_or_else(|| step_no("\"name\" is required".to_owned()))?;
                        d.rename_subtool(idx, name).map_err(step_no)?;
                        println!("[{index}] subtool_rename index={idx} name='{name}'");
                    }
                    "subtool_visible" => {
                        let idx = step.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                        let v = step.get("visible").and_then(Value::as_bool).unwrap_or(true);
                        d.set_subtool_visible(idx, v).map_err(step_no)?;
                        println!("[{index}] subtool_visible index={idx} visible={v}");
                    }
                    "subtool_material" => {
                        let idx = step.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                        let material = step
                            .get("material")
                            .and_then(Value::as_str)
                            .ok_or_else(|| step_no("\"material\" is required".to_owned()))?;
                        d.set_subtool_material(idx, material).map_err(step_no)?;
                        println!("[{index}] subtool_material index={idx} material={material}");
                    }
                    "subtool_merge" => {
                        let idx = step.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                        let st = d.merge_subtool(idx).map_err(step_no)?;
                        println!(
                            "[{index}] subtool_merge source='{}' target='{}' res={} resampled={} blocks={} subtools={} ms={:.1}",
                            st.source,
                            st.target,
                            st.target_res,
                            st.source_resampled,
                            st.merged_active_blocks,
                            d.subtools_info().count,
                            t.elapsed().as_secs_f64() * 1000.0
                        );
                    }
                    "subtool_split" => {
                        let g = step.get("group").and_then(Value::as_u64).unwrap_or(1) as u8;
                        let r = gouge_mesh::split_by_polygroup(d, g).map_err(step_no)?;
                        println!(
                            "[{index}] subtool_split group={} new='{}' new_tris={} remaining_tris={} subtools={} ms={:.1}",
                            r.group,
                            r.new_subtool,
                            r.new_triangles,
                            r.remaining_triangles,
                            d.subtools_info().count,
                            t.elapsed().as_secs_f64() * 1000.0
                        );
                    }
                    "group_paint" => {
                        let pts =
                            parse_json_points(step.get("points").ok_or("`points` is required")?)
                                .map_err(step_no)?;
                        let radius =
                            step.get("radius").and_then(Value::as_f64).unwrap_or(0.1) as f32;
                        let g = step.get("group").and_then(Value::as_u64).unwrap_or(1) as u8;
                        let st = d.paint_group(&pts, radius, g).map_err(step_no)?;
                        println!(
                            "[{index}] group_paint group={} cells={} blocks={} ms={:.1}",
                            st.group,
                            st.cells,
                            st.blocks_changed,
                            t.elapsed().as_secs_f64() * 1000.0
                        );
                    }
                    "group_fill" => {
                        let pts = parse_json_points(step.get("seed").ok_or("`seed` is required")?)
                            .map_err(step_no)?;
                        let seed = *pts
                            .first()
                            .ok_or_else(|| step_no("seed is empty".to_owned()))?;
                        let g = step.get("group").and_then(Value::as_u64).unwrap_or(1) as u8;
                        let st = d.fill_group(seed, g).map_err(step_no)?;
                        println!(
                            "[{index}] group_fill group={} cells={} blocks={} ms={:.1}",
                            st.group,
                            st.cells,
                            st.blocks_changed,
                            t.elapsed().as_secs_f64() * 1000.0
                        );
                    }
                    "group_clear" => {
                        let st = d.clear_groups().map_err(step_no)?;
                        println!("[{index}] group_clear blocks={}", st.blocks_changed);
                    }
                    "mask_group" => {
                        let g = step.get("group").and_then(Value::as_u64).unwrap_or(1) as u8;
                        let inv = step.get("invert").and_then(Value::as_bool).unwrap_or(false);
                        let st = d.mask_by_group(g, inv).map_err(step_no)?;
                        println!(
                            "[{index}] mask_group group={} invert={} protected_cells={} mask_blocks={} ms={:.1}",
                            g,
                            inv,
                            st.protected_cells,
                            st.mask_blocks,
                            t.elapsed().as_secs_f64() * 1000.0
                        );
                    }
                    "mask_grow" | "mask_shrink" => {
                        let steps = step.get("steps").and_then(Value::as_u64).unwrap_or(1) as usize;
                        let st = if cmd == "mask_grow" {
                            d.grow_mask(steps)
                        } else {
                            d.shrink_mask(steps)
                        }
                        .map_err(step_no)?;
                        println!(
                            "[{index}] {cmd} steps={steps} protected_cells={} mask_blocks={} ms={:.1}",
                            st.protected_cells,
                            st.mask_blocks,
                            t.elapsed().as_secs_f64() * 1000.0
                        );
                    }
                    "mask_blur" => {
                        let steps = step.get("steps").and_then(Value::as_u64).unwrap_or(1) as usize;
                        let st = d.blur_mask(steps).map_err(step_no)?;
                        println!(
                            "[{index}] mask_blur steps={steps} protected_cells={} mask_blocks={} ms={:.1}",
                            st.protected_cells,
                            st.mask_blocks,
                            t.elapsed().as_secs_f64() * 1000.0
                        );
                    }
                    "mask_all" => {
                        let st = d.mask_all().map_err(step_no)?;
                        println!(
                            "[{index}] mask_all protected_cells={} mask_blocks={} ms={:.1}",
                            st.protected_cells,
                            st.mask_blocks,
                            t.elapsed().as_secs_f64() * 1000.0
                        );
                    }
                    "mask_invert" => {
                        let st = d.invert_mask().map_err(step_no)?;
                        println!(
                            "[{index}] mask_invert protected_cells={} mask_blocks={} ms={:.1}",
                            st.protected_cells,
                            st.mask_blocks,
                            t.elapsed().as_secs_f64() * 1000.0
                        );
                    }
                    "mask_clear" => {
                        let st = d.clear_mask().map_err(step_no)?;
                        println!(
                            "[{index}] mask_clear protected_cells={} mask_blocks={} ms={:.1}",
                            st.protected_cells,
                            st.mask_blocks,
                            t.elapsed().as_secs_f64() * 1000.0
                        );
                    }
                    "retopo" => {
                        let opts = RetopoOptions {
                            target_quads: step
                                .get("target_quads")
                                .and_then(Value::as_u64)
                                .unwrap_or(2000) as usize,
                            guides: Vec::new(),
                            curvature: step.get("curvature").and_then(Value::as_f64).unwrap_or(0.5)
                                as f32,
                            loops: step.get("loops").and_then(Value::as_bool).unwrap_or(true),
                        };
                        let (res, ms) = run_retopo(d, &opts).map_err(step_no)?;
                        if let Some(out) = step.get("out").and_then(Value::as_str) {
                            let full = resolve(out);
                            let fmt = full
                                .extension()
                                .map(|e| e.to_string_lossy().to_ascii_lowercase())
                                .unwrap_or_default();
                            match fmt.as_str() {
                                "obj" => {
                                    gouge_mesh::write_obj_faces(&full, &res.mesh, true, &res.faces)
                                        .map_err(step_no)?
                                }
                                "ply" => gouge_mesh::write_ply_faces(&full, &res.mesh, &res.faces)
                                    .map_err(step_no)?,
                                _ => {
                                    return Err(step_no(
                                        "retopo out must be .obj or .ply".to_owned(),
                                    ))
                                }
                            };
                        }
                        let st = &res.stats;
                        println!(
                            "[{index}] retopo quads={} triangles={} faces={} quad_percent={:.1} baseline_quad_percent={:.1} vertices={} target={} mean_dist={:.6} max_dist={:.6} dist_before={:.6}/{:.6} loops={} loop_quad_percent={:.1} boundary_edges={} ms={:.1}",
                            st.quads,
                            st.triangles,
                            st.faces,
                            st.quad_percent,
                            st.quad_percent_baseline,
                            st.vertices,
                            st.target_quads,
                            st.mean_surface_distance,
                            st.max_surface_distance,
                            st.mean_surface_distance_before,
                            st.max_surface_distance_before,
                            st.loops,
                            st.loop_quad_percent,
                            st.boundary_edges,
                            ms
                        );
                    }
                    _ => unreachable!(),
                }
                if let Some(p) = &path {
                    save_doc(d, p).map_err(step_no)?;
                }
            }
            "history_budget" => {
                let d = doc
                    .as_mut()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                let bytes = step
                    .get("bytes")
                    .and_then(Value::as_u64)
                    .ok_or_else(|| step_no("\"bytes\" is required".to_owned()))?
                    as usize;
                d.set_history_budget(bytes);
                println!(
                    "[{index}] history_budget={} bytes depth={} history={} bytes",
                    d.history_budget(),
                    d.undo_depth(),
                    d.history_bytes()
                );
            }
            "paint" => {
                let d = doc
                    .as_mut()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                let pts = parse_json_points(
                    step.get("points")
                        .ok_or_else(|| step_no("\"points\" is required".to_owned()))?,
                )
                .map_err(step_no)?;
                let color = parse_color(
                    step.get("color")
                        .and_then(Value::as_str)
                        .ok_or_else(|| step_no("\"color\" is required".to_owned()))?,
                )
                .map_err(step_no)?;
                let radius = step.get("radius").and_then(Value::as_f64).unwrap_or(0.1) as f32;
                let strength = step.get("strength").and_then(Value::as_f64).unwrap_or(1.0) as f32;
                let t = Instant::now();
                let st = d
                    .paint_color(&pts, radius, color, strength)
                    .map_err(step_no)?;
                let ms = t.elapsed().as_secs_f64() * 1000.0;
                if let Some(p) = &path {
                    save_doc(d, p).map_err(step_no)?;
                }
                println!(
                    "[{index}] paint colour {} cells={} blocks={} ms={:.1}",
                    color_hex(st.color),
                    st.cells,
                    st.blocks_changed,
                    ms
                );
            }
            "paint_fill" => {
                let d = doc
                    .as_mut()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                let color = parse_color(
                    step.get("color")
                        .and_then(Value::as_str)
                        .ok_or_else(|| step_no("\"color\" is required".to_owned()))?,
                )
                .map_err(step_no)?;
                let t = Instant::now();
                let st = match step.get("group").and_then(Value::as_u64) {
                    Some(g) => d.fill_group_color(g as u8, color),
                    None => d.fill_color(color),
                }
                .map_err(step_no)?;
                let ms = t.elapsed().as_secs_f64() * 1000.0;
                if let Some(p) = &path {
                    save_doc(d, p).map_err(step_no)?;
                }
                println!(
                    "[{index}] {} cells={} blocks={} ms={:.1}",
                    st.action, st.cells, st.blocks_changed, ms
                );
            }
            "paint_clear" => {
                let d = doc
                    .as_mut()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                let st = d.clear_color().map_err(step_no)?;
                if let Some(p) = &path {
                    save_doc(d, p).map_err(step_no)?;
                }
                println!("[{index}] clear colour blocks={}", st.blocks_changed);
            }
            "pick_color" => {
                let d = doc
                    .as_ref()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                let pt = step
                    .get("point")
                    .ok_or_else(|| step_no("\"point\" is required".to_owned()))?;
                let p = parse_json_points_value(pt).map_err(step_no)?;
                let (rgb, painted) = d.pick_color(p).map_err(step_no)?;
                println!(
                    "[{index}] pick colour {} {}",
                    color_hex(rgb),
                    if painted { "painted" } else { "unpainted" }
                );
            }
            "mask_cavity" | "mask_cavity_inv" => {
                let d = doc
                    .as_mut()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                let threshold = step.get("threshold").and_then(Value::as_f64).unwrap_or(1.0) as f32;
                let invert = cmd == "mask_cavity_inv"
                    || step.get("invert").and_then(Value::as_bool).unwrap_or(false);
                let st = d.mask_by_cavity(threshold, invert).map_err(step_no)?;
                if let Some(p) = &path {
                    save_doc(d, p).map_err(step_no)?;
                }
                println!(
                    "[{index}] mask by cavity protected={} mask_blocks={}",
                    st.protected_cells, st.mask_blocks
                );
            }
            "blockout" => {
                let spec = BlockoutSpec {
                    prompt: step
                        .get("prompt")
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                    image: step.get("image").and_then(Value::as_str).map(resolve),
                    provider: step
                        .get("provider")
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                    seed: step.get("seed").and_then(Value::as_u64).unwrap_or(0),
                    res: step.get("res").and_then(Value::as_f64).unwrap_or(96.0) as f32,
                    smooth: step.get("smooth").and_then(Value::as_u64).unwrap_or(1) as u32,
                    mirror_x: step
                        .get("mirror_x")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    depth_scale: step
                        .get("depth_scale")
                        .and_then(Value::as_f64)
                        .unwrap_or(0.45) as f32,
                };
                let (vol, info, blockout_ms) = build_blockout_volume(&spec).map_err(step_no)?;
                let explicit = step.get("name").and_then(Value::as_str);
                let name = default_blockout_name(&info, explicit);
                let added = doc.is_some();
                if let Some(d) = doc.as_mut() {
                    d.add_subtool(&name, vol, "clay").map_err(step_no)?;
                } else {
                    doc = Some(SculptDoc::new(name.clone(), vol));
                }
                if let Some(out) = step.get("out").and_then(Value::as_str) {
                    let full = resolve(out);
                    let d = doc.as_ref().expect("doc exists after blockout");
                    save_doc(d, &full).map_err(step_no)?;
                    path = Some(full);
                } else if let Some(p) = &path {
                    let d = doc.as_ref().expect("doc exists after blockout");
                    save_doc(d, p).map_err(step_no)?;
                }
                let tris =
                    gouge_mesh::extract_mesh(&doc.as_ref().expect("doc").volume).triangle_count();
                println!(
                    "[{index}] blockout {} preset='{}' {} blocks={} cells={} triangles={} added_subtool={} ms={:.1}",
                    info.method,
                    info.preset,
                    name,
                    info.active_blocks,
                    info.cells(),
                    tris,
                    added,
                    blockout_ms
                );
            }
            "insert_mesh" => {
                let d = doc
                    .as_mut()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                let centre = match step.get("at").or_else(|| step.get("position")) {
                    Some(v) => parse_json_points_value(v).map_err(step_no)?,
                    None => Vec3::ZERO,
                };
                let rotation_deg = match step.get("rotation_deg").or_else(|| step.get("rotation")) {
                    Some(v) => {
                        let r = parse_json_points_value(v).map_err(step_no)?;
                        [r.x, r.y, r.z]
                    }
                    None => [0.0, 0.0, 0.0],
                };
                let size = step.get("size").and_then(Value::as_f64).map(|v| v as f32);
                let mirror = step
                    .get("mirror_x")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let remesh = step
                    .get("remesh_join")
                    .and_then(Value::as_bool)
                    .unwrap_or(true);
                let st = if let Some(shape) = step.get("shape").and_then(Value::as_str) {
                    d.insert_shape(shape, centre, size, rotation_deg, mirror, remesh)
                        .map_err(step_no)?
                } else if let Some(file) = step.get("file").and_then(Value::as_str) {
                    let mesh = gouge_mesh::load_obj(&resolve(file)).map_err(step_no)?;
                    let res = d.volume.res;
                    let vol =
                        voxelize_mesh(&mesh.positions, &mesh.indices, res).map_err(step_no)?;
                    d.insert_volume(&vol, file, centre, size, rotation_deg, mirror, remesh)
                        .map_err(step_no)?
                } else {
                    return Err(step_no("\"shape\" or \"file\" is required".to_owned()));
                };
                if let Some(p) = &path {
                    save_doc(d, p).map_err(step_no)?;
                }
                println!(
                    "[{index}] insert mesh '{}' mirrored={} remeshed={} merged_blocks={}",
                    st.source,
                    st.mirrored,
                    st.remesh.is_some(),
                    st.merged_active_blocks
                );
            }
            "symmetry" => {
                let d = doc
                    .as_mut()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                let x = step.get("x").and_then(Value::as_bool);
                let y = step.get("y").and_then(Value::as_bool);
                let z = step.get("z").and_then(Value::as_bool);
                let radial = step.get("radial").and_then(Value::as_u64).map(|v| v as u32);
                if x.is_none() && y.is_none() && z.is_none() && radial.is_none() {
                    return Err(step_no(
                        "pass at least one of \"x\", \"y\", \"z\" (boolean) or \"radial\" (1 to 32)"
                            .to_owned(),
                    ));
                }
                if let Some(r) = radial {
                    if !(1..=32).contains(&r) {
                        return Err(step_no("\"radial\" must be 1 to 32".to_owned()));
                    }
                    d.radial = r;
                }
                if let Some(v) = x {
                    d.symmetry_x = v;
                }
                if let Some(v) = y {
                    d.symmetry_y = v;
                }
                if let Some(v) = z {
                    d.symmetry_z = v;
                }
                if let Some(p) = &path {
                    save_doc(d, p).map_err(step_no)?;
                }
                println!(
                    "[{index}] symmetry x={} y={} z={} radial={}",
                    d.symmetry_x,
                    d.symmetry_y,
                    d.symmetry_z,
                    d.radial_count()
                );
            }
            "undo" | "redo" => {
                let d = doc
                    .as_mut()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                let t = Instant::now();
                let label = if cmd == "undo" { d.undo() } else { d.redo() };
                let ms = t.elapsed().as_secs_f64() * 1000.0;
                if let Some(p) = &path {
                    save_doc(d, p).map_err(step_no)?;
                }
                println!(
                    "[{index}] {cmd}: {} in {ms:.1} ms history={} bytes",
                    label.as_deref().unwrap_or("(nothing to do)"),
                    d.history_bytes()
                );
            }
            "save" => {
                let d = doc
                    .as_ref()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                let p = match step.get("path").and_then(Value::as_str) {
                    Some(p) => resolve(p),
                    None => path
                        .clone()
                        .ok_or_else(|| step_no("no path set".to_owned()))?,
                };
                let bytes = save_doc(d, &p).map_err(step_no)?;
                path = Some(p.clone());
                println!("[{index}] save {} ({bytes} bytes)", p.display());
            }
            "import" => {
                let p = step
                    .get("path")
                    .and_then(Value::as_str)
                    .ok_or_else(|| step_no("\"path\" is required".to_owned()))?;
                let res = step.get("res").and_then(Value::as_f64).unwrap_or(128.0) as f32;
                let mesh = gouge_mesh::load_obj(&resolve(p)).map_err(step_no)?;
                let volume = voxelize_mesh(&mesh.positions, &mesh.indices, res).map_err(step_no)?;
                let d = SculptDoc::new("Imported", volume);
                if let Some(out) = step.get("out").and_then(Value::as_str) {
                    let full = resolve(out);
                    save_doc(&d, &full).map_err(step_no)?;
                    path = Some(full);
                } else {
                    path = None;
                }
                println!(
                    "[{index}] import {} ({} triangles) at res {}",
                    p,
                    mesh.triangle_count(),
                    res
                );
                doc = Some(d);
            }
            "unwrap" => {
                let d = doc
                    .as_mut()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                if step.get("clear").and_then(Value::as_bool).unwrap_or(false) {
                    d.clear_uv_layout().map_err(step_no)?;
                    if let Some(p) = &path {
                        save_doc(d, p).map_err(step_no)?;
                    }
                    println!("[{index}] unwrap cleared");
                } else {
                    let opts = UvOptions {
                        angle_deg: step.get("angle").and_then(Value::as_f64).unwrap_or(66.0) as f32,
                        atlas_size: step.get("atlas").and_then(Value::as_u64).unwrap_or(1024)
                            as u32,
                        padding_px: step.get("padding").and_then(Value::as_f64).unwrap_or(2.0)
                            as f32,
                        iterations: step
                            .get("iterations")
                            .and_then(Value::as_u64)
                            .unwrap_or(4000) as u32,
                        rotate_to_fit: step
                            .get("rotate_to_fit")
                            .and_then(Value::as_bool)
                            .unwrap_or_else(|| {
                                !step
                                    .get("no_rotate")
                                    .and_then(Value::as_bool)
                                    .unwrap_or(false)
                            }),
                    };
                    opts.validate().map_err(step_no)?;
                    let mesh = gouge_mesh::extract_doc_mesh(d, false);
                    if mesh.triangle_count() == 0 {
                        return Err(step_no(
                            "cannot unwrap: the active level has no surface".to_owned(),
                        ));
                    }
                    let use_seams = step
                        .get("use_seams")
                        .and_then(Value::as_bool)
                        .unwrap_or(true);
                    let seams: &[[[f32; 3]; 2]] = if use_seams { d.seams() } else { &[] };
                    let painted = seams.len();
                    let layout =
                        gouge_mesh::unwrap_mesh_with_seams(&mesh, &opts, seams).map_err(step_no)?;
                    let islands = layout.islands.len();
                    let distortion = layout.angle_distortion;
                    let density = layout.texel_density;
                    let coverage = layout.coverage;
                    let ms = layout.ms;
                    let add_set = step
                        .get("add_set")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    let uv_set = if add_set {
                        d.add_uv_set(layout).map_err(step_no)?
                    } else if let Some(set) = step.get("set").and_then(Value::as_u64) {
                        d.set_uv_layout_at(set as usize, layout).map_err(step_no)?;
                        set as usize
                    } else {
                        d.set_uv_layout(layout).map_err(step_no)?;
                        d.active_uv_set()
                    };
                    if let Some(p) = &path {
                        save_doc(d, p).map_err(step_no)?;
                    }
                    println!(
                        "[{index}] unwrap islands={islands} set={uv_set} seams={painted} triangles={} angle_distortion={distortion:.4} texel_density={density:.1} coverage={coverage:.3} ms={ms:.1}",
                        mesh.triangle_count()
                    );
                }
            }
            "select" => {
                let d = doc
                    .as_mut()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                if let Some(points) = step.get("points").filter(|v| !v.is_null()) {
                    let pts = step_points(step, "points").map_err(step_no)?;
                    let mode_name = step
                        .get("mode")
                        .and_then(Value::as_str)
                        .unwrap_or("replace");
                    let mode = SelectMode::parse(mode_name).ok_or_else(|| {
                        step_no(format!(
                            "unknown select mode '{mode_name}' (expected replace, add or subtract)"
                        ))
                    })?;
                    let feather = step.get("feather").and_then(Value::as_f64).unwrap_or(0.0) as f32;
                    let _ = points;
                    let stats = d.lasso_select(&pts, mode, feather).map_err(step_no)?;
                    if let Some(p) = &path {
                        save_doc(d, p).map_err(step_no)?;
                    }
                    println!(
                        "[{index}] select lasso mode={} inside={} cells={} blocks={} selected={}",
                        stats.mode,
                        stats.inside_cells,
                        stats.cells,
                        stats.blocks_changed,
                        stats.selected_cells
                    );
                } else if step.get("all").and_then(Value::as_bool).unwrap_or(false) {
                    let info = d.select_all().map_err(step_no)?;
                    if let Some(p) = &path {
                        save_doc(d, p).map_err(step_no)?;
                    }
                    println!(
                        "[{index}] select all selected={} full={}",
                        info.selected_cells, info.full_cells
                    );
                } else if step.get("clear").and_then(Value::as_bool).unwrap_or(false) {
                    let info = d.clear_selection().map_err(step_no)?;
                    if let Some(p) = &path {
                        save_doc(d, p).map_err(step_no)?;
                    }
                    println!("[{index}] select clear selected={}", info.selected_cells);
                } else if step
                    .get("to_mask")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
                {
                    let stats = d.selection_to_mask().map_err(step_no)?;
                    if let Some(p) = &path {
                        save_doc(d, p).map_err(step_no)?;
                    }
                    println!(
                        "[{index}] select to_mask protected={} blocks={}",
                        stats.protected_cells, stats.mask_blocks
                    );
                } else if step
                    .get("from_mask")
                    .and_then(Value::as_bool)
                    .unwrap_or(false)
                {
                    let stats = d.mask_to_selection().map_err(step_no)?;
                    if let Some(p) = &path {
                        save_doc(d, p).map_err(step_no)?;
                    }
                    println!(
                        "[{index}] select from_mask selected={} blocks={}",
                        stats.protected_cells, stats.mask_blocks
                    );
                } else {
                    return Err(step_no(
                        "pass points, all, clear, to_mask or from_mask".to_owned(),
                    ));
                }
            }
            "seam" => {
                let d = doc
                    .as_mut()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                if step.get("list").and_then(Value::as_bool).unwrap_or(false) {
                    let info = d.seams_info();
                    println!(
                        "[{index}] seam list segments={} total_length={:.3}",
                        info.segments, info.total_length
                    );
                } else if step.get("clear").and_then(Value::as_bool).unwrap_or(false) {
                    let stats = d.clear_seams().map_err(step_no)?;
                    if let Some(p) = &path {
                        save_doc(d, p).map_err(step_no)?;
                    }
                    println!("[{index}] seam clear removed={}", stats.added);
                } else if step.get("pick").is_some_and(|v| !v.is_null())
                    || step.get("view").is_some_and(|v| !v.is_null())
                {
                    let mesh = gouge_mesh::extract_doc_mesh(d, false);
                    let picked = if let Some(view) = step.get("view").and_then(Value::as_str) {
                        let view = view.to_ascii_lowercase();
                        if !matches!(
                            view.as_str(),
                            "front" | "back" | "left" | "right" | "top" | "bottom"
                        ) {
                            return Err(step_no(format!(
                                "unknown view '{view}' (expected front, back, left, right, top or bottom)"
                            )));
                        }
                        let u = step.get("u").and_then(Value::as_f64).unwrap_or(0.5) as f32;
                        let v = step.get("v").and_then(Value::as_f64).unwrap_or(0.5) as f32;
                        if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
                            return Err(step_no("\"u\" and \"v\" must be in 0..=1".to_owned()));
                        }
                        pick_seam_edge_in_view(&mesh, &view, u, v).ok_or_else(|| {
                            step_no(format!("no mesh edge under view point ({u}, {v})"))
                        })?
                    } else {
                        let obj = step.get("pick").unwrap_or(step);
                        let vec3 = |key: &str| -> Result<[f32; 3], String> {
                            let arr = obj
                                .get(key)
                                .and_then(Value::as_array)
                                .filter(|a| a.len() == 3)
                                .ok_or_else(|| {
                                    step_no(format!("pick needs \"{key}\" as [x, y, z]"))
                                })?;
                            let mut v = [0.0f32; 3];
                            for (i, x) in arr.iter().enumerate() {
                                v[i] = x.as_f64().ok_or_else(|| {
                                    step_no(format!("\"{key}\" must contain numbers"))
                                })? as f32;
                            }
                            Ok(v)
                        };
                        let origin = vec3("origin")?;
                        let dir = vec3("direction")?;
                        if (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt() < 1e-9 {
                            return Err(step_no("\"direction\" must be non-zero".to_owned()));
                        }
                        pick_seam_edge(&mesh, origin, dir)
                            .ok_or_else(|| step_no("no mesh edge under that ray".to_owned()))?
                    };
                    let stats = d.add_seams(&[picked.points]).map_err(step_no)?;
                    if let Some(p) = &path {
                        save_doc(d, p).map_err(step_no)?;
                    }
                    println!(
                        "[{index}] seam pick triangle={} edge=({},{}) added={} segments={} total_length={:.3}",
                        picked.triangle,
                        picked.edge[0],
                        picked.edge[1],
                        stats.added,
                        stats.segments,
                        stats.total_length
                    );
                } else {
                    let pts = step_points(step, "points").map_err(step_no)?;
                    let radius = step.get("radius").and_then(Value::as_f64).unwrap_or(0.05) as f32;
                    if !(radius.is_finite() && radius > 0.0) {
                        return Err(step_no("--radius must be positive".to_owned()));
                    }
                    let snapped: Vec<Vec3> = pts
                        .iter()
                        .map(|&p| d.volume.snap_world(p).unwrap_or(p))
                        .collect();
                    let mesh = gouge_mesh::extract_doc_mesh(d, false);
                    let picked = gouge_mesh::seam_segments(&mesh, &snapped, radius);
                    let stats = d.add_seams(&picked).map_err(step_no)?;
                    if let Some(p) = &path {
                        save_doc(d, p).map_err(step_no)?;
                    }
                    println!(
                        "[{index}] seam paint picked={} added={} segments={} total_length={:.3}",
                        picked.len(),
                        stats.added,
                        stats.segments,
                        stats.total_length
                    );
                }
            }
            "uv" => {
                let d = doc
                    .as_mut()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                let action = step.get("action").and_then(Value::as_str).unwrap_or(
                    if step.get("islands").is_some() {
                        "islands"
                    } else if step.get("pack").is_some() {
                        "pack"
                    } else if step.get("udim").is_some()
                        && step.get("island").is_some()
                        && step.get("tile").is_none()
                    {
                        "activate_tile"
                    } else if step.get("island").is_some() {
                        "edit"
                    } else {
                        "show"
                    },
                );
                match action {
                    "show" | "islands" => {
                        let mut uv = match step.get("set").and_then(Value::as_u64) {
                            Some(i) => d.uv_layout_at(i as usize).cloned().ok_or_else(|| {
                                step_no(format!(
                                    "UV set {i} does not exist (the subtool has {} set(s))",
                                    d.uv_set_count()
                                ))
                            })?,
                            None => d.uv_layout().cloned().ok_or_else(|| {
                                step_no("no UV layout: run an \"unwrap\" step first".to_owned())
                            })?,
                        };
                        let mesh = gouge_mesh::extract_doc_mesh(d, false);
                        if uv.matches_mesh(mesh.positions.len(), mesh.triangle_count()) {
                            let _ = ensure_tri_island(&mesh, &mut uv);
                        }
                        let tiles: Vec<u32> =
                            uv.tiles_used().iter().map(|&t| udim_label(t)).collect();
                        println!(
                            "[{index}] uv {action} islands={} active_tile={} active_udim={} tiles={:?}",
                            uv.islands.len(),
                            uv.active_tile,
                            udim_label(uv.active_tile),
                            tiles
                        );
                    }
                    "edit" => {
                        let island = step
                            .get("island")
                            .and_then(Value::as_u64)
                            .ok_or_else(|| step_no("\"island\" is required".to_owned()))?
                            as usize;
                        let kind = step
                            .get("edit")
                            .and_then(Value::as_str)
                            .unwrap_or("move");
                        let snap = step.get("snap").and_then(Value::as_f64).unwrap_or(0.0) as f32;
                        let edit = match kind {
                            "move" => IslandEdit::Move {
                                du: step.get("du").and_then(Value::as_f64).unwrap_or(0.0) as f32,
                                dv: step.get("dv").and_then(Value::as_f64).unwrap_or(0.0) as f32,
                            },
                            "rotate" => IslandEdit::Rotate {
                                deg: step.get("deg").and_then(Value::as_f64).unwrap_or(0.0) as f32,
                            },
                            "scale" => IslandEdit::Scale {
                                factor: step
                                    .get("factor")
                                    .and_then(Value::as_f64)
                                    .unwrap_or(1.0) as f32,
                            },
                            other => {
                                return Err(step_no(format!(
                                    "unknown edit '{other}' (expected move, rotate or scale)"
                                )))
                            }
                        };
                        let (mut uv, mesh) = active_uv_for_edit(d).map_err(step_no)?;
                        let ok = ensure_tri_island(&mesh, &mut uv);
                        if !ok || !gouge_mesh::tri_island_valid(&uv) {
                            return Err(step_no(
                                "UV islands cannot be matched to the mesh: unwrap again"
                                    .to_owned(),
                            ));
                        }
                        let res = edit_island(&mut uv, island, edit, snap).map_err(step_no)?;
                        let coverage = uv.coverage;
                        d.replace_active_uv_layout(uv, "edit UV island")
                            .map_err(step_no)?;
                        if let Some(p) = &path {
                            save_doc(d, p).map_err(step_no)?;
                        }
                        println!(
                            "[{index}] uv edit action={kind} island={island} bbox=[{:.3},{:.3},{:.3},{:.3}] snapped={} snap={:.3} coverage={:.3}",
                            res.bbox_after[0],
                            res.bbox_after[1],
                            res.bbox_after[2],
                            res.bbox_after[3],
                            res.snapped,
                            snap,
                            coverage
                        );
                    }
                    "pack" => {
                        let margin_px = step
                            .get("margin_px")
                            .or_else(|| step.get("margin"))
                            .and_then(Value::as_f64)
                            .unwrap_or(2.0) as f32;
                        let rotate_to_fit = step
                            .get("rotate_to_fit")
                            .and_then(Value::as_bool)
                            .unwrap_or(true);
                        let strong = step.get("strong").and_then(Value::as_bool).unwrap_or(false);
                        let (mut uv, mesh) = active_uv_for_edit(d).map_err(step_no)?;
                        let ok = ensure_tri_island(&mesh, &mut uv);
                        if !ok || !gouge_mesh::tri_island_valid(&uv) {
                            return Err(step_no(
                                "UV islands cannot be matched to the mesh: unwrap again"
                                    .to_owned(),
                            ));
                        }
                        if strong {
                            let tile_count = step.get("tiles").and_then(Value::as_u64).unwrap_or(0)
                                as u32;
                            let tile_count = match tile_count {
                                0 | 1 => 0,
                                n @ (2 | 4 | 8) => n,
                                other => {
                                    return Err(step_no(format!(
                                        "tiles {other} is not supported (use 0, 2, 4 or 8)"
                                    )))
                                }
                            };
                            let w = step.get("weights");
                            let weight = |key: &str, default: f32| {
                                w.and_then(|v| v.get(key))
                                    .and_then(Value::as_f64)
                                    .map(|v| v as f32)
                                    .unwrap_or(default)
                            };
                            let dflt = PackCostWeights::default();
                            let opts = StrongPackOptions {
                                margin_px,
                                rotate_to_fit,
                                tile_count,
                                weights: PackCostWeights {
                                    fill: weight("fill", dflt.fill),
                                    distortion: weight("distortion", dflt.distortion),
                                    seam: weight("seam", dflt.seam),
                                },
                            };
                            opts.validate().map_err(step_no)?;
                            let stats = strong_pack_uv(&mesh, &mut uv, &opts).map_err(step_no)?;
                            let tiles: Vec<u32> =
                                stats.tiles.iter().map(|&t| udim_label(t)).collect();
                            d.replace_active_uv_layout(uv, "pack UV islands")
                                .map_err(step_no)?;
                            if let Some(p) = &path {
                                save_doc(d, p).map_err(step_no)?;
                            }
                            let cost = stats.cost;
                            let (total, distortion, seam_ratio, seam_length, fill_ratio) = cost
                                .map(|c| {
                                    (
                                        c.total,
                                        c.distortion,
                                        c.seam_ratio,
                                        c.seam_length,
                                        c.fill_ratio,
                                    )
                                })
                                .unwrap_or((-1.0, -1.0, -1.0, -1.0, stats.fill_ratio));
                            println!(
                                "[{index}] uv pack packer=strong islands={} tiles={:?} target_tiles={} fill_ratio={:.3} cost_fill_ratio={:.4} margin_px={:.1} rotate_to_fit={} cost_total={:.4} distortion={:.4} seam_ratio={:.4} seam_length={:.3}",
                                stats.islands, tiles, tile_count, stats.fill_ratio, fill_ratio, opts.margin_px, stats.rotate_to_fit, total, distortion, seam_ratio, seam_length
                            );
                        } else {
                            let opts = UvPackOptions {
                                margin_px,
                                rotate_to_fit,
                                cross_tile: step
                                    .get("cross_tile")
                                    .and_then(Value::as_bool)
                                    .unwrap_or(false),
                            };
                            opts.validate(uv.atlas_size).map_err(step_no)?;
                            let stats = repack_uv(&mesh, &mut uv, &opts).map_err(step_no)?;
                            let tiles: Vec<u32> =
                                stats.tiles.iter().map(|&t| udim_label(t)).collect();
                            d.replace_active_uv_layout(uv, "pack UV islands")
                                .map_err(step_no)?;
                            if let Some(p) = &path {
                                save_doc(d, p).map_err(step_no)?;
                            }
                            println!(
                                "[{index}] uv pack islands={} tiles={:?} fill_ratio={:.3} margin_px={:.1} rotate_to_fit={} cross_tile={}",
                                stats.islands, tiles, stats.fill_ratio, opts.margin_px, stats.rotate_to_fit, stats.cross_tile
                            );
                        }
                    }
                    "merge" => {
                        let a = step
                            .get("island_a")
                            .or_else(|| step.get("a"))
                            .and_then(Value::as_u64)
                            .ok_or_else(|| step_no("\"island_a\" is required".to_owned()))?
                            as usize;
                        let b = step
                            .get("island_b")
                            .or_else(|| step.get("b"))
                            .and_then(Value::as_u64)
                            .ok_or_else(|| step_no("\"island_b\" is required".to_owned()))?
                            as usize;
                        let (mut uv, mesh) = active_uv_for_edit(d).map_err(step_no)?;
                        let ok = ensure_tri_island(&mesh, &mut uv);
                        if !ok || !gouge_mesh::tri_island_valid(&uv) {
                            return Err(step_no(
                                "UV islands cannot be matched to the mesh: unwrap again"
                                    .to_owned(),
                            ));
                        }
                        let auto_resolve = step
                            .get("auto_resolve")
                            .or_else(|| step.get("resolve"))
                            .and_then(Value::as_bool)
                            .unwrap_or(true)
                            && !step
                                .get("no_resolve")
                                .and_then(Value::as_bool)
                                .unwrap_or(false);
                        let (res, resolve) =
                            merge_islands_resolved(&mesh, &mut uv, a, b, auto_resolve)
                                .map_err(step_no)?;
                        d.replace_active_uv_layout(uv, "merge UV islands")
                            .map_err(step_no)?;
                        if let Some(p) = &path {
                            save_doc(d, p).map_err(step_no)?;
                        }
                        print!(
                            "[{index}] uv merge islands={}->{} island={} triangles={} mesh_edge={} uv_scale={:.3} uv_rotation_deg={:.1} limit={}",
                            res.islands_before,
                            res.islands_after,
                            res.island,
                            res.triangles_merged,
                            res.mesh_edge,
                            res.uv_scale,
                            res.uv_rotation_deg,
                            UV_ISLAND_LIMIT
                        );
                        match &resolve {
                            Some(r) => println!(
                                " auto_resolve={} solved={} angle_before={:.4} angle_after={:.4} area_before={:.4} area_after={:.4} total_angle_before={:.4} total_angle_after={:.4} total_area_before={:.4} total_area_after={:.4}",
                                auto_resolve, r.solved, r.angle_before, r.angle_after, r.area_before, r.area_after, r.total_angle_before, r.total_angle_after, r.total_area_before, r.total_area_after
                            ),
                            None => println!(" auto_resolve={auto_resolve} solved=false"),
                        }
                    }
                    "stitch" => {
                        let edge_text = |key: &str| -> Result<(usize, usize), String> {
                            match step.get(key) {
                                Some(Value::String(s)) => parse_edge_spec(s),
                                Some(Value::Array(a)) if a.len() == 2 => {
                                    let tri = a[0]
                                        .as_u64()
                                        .ok_or_else(|| step_no(format!("bad \"{key}\" triangle")))?
                                        as usize;
                                    let slot = a[1]
                                        .as_u64()
                                        .ok_or_else(|| step_no(format!("bad \"{key}\" slot")))?
                                        as usize;
                                    Ok((tri, slot))
                                }
                                _ => Err(step_no(format!(
                                    "\"{key}\" is required: \"TRI:SLOT\" or [tri, slot]"
                                ))),
                            }
                        };
                        let ea = edge_text("edge_a").map_err(step_no)?;
                        let eb = edge_text("edge_b").map_err(step_no)?;
                        let (mut uv, mesh) = active_uv_for_edit(d).map_err(step_no)?;
                        let ok = ensure_tri_island(&mesh, &mut uv);
                        if !ok || !gouge_mesh::tri_island_valid(&uv) {
                            return Err(step_no(
                                "UV islands cannot be matched to the mesh: unwrap again"
                                    .to_owned(),
                            ));
                        }
                        let auto_resolve = step
                            .get("auto_resolve")
                            .or_else(|| step.get("resolve"))
                            .and_then(Value::as_bool)
                            .unwrap_or(true)
                            && !step
                                .get("no_resolve")
                                .and_then(Value::as_bool)
                                .unwrap_or(false);
                        let (res, resolve) =
                            stitch_edges_resolved(&mesh, &mut uv, ea, eb, auto_resolve)
                                .map_err(step_no)?;
                        d.replace_active_uv_layout(uv, "stitch UV edges")
                            .map_err(step_no)?;
                        if let Some(p) = &path {
                            save_doc(d, p).map_err(step_no)?;
                        }
                        print!(
                            "[{index}] uv stitch edge_a={}:{} edge_b={}:{} islands={}->{} island={} triangles={} mesh_edge={} uv_scale={:.3} uv_rotation_deg={:.1} limit={}",
                            ea.0, ea.1, eb.0, eb.1,
                            res.islands_before,
                            res.islands_after,
                            res.island,
                            res.triangles_merged,
                            res.mesh_edge,
                            res.uv_scale,
                            res.uv_rotation_deg,
                            UV_ISLAND_LIMIT
                        );
                        match &resolve {
                            Some(r) => println!(
                                " auto_resolve={} solved={} angle_before={:.4} angle_after={:.4} area_before={:.4} area_after={:.4} total_angle_before={:.4} total_angle_after={:.4} total_area_before={:.4} total_area_after={:.4}",
                                auto_resolve, r.solved, r.angle_before, r.angle_after, r.area_before, r.area_after, r.total_angle_before, r.total_angle_after, r.total_area_before, r.total_area_after
                            ),
                            None => println!(" auto_resolve={auto_resolve} solved=false"),
                        }
                    }
                    "tile" => {
                        let island = step
                            .get("island")
                            .and_then(Value::as_u64)
                            .ok_or_else(|| step_no("\"island\" is required".to_owned()))?
                            as usize;
                        let udim = step
                            .get("udim")
                            .and_then(Value::as_u64)
                            .ok_or_else(|| step_no("\"udim\" (1001 to 1100) is required".to_owned()))?
                            as u32;
                        let tile = parse_udim(udim).ok_or_else(|| {
                            step_no(format!("udim {udim} is outside 1001..=1100"))
                        })?;
                        let (mut uv, mesh) = active_uv_for_edit(d).map_err(step_no)?;
                        let ok = ensure_tri_island(&mesh, &mut uv);
                        if !ok || !gouge_mesh::tri_island_valid(&uv) {
                            return Err(step_no(
                                "UV islands cannot be matched to the mesh: unwrap again"
                                    .to_owned(),
                            ));
                        }
                        set_island_tile(&mut uv, island, tile).map_err(step_no)?;
                        let tiles: Vec<u32> =
                            uv.tiles_used().iter().map(|&t| udim_label(t)).collect();
                        let coverage = uv.coverage;
                        d.replace_active_uv_layout(uv, "assign UV tile")
                            .map_err(step_no)?;
                        if let Some(p) = &path {
                            save_doc(d, p).map_err(step_no)?;
                        }
                        println!(
                            "[{index}] uv tile island={island} udim={} tiles={:?} coverage={:.3}",
                            udim_label(tile),
                            tiles,
                            coverage
                        );
                    }
                    "activate_tile" => {
                        let udim = step
                            .get("udim")
                            .and_then(Value::as_u64)
                            .ok_or_else(|| step_no("\"udim\" (1001 to 1100) is required".to_owned()))?
                            as u32;
                        let tile = parse_udim(udim).ok_or_else(|| {
                            step_no(format!("udim {udim} is outside 1001..=1100"))
                        })?;
                        let previous = d.activate_uv_tile(tile).map_err(step_no)?;
                        if let Some(p) = &path {
                            save_doc(d, p).map_err(step_no)?;
                        }
                        println!(
                            "[{index}] uv activate_tile previous={} active_udim={}",
                            udim_label(previous),
                            udim_label(tile)
                        );
                    }
                    other => {
                        return Err(step_no(format!(
                            "unknown uv action '{other}' (show, islands, edit, pack, merge, stitch, tile or activate_tile)"
                        )))
                    }
                }
            }
            "margin" => {
                let d = doc
                    .as_mut()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                let action = step.get("action").and_then(Value::as_str).unwrap_or(
                    if step.get("clear").and_then(Value::as_bool).unwrap_or(false) {
                        "clear"
                    } else if step.get("points").is_some() {
                        if step.get("erase").and_then(Value::as_bool).unwrap_or(false) {
                            "erase"
                        } else {
                            "paint"
                        }
                    } else {
                        "info"
                    },
                );
                let fallback = step
                    .get("fallback")
                    .or_else(|| step.get("fallback_margin"))
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0) as f32;
                match action {
                    "clear" => {
                        let st = d.clear_bake_margins().map_err(step_no)?;
                        if let Some(p) = &path {
                            save_doc(d, p).map_err(step_no)?;
                        }
                        let info = d.bake_margin_info(fallback);
                        println!(
                            "[{index}] margin clear erased={} painted={} vertices={}",
                            st.erased, info.painted, info.vertices
                        );
                    }
                    "paint" | "erase" => {
                        let pts = step_points(step, "points").map_err(step_no)?;
                        let radius =
                            step.get("radius").and_then(Value::as_f64).unwrap_or(0.1) as f32;
                        let flat: Vec<[f32; 3]> = pts.iter().map(|p| p.to_array()).collect();
                        let mesh = gouge_mesh::extract_doc_mesh(d, false);
                        let value = if action == "erase" {
                            None
                        } else {
                            Some(step.get("value").and_then(Value::as_f64).unwrap_or(0.0) as f32)
                        };
                        let st = d
                            .paint_bake_margins(&mesh.positions, &flat, radius, value, fallback)
                            .map_err(step_no)?;
                        if let Some(p) = &path {
                            save_doc(d, p).map_err(step_no)?;
                        }
                        let info = d.bake_margin_info(fallback);
                        println!(
                            "[{index}] margin {} touched={} erased={} painted={} unpainted={} vertices={} min={:.3} max={:.3} mean={:.3}",
                            st.action,
                            st.touched,
                            st.erased,
                            info.painted,
                            info.unpainted,
                            info.vertices,
                            info.min,
                            info.max,
                            info.mean
                        );
                    }
                    "info" => {
                        let info = d.bake_margin_info(fallback);
                        println!(
                            "[{index}] margin info painted={} unpainted={} vertices={} fallback={:.3} min={:.3} max={:.3} mean={:.3}",
                            info.painted,
                            info.unpainted,
                            info.vertices,
                            info.fallback,
                            info.min,
                            info.max,
                            info.mean
                        );
                    }
                    other => {
                        return Err(step_no(format!(
                            "unknown margin action '{other}' (paint, erase, clear or info)"
                        )))
                    }
                }
            }
            "cage" => {
                let d = doc
                    .as_mut()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                let action = step.get("action").and_then(Value::as_str).unwrap_or("info");
                let envelope = step.get("envelope").and_then(Value::as_f64).unwrap_or(0.05) as f32;
                let fallback_margin = step
                    .get("fallback_margin")
                    .or_else(|| step.get("fallback"))
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0) as f32;
                match action {
                    "info" => {
                        let info = d.cage_info();
                        println!(
                            "[{index}] cage info enabled={} vertices={}",
                            info.enabled, info.vertices
                        );
                    }
                    "reset" => {
                        let info = d.clear_cage_mesh().map_err(step_no)?;
                        if let Some(p) = &path {
                            save_doc(d, p).map_err(step_no)?;
                        }
                        println!(
                            "[{index}] cage reset enabled={} vertices={}",
                            info.enabled, info.vertices
                        );
                    }
                    "push" | "smooth" | "inflate" | "deflate" => {
                        let mesh = gouge_mesh::extract_doc_mesh(d, false);
                        if mesh.positions.is_empty() {
                            return Err(step_no(
                                "the active level has no mesh to edit the cage on".to_owned(),
                            ));
                        }
                        let mut cage = current_cage_mesh(d, &mesh, envelope, fallback_margin);
                        if cage.len() != mesh.positions.len() {
                            return Err(step_no(format!(
                                "stored cage mesh has {} vertices for a mesh with {} vertices: reset the cage first",
                                cage.len(), mesh.positions.len()
                            )));
                        }
                        let mut moved = 0usize;
                        match action {
                            "push" => {
                                let pts = step_points(step, "points").map_err(step_no)?;
                                let radius = step
                                    .get("radius")
                                    .and_then(Value::as_f64)
                                    .unwrap_or(0.1) as f32;
                                let delta = step
                                    .get("delta")
                                    .and_then(Value::as_f64)
                                    .unwrap_or(0.02) as f32;
                                let flat: Vec<[f32; 3]> = pts.iter().map(|p| p.to_array()).collect();
                                let (next, n) = cage_push(&cage, &mesh, &flat, radius, delta);
                                cage = next;
                                moved = n;
                            }
                            "smooth" => {
                                let iterations = step
                                    .get("iterations")
                                    .and_then(Value::as_u64)
                                    .unwrap_or(1) as u32;
                                let factor = step
                                    .get("factor")
                                    .and_then(Value::as_f64)
                                    .unwrap_or(0.5) as f32;
                                cage = cage_smooth(&cage, &mesh, iterations, factor);
                            }
                            "inflate" => {
                                let delta = step
                                    .get("delta")
                                    .and_then(Value::as_f64)
                                    .unwrap_or(0.02) as f32;
                                cage = cage_inflate(&cage, &mesh, delta);
                            }
                            _ => {
                                let delta = step
                                    .get("delta")
                                    .and_then(Value::as_f64)
                                    .unwrap_or(0.02) as f32;
                                cage = cage_inflate(&cage, &mesh, -delta);
                            }
                        }
                        let label = format!("{action} cage mesh");
                        d.set_cage_mesh(cage, &label).map_err(step_no)?;
                        if let Some(p) = &path {
                            save_doc(d, p).map_err(step_no)?;
                        }
                        let info = d.cage_info();
                        println!(
                            "[{index}] cage {} enabled={} vertices={} moved={} undo={}",
                            action, info.enabled, info.vertices, moved, d.undo_depth()
                        );
                    }
                    other => {
                        return Err(step_no(format!(
                            "unknown cage action '{other}' (push, smooth, inflate, deflate, reset or info)"
                        )))
                    }
                }
            }
            "uv_sets" => {
                let d = doc
                    .as_mut()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                let action = step.get("action").and_then(Value::as_str).unwrap_or("list");
                match action {
                    "list" => {
                        let info = d.uv_sets_info();
                        println!(
                            "[{index}] uv_sets count={} active={}",
                            info.count, info.active
                        );
                    }
                    "activate" => {
                        let idx = step
                            .get("index")
                            .and_then(Value::as_u64)
                            .ok_or_else(|| step_no("\"index\" is required".to_owned()))?
                            as usize;
                        let prev = d.activate_uv_set(idx).map_err(step_no)?;
                        if let Some(p) = &path {
                            save_doc(d, p).map_err(step_no)?;
                        }
                        println!("[{index}] uv_sets activate set={idx} previous={prev}");
                    }
                    "remove" => {
                        let idx = step
                            .get("index")
                            .and_then(Value::as_u64)
                            .ok_or_else(|| step_no("\"index\" is required".to_owned()))?
                            as usize;
                        d.remove_uv_set(idx).map_err(step_no)?;
                        if let Some(p) = &path {
                            save_doc(d, p).map_err(step_no)?;
                        }
                        println!(
                            "[{index}] uv_sets remove set={idx} remaining={}",
                            d.uv_set_count()
                        );
                    }
                    other => {
                        return Err(step_no(format!(
                            "unknown uv_sets action '{other}' (list, activate or remove)"
                        )))
                    }
                }
            }
            "export" => {
                let d = doc
                    .as_ref()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                let out = step
                    .get("out")
                    .and_then(Value::as_str)
                    .ok_or_else(|| step_no("\"out\" is required".to_owned()))?;
                let full = resolve(out);
                let format = match step.get("format").and_then(Value::as_str) {
                    Some(f) => f.to_ascii_lowercase(),
                    None => full
                        .extension()
                        .map(|e| e.to_string_lossy().to_ascii_lowercase())
                        .unwrap_or_default(),
                };
                let t = Instant::now();
                let mesh = gouge_mesh::extract_doc_mesh(
                    d,
                    step.get("all").and_then(Value::as_bool).unwrap_or(false),
                );
                let decimate = step
                    .get("decimate")
                    .and_then(Value::as_f64)
                    .map(|v| v as f32);
                let quads = step.get("quads").and_then(Value::as_bool).unwrap_or(false);
                let all = step.get("all").and_then(Value::as_bool).unwrap_or(false);
                let want_uvs = step.get("uvs").and_then(Value::as_bool).unwrap_or(true);
                let uvs = if format == "obj" && want_uvs && !all && !quads && decimate.is_none() {
                    d.uv_layout()
                        .filter(|uv| uv.matches_mesh(mesh.positions.len(), mesh.triangle_count()))
                        .map(|uv| {
                            // Global UDIM coordinates: islands in tile 1 or later get their
                            // 10 x 10 grid offset; tile 0 is unchanged.
                            let mut layout = uv.clone();
                            let _ = ensure_tri_island(&mesh, &mut layout);
                            (0..layout.uvs.len())
                                .map(|c| layout.udim_uv(c))
                                .collect::<Vec<[f32; 2]>>()
                        })
                } else {
                    None
                };
                let opts = gouge_mcp::ExportOptions {
                    normals: step.get("normals").and_then(Value::as_bool).unwrap_or(true),
                    decimate,
                    quads,
                    uvs,
                };
                let outcome = gouge_mcp::export_with_options(&full, &mesh, &format, &opts)
                    .map_err(step_no)?;
                println!(
                    "[{index}] export {} -> {} triangles, {} quads, {} uvs, {bytes} bytes to {} ({format}) in {:.1} ms",
                    outcome.triangles_before,
                    outcome.triangles_after,
                    outcome.quads,
                    if outcome.uvs { "with" } else { "no" },
                    full.display(),
                    t.elapsed().as_secs_f64() * 1000.0,
                    bytes = outcome.bytes
                );
            }
            "curve" => {
                let d = doc
                    .as_mut()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                let op = step.get("op").and_then(Value::as_str).unwrap_or(
                    if step.get("points").is_some() {
                        "add"
                    } else if step.get("index").is_some() {
                        "apply"
                    } else {
                        "list"
                    },
                );
                match op {
                    "list" => {
                        let list = d.curves_info().map_err(step_no)?;
                        println!(
                            "[{index}] curve list count={}{}",
                            list.len(),
                            list.first()
                                .map(|c| format!(" first='{}' points={}", c.name, c.points))
                                .unwrap_or_default()
                        );
                    }
                    "add" => {
                        let pts = batch_points(step.get("points")).map_err(step_no)?;
                        let curve = SplineCurve {
                            name: step
                                .get("name")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned(),
                            closed: step.get("closed").and_then(Value::as_bool).unwrap_or(false),
                            points: pts.iter().map(|&p| CurvePoint::new(p)).collect(),
                            brush: step
                                .get("brush")
                                .and_then(Value::as_str)
                                .unwrap_or("draw")
                                .to_owned(),
                            radius: step.get("radius").and_then(Value::as_f64).unwrap_or(0.1)
                                as f32,
                            strength: step.get("strength").and_then(Value::as_f64).unwrap_or(0.5)
                                as f32,
                            falloff: step
                                .get("falloff")
                                .and_then(Value::as_str)
                                .unwrap_or("smooth")
                                .to_owned(),
                            spacing: step.get("spacing").and_then(Value::as_f64).unwrap_or(0.25)
                                as f32,
                            samples: step.get("samples").and_then(Value::as_u64).unwrap_or(12)
                                as u32,
                        };
                        let info = d.add_curve(curve).map_err(step_no)?;
                        let mut applied = String::new();
                        if step.get("apply").and_then(Value::as_bool).unwrap_or(false) {
                            let s = d.apply_curve(info.index).map_err(step_no)?;
                            applied = format!(
                                " dabs={} blocks_changed={} dyn_topo_steps={}",
                                s.dabs, s.blocks_changed, s.dyn_topo_steps
                            );
                        }
                        if let Some(p) = &path {
                            save_doc(d, p).map_err(step_no)?;
                        }
                        println!(
                            "[{index}] curve add {} '{}' points={} closed={} samples={}{applied}",
                            info.index, info.name, info.points, info.closed, info.sample_points
                        );
                    }
                    "apply" => {
                        let idx = step
                            .get("index")
                            .or_else(|| step.get("curve"))
                            .and_then(Value::as_u64)
                            .ok_or_else(|| step_no("\"index\" is required".to_owned()))?
                            as usize;
                        let t = Instant::now();
                        let s = d.apply_curve(idx).map_err(step_no)?;
                        if let Some(p) = &path {
                            save_doc(d, p).map_err(step_no)?;
                        }
                        println!(
                            "[{index}] curve apply {idx} dabs={} blocks_changed={} dyn_topo_steps={} res={} ms={:.1}",
                            s.dabs,
                            s.blocks_changed,
                            s.dyn_topo_steps,
                            d.volume.res,
                            t.elapsed().as_secs_f64() * 1000.0
                        );
                    }
                    "edit" => {
                        let idx = step
                            .get("index")
                            .and_then(Value::as_u64)
                            .ok_or_else(|| step_no("\"index\" is required".to_owned()))?
                            as usize;
                        let vec3_opt = |key: &str| -> Result<Option<[f32; 3]>, String> {
                            match step.get(key) {
                                Some(v) if !v.is_null() => {
                                    Ok(Some(parse_json_points_value(v)?.to_array()))
                                }
                                _ => Ok(None),
                            }
                        };
                        let add_point = match step.get("add_point") {
                            Some(v) if !v.is_null() => {
                                let arr =
                                    v.as_array().filter(|a| a.len() == 2).ok_or_else(|| {
                                        "\"add_point\" must be [index, [x, y, z]]".to_owned()
                                    })?;
                                let at = arr[0].as_u64().ok_or_else(|| {
                                    "\"add_point\" index must be an integer".to_owned()
                                })? as usize;
                                let pos = if let Some(s) = arr[1].as_str() {
                                    parse_vec3(s, "add_point")?.to_array()
                                } else {
                                    parse_json_points_value(&arr[1])?.to_array()
                                };
                                Some((at, pos))
                            }
                            _ => None,
                        };
                        let edit = CurveEdit {
                            point: step
                                .get("point")
                                .and_then(Value::as_u64)
                                .map(|v| v as usize),
                            pos: vec3_opt("pos").map_err(step_no)?,
                            in_handle: vec3_opt("in_handle").map_err(step_no)?,
                            out_handle: vec3_opt("out_handle").map_err(step_no)?,
                            closed: step.get("closed").and_then(Value::as_bool),
                            name: step.get("name").and_then(Value::as_str).map(str::to_owned),
                            brush: step.get("brush").and_then(Value::as_str).map(str::to_owned),
                            radius: step.get("radius").and_then(Value::as_f64).map(|v| v as f32),
                            strength: step
                                .get("strength")
                                .and_then(Value::as_f64)
                                .map(|v| v as f32),
                            falloff: step
                                .get("falloff")
                                .and_then(Value::as_str)
                                .map(str::to_owned),
                            spacing: step
                                .get("spacing")
                                .and_then(Value::as_f64)
                                .map(|v| v as f32),
                            samples: step
                                .get("samples")
                                .and_then(Value::as_u64)
                                .map(|v| v as u32),
                            add_point,
                            remove_point: step
                                .get("remove_point")
                                .and_then(Value::as_u64)
                                .map(|v| v as usize),
                        };
                        let info = d.edit_curve(idx, &edit).map_err(step_no)?;
                        if let Some(p) = &path {
                            save_doc(d, p).map_err(step_no)?;
                        }
                        println!(
                            "[{index}] curve edit {} '{}' points={} closed={} brush={} samples={} length={:.3}",
                            info.index,
                            info.name,
                            info.points,
                            info.closed,
                            info.brush,
                            info.samples,
                            info.length
                        );
                    }
                    "remove" => {
                        let idx = step
                            .get("index")
                            .and_then(Value::as_u64)
                            .ok_or_else(|| step_no("\"index\" is required".to_owned()))?
                            as usize;
                        let info = d.remove_curve(idx).map_err(step_no)?;
                        if let Some(p) = &path {
                            save_doc(d, p).map_err(step_no)?;
                        }
                        println!(
                            "[{index}] curve remove {idx} '{}' remaining={}",
                            info.name,
                            d.curves().len()
                        );
                    }
                    other => {
                        return Err(step_no(format!(
                            "unknown curve op '{other}' (expected add, apply, edit, list or remove)"
                        )))
                    }
                }
            }
            "dyn_topo" => {
                let d = doc
                    .as_mut()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                apply_dyn_topo_args(d, step).map_err(step_no)?;
                let mut refined: Option<f32> = None;
                if step.get("refine").and_then(Value::as_bool).unwrap_or(false) {
                    refined = Some(d.refine_active_level().map_err(step_no)?);
                }
                if let Some(p) = &path {
                    save_doc(d, p).map_err(step_no)?;
                }
                let dt = d.dynamic_topology().clone();
                println!(
                    "[{index}] dyn_topo enabled={} min_radius_voxels={} max_res={} max_steps={} res={}{}",
                    dt.enabled,
                    dt.min_radius_voxels,
                    dt.max_res,
                    dt.max_steps,
                    d.volume.res,
                    refined
                        .map(|r| format!(" refined_res={r}"))
                        .unwrap_or_default()
                );
            }
            "mask_export" => {
                let d = doc
                    .as_ref()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                let out = step
                    .get("out")
                    .and_then(Value::as_str)
                    .ok_or_else(|| step_no("\"out\" is required".to_owned()))?;
                let res = step.get("res").and_then(Value::as_u64).unwrap_or(1024) as u32;
                let v = run_mask_export(d, &resolve(out), res).map_err(step_no)?;
                println!(
                    "[{index}] mask_export {} {}x{} bytes={} masked_cells={} ms={:.1}",
                    v["file"].as_str().unwrap_or(""),
                    v["resolution"],
                    v["resolution"],
                    v["bytes"],
                    v["masked_cells"],
                    v["ms"].as_f64().unwrap_or(0.0)
                );
            }
            "mask_import" => {
                let d = doc
                    .as_mut()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                let png = step
                    .get("png")
                    .and_then(Value::as_str)
                    .ok_or_else(|| step_no("\"png\" is required".to_owned()))?;
                let v = run_mask_import(d, &resolve(png)).map_err(step_no)?;
                if let Some(p) = &path {
                    save_doc(d, p).map_err(step_no)?;
                }
                println!(
                    "[{index}] mask_import cells={} protected_cells={} mask_blocks={} ms={:.1}",
                    v["cells"],
                    v["protected_cells"],
                    v["mask_blocks"],
                    v["ms"].as_f64().unwrap_or(0.0)
                );
            }
            "deform" => {
                let d = doc
                    .as_mut()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                let action = step.get("action").and_then(Value::as_str).unwrap_or("add");
                let idx = step
                    .get("index")
                    .and_then(Value::as_u64)
                    .map(|v| v as usize);
                let t = Instant::now();
                match action {
                    "add" => {
                        let kind_name = step
                            .get("kind")
                            .and_then(Value::as_str)
                            .ok_or_else(|| step_no("\"kind\" is required".to_owned()))?;
                        let kind = parse_deform_kind(kind_name).map_err(step_no)?;
                        let axis = parse_deform_axis(
                            step.get("axis").and_then(Value::as_str).unwrap_or("y"),
                        )
                        .map_err(step_no)?;
                        let strength = step
                            .get("strength")
                            .and_then(Value::as_f64)
                            .ok_or_else(|| step_no("\"strength\" is required".to_owned()))?
                            as f32;
                        d.add_deformer(kind, axis, strength).map_err(step_no)?;
                    }
                    "set" => {
                        let idx = idx.ok_or_else(|| step_no("\"index\" is required".to_owned()))?;
                        let kind = match step.get("kind").and_then(Value::as_str) {
                            Some(k) => Some(parse_deform_kind(k).map_err(step_no)?),
                            None => None,
                        };
                        let axis = match step.get("axis").and_then(Value::as_str) {
                            Some(a) => Some(parse_deform_axis(a).map_err(step_no)?),
                            None => None,
                        };
                        let strength = step
                            .get("strength")
                            .and_then(Value::as_f64)
                            .map(|v| v as f32);
                        d.set_deformer(idx, kind, axis, strength).map_err(step_no)?;
                    }
                    "remove" => {
                        let idx = idx.ok_or_else(|| step_no("\"index\" is required".to_owned()))?;
                        d.remove_deformer(idx).map_err(step_no)?;
                    }
                    "clear" => {
                        d.clear_deformers().map_err(step_no)?;
                    }
                    "bake" => {
                        let stats = d.bake_deformers().map_err(step_no)?;
                        if let Some(p) = &path {
                            save_doc(d, p).map_err(step_no)?;
                        }
                        println!(
                            "[{index}] deform bake baked={} levels_baked={} higher_levels_kept={} layers_resampled={} active_blocks={} ms={:.1}",
                            stats.deformers_baked,
                            stats.levels_baked,
                            stats.higher_levels_kept,
                            stats.layers_resampled,
                            stats.active_blocks,
                            t.elapsed().as_secs_f64() * 1000.0
                        );
                        continue;
                    }
                    other => {
                        return Err(step_no(format!(
                            "unknown deform action '{other}' (add, set, remove, clear or bake)"
                        )))
                    }
                }
                if let Some(p) = &path {
                    save_doc(d, p).map_err(step_no)?;
                }
                let list = d.deformers().to_vec();
                println!(
                    "[{index}] deform {action} count={} undo_depth={} ms={:.1}",
                    list.len(),
                    d.undo_depth(),
                    t.elapsed().as_secs_f64() * 1000.0
                );
            }
            "extract_shell" => {
                let d = doc
                    .as_mut()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                let source_name = step.get("source").and_then(Value::as_str).unwrap_or("mask");
                let source = ShellSource::parse(source_name)
                    .ok_or_else(|| step_no(format!("unknown shell source '{source_name}'")))?;
                let opts = ShellOptions {
                    thickness: step
                        .get("thickness")
                        .and_then(Value::as_f64)
                        .unwrap_or(0.05) as f32,
                    smooth: step.get("smooth").and_then(Value::as_u64).unwrap_or(1) as u32,
                    source,
                    copy: step.get("copy").and_then(Value::as_bool).unwrap_or(true),
                };
                let t = Instant::now();
                let stats = d.extract_shell(&opts).map_err(step_no)?;
                let ms = t.elapsed().as_secs_f64() * 1000.0;
                if let Some(p) = &path {
                    save_doc(d, p).map_err(step_no)?;
                }
                println!(
                    "[{index}] extract_shell subtool={} thickness={} smooth={} copy={} region_cells={} blocks={} masks_copied={} color_cells={} groups_copied={} layers_copied={} ms={:.1}",
                    d.active_subtool(),
                    stats.thickness,
                    stats.smooth,
                    stats.copy,
                    stats.region_cells,
                    stats.active_blocks,
                    stats.masks_copied,
                    stats.color_cells,
                    stats.groups_copied,
                    stats.layers_copied,
                    ms
                );
            }
            "thickness_check" => {
                let d = doc
                    .as_mut()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                let opts = ThicknessOptions {
                    min_thickness: step
                        .get("min_thickness")
                        .and_then(Value::as_f64)
                        .unwrap_or(0.04) as f32,
                    cavity_threshold: step
                        .get("cavity_threshold")
                        .and_then(Value::as_f64)
                        .unwrap_or(1.0) as f32,
                    max_regions: step
                        .get("max_regions")
                        .and_then(Value::as_u64)
                        .unwrap_or(16) as usize,
                    rays: step
                        .get("rays")
                        .and_then(Value::as_u64)
                        .unwrap_or(5)
                        .clamp(1, 9) as u8,
                    cone_deg: step.get("cone_deg").and_then(Value::as_f64).unwrap_or(30.0) as f32,
                };
                let mark = step.get("mark").and_then(Value::as_bool).unwrap_or(false);
                let report = d.thickness_check(&opts, mark).map_err(step_no)?;
                if mark {
                    if let Some(p) = &path {
                        save_doc(d, p).map_err(step_no)?;
                    }
                }
                println!(
                    "[{index}] thickness_check checked={} thin={} ({:.2}%) cavity={} thin_cavity={} void={} rays={} cone_deg={} regions={} min={:.4} mean={:.4} masked={} ms={:.1}",
                    report.cells_checked,
                    report.thin_cells,
                    report.thin_percent,
                    report.cavity_cells,
                    report.thin_cavity_cells,
                    report.void_cells,
                    report.rays,
                    report.cone_deg,
                    report.region_count,
                    report.min_measured,
                    report.mean_thickness,
                    report.masked_cells,
                    report.ms
                );
            }
            "info" => {
                let d = doc
                    .as_mut()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                let t = Instant::now();
                let mesh = gouge_mesh::extract_doc_mesh(d, false);
                let info = mesh_info_json(d, &mesh, t.elapsed().as_secs_f64() * 1000.0, 0.0);
                if step.get("print").and_then(Value::as_bool).unwrap_or(true) {
                    println!(
                        "[{index}] info triangles={} vertices={} res={} active_blocks={} memory={:.1} MiB subtool={} subtools={} groups={}",
                        info["triangles"],
                        info["vertices"],
                        info["resolution"],
                        info["volume"]["active_blocks"],
                        info["volume"]["memory_bytes"].as_f64().unwrap_or(0.0) / (1024.0 * 1024.0),
                        info["active_subtool"],
                        info["subtools"]["count"],
                        info["groups"].as_array().map(|a| a.len()).unwrap_or(0)
                    );
                }
            }
            "render" => {
                let d = doc
                    .as_ref()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                let out = step
                    .get("out")
                    .and_then(Value::as_str)
                    .ok_or_else(|| step_no("\"out\" is required".to_owned()))?;
                let args = RenderArgs {
                    path: PathBuf::new(),
                    out: resolve(out),
                    width: step.get("width").and_then(Value::as_u64).unwrap_or(1024) as u32,
                    height: step.get("height").and_then(Value::as_u64).unwrap_or(1024) as u32,
                    yaw: step.get("yaw").and_then(Value::as_f64).map(|v| v as f32),
                    pitch: step.get("pitch").and_then(Value::as_f64).map(|v| v as f32),
                    distance: step
                        .get("distance")
                        .and_then(Value::as_f64)
                        .map(|v| v as f32),
                    material: step
                        .get("material")
                        .and_then(Value::as_str)
                        .unwrap_or("clay")
                        .to_owned(),
                    supersample: step.get("supersample").and_then(Value::as_u64).unwrap_or(2)
                        as u32,
                    wireframe: step
                        .get("wireframe")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    retopo: None,
                    view: step
                        .get("view")
                        .and_then(Value::as_str)
                        .unwrap_or("clay")
                        .to_owned(),
                    preview: step
                        .get("preview")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    cavity: step.get("cavity").and_then(Value::as_f64).unwrap_or(0.7) as f32,
                    curvature: step.get("curvature").and_then(Value::as_f64).unwrap_or(0.6) as f32,
                    no_floor: !step
                        .get("show_floor")
                        .and_then(Value::as_bool)
                        .unwrap_or(true),
                    seams: step.get("seams").and_then(Value::as_bool).unwrap_or(false),
                    cage: step.get("cage").and_then(Value::as_f64).map(|v| v as f32),
                    json: false,
                };
                let outcome = run_render(d, &args).map_err(step_no)?;
                let j = &outcome.json;
                println!(
                    "[{index}] render {} triangles -> {} ({} x {}, {}, {}) in {:.1} ms",
                    j["triangles"],
                    j["output"].as_str().unwrap_or(""),
                    j["width"],
                    j["height"],
                    j["adapter"].as_str().unwrap_or(""),
                    if j["preview"].as_bool().unwrap_or(false) {
                        format!(
                            "material preview cavity={:.2} curvature={:.2}",
                            j["cavity"].as_f64().unwrap_or(0.0),
                            j["curvature"].as_f64().unwrap_or(0.0)
                        )
                    } else {
                        "plain shading".to_owned()
                    },
                    j["render_ms"].as_f64().unwrap_or(0.0)
                        + j["extraction_ms"].as_f64().unwrap_or(0.0)
                );
            }
            "bake" => {
                let d = doc
                    .as_mut()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                let out = step
                    .get("out")
                    .and_then(Value::as_str)
                    .ok_or_else(|| step_no("\"out\" is required".to_owned()))?;
                let dir = resolve(out);
                let space = step
                    .get("space")
                    .and_then(Value::as_str)
                    .unwrap_or("world")
                    .to_ascii_lowercase();
                let format_name = step.get("format").and_then(Value::as_str).unwrap_or("png");
                let format = BakeFormat::parse(format_name).ok_or_else(|| {
                    step_no(format!(
                        "unknown format '{format_name}' (expected png, png16, exr or exr32)"
                    ))
                })?;
                let normal_name = step
                    .get("normal_space")
                    .and_then(Value::as_str)
                    .unwrap_or("tangent");
                let normal_space = NormalSpace::parse(normal_name).ok_or_else(|| {
                    step_no(format!(
                        "unknown normal_space '{normal_name}' (expected object or tangent)"
                    ))
                })?;
                match space.as_str() {
                    "world" => {
                        if format != BakeFormat::Png8 {
                            return Err(step_no(format!(
                                "format '{}' is only supported with \"space\": \"uv\" (the world-space bake writes 8-bit PNG)",
                                format.label()
                            )));
                        }
                        if normal_space != NormalSpace::Tangent {
                            return Err(step_no(
                                "\"normal_space\" is only supported with \"space\": \"uv\""
                                    .to_owned(),
                            ));
                        }
                        if step.get("map_res").is_some_and(|v| !v.is_null()) {
                            return Err(step_no(
                                "\"map_res\" is only supported with \"space\": \"uv\"".to_owned(),
                            ));
                        }
                        let view = step.get("view").and_then(Value::as_str).unwrap_or("front");
                        let view = BakeView::parse(view)
                            .ok_or_else(|| step_no(format!("unknown view '{view}'")))?;
                        let mut opts = BakeOptions {
                            resolution: step.get("res").and_then(Value::as_u64).unwrap_or(1024)
                                as u32,
                            view,
                            normal: false,
                            ao: false,
                            cavity: false,
                            ao_directions: step
                                .get("ao_directions")
                                .and_then(Value::as_u64)
                                .unwrap_or(12) as u32,
                            ao_steps: step.get("ao_steps").and_then(Value::as_u64).unwrap_or(6)
                                as u32,
                            ..BakeOptions::default()
                        };
                        let maps_text = match step.get("maps") {
                            None | Some(Value::Null) => "normal,ao,cavity".to_owned(),
                            Some(Value::String(s)) => s.clone(),
                            Some(Value::Array(items)) => items
                                .iter()
                                .filter_map(Value::as_str)
                                .collect::<Vec<_>>()
                                .join(","),
                            Some(_) => {
                                return Err(step_no(
                                    "\"maps\" must be a string or array".to_owned(),
                                ))
                            }
                        };
                        for name in maps_text.split(',') {
                            match name.trim() {
                                "normal" => opts.normal = true,
                                "ao" => opts.ao = true,
                                "cavity" => opts.cavity = true,
                                "all" => {
                                    opts.normal = true;
                                    opts.ao = true;
                                    opts.cavity = true;
                                }
                                "" => {}
                                "curvature" | "thickness" | "color" => {
                                    return Err(step_no(format!(
                                        "map '{name}' is only available with \"space\": \"uv\""
                                    )))
                                }
                                other => return Err(step_no(format!("unknown map '{other}'"))),
                            }
                        }
                        if let Some(v) = step.get("ao_radius_voxels").and_then(Value::as_f64) {
                            opts.ao_radius_voxels = v as f32;
                        }
                        if let Some(v) = step.get("cavity_radius_voxels").and_then(Value::as_f64) {
                            opts.cavity_radius_voxels = v as f32;
                        }
                        let result = bake_maps(&d.volume, &opts, &|_| {}).map_err(step_no)?;
                        let paths = write_bake_files(&dir, &result.files).map_err(step_no)?;
                        println!(
                            "[{index}] bake {} map(s) {}x{} space=world view={} hits={} coverage={:.3} ms={:.1} out={} files={}",
                            result.files.len(),
                            result.resolution,
                            result.resolution,
                            result.view,
                            result.hits,
                            result.coverage,
                            result.ms,
                            dir.display(),
                            paths.len()
                        );
                    }
                    "uv" => {
                        let uv = d.uv_layout().ok_or_else(|| {
                            step_no("no UV layout: add an \"unwrap\" step first".to_owned())
                        })?;
                        let mesh = gouge_mesh::extract_doc_mesh(d, false);
                        if !uv.matches_mesh(mesh.positions.len(), mesh.triangle_count()) {
                            return Err(step_no(format!(
                                "UV layout is out of date for this mesh ({} triangles; the layout was built for {}): add an \"unwrap\" step again",
                                mesh.triangle_count(),
                                uv.triangles
                            )));
                        }
                        let maps_text =
                            step_maps_text(step, "normal,ao,cavity,curvature,thickness")
                                .map_err(step_no)?;
                        let sel = parse_uv_map_selection(&maps_text).map_err(step_no)?;
                        let mut map_res = [0u32; 8];
                        match step.get("map_res") {
                            None | Some(Value::Null) => {}
                            Some(Value::String(text)) => {
                                parse_map_res(text, &mut map_res).map_err(step_no)?
                            }
                            Some(Value::Object(obj)) => {
                                for (name, v) in obj {
                                    let idx = UvBakeOptions::map_index(name).ok_or_else(|| {
                                        step_no(format!("unknown map '{name}' in map_res"))
                                    })?;
                                    let res = v.as_u64().ok_or_else(|| {
                                        step_no(format!(
                                            "map_res.{name} must be a non-negative integer"
                                        ))
                                    })?;
                                    map_res[idx] = res as u32;
                                }
                            }
                            Some(_) => {
                                return Err(step_no(
                                    "\"map_res\" must be an object or a \"map=res,...\" string"
                                        .to_owned(),
                                ))
                            }
                        }
                        let uv_set = match step.get("uv_set").and_then(Value::as_u64) {
                            Some(i) => i as usize,
                            None => d.active_uv_set(),
                        };
                        let select_only = step
                            .get("select")
                            .or_else(|| step.get("select_only"))
                            .and_then(Value::as_bool)
                            .unwrap_or(false);
                        let opts = UvBakeOptions {
                            resolution: step.get("res").and_then(Value::as_u64).unwrap_or(1024)
                                as u32,
                            map_res,
                            normal: sel[0],
                            ao: sel[1],
                            cavity: sel[2],
                            curvature: sel[3],
                            thickness: sel[4],
                            color: sel[5],
                            ao_wide: sel[6]
                                || step
                                    .get("ao_wide")
                                    .and_then(Value::as_bool)
                                    .unwrap_or(false),
                            curvature_wide: sel[7]
                                || step
                                    .get("curvature_wide")
                                    .and_then(Value::as_bool)
                                    .unwrap_or(false),
                            ao_wide_radius_voxels: step
                                .get("ao_wide_radius")
                                .or_else(|| step.get("ao_wide_radius_voxels"))
                                .and_then(Value::as_f64)
                                .unwrap_or(gouge_core::bake::DEFAULT_AO_WIDE_RADIUS_VOXELS as f64)
                                as f32,
                            curvature_wide_radius_voxels: step
                                .get("curvature_wide_radius")
                                .or_else(|| step.get("curvature_wide_radius_voxels"))
                                .and_then(Value::as_f64)
                                .unwrap_or(
                                    gouge_core::bake::DEFAULT_CURVATURE_WIDE_RADIUS_VOXELS as f64,
                                ) as f32,
                            select_only,
                            format,
                            normal_space,
                            ao_directions: step
                                .get("ao_directions")
                                .and_then(Value::as_u64)
                                .unwrap_or(12) as u32,
                            ao_steps: step.get("ao_steps").and_then(Value::as_u64).unwrap_or(6)
                                as u32,
                            ao_radius_voxels: step
                                .get("ao_radius_voxels")
                                .and_then(Value::as_f64)
                                .unwrap_or(16.0)
                                as f32,
                            cavity_radius_voxels: step
                                .get("cavity_radius_voxels")
                                .and_then(Value::as_f64)
                                .unwrap_or(4.0)
                                as f32,
                            thickness_steps: step
                                .get("thickness_steps")
                                .and_then(Value::as_u64)
                                .unwrap_or(64) as u32,
                            thickness_max_voxels: step
                                .get("thickness_max")
                                .or_else(|| step.get("thickness_max_voxels"))
                                .and_then(Value::as_f64)
                                .unwrap_or(48.0)
                                as f32,
                            padding: step.get("padding").and_then(Value::as_u64).unwrap_or(4)
                                as u32,
                            ao_cone: step
                                .get("ao_cone")
                                .and_then(Value::as_bool)
                                .unwrap_or(false),
                            ao_samples: step_ao_samples(step, DEFAULT_AO_SAMPLES)
                                .map_err(step_no)?,
                            ao_cone_deg: step
                                .get("ao_cone_deg")
                                .and_then(Value::as_f64)
                                .unwrap_or(60.0) as f32,
                            ao_denoise: step.get("ao_denoise").and_then(Value::as_u64).unwrap_or(1)
                                as u32,
                            ao_denoise_mode: parse_step_ao_denoise(step).map_err(step_no)?,
                            exr_compression: parse_step_exr_compression(step).map_err(step_no)?,
                            exr_tiles: step
                                .get("exr_tiles")
                                .and_then(Value::as_u64)
                                .map(|v| v as u32),
                            tile_res: step_tile_res(step).map_err(step_no)?,
                            material: step
                                .get("material")
                                .or_else(|| step.get("material_name"))
                                .and_then(Value::as_str)
                                .map(str::to_owned),
                            mirror_reuse: step
                                .get("mirror_reuse")
                                .and_then(Value::as_bool)
                                .unwrap_or(true)
                                && !step
                                    .get("no_mirror_reuse")
                                    .and_then(Value::as_bool)
                                    .unwrap_or(false),
                        };
                        opts.validate().map_err(step_no)?;
                        let uv = d.uv_layout_at(uv_set).ok_or_else(|| {
                            step_no(format!(
                                "UV set {uv_set} does not exist (the subtool has {} set(s))",
                                d.uv_set_count()
                            ))
                        })?;
                        let result = gouge_mesh::bake_uv_maps(&d.volume, &mesh, uv, &opts, &|_| {})
                            .map_err(step_no)?;
                        let paths = write_bake_files(&dir, &result.files).map_err(step_no)?;
                        println!(
                            "[{index}] bake {} map(s) {}x{} space=uv format={} normal_space={} set={} select_only={} islands={} coverage={:.3} ms={:.1} out={} files={}",
                            result.files.len(),
                            result.resolution,
                            result.resolution,
                            result.format,
                            result.normal_space,
                            uv_set,
                            opts.select_only,
                            result.islands,
                            result.coverage,
                            result.ms,
                            dir.display(),
                            paths.len()
                        );
                        println!(
                            "[{index}] bake material={} mirror_reuse_enabled={} mirror_pairs={} reused_islands={} reused_triangles={} reused_texels={}",
                            opts.material.as_deref().unwrap_or(""),
                            result.mirror.enabled,
                            result.mirror.pairs,
                            result.mirror.reused_islands.len(),
                            result.mirror.reused_triangles,
                            result.mirror.reused_texels
                        );
                        for entry in &result.map_coverage {
                            let udim = if uv.is_udim() || entry.tile != 0 {
                                format!(" UDIM {}", udim_label(entry.tile))
                            } else {
                                String::new()
                            };
                            println!(
                                "[{index}] bake map_coverage {}{} {:.1}% ({}/{})",
                                entry.map,
                                udim,
                                entry.coverage * 100.0,
                                entry.covered,
                                entry.pixels
                            );
                        }
                    }
                    "cage" => {
                        let uv_set = match step.get("uv_set").and_then(Value::as_u64) {
                            Some(i) => i as usize,
                            None => d.active_uv_set(),
                        };
                        let uv = d.uv_layout_at(uv_set).ok_or_else(|| {
                            step_no(format!(
                                "UV set {uv_set} does not exist (the subtool has {} set(s))",
                                d.uv_set_count()
                            ))
                        })?;
                        let mesh = gouge_mesh::extract_doc_mesh(d, false);
                        if !uv.matches_mesh(mesh.positions.len(), mesh.triangle_count()) {
                            return Err(step_no(format!(
                                "UV layout is out of date for this mesh ({} triangles; the layout was built for {}): add an \"unwrap\" step again",
                                mesh.triangle_count(),
                                uv.triangles
                            )));
                        }
                        let maps_text =
                            step_maps_text(step, "normal,ao,curvature").map_err(step_no)?;
                        let mut opts = CageBakeOptions {
                            material: step
                                .get("material")
                                .or_else(|| step.get("material_name"))
                                .and_then(Value::as_str)
                                .map(str::to_owned),
                            resolution: step.get("res").and_then(Value::as_u64).unwrap_or(1024)
                                as u32,
                            envelope: step.get("envelope").and_then(Value::as_f64).unwrap_or(0.05)
                                as f32,
                            format,
                            ao_directions: step
                                .get("ao_directions")
                                .and_then(Value::as_u64)
                                .unwrap_or(12) as u32,
                            ao_steps: step.get("ao_steps").and_then(Value::as_u64).unwrap_or(6)
                                as u32,
                            ao_radius_voxels: step
                                .get("ao_radius_voxels")
                                .and_then(Value::as_f64)
                                .unwrap_or(16.0)
                                as f32,
                            curvature_radius_voxels: step
                                .get("cavity_radius_voxels")
                                .or_else(|| step.get("curvature_radius_voxels"))
                                .and_then(Value::as_f64)
                                .unwrap_or(4.0)
                                as f32,
                            padding: step.get("padding").and_then(Value::as_u64).unwrap_or(4)
                                as u32,
                            select_only: step
                                .get("select")
                                .or_else(|| step.get("select_only"))
                                .and_then(Value::as_bool)
                                .unwrap_or(false),
                            mode: {
                                let mode_name = step
                                    .get("cage_mode")
                                    .or_else(|| step.get("mode"))
                                    .and_then(Value::as_str)
                                    .unwrap_or("ray");
                                CageMode::parse(mode_name).ok_or_else(|| {
                                    step_no(format!(
                                        "unknown cage_mode '{mode_name}' (expected ray or offset)"
                                    ))
                                })?
                            },
                            margin: step.get("margin").and_then(Value::as_f64).unwrap_or(0.0)
                                as f32,
                            rays: step.get("cage_rays").and_then(Value::as_u64).unwrap_or(5) as u32,
                            cone_deg: step
                                .get("cage_cone")
                                .or_else(|| step.get("cone_deg"))
                                .and_then(Value::as_f64)
                                .unwrap_or(20.0) as f32,
                            ao_cone: step
                                .get("ao_cone")
                                .and_then(Value::as_bool)
                                .unwrap_or(false),
                            ao_samples: step_ao_samples(step, DEFAULT_AO_SAMPLES)
                                .map_err(step_no)?,
                            ao_cone_deg: step
                                .get("ao_cone_deg")
                                .and_then(Value::as_f64)
                                .unwrap_or(60.0) as f32,
                            ao_denoise: step.get("ao_denoise").and_then(Value::as_u64).unwrap_or(1)
                                as u32,
                            ao_denoise_mode: parse_step_ao_denoise(step).map_err(step_no)?,
                            exr_compression: parse_step_exr_compression(step).map_err(step_no)?,
                            exr_tiles: step
                                .get("exr_tiles")
                                .and_then(Value::as_u64)
                                .map(|v| v as u32),
                            tile_res: step_tile_res(step).map_err(step_no)?,
                            vertex_margin: doc_margin_values(d),
                            cage_mesh: doc_cage_values(d),
                            normal: false,
                            ao: false,
                            curvature: false,
                            map_res: [0; 3],
                        };
                        for name in maps_text.split(',') {
                            match name.trim() {
                                "normal" => opts.normal = true,
                                "ao" => opts.ao = true,
                                "curvature" => opts.curvature = true,
                                "all" => {
                                    opts.normal = true;
                                    opts.ao = true;
                                    opts.curvature = true;
                                }
                                "" => {}
                                "cavity" | "thickness" | "color" | "ao_wide" | "curvature_wide" => {
                                    return Err(step_no(format!(
                                        "map '{name}' is only available with \"space\": \"uv\""
                                    )))
                                }
                                other => {
                                    return Err(step_no(format!(
                                        "unknown cage map '{other}' (normal, ao, curvature or all)"
                                    )))
                                }
                            }
                        }
                        match step.get("map_res") {
                            None | Some(Value::Null) => {}
                            Some(Value::String(text)) => {
                                parse_cage_map_res(text, &mut opts.map_res).map_err(step_no)?
                            }
                            Some(Value::Object(obj)) => {
                                for (name, v) in obj {
                                    let idx =
                                        CageBakeOptions::map_index(name).ok_or_else(|| {
                                            step_no(format!("unknown cage map '{name}' in map_res"))
                                        })?;
                                    let res = v.as_u64().ok_or_else(|| {
                                        step_no(format!(
                                            "map_res.{name} must be a non-negative integer"
                                        ))
                                    })?;
                                    opts.map_res[idx] = res as u32;
                                }
                            }
                            Some(_) => {
                                return Err(step_no(
                                    "\"map_res\" must be an object or a \"map=res,...\" string"
                                        .to_owned(),
                                ))
                            }
                        }
                        opts.validate().map_err(step_no)?;
                        let high_mesh: Option<Mesh> = match step
                            .get("high_mesh")
                            .and_then(Value::as_str)
                        {
                            Some(p) => Some(gouge_mesh::load_obj(&resolve(p)).map_err(step_no)?),
                            None => None,
                        };
                        let levels = d.levels();
                        let high_level: Option<usize> = if high_mesh.is_some() {
                            None
                        } else if let Some(i) = step.get("high_level").and_then(Value::as_u64) {
                            let i = i as usize;
                            if i >= levels.len() {
                                return Err(step_no(format!(
                                    "high_level {i} is out of range ({} level(s))",
                                    levels.len()
                                )));
                            }
                            Some(i)
                        } else if levels.len() < 2 {
                            return Err(step_no(
                                "cage bake needs a higher multires level (subdivide) or high_mesh"
                                    .to_owned(),
                            ));
                        } else {
                            Some(levels.len() - 1)
                        };
                        let high_label = match (&high_mesh, high_level) {
                            (Some(_), _) => "mesh".to_owned(),
                            (None, Some(i)) => format!("level {i} (res {})", levels[i].res),
                            (None, None) => "mesh".to_owned(),
                        };
                        let high = match (&high_mesh, high_level) {
                            (Some(m), _) => CageHigh::Mesh(m),
                            (None, Some(i)) => CageHigh::Volume(&levels[i]),
                            (None, None) => unreachable!("cage bake always has a high source"),
                        };
                        let result = gouge_mesh::bake_cage_maps(&mesh, uv, high, &opts, &|_| {})
                            .map_err(step_no)?;
                        let paths = write_bake_files(&dir, &result.files).map_err(step_no)?;
                        println!(
                            "[{index}] bake {} map(s) {}x{} space=cage set={} high={} envelope={:.3} format={} coverage={:.3} ms={:.1} out={} files={}",
                            result.files.len(),
                            result.resolution,
                            result.resolution,
                            uv_set,
                            high_label,
                            opts.envelope,
                            result.format,
                            result.coverage,
                            result.ms,
                            dir.display(),
                            paths.len()
                        );
                        println!(
                            "[{index}] bake cage_mode={} margin={:+.3} envelope={:.3} ao_cone={} map_coverage_count={}",
                            opts.mode.name(),
                            opts.margin,
                            opts.envelope,
                            opts.ao_cone,
                            result.map_coverage.len()
                        );
                        for entry in &result.map_coverage {
                            let udim = if uv.is_udim() || entry.tile != 0 {
                                format!(" UDIM {}", udim_label(entry.tile))
                            } else {
                                String::new()
                            };
                            println!(
                                "[{index}] bake map_coverage {}{} {:.1}% ({}/{})",
                                entry.map,
                                udim,
                                entry.coverage * 100.0,
                                entry.covered,
                                entry.pixels
                            );
                        }
                    }
                    other => {
                        return Err(step_no(format!(
                            "unknown bake space '{other}' (expected world, uv or cage)"
                        )))
                    }
                }
            }
            "turntable" => {
                let d = doc
                    .as_ref()
                    .ok_or_else(|| step_no("no document open".to_owned()))?;
                let out = step
                    .get("out")
                    .and_then(Value::as_str)
                    .ok_or_else(|| step_no("\"out\" is required".to_owned()))?;
                let args = TurntableArgs {
                    path: PathBuf::new(),
                    out: resolve(out),
                    frames: step.get("frames").and_then(Value::as_u64).unwrap_or(24) as u32,
                    axis: step
                        .get("axis")
                        .and_then(Value::as_str)
                        .unwrap_or("y")
                        .to_owned(),
                    res: step.get("res").and_then(Value::as_u64).unwrap_or(512) as u32,
                    width: step.get("width").and_then(Value::as_u64).map(|v| v as u32),
                    height: step.get("height").and_then(Value::as_u64).map(|v| v as u32),
                    fps: step.get("fps").and_then(Value::as_u64).unwrap_or(25) as u32,
                    start: step.get("start").and_then(Value::as_f64).unwrap_or(0.0) as f32,
                    orbit_path: step
                        .get("path")
                        .and_then(Value::as_str)
                        .unwrap_or("spin")
                        .to_owned(),
                    end: step
                        .get("end_deg")
                        .or_else(|| step.get("end"))
                        .and_then(Value::as_f64)
                        .map(|v| v as f32),
                    elevation: step
                        .get("elevation_deg")
                        .or_else(|| step.get("elevation"))
                        .and_then(Value::as_f64)
                        .unwrap_or(15.0) as f32,
                    radius: step.get("radius").and_then(Value::as_f64).map(|v| v as f32),
                    gif_palette: step
                        .get("gif_palette")
                        .and_then(Value::as_str)
                        .unwrap_or("global")
                        .to_owned(),
                    webp_lossy: step
                        .get("webp_lossy")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    webp_quality: step
                        .get("webp_quality")
                        .and_then(Value::as_u64)
                        .map(|v| v as u8),
                    webp_preset: step
                        .get("webp_preset")
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                    webp_report: step
                        .get("webp_report")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    material: step
                        .get("material")
                        .and_then(Value::as_str)
                        .unwrap_or("clay")
                        .to_owned(),
                    view: step
                        .get("view")
                        .and_then(Value::as_str)
                        .unwrap_or("clay")
                        .to_owned(),
                    supersample: step.get("supersample").and_then(Value::as_u64).unwrap_or(1)
                        as u32,
                    no_floor: !step
                        .get("show_floor")
                        .and_then(Value::as_bool)
                        .unwrap_or(true),
                    json: false,
                };
                let j = run_turntable(d, &args).map_err(step_no)?;
                println!(
                    "[{index}] turntable frames={} path={} axis={} {}x{} fps={} gif_bytes={} webp_bytes={} gif_palette={} png_count={} out={} ms={:.1}",
                    j["frames"],
                    j["path"].as_str().unwrap_or("spin"),
                    j["axis"].as_str().unwrap_or("y"),
                    j["width"],
                    j["height"],
                    j["fps"],
                    j["gif_bytes"],
                    j["webp_bytes"],
                    j["gif_palette"].as_str().unwrap_or("global"),
                    j["png_count"],
                    j["out"].as_str().unwrap_or(""),
                    j["ms"].as_f64().unwrap_or(0.0)
                );
                if let Some(entry) = j.get("webp_lossy").filter(|v| !v.is_null()) {
                    println!(
                        "[{index}] turntable webp_lossy file={} bytes={} quality={} preset={}",
                        entry["file"].as_str().unwrap_or(""),
                        entry["bytes"],
                        entry["quality"],
                        entry["preset"].as_str().unwrap_or("custom")
                    );
                }
                if let Some(report) = j.get("webp_report").filter(|v| !v.is_null()) {
                    println!(
                        "[{index}] turntable webp_report gif_bytes={} lossless_webp_bytes={} presets={}",
                        report["gif_bytes"], report["lossless_webp_bytes"], report["presets"]
                    );
                }
            }
            "note" | "echo" => {
                if let Some(text) = step.get("text").and_then(Value::as_str) {
                    println!("[{index}] {text}");
                }
            }
            other => return Err(step_no(format!("unknown batch step '{other}'"))),
        }
    }
    Ok(())
}

fn cmd_batch(args: BatchArgs) -> Result<(), String> {
    let (text, base) = if args.script == "-" {
        let mut buf = String::new();
        std::io::Read::read_to_string(&mut std::io::stdin(), &mut buf)
            .map_err(|e| format!("cannot read stdin: {e}"))?;
        (buf, std::env::current_dir().map_err(|e| e.to_string())?)
    } else {
        let path = PathBuf::from(&args.script);
        let text = std::fs::read_to_string(&path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let base = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
        (text, base)
    };
    let script: Value =
        serde_json::from_str(&text).map_err(|e| format!("invalid batch script: {e}"))?;
    let t = Instant::now();
    run_batch(&script, &base)?;
    println!(
        "Batch finished in {:.1} ms",
        t.elapsed().as_secs_f64() * 1000.0
    );
    Ok(())
}

/// Count protected cells the same way the mask commands do: cells of active blocks whose mask
/// value is 128 or above.
fn masked_cell_count(vol: &Volume) -> usize {
    let mut cells = 0usize;
    for b in vol.active_coords() {
        if vol.mask_block_at(b).is_none() {
            continue;
        }
        let base = [b[0] * 8, b[1] * 8, b[2] * 8];
        for lx in 0..8i32 {
            for ly in 0..8i32 {
                for lz in 0..8i32 {
                    if vol.mask_at([base[0] + lx, base[1] + ly, base[2] + lz]) >= 128 {
                        cells += 1;
                    }
                }
            }
        }
    }
    cells
}

fn parse_single_vec3(text: &str, flag: &str) -> Result<[f32; 3], String> {
    let v = parse_vec3(text, flag)?;
    Ok(v.to_array())
}

fn print_curve_text(v: &Value) {
    println!(
        "curve {}: {}  points={} closed={} brush={} radius={:.3} strength={:.2} falloff={} samples={} length={:.3}",
        v["index"],
        v["name"].as_str().unwrap_or(""),
        v["points"],
        v["closed"],
        v["brush"].as_str().unwrap_or(""),
        v["radius"].as_f64().unwrap_or(0.0),
        v["strength"].as_f64().unwrap_or(0.0),
        v["falloff"].as_str().unwrap_or(""),
        v["samples"],
        v["length"].as_f64().unwrap_or(0.0)
    );
}

fn print_stroke_text(s: &Value) {
    println!(
        "stroke: brush={} dabs={} blocks_changed={} ms={:.1}",
        s["brush"].as_str().unwrap_or(""),
        s["dabs"],
        s["blocks_changed"],
        s["ms"].as_f64().unwrap_or(0.0)
    );
    if s["dyn_topo_steps"].as_u64().unwrap_or(0) > 0 {
        println!(
            "  dynamic topology: {} refinement step(s), resolution now {}",
            s["dyn_topo_steps"], s["dyn_topo_res"]
        );
    }
}

fn parse_deform_kind(text: &str) -> Result<DeformerKind, String> {
    DeformerKind::parse(text)
        .ok_or_else(|| format!("unknown deformer kind '{text}' (bend, twist, taper or squash)"))
}

fn parse_deform_axis(text: &str) -> Result<DeformAxis, String> {
    DeformAxis::parse(text).ok_or_else(|| format!("unknown axis '{text}' (x, y or z)"))
}

fn cmd_deform(args: DeformArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let t = Instant::now();
    let action: &str;
    if args.list {
        action = "list";
    } else if args.clear {
        doc.clear_deformers()?;
        action = "clear";
    } else if let Some(index) = args.remove {
        doc.remove_deformer(index)?;
        action = "remove";
    } else if args.bake {
        let stats = doc.bake_deformers()?;
        let save_bytes = save_doc(&doc, &args.path)?;
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        if args.json {
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "action": "bake",
                    "baked": stats.deformers_baked,
                    "levels_baked": stats.levels_baked,
                    "higher_levels_kept": stats.higher_levels_kept,
                    "layers_resampled": stats.layers_resampled,
                    "active_blocks": stats.active_blocks,
                    "memory_bytes": stats.memory_bytes,
                    "saved_bytes": save_bytes,
                    "undo_depth": doc.undo_depth(),
                    "history_bytes": doc.history_bytes(),
                    "ms": ms
                }))
                .map_err(|e| e.to_string())?
            );
        } else {
            println!(
                "baked deformers: {} baked into {} level(s), {} higher level(s) kept, {} layer(s) resampled, {} active blocks, {:.1} ms",
                stats.deformers_baked,
                stats.levels_baked,
                stats.higher_levels_kept,
                stats.layers_resampled,
                stats.active_blocks,
                ms
            );
            println!("undo_depth: {}", doc.undo_depth());
            println!("Saved {}", args.path.display());
        }
        return Ok(());
    } else if let Some(index) = args.set {
        let kind = match &args.kind {
            Some(k) => Some(parse_deform_kind(k)?),
            None => None,
        };
        let axis = match &args.axis {
            Some(a) => Some(parse_deform_axis(a)?),
            None => None,
        };
        doc.set_deformer(index, kind, axis, args.strength)?;
        action = "set";
    } else {
        let kind_name = args.kind.as_deref().ok_or(
            "pass --kind bend|twist|taper|squash to add, or --list, --set, --remove, --clear, --bake",
        )?;
        let kind = parse_deform_kind(kind_name)?;
        let axis = parse_deform_axis(args.axis.as_deref().unwrap_or("y"))?;
        let strength = args
            .strength
            .ok_or("pass --strength F (-1 to 1) to add a deformer")?;
        doc.add_deformer(kind, axis, strength)?;
        action = "add";
    }
    let deformers = doc.deformers().to_vec();
    let save_bytes = save_doc(&doc, &args.path)?;
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    if args.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "action": action,
                "deformers": deformers,
                "saved_bytes": save_bytes,
                "undo_depth": doc.undo_depth(),
                "history_bytes": doc.history_bytes(),
                "ms": ms
            }))
            .map_err(|e| e.to_string())?
        );
    } else {
        println!("deformers ({}):", deformers.len());
        for (i, d) in deformers.iter().enumerate() {
            println!(
                "  {i}: {} axis={} strength={:.3}",
                d.kind, d.axis, d.strength
            );
        }
        println!("undo_depth: {} ({:.1} ms)", doc.undo_depth(), ms);
        println!("Saved {}", args.path.display());
    }
    Ok(())
}

fn cmd_extract_shell(args: ExtractShellArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let source = ShellSource::parse(&args.source).ok_or_else(|| {
        format!(
            "unknown shell source '{}' (mask, paint or any)",
            args.source
        )
    })?;
    let opts = ShellOptions {
        thickness: args.thickness,
        smooth: args.smooth,
        source,
        copy: !args.no_copy,
    };
    let t = Instant::now();
    let stats = doc.extract_shell(&opts)?;
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    let mesh = gouge_mesh::extract_doc_mesh(&doc, false);
    let save_bytes = save_doc(&doc, &args.path)?;
    if args.json {
        let mut value = serde_json::to_value(&stats).map_err(|e| e.to_string())?;
        value["subtool"] = json!(doc.active_subtool());
        value["triangles"] = json!(mesh.triangle_count());
        value["vertices"] = json!(mesh.vertex_count());
        value["undo_depth"] = json!(doc.undo_depth());
        value["saved_bytes"] = json!(save_bytes);
        value["ms"] = json!(ms);
        println!(
            "{}",
            serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?
        );
    } else {
        println!(
            "extracted shell subtool {} from {} region: thickness {:.3} units ({:.1} mm), smooth {}, {} region cells, {} blocks, {} triangles",
            doc.active_subtool(),
            stats.source,
            stats.thickness,
            stats.thickness_mm,
            stats.smooth,
            stats.region_cells,
            stats.active_blocks,
            mesh.triangle_count()
        );
        println!(
            "copied: {} (mask cells {}, colour cells {}, group cells {}, layers {})",
            stats.copy,
            stats.masks_copied,
            stats.color_cells,
            stats.groups_copied,
            stats.layers_copied
        );
        println!("undo_depth: {} ({:.1} ms)", doc.undo_depth(), ms);
        println!("Saved {}", args.path.display());
    }
    Ok(())
}

fn cmd_thickness_check(args: ThicknessCheckArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let opts = ThicknessOptions {
        min_thickness: args.min_thickness,
        cavity_threshold: args.cavity_threshold,
        max_regions: args.max_regions,
        rays: args.rays,
        cone_deg: args.cone_deg,
    };
    let report = doc.thickness_check(&opts, args.mark)?;
    let saved = if args.mark {
        save_doc(&doc, &args.path)?;
        true
    } else {
        false
    };
    if args.json {
        let mut value = serde_json::to_value(&report).map_err(|e| e.to_string())?;
        value["saved"] = json!(saved);
        value["undo_depth"] = json!(doc.undo_depth());
        println!(
            "{}",
            serde_json::to_string_pretty(&value).map_err(|e| e.to_string())?
        );
    } else {
        println!(
            "thickness check: {} surface cells, min thickness {:.3} units, cavity threshold {:.2}/unit, {} ray(s) on a {} degree cone, {:.1} ms",
            report.cells_checked,
            report.min_thickness,
            report.cavity_threshold,
            report.rays,
            report.cone_deg,
            report.ms
        );
        println!(
            "thin cells: {} ({:.2}% of checked), cavity cells: {}, thin cavity cells: {}, void cells: {}",
            report.thin_cells,
            report.thin_percent,
            report.cavity_cells,
            report.thin_cavity_cells,
            report.void_cells
        );
        println!(
            "measured thickness: min {:.4}, mean {:.4} units (capped at min)",
            report.min_measured, report.mean_thickness
        );
        println!("thin regions: {}", report.region_count);
        for (i, r) in report.thin_regions.iter().enumerate() {
            println!(
                "  region {}: {} cells, min {:.4}, {} cavity cells, center [{:.3}, {:.3}, {:.3}]",
                i + 1,
                r.cells,
                r.min_thickness,
                r.cavity_cells,
                r.center[0],
                r.center[1],
                r.center[2]
            );
        }
        if args.mark {
            println!("masked {} thin cells", report.masked_cells);
            println!("Saved {}", args.path.display());
        }
    }
    Ok(())
}

fn cmd_curve(args: CurveArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    if args.list {
        let list = doc.curves_info()?;
        let v = json!({
            "curves": list,
            "count": list.len(),
            "path": args.path.display().to_string()
        });
        return json_out(&v, args.json, || {
            if list.is_empty() {
                println!("no curves on the active subtool");
            }
            for c in &list {
                let cj = serde_json::to_value(c).unwrap_or(Value::Null);
                print_curve_text(&cj);
            }
        });
    }
    // Add a curve through --points; sculpt along it when --apply is given.
    if let Some(points_text) = &args.points {
        let pts = parse_points(points_text)?;
        let curve = SplineCurve {
            name: args.name.clone().unwrap_or_default(),
            closed: args.closed.unwrap_or(false),
            points: pts.iter().map(|&p| CurvePoint::new(p)).collect(),
            brush: args.brush.clone().unwrap_or_else(|| "draw".to_owned()),
            radius: args.radius.unwrap_or(0.1),
            strength: args.strength.unwrap_or(0.5),
            falloff: args.falloff.clone().unwrap_or_else(|| "smooth".to_owned()),
            spacing: args.spacing.unwrap_or(0.25),
            samples: args.samples.unwrap_or(CURVE_DEFAULT_SAMPLES),
        };
        let info = doc.add_curve(curve)?;
        let index = info.index;
        let mut v = json!({
            "curve": info,
            "path": args.path.display().to_string()
        });
        if args.apply.is_some() {
            let t = Instant::now();
            let stats = doc.apply_curve(index)?;
            let mut sj = serde_json::to_value(stats).map_err(|e| e.to_string())?;
            sj["ms"] = json!(t.elapsed().as_secs_f64() * 1000.0);
            v["stroke"] = sj;
        }
        v["saved_bytes"] = json!(save_after(&doc, &args.path)?);
        v["undo_depth"] = json!(doc.undo_depth());
        return json_out(&v, args.json, || {
            print_curve_text(&v["curve"]);
            if let Some(s) = v.get("stroke") {
                print_stroke_text(s);
            }
            println!("Saved {}", args.path.display());
        });
    }
    // Edit an existing curve: point, handles, point insert/remove, closed, brush settings.
    if let Some(index) = args.edit {
        let add_point = match &args.add_point {
            Some(text) => {
                let (idx, rest) = text
                    .split_once(':')
                    .ok_or_else(|| "--add-point expects \"INDEX:x,y,z\"".to_owned())?;
                let idx: usize = idx
                    .trim()
                    .parse()
                    .map_err(|_| "--add-point index must be an integer".to_owned())?;
                Some((idx, parse_single_vec3(rest, "--add-point")?))
            }
            None => None,
        };
        let edit = CurveEdit {
            point: args.point,
            pos: args
                .pos
                .as_deref()
                .map(|s| parse_single_vec3(s, "--pos"))
                .transpose()?,
            in_handle: args
                .in_handle
                .as_deref()
                .map(|s| parse_single_vec3(s, "--in"))
                .transpose()?,
            out_handle: args
                .out_handle
                .as_deref()
                .map(|s| parse_single_vec3(s, "--out"))
                .transpose()?,
            closed: args.closed,
            name: args.name.clone(),
            brush: args.brush.clone(),
            radius: args.radius,
            strength: args.strength,
            falloff: args.falloff.clone(),
            spacing: args.spacing,
            samples: args.samples,
            add_point,
            remove_point: args.remove_point,
        };
        let info = doc.edit_curve(index, &edit)?;
        let save_bytes = save_after(&doc, &args.path)?;
        let v = json!({
            "curve": info,
            "path": args.path.display().to_string(),
            "saved_bytes": save_bytes,
            "undo_depth": doc.undo_depth()
        });
        return json_out(&v, args.json, || {
            print_curve_text(&v["curve"]);
            println!("Saved {}", args.path.display());
        });
    }
    if let Some(index) = args.remove {
        let info = doc.remove_curve(index)?;
        let save_bytes = save_after(&doc, &args.path)?;
        let v = json!({
            "removed": info,
            "path": args.path.display().to_string(),
            "saved_bytes": save_bytes,
            "undo_depth": doc.undo_depth()
        });
        return json_out(&v, args.json, || {
            print_curve_text(&v["removed"]);
            println!("Removed curve {index}; saved {}", args.path.display());
        });
    }
    // Sculpt along an existing curve: --apply INDEX.
    if let Some(target) = &args.apply {
        if target == "new" {
            return Err(
                "--apply needs a curve index when no --points are given (for example --apply 0)"
                    .to_owned(),
            );
        }
        let index: usize = target
            .parse()
            .map_err(|_| format!("bad curve index '{target}'"))?;
        let info = doc
            .curves_info()?
            .into_iter()
            .nth(index)
            .ok_or_else(|| format!("curve {index} does not exist"))?;
        let t = Instant::now();
        let stats = doc.apply_curve(index)?;
        let mut sj = serde_json::to_value(stats).map_err(|e| e.to_string())?;
        sj["ms"] = json!(t.elapsed().as_secs_f64() * 1000.0);
        let save_bytes = save_after(&doc, &args.path)?;
        let v = json!({
            "curve": info,
            "stroke": sj,
            "path": args.path.display().to_string(),
            "saved_bytes": save_bytes,
            "undo_depth": doc.undo_depth()
        });
        return json_out(&v, args.json, || {
            print_curve_text(&v["curve"]);
            print_stroke_text(&v["stroke"]);
            println!("Saved {}", args.path.display());
        });
    }
    Err(
        "pass --points to add a curve, or --list, --edit INDEX, --apply [INDEX] or --remove INDEX"
            .to_owned(),
    )
}

fn dyn_topo_json(doc: &SculptDoc, refined: Option<f32>) -> Value {
    let dt = doc.dynamic_topology();
    json!({
        "enabled": dt.enabled,
        "min_radius_voxels": dt.min_radius_voxels,
        "max_res": dt.max_res,
        "max_steps": dt.max_steps,
        "res": doc.volume.res,
        "level": doc.active_level(),
        "level_count": doc.level_count(),
        "refined_res": refined
    })
}

/// Apply dynamic topology settings from batch step fields (`dyn_topo`/`enabled`, `min_radius_voxels`,
/// `max_res`, `max_steps`). Returns true when the document setting changed.
fn apply_dyn_topo_args(doc: &mut SculptDoc, step: &Value) -> Result<bool, String> {
    let has = step.get("dyn_topo").is_some()
        || step.get("enabled").is_some()
        || step.get("min_radius_voxels").is_some()
        || step.get("max_res").is_some()
        || step.get("max_steps").is_some();
    if !has {
        return Ok(false);
    }
    let mut dt: DynamicTopology = doc.dynamic_topology().clone();
    if let Some(b) = step.get("dyn_topo").and_then(Value::as_bool) {
        dt.enabled = b;
    }
    if let Some(b) = step.get("enabled").and_then(Value::as_bool) {
        dt.enabled = b;
    }
    if let Some(v) = step
        .get("min_radius_voxels")
        .or_else(|| step.get("dyn_min_radius_voxels"))
        .and_then(Value::as_f64)
    {
        dt.min_radius_voxels = v as f32;
    }
    if let Some(v) = step
        .get("max_res")
        .or_else(|| step.get("dyn_max_res"))
        .and_then(Value::as_f64)
    {
        dt.max_res = v as f32;
    }
    if let Some(v) = step.get("max_steps").and_then(Value::as_u64) {
        dt.max_steps = v as u32;
    }
    doc.set_dynamic_topology(dt)?;
    Ok(true)
}

fn cmd_dyn_topo(args: DynTopoArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let mut dt = doc.dynamic_topology().clone();
    let mut changed = false;
    if args.enable {
        dt.enabled = true;
        changed = true;
    }
    if args.disable {
        dt.enabled = false;
        changed = true;
    }
    if let Some(v) = args.min_radius_voxels {
        dt.min_radius_voxels = v;
        changed = true;
    }
    if let Some(v) = args.max_res {
        dt.max_res = v;
        changed = true;
    }
    if let Some(v) = args.max_steps {
        dt.max_steps = v;
        changed = true;
    }
    if changed {
        doc.set_dynamic_topology(dt)?;
    }
    let mut refined = None;
    if args.refine {
        refined = Some(doc.refine_active_level()?);
    }
    if changed || args.refine {
        save_after(&doc, &args.path)?;
    }
    let mut v = dyn_topo_json(&doc, refined);
    v["path"] = json!(args.path.display().to_string());
    json_out(&v, args.json, || {
        println!(
            "dynamic topology: {} (min radius {} voxels, max res {}, max steps {})",
            if v["enabled"].as_bool().unwrap_or(false) {
                "on"
            } else {
                "off"
            },
            v["min_radius_voxels"],
            v["max_res"],
            v["max_steps"]
        );
        println!(
            "active level: {} at res {} voxels/unit ({} level(s))",
            v["level"], v["res"], v["level_count"]
        );
        if let Some(r) = v["refined_res"].as_f64() {
            println!("refined in place to res {r}");
        }
        if changed || args.refine {
            println!("Saved {}", args.path.display());
        }
    })
}

/// Export the protection mask of `doc` through its UV layout to `out/mask.png`.
fn run_mask_export(doc: &SculptDoc, out: &Path, res: u32) -> Result<Value, String> {
    if !(16..=4096).contains(&res) {
        return Err(format!(
            "mask map resolution must be between 16 and 4096 (got {res})"
        ));
    }
    let uv = doc
        .uv_layout()
        .ok_or_else(|| "no UV layout: run `gouge unwrap PATH` first".to_owned())?;
    let t = Instant::now();
    let mesh = gouge_mesh::extract_doc_mesh(doc, false);
    let png = gouge_mesh::export_mask_map(&doc.volume, &mesh, uv, res)?;
    std::fs::create_dir_all(out).map_err(|e| format!("cannot create {}: {e}", out.display()))?;
    let file = out.join("mask.png");
    std::fs::write(&file, &png).map_err(|e| format!("cannot write {}: {e}", file.display()))?;
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    Ok(json!({
        "file": file.display().to_string(),
        "resolution": res,
        "bytes": png.len(),
        "masked_cells": masked_cell_count(&doc.volume),
        "mask_blocks": doc.volume.stats().mask_blocks,
        "ms": ms
    }))
}

/// Import a painted mask PNG through the UV layout into the active level's mask.
fn run_mask_import(doc: &mut SculptDoc, png_path: &Path) -> Result<Value, String> {
    let uv = doc
        .uv_layout()
        .cloned()
        .ok_or_else(|| "no UV layout: run `gouge unwrap PATH` first".to_owned())?;
    let png =
        std::fs::read(png_path).map_err(|e| format!("cannot read {}: {e}", png_path.display()))?;
    let t = Instant::now();
    let mesh = gouge_mesh::extract_doc_mesh(doc, false);
    let cells = gouge_mesh::import_mask_map(&doc.volume, &mesh, &uv, &png)?;
    let stats = doc.paint_mask_cells(&cells)?;
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    Ok(json!({
        "png": png_path.display().to_string(),
        "cells": cells.len(),
        "protected_cells": stats.protected_cells,
        "mask_blocks": stats.mask_blocks,
        "ms": ms
    }))
}

fn cmd_mask_export(args: MaskExportArgs) -> Result<(), String> {
    let doc = load_doc(&args.path)?;
    let mut v = run_mask_export(&doc, &args.out, args.res)?;
    v["path"] = json!(args.path.display().to_string());
    json_out(&v, args.json, || {
        println!(
            "mask map: {} x {} px (8-bit grey), {} bytes, {} masked cells in {} mask blocks, {:.1} ms",
            v["resolution"],
            v["resolution"],
            v["bytes"],
            v["masked_cells"],
            v["mask_blocks"],
            v["ms"].as_f64().unwrap_or(0.0)
        );
        println!("Wrote {}", v["file"].as_str().unwrap_or(""));
    })
}

fn cmd_mask_import(args: MaskImportArgs) -> Result<(), String> {
    let mut doc = load_doc(&args.path)?;
    let mut v = run_mask_import(&mut doc, &args.png)?;
    v["saved_bytes"] = json!(save_after(&doc, &args.path)?);
    v["undo_depth"] = json!(doc.undo_depth());
    v["path"] = json!(args.path.display().to_string());
    json_out(&v, args.json, || {
        println!(
            "imported mask from {}: {} cells, {} protected cells in {} mask blocks, {:.1} ms",
            v["png"].as_str().unwrap_or(""),
            v["cells"],
            v["protected_cells"],
            v["mask_blocks"],
            v["ms"].as_f64().unwrap_or(0.0)
        );
        println!("Saved {}", args.path.display());
    })
}

/// Batch points: an array of [x, y, z] or the text form "x,y,z;x,y,z".
fn batch_points(value: Option<&Value>) -> Result<Vec<Vec3>, String> {
    match value {
        Some(Value::String(text)) => parse_points(text),
        Some(v) => parse_json_points(v),
        None => Err("\"points\" is required".to_owned()),
    }
}

/// Convert RGBA8 frames to RGB8 frames for the lossy WebP (VP8) encoder.
fn rgba_frames_to_rgb(frames: &[Vec<u8>]) -> Vec<Vec<u8>> {
    frames
        .iter()
        .map(|f| {
            let mut rgb = Vec::with_capacity(f.len() / 4 * 3);
            for px in f.as_chunks::<4>().0 {
                rgb.extend_from_slice(&px[..3]);
            }
            rgb
        })
        .collect()
}

/// Resolve the lossy WebP quality from `--webp-quality` and `--webp-preset` (default: Web, 75).
fn webp_quality_option(
    quality: Option<u8>,
    preset: Option<&str>,
) -> Result<(u8, Option<WebpPreset>), String> {
    let parsed = match preset {
        Some(name) => Some(webp_preset(name).ok_or_else(|| {
            format!("unknown WebP preset '{name}' (expected small, web or quality)")
        })?),
        None => None,
    };
    let q = match (quality, parsed) {
        (Some(q), _) => {
            if !(WEBP_QUALITY_MIN..=WEBP_QUALITY_MAX).contains(&q) {
                return Err(format!(
                    "WebP quality {q} is outside {}..={}",
                    WEBP_QUALITY_MIN, WEBP_QUALITY_MAX
                ));
            }
            q
        }
        (None, Some(p)) => p.quality(),
        (None, None) => WebpPreset::Web.quality(),
    };
    Ok((q, parsed))
}

fn distortion_value(r: &UvDistortionReport) -> Value {
    json!({
        "islands": r.islands.iter().map(|i| json!({
            "island": i.island,
            "triangles": i.triangles,
            "angle_mean": i.angle_mean,
            "angle_max": i.angle_max,
            "area_mean": i.area_mean,
            "area_max": i.area_max
        })).collect::<Vec<_>>(),
        "total_angle_mean": r.total_angle_mean,
        "total_angle_max": r.total_angle_max,
        "total_area_mean": r.total_area_mean,
        "total_area_max": r.total_area_max,
        "world_area": r.world_area,
        "uv_area": r.uv_area
    })
}

fn resolve_value(r: &ResolveStats) -> Value {
    json!({
        "island": r.island,
        "triangles": r.triangles,
        "angle_before": r.angle_before,
        "angle_after": r.angle_after,
        "area_before": r.area_before,
        "area_after": r.area_after,
        "total_angle_before": r.total_angle_before,
        "total_angle_after": r.total_angle_after,
        "total_area_before": r.total_area_before,
        "total_area_after": r.total_area_after,
        "uv_scale": r.uv_scale,
        "uv_rotation_deg": r.uv_rotation_deg,
        "solved": r.solved
    })
}

fn pack_cost_value(c: &PackCost) -> Value {
    json!({
        "fill_ratio": c.fill_ratio,
        "distortion": c.distortion,
        "seam_length": c.seam_length,
        "seam_ratio": c.seam_ratio,
        "total": c.total,
        "weight_fill": c.weight_fill,
        "weight_distortion": c.weight_distortion,
        "weight_seam": c.weight_seam
    })
}

fn main() {
    let cli = Cli::parse();
    if let Some(n) = cli.threads {
        if n == 0 {
            eprintln!("error: --threads must be at least 1");
            std::process::exit(2);
        }
        gouge_core::threads::set(n);
    }
    let result = match cli.command {
        Commands::New(a) => cmd_new(a),
        Commands::Open(a) => cmd_info(InfoArgs {
            path: a.path,
            json: false,
        }),
        Commands::Info(a) => cmd_info(a),
        Commands::Brush(a) => cmd_brush(a),
        Commands::Remesh(a) => cmd_remesh(a),
        Commands::Subdivide(a) => cmd_subdivide(a),
        Commands::Levels(a) => cmd_levels(a),
        Commands::SetLevel(a) => cmd_set_level(a),
        Commands::Symmetry(a) => cmd_symmetry(a),
        Commands::DeleteHigher(a) => cmd_delete_higher(a),
        Commands::DeleteLower(a) => cmd_delete_lower(a),
        Commands::Layers(a) => cmd_layers(a),
        Commands::LayerAdd(a) => cmd_layer_add(a),
        Commands::LayerSelect(a) => cmd_layer_select(a),
        Commands::LayerStrength(a) => cmd_layer_strength(a),
        Commands::LayerMute(a) => cmd_layer_mute(a),
        Commands::LayerRemove(a) => cmd_layer_remove(a),
        Commands::LayerBake(a) => cmd_layer_bake(a),
        Commands::LayerMove(a) => cmd_layer_move(a),
        Commands::Select(a) => cmd_select(a),
        Commands::Seam(a) => cmd_seam(a),
        Commands::Unwrap(a) => cmd_unwrap(a),
        Commands::Uv(a) => cmd_uv(a),
        Commands::UvMerge(a) => cmd_uv_merge(a),
        Commands::UvStitch(a) => cmd_uv_stitch(a),
        Commands::UvResolve(a) => cmd_uv_resolve(a),
        Commands::Margin(a) => cmd_margin(a),
        Commands::Cage(a) => cmd_cage(a),
        Commands::Subtools(a) => cmd_subtools(a),
        Commands::SubtoolAdd(a) => cmd_subtool_add(a),
        Commands::SubtoolSelect(a) => cmd_subtool_select(a),
        Commands::SubtoolRename(a) => cmd_subtool_rename(a),
        Commands::SubtoolMaterial(a) => cmd_subtool_material(a),
        Commands::SubtoolVisible(a) => cmd_subtool_visible(a),
        Commands::SubtoolDuplicate(a) => cmd_subtool_duplicate(a),
        Commands::SubtoolRemove(a) => cmd_subtool_remove(a),
        Commands::SubtoolMerge(a) => cmd_subtool_merge(a),
        Commands::SubtoolSplit(a) => cmd_subtool_split(a),
        Commands::GroupPaint(a) => cmd_group_paint(a),
        Commands::GroupFill(a) => cmd_group_fill(a),
        Commands::Groups(a) => cmd_groups(a),
        Commands::GroupClear(a) => cmd_group_clear(a),
        Commands::MaskGroup(a) => cmd_mask_group(a),
        Commands::MaskGrow(a) => cmd_mask_grow(a),
        Commands::MaskShrink(a) => cmd_mask_shrink(a),
        Commands::MaskBlur(a) => cmd_mask_blur(a),
        Commands::MaskAll(a) => cmd_mask_all(a),
        Commands::MaskInvert(a) => cmd_mask_invert(a),
        Commands::MaskClear(a) => cmd_mask_clear(a),
        Commands::MaskExport(a) => cmd_mask_export(a),
        Commands::MaskImport(a) => cmd_mask_import(a),
        Commands::Deform(a) => cmd_deform(a),
        Commands::ExtractShell(a) => cmd_extract_shell(a),
        Commands::ThicknessCheck(a) => cmd_thickness_check(a),
        Commands::Curve(a) => cmd_curve(a),
        Commands::DynTopo(a) => cmd_dyn_topo(a),
        Commands::Paint(a) => cmd_paint(a),
        Commands::PaintFill(a) => cmd_paint_fill(a),
        Commands::PaintClear(a) => cmd_paint_clear(a),
        Commands::PickColor(a) => cmd_pick_color(a),
        Commands::MaskCavity(a) => cmd_mask_cavity(a),
        Commands::InsertMesh(a) => cmd_insert_mesh(a),
        Commands::Blockout(a) => cmd_blockout(a),
        Commands::Retopo(a) => cmd_retopo(a),
        Commands::Import(a) => cmd_import(a),
        Commands::Export(a) => cmd_export(a),
        Commands::Render(a) => cmd_render(a),
        Commands::Turntable(a) => cmd_turntable(a),
        Commands::Bake(a) => cmd_bake(a),
        Commands::Batch(a) => cmd_batch(a),
        Commands::Mcp => {
            let code = gouge_mcp::Server::new().run_stdio();
            std::process::exit(code);
        }
    };
    if let Err(err) = result {
        eprintln!("error: {err}");
        std::process::exit(1);
    }
    let _ = SHAPE_NAMES;
}
