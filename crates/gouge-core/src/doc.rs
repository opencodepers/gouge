//! Sculpt document: volume plus symmetry, brush strokes, undo/redo history and remesh.
//!
//! History is local to keep large sculpts light:
//! - A stroke entry stores only the first-touch state of the SDF blocks and mask blocks the
//!   stroke changed, plus its dab list. Redo replays the dab list from that state, which is
//!   deterministic and bit-identical to the original application.
//! - A remesh entry stores only the volume before the remesh and the target settings. Redo
//!   resamples that volume again, which is deterministic.

use crate::brush::{
    apply_dab, surface_normal, BrushKind, BrushParams, ClipMode, Dab, EditCtx, Falloff,
    FalloffCurve, Symmetry,
};
use crate::curve::SplineCurve;
use crate::deform::{
    deformers_are_identity, inverse_deform_point, DeformAxis, DeformFrame, Deformer, DeformerKind,
};
use crate::remesh::{
    carry_attributes, fill_small_holes, propagate_delta, propagate_delta_changed,
    resample_volume_opts,
};
use crate::select::{Lasso, SeamInfo, SelectMode, SelectStats, SelectionInfo};
use crate::threads;
use crate::uv::UvLayout;
use crate::volume::{li, BCoord, Block, BlockSnapshot, Volume, BAND, BLOCK, BLOCK_POINTS};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

/// Millimetres per world unit. One world unit is 100 mm (10 cm), so a starter sphere with
/// radius 0.5 units has a 50 mm radius.
pub const MM_PER_UNIT: f32 = 100.0;

/// Resolution in voxels per world unit for a voxel size in millimetres.
pub fn res_for_voxel_mm(mm: f32) -> f32 {
    MM_PER_UNIT / mm
}

/// Voxel size in millimetres for a resolution in voxels per world unit.
pub fn voxel_mm_for_res(res: f32) -> f32 {
    MM_PER_UNIT / res
}

/// A stroke path in a stroke specification file.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StrokePath {
    /// World-space points along the stroke. Points near the surface snap to it.
    pub points: Vec<[f32; 3]>,
    #[serde(default)]
    pub brush: Option<String>,
    #[serde(default)]
    pub radius: Option<f32>,
    #[serde(default)]
    pub strength: Option<f32>,
}

/// JSON stroke specification (see docs/CLI.md).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct StrokeSpec {
    pub brush: String,
    pub radius: f32,
    pub strength: f32,
    pub falloff: String,
    pub spacing: f32,
    /// Overrides the document symmetry for this spec when set.
    pub symmetry_x: Option<bool>,
    /// Overrides the document Y mirror for this spec when set.
    #[serde(default)]
    pub symmetry_y: Option<bool>,
    /// Overrides the document Z mirror for this spec when set.
    #[serde(default)]
    pub symmetry_z: Option<bool>,
    /// Overrides the document radial count around the Y axis for this spec when set.
    #[serde(default)]
    pub radial: Option<u32>,
    /// Lazy mouse radius in world units for this spec (0 = off).
    #[serde(default)]
    pub lazy: Option<f32>,
    /// Control points `[x, y]` for a custom falloff curve (2 to 16 points, x from 0 to 1).
    /// Required when `falloff` is `"curve"`; ignored by the named presets.
    #[serde(default)]
    pub falloff_curve: Vec<[f32; 2]>,
    /// Clip-curve mode: `"plane"` (whole-solid half-space cut, default) or `"stroke"` (dabs
    /// along the path). Ignored by every other brush.
    #[serde(default)]
    pub clip_mode: Option<String>,
    pub strokes: Vec<StrokePath>,
}

impl Default for StrokeSpec {
    fn default() -> Self {
        Self {
            brush: "draw".to_owned(),
            radius: 0.1,
            strength: 0.5,
            falloff: "smooth".to_owned(),
            spacing: 0.25,
            symmetry_x: None,
            symmetry_y: None,
            symmetry_z: None,
            radial: None,
            lazy: None,
            falloff_curve: Vec::new(),
            clip_mode: None,
            strokes: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct StrokeStats {
    pub brush: String,
    pub dabs: usize,
    pub blocks_changed: usize,
    pub triangles_before: Option<usize>,
    pub triangles_after: Option<usize>,
    /// Number of dynamic topology refinement steps done for this stroke (0 = none).
    #[serde(default)]
    pub dyn_topo_steps: u32,
    /// Active resolution after dynamic topology refinement, when `dyn_topo_steps` > 0.
    #[serde(default)]
    pub dyn_topo_res: Option<f32>,
}

/// Dynamic topology settings: automatic in-place refinement of the active level when a brush
/// is finer than the voxel grid. Layers of the active level are kept (resampled).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DynamicTopology {
    /// Off by default. When on, a stroke whose radius covers fewer than `min_radius_voxels`
    /// voxels refines the active level in place before the first dab.
    pub enabled: bool,
    /// Required voxels across the brush radius (1.5 to 32, default 4).
    pub min_radius_voxels: f32,
    /// Highest resolution a stroke may refine to, in voxels per world unit (default 1024).
    pub max_res: f32,
    /// Largest number of refinement steps (each doubles the resolution) per stroke (1 to 4).
    pub max_steps: u32,
}

impl Default for DynamicTopology {
    fn default() -> Self {
        Self {
            enabled: false,
            min_radius_voxels: 4.0,
            max_res: 1024.0,
            max_steps: 3,
        }
    }
}

impl DynamicTopology {
    /// Check the ranges of every field.
    pub fn validate(&self) -> Result<(), String> {
        if !(self.min_radius_voxels.is_finite() && (1.5..=32.0).contains(&self.min_radius_voxels)) {
            return Err("min_radius_voxels must be between 1.5 and 32".to_owned());
        }
        if !(self.max_res.is_finite() && (16.0..=MAX_LEVEL_RES).contains(&self.max_res)) {
            return Err(format!("max_res must be between 16 and {MAX_LEVEL_RES}"));
        }
        if !(1..=4).contains(&self.max_steps) {
            return Err("max_steps must be between 1 and 4".to_owned());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct RemeshStats {
    pub old_res: f32,
    pub new_res: f32,
    pub old_active_blocks: usize,
    pub new_active_blocks: usize,
    pub memory_bytes: usize,
    /// Voxel size after the remesh, in millimetres (1 world unit = 100 mm).
    pub voxel_size_mm: f32,
    /// Number of field smoothing passes applied after resampling.
    pub smooth_passes: u32,
    /// True when the new grid origin was snapped to a world-aligned voxel grid.
    pub snapped_grid: bool,
    /// True when detail projection onto the old surface was applied.
    pub projected: bool,
    /// Number of enclosed holes filled.
    pub holes_filled: usize,
    /// Number of blocks filled by hole filling.
    pub hole_blocks_filled: usize,
    /// Number of higher multires levels removed by this remesh (always 0 since v1.0.0;
    /// higher levels are kept and receive the change of the active level).
    pub removed_higher_levels: usize,
    /// Number of higher multires levels kept by this remesh.
    pub higher_levels_kept: usize,
    /// Mask blocks carried to the remeshed level.
    pub masks_kept: usize,
    /// Polygroup blocks carried to the remeshed level.
    pub groups_kept: usize,
    /// Colour blocks carried to the remeshed level.
    pub colors_kept: usize,
}

/// Default block limit for `RemeshOptions::fill_holes` when `hole_limit_blocks` is 0.
pub const DEFAULT_HOLE_LIMIT_BLOCKS: usize = 64;

/// Remesh settings. Pass `res` (voxels per world unit) or `voxel_size_mm`, plus optional
/// smoothing passes and the v0.3.0 polish options.
#[derive(Clone, Debug, Default)]
pub struct RemeshOptions {
    pub res: Option<f32>,
    pub voxel_size_mm: Option<f32>,
    pub smooth: u32,
    /// Snap the new grid origin to a whole new voxel (moves the shape by at most half a new
    /// voxel).
    pub snap_grid: bool,
    /// Project new samples onto the old surface with a few Newton steps before converting to
    /// the new voxel size (reduces corner rounding at the cost of extra field samples).
    pub project: bool,
    /// Fill enclosed holes of at most `hole_limit_blocks` blocks and mark them solid.
    pub fill_holes: bool,
    /// Largest hole (in blocks) that `fill_holes` fills. 0 means the default (64).
    pub hole_limit_blocks: usize,
}

impl RemeshOptions {
    pub fn with_res(res: f32) -> Self {
        Self {
            res: Some(res),
            ..Self::default()
        }
    }

    /// Effective hole limit in blocks.
    pub fn hole_limit(&self) -> usize {
        if self.hole_limit_blocks == 0 {
            DEFAULT_HOLE_LIMIT_BLOCKS
        } else {
            self.hole_limit_blocks
        }
    }

    /// Resolve the target resolution from the options.
    pub fn target_res(&self) -> Result<f32, String> {
        match (self.res, self.voxel_size_mm) {
            (Some(r), None) => Ok(r),
            (None, Some(mm)) => {
                if !(mm.is_finite() && mm > 0.0) {
                    return Err("voxel size in mm must be a positive number".to_owned());
                }
                Ok(res_for_voxel_mm(mm))
            }
            (Some(r), Some(mm)) => {
                let from_mm = res_for_voxel_mm(mm);
                if (from_mm - r).abs() > 0.5 {
                    Err(format!(
                        "res {r} voxels/unit and voxel size {mm} mm disagree ({from_mm:.1} voxels/unit); pass only one"
                    ))
                } else {
                    Ok(r)
                }
            }
            (None, None) => Err("pass a resolution or a voxel size in mm".to_owned()),
        }
    }
}

/// One subtool: its own multires stack, visibility and material. The active subtool's levels
/// live in `SculptDoc::levels`; `SubTool::levels` mirrors them and is refreshed by
/// `stash_active`.
/// One morph layer (morph target) on one multires level of a subtool. Deltas are sparse
/// field offsets in voxel units on that level's grid; the visible field is the stored level
/// plus `strength * delta` summed over every unmuted layer of the level.
#[derive(Clone, Debug)]
pub struct Layer {
    pub name: String,
    pub level: usize,
    pub strength: f32,
    pub muted: bool,
    pub deltas: BTreeMap<BCoord, [f32; BLOCK_POINTS]>,
}

impl Layer {
    /// Effective multiplier of this layer's deltas (0 when muted).
    pub fn effective(&self) -> f32 {
        if self.muted {
            0.0
        } else {
            self.strength
        }
    }

    fn memory_bytes(&self) -> usize {
        self.deltas.len() * BLOCK_POINTS * 4 + self.name.len() + 64
    }
}

/// Summary of one layer for JSON outputs.
#[derive(Clone, Debug, Serialize)]
pub struct LayerInfo {
    pub index: usize,
    pub name: String,
    pub level: usize,
    pub strength: f32,
    pub muted: bool,
    pub blocks: usize,
    /// True for the selected (active) layer of the active subtool.
    pub selected: bool,
    /// True when sculpt strokes on the active level are recorded into this layer.
    pub recording: bool,
    /// True when the layer belongs to the active multires level.
    pub on_active_level: bool,
}

/// Summary of the layer stack of the active subtool.
#[derive(Clone, Debug, Serialize)]
pub struct LayersInfo {
    pub active_layer: Option<usize>,
    pub active_level: usize,
    pub layers: Vec<LayerInfo>,
}

#[derive(Clone)]
pub struct SubTool {
    pub name: String,
    pub levels: Vec<Volume>,
    pub active_level: usize,
    pub visible: bool,
    pub material: String,
    /// Morph layers of this subtool; each layer stores offsets for one level index.
    pub layers: Vec<Layer>,
    /// Selected layer index (the layer that receives recorded strokes on its level).
    pub active_layer: Option<usize>,
    /// UV sets of this subtool's active-level mesh, saved in the project (format v7 as one
    /// `uv` field; v1.7.0 stores several sets and the active index).
    pub uv_sets: Vec<UvLayout>,
    /// Index of the UV set that exports and baking use by default.
    pub active_uv_set: usize,
    /// Manually painted seam edges as world-space segments (format v10).
    pub seams: Vec<[[f32; 3]; 2]>,
    /// Surface curves of this subtool (saved since format v8).
    pub curves: Vec<SplineCurve>,
    /// Non-destructive deformers of this subtool (saved in format v9).
    pub deformers: Vec<Deformer>,
    /// For each level with layers: the base field with every layer contribution removed.
    /// Evaluated level = `clamp(base + sum(effective * delta))`, so strength, mute, add,
    /// remove and bake re-evaluate from the exact base and never accumulate clamp errors.
    pub layer_bases: BTreeMap<usize, Volume>,
    /// Edited cage mesh positions of the active-level mesh (format v12), one per low mesh
    /// vertex in mesh vertex order. Empty means the automatic offset shell is used.
    pub cage: Vec<[f32; 3]>,
    /// Painted per-vertex bake margins of the active-level mesh (format v12), one value per
    /// low mesh vertex; `NaN` means unpainted and uses the fallback margin.
    pub bake_margins: Vec<f32>,
}

/// Summary of the edited cage mesh of a subtool.
#[derive(Clone, Debug, Serialize)]
pub struct CageInfo {
    /// True when an edited cage mesh is stored (false = automatic offset shell).
    pub enabled: bool,
    /// Stored cage vertices (0 when the automatic shell is used).
    pub vertices: usize,
}

/// Summary of the painted per-vertex bake margins of a subtool.
#[derive(Clone, Debug, Serialize)]
pub struct BakeMarginInfo {
    /// Number of margin slots (mesh vertex count of the last paint).
    pub vertices: usize,
    /// Vertices with a painted margin.
    pub painted: usize,
    /// Vertices without paint (they use the fallback margin).
    pub unpainted: usize,
    /// Fallback margin passed to this summary.
    pub fallback: f32,
    /// Smallest painted margin (0 when none are painted).
    pub min: f32,
    /// Largest painted margin (0 when none are painted).
    pub max: f32,
    /// Mean painted margin (0 when none are painted).
    pub mean: f32,
}

/// Result of one margin paint or erase stroke (or a clear).
#[derive(Clone, Debug, Serialize)]
pub struct BakeMarginPaint {
    /// `paint`, `erase` or `clear`.
    pub action: String,
    /// Mesh vertices inside the brush.
    pub touched: usize,
    /// Vertices with a painted margin after the stroke.
    pub painted: usize,
    /// Vertices whose paint was removed by this stroke.
    pub erased: usize,
    /// Total margin slots (mesh vertex count).
    pub vertices: usize,
}

/// Summary of one subtool.
#[derive(Clone, Debug, Serialize)]
pub struct SubToolInfo {
    pub index: usize,
    pub name: String,
    pub res: f32,
    pub active_level: usize,
    pub level_count: usize,
    pub visible: bool,
    pub material: String,
    pub active_blocks: usize,
    pub memory_bytes: usize,
    pub active: bool,
}

/// Summary of the subtool list.
#[derive(Clone, Debug, Serialize)]
pub struct SubtoolsInfo {
    pub active: usize,
    pub count: usize,
    pub subtools: Vec<SubToolInfo>,
}

/// Result of adding, switching or merging subtools.
#[derive(Clone, Debug, Serialize)]
pub struct MergeStats {
    pub source: String,
    pub target: String,
    pub target_res: f32,
    pub source_resampled: bool,
    pub merged_active_blocks: usize,
    pub memory_bytes: usize,
    pub removed_subtool: bool,
}

/// Summary of one polygroup on the active level.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct GroupInfo {
    pub group: u8,
    pub cells: usize,
    pub blocks: usize,
}

/// Result of a polygroup operation.
#[derive(Clone, Debug, Serialize)]
pub struct GroupStats {
    pub group: u8,
    pub cells: usize,
    pub blocks_changed: usize,
}

/// Result of baking a subtool's deformers into its active level.
#[derive(Clone, Debug, Serialize)]
pub struct DeformerBakeStats {
    pub deformers_baked: usize,
    pub active_blocks: usize,
    pub memory_bytes: usize,
    /// Number of multires levels (active level and higher) resampled into the deformed
    /// shape (0 when the deformers were the identity and nothing changed).
    pub levels_baked: usize,
    /// Number of higher multires levels kept (never dropped by the bake).
    pub higher_levels_kept: usize,
    /// Number of sculpt layers (active level and higher) carried through the bake.
    pub layers_resampled: usize,
}

/// Result of a seam paint or clear operation.
#[derive(Clone, Debug, Serialize)]
pub struct SeamStats {
    pub action: String,
    /// Seam segments on the active subtool after the operation.
    pub segments: usize,
    /// Seam segments added by this operation.
    pub added: usize,
    pub total_length: f32,
}

/// Summary of one UV set of the active subtool.
#[derive(Clone, Debug, Serialize)]
pub struct UvSetInfo {
    pub index: usize,
    pub active: bool,
    pub islands: usize,
    pub vertices: usize,
    pub triangles: usize,
    pub coverage: f32,
    pub angle_distortion: f32,
    pub texel_density: f32,
    /// UDIM tiles that hold at least one island (labels such as `1001`).
    pub tiles: Vec<u32>,
    /// Active tile index of the set (`0` = UDIM 1001).
    pub active_tile: u32,
}

/// Summary of the UV sets of the active subtool.
#[derive(Clone, Debug, Serialize)]
pub struct UvSetsInfo {
    pub active: usize,
    pub count: usize,
    pub sets: Vec<UvSetInfo>,
}

/// Result of a mask operation.
#[derive(Clone, Debug, Serialize)]
pub struct MaskStats {
    pub action: String,
    pub protected_cells: usize,
    pub mask_blocks: usize,
}

/// Level-stack operation recorded in history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LevelAction {
    Subdivide,
    DeleteHigher,
    DeleteLower,
    /// Dynamic topology: active level refined in place to twice its resolution.
    Refine,
}

#[derive(Clone)]
#[allow(clippy::large_enum_variant)]
enum Entry {
    /// One stroke on `level`. `higher_before` holds the before-state of higher-level blocks
    /// changed by propagation of the low-frequency delta.
    Blocks {
        label: String,
        subtool: usize,
        level: usize,
        before: BlockSnapshot,
        dabs: Vec<Dab>,
        higher_before: Vec<(usize, BlockSnapshot)>,
    },
    /// Remesh of `level`; `before_levels` holds `levels[level..]` before the remesh (higher
    /// levels are removed by a remesh).
    Remesh {
        label: String,
        subtool: usize,
        level: usize,
        before_levels: Vec<Volume>,
        before_layers: Vec<Layer>,
        before_active_layer: Option<usize>,
        opts: RemeshOptions,
    },
    /// Stack change: subdivide or delete higher levels. `before_levels` holds the whole stack.
    Levels {
        label: String,
        subtool: usize,
        before_levels: Vec<Volume>,
        before_active: usize,
        before_layers: Vec<Layer>,
        before_active_layer: Option<usize>,
        action: LevelAction,
        memory: usize,
    },
    /// Layer stack or layer effect changed on `level`: add, select, strength, mute, remove,
    /// bake or a stroke recorded into a layer. Holds the layer lists and the evaluated level.
    Layers {
        label: String,
        subtool: usize,
        level: usize,
        before_layers: Vec<Layer>,
        before_active_layer: Option<usize>,
        before_volume: Volume,
        after_layers: Vec<Layer>,
        after_active_layer: Option<usize>,
        after_volume: Volume,
    },
    /// Masks, polygroup blocks or a clipped field changed on `level`; before/after hold only
    /// the changed blocks. `higher` holds higher-level block snapshots for propagated deltas.
    Snapshots {
        label: String,
        subtool: usize,
        level: usize,
        before: BlockSnapshot,
        after: BlockSnapshot,
        higher: Vec<(usize, BlockSnapshot, BlockSnapshot)>,
    },
    /// Deformer list of a subtool changed (add, set, remove, clear).
    Deformers {
        label: String,
        subtool: usize,
        before: Vec<Deformer>,
        after: Vec<Deformer>,
    },
    /// UV sets of a subtool changed (unwrap, add, remove, clear or active-set unlock).
    Uv {
        label: String,
        subtool: usize,
        before: Vec<UvLayout>,
        before_active: usize,
        after: Vec<UvLayout>,
        after_active: usize,
    },
    /// Painted seam list of a subtool changed.
    Seams {
        label: String,
        subtool: usize,
        before: Vec<[[f32; 3]; 2]>,
        after: Vec<[[f32; 3]; 2]>,
    },
    /// Curves of a subtool changed (add, edit or remove).
    Curves {
        label: String,
        subtool: usize,
        before: Vec<SplineCurve>,
        after: Vec<SplineCurve>,
    },
    /// Edited cage mesh of a subtool changed (v1.9.0).
    Cage {
        label: String,
        subtool: usize,
        before: Vec<[f32; 3]>,
        after: Vec<[f32; 3]>,
    },
    /// Painted per-vertex bake margins of a subtool changed (v1.9.0).
    BakeMargins {
        label: String,
        subtool: usize,
        before: Vec<f32>,
        after: Vec<f32>,
    },
    /// Subtool list changed: add, duplicate, remove, split, merge or geometry replace.
    Subtools {
        label: String,
        before: Vec<SubTool>,
        before_active: usize,
        after: Vec<SubTool>,
        after_active: usize,
        memory: usize,
    },
}

impl Entry {
    fn label(&self) -> &str {
        match self {
            Entry::Blocks { label, .. } => label,
            Entry::Remesh { label, .. } => label,
            Entry::Levels { label, .. } => label,
            Entry::Snapshots { label, .. } => label,
            Entry::Subtools { label, .. } => label,
            Entry::Layers { label, .. } => label,
            Entry::Uv { label, .. } => label,
            Entry::Seams { label, .. } => label,
            Entry::Curves { label, .. } => label,
            Entry::Deformers { label, .. } => label,
            Entry::Cage { label, .. } => label,
            Entry::BakeMargins { label, .. } => label,
        }
    }

    fn memory_bytes(&self) -> usize {
        match self {
            Entry::Blocks {
                before,
                dabs,
                higher_before,
                ..
            } => {
                before.memory_bytes()
                    + dabs.len() * std::mem::size_of::<Dab>()
                    + higher_before
                        .iter()
                        .map(|(_, s)| s.memory_bytes())
                        .sum::<usize>()
            }
            Entry::Remesh {
                level,
                before_levels,
                ..
            } => before_levels
                .iter()
                .skip(*level)
                .map(|v| v.stats().memory_bytes)
                .sum(),
            Entry::Levels { memory, .. } => *memory,
            Entry::Snapshots {
                before,
                after,
                higher,
                ..
            } => {
                before.memory_bytes()
                    + after.memory_bytes()
                    + higher
                        .iter()
                        .map(|(_, b, a)| b.memory_bytes() + a.memory_bytes())
                        .sum::<usize>()
            }
            Entry::Deformers { before, after, .. } => {
                (before.len() + after.len()) * std::mem::size_of::<Deformer>()
            }
            Entry::Subtools { memory, .. } => *memory,
            Entry::Uv { before, after, .. } => {
                let size = |u: &[UvLayout]| {
                    u.iter()
                        .map(|l| {
                            l.uvs.len() * std::mem::size_of::<[f32; 2]>()
                                + l.islands.len() * std::mem::size_of::<crate::uv::UvIsland>()
                        })
                        .sum::<usize>()
                };
                size(before) + size(after)
            }
            Entry::Seams { before, after, .. } => {
                (before.len() + after.len()) * std::mem::size_of::<[[f32; 3]; 2]>()
            }
            Entry::Layers {
                before_layers,
                before_volume,
                after_layers,
                after_volume,
                ..
            } => {
                before_layers.iter().map(Layer::memory_bytes).sum::<usize>()
                    + after_layers.iter().map(Layer::memory_bytes).sum::<usize>()
                    + before_volume.stats().memory_bytes
                    + after_volume.stats().memory_bytes
            }
            Entry::Curves { before, after, .. } => {
                (before.len() + after.len()) * (std::mem::size_of::<SplineCurve>() + 64)
            }
            Entry::Cage { before, after, .. } => {
                (before.len() + after.len()) * std::mem::size_of::<[f32; 3]>()
            }
            Entry::BakeMargins { before, after, .. } => {
                (before.len() + after.len()) * std::mem::size_of::<f32>()
            }
        }
    }
}

/// Maximum number of multires levels (base plus 5 subdivisions).
pub const MAX_LEVELS: usize = 6;
/// Highest resolution a multires level may reach, in voxels per world unit.
pub const MAX_LEVEL_RES: f32 = 8192.0;

/// Summary of one multires level.
#[derive(Clone, Debug, Serialize)]
pub struct LevelInfo {
    pub level: usize,
    pub res: f32,
    pub voxel_size_mm: f32,
    pub active_blocks: usize,
    pub solid_blocks: usize,
    pub memory_bytes: usize,
    pub active: bool,
}

/// Summary of the multires level stack.
#[derive(Clone, Debug, Serialize)]
pub struct LevelsInfo {
    pub active_level: usize,
    pub count: usize,
    pub max_levels: usize,
    pub levels: Vec<LevelInfo>,
}

/// Result of a subdivide operation.
#[derive(Clone, Debug, Serialize)]
pub struct SubdivideStats {
    pub from_level: usize,
    pub new_level: usize,
    pub from_res: f32,
    pub new_res: f32,
    pub active_blocks: usize,
    pub memory_bytes: usize,
}

/// Maximum number of history entries kept.
pub const MAX_HISTORY_ENTRIES: usize = 64;
/// Default history memory budget in bytes. Oldest entries are dropped beyond this.
pub const HISTORY_BUDGET_BYTES: usize = 1 << 30;
/// Smallest history budget that can be set, in bytes.
pub const MIN_HISTORY_BUDGET_BYTES: usize = 64 * 1024;

/// Live state of one stroke being dragged out in the editor. Dabs are generated against the
/// volume as it was when the stroke began. During the drag only the step-spaced dabs are applied
/// (the tip dab is held back until `finish_stroke`), so every step applies only new dabs and the
/// committed stroke gives the same field and dab list as one `apply_stroke` call with the same
/// points.
pub struct StrokeSession {
    label: String,
    level: usize,
    params: BrushParams,
    base: Volume,
    dabs: Vec<Dab>,
    applied: usize,
    before_blocks: BTreeMap<BCoord, Block>,
    before_masks: BTreeMap<BCoord, Option<Box<[u8; BLOCK_POINTS]>>>,
    refine_steps: u32,
}

impl StrokeSession {
    /// Total number of dabs for the current point list.
    pub fn dab_count(&self) -> usize {
        self.dabs.len()
    }

    /// Number of dabs already applied to the document.
    pub fn applied_dabs(&self) -> usize {
        self.applied
    }

    /// Blocks and mask blocks touched so far.
    pub fn touched_blocks(&self) -> usize {
        self.before_blocks.len().max(self.before_masks.len())
    }
}

/// A sculpt document: the sparse volume, symmetry setting, and undo/redo stacks.
#[derive(Clone)]
pub struct SculptDoc {
    pub name: String,
    /// Always equals `levels[active_level]`; kept as a direct field for existing callers.
    pub volume: Volume,
    pub symmetry_x: bool,
    /// Mirror strokes across the Y = 0 plane.
    pub symmetry_y: bool,
    /// Mirror strokes across the Z = 0 plane.
    pub symmetry_z: bool,
    /// Radial symmetry copies around the Y axis (1 = off, 2 to 32).
    pub radial: u32,
    /// Dynamic topology settings (automatic in-place refinement during strokes).
    dyn_topo: DynamicTopology,
    /// Multires stack: `levels[0]` is the base field, each next level doubles the resolution.
    levels: Vec<Volume>,
    active_level: usize,
    /// All subtools. `subtools[active_subtool]` mirrors the active levels and metadata.
    subtools: Vec<SubTool>,
    active_subtool: usize,
    undo_stack: Vec<Entry>,
    redo_stack: Vec<Entry>,
    total_steps: u64,
    history_budget: usize,
}

impl SculptDoc {
    pub fn new(name: impl Into<String>, volume: Volume) -> Self {
        Self {
            name: name.into(),
            volume: volume.clone(),
            symmetry_x: false,
            symmetry_y: false,
            symmetry_z: false,
            radial: 1,
            dyn_topo: DynamicTopology::default(),
            subtools: vec![SubTool {
                name: "base".to_owned(),
                levels: Vec::new(),
                active_level: 0,
                visible: true,
                material: "clay".to_owned(),
                layers: Vec::new(),
                active_layer: None,
                uv_sets: Vec::new(),
                active_uv_set: 0,
                seams: Vec::new(),
                curves: Vec::new(),
                deformers: Vec::new(),
                layer_bases: BTreeMap::new(),
                cage: Vec::new(),
                bake_margins: Vec::new(),
            }],
            levels: vec![volume.clone()],
            active_level: 0,
            active_subtool: 0,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            total_steps: 0,
            history_budget: HISTORY_BUDGET_BYTES,
        }
    }

    /// Build a document from a saved level stack (used by the file reader).
    pub fn from_levels(
        name: impl Into<String>,
        levels: Vec<Volume>,
        active_level: usize,
    ) -> Result<Self, String> {
        if levels.is_empty() {
            return Err("document has no levels".to_owned());
        }
        let active_level = active_level.min(levels.len() - 1);
        let volume = levels[active_level].clone();
        let doc_name = name.into();
        Ok(Self {
            name: doc_name.clone(),
            volume,
            symmetry_x: false,
            symmetry_y: false,
            symmetry_z: false,
            radial: 1,
            dyn_topo: DynamicTopology::default(),
            subtools: vec![SubTool {
                name: doc_name,
                levels: Vec::new(),
                active_level,
                visible: true,
                material: "clay".to_owned(),
                layers: Vec::new(),
                active_layer: None,
                uv_sets: Vec::new(),
                active_uv_set: 0,
                seams: Vec::new(),
                curves: Vec::new(),
                deformers: Vec::new(),
                layer_bases: BTreeMap::new(),
                cage: Vec::new(),
                bake_margins: Vec::new(),
            }],
            levels,
            active_level,
            active_subtool: 0,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            total_steps: 0,
            history_budget: HISTORY_BUDGET_BYTES,
        })
    }

    /// Build a document from several saved subtools (used by the file reader and split).
    pub fn from_subtools(
        name: impl Into<String>,
        mut subtools: Vec<SubTool>,
        active_subtool: usize,
    ) -> Result<Self, String> {
        if subtools.is_empty() {
            return Err("document has no subtools".to_owned());
        }
        let active = active_subtool.min(subtools.len() - 1);
        for st in &mut subtools {
            if st.levels.is_empty() {
                return Err("subtool has no levels".to_owned());
            }
            st.active_level = st.active_level.min(st.levels.len() - 1);
            let mut map = vec![None; st.layers.len()];
            let mut kept = Vec::new();
            for (i, layer) in st.layers.drain(..).enumerate() {
                if layer.level < st.levels.len() {
                    map[i] = Some(kept.len());
                    kept.push(layer);
                }
            }
            st.layers = kept;
            st.active_layer = st.active_layer.and_then(|a| map.get(a).copied().flatten());
            // Layer bases: keep existing ones for levels with layers, rebuild missing ones
            // from the evaluated level (files store the evaluated field, not the bases).
            let mut bases = std::mem::take(&mut st.layer_bases);
            st.layer_bases.clear();
            for lvl in 0..st.levels.len() {
                if !st.layers.iter().any(|ly| ly.level == lvl) {
                    continue;
                }
                if let Some(b) = bases.remove(&lvl) {
                    st.layer_bases.insert(lvl, b);
                    continue;
                }
                let mut base = st.levels[lvl].clone();
                for l in st.layers.iter().filter(|l| l.level == lvl) {
                    let eff = l.effective();
                    if eff == 0.0 {
                        continue;
                    }
                    for (b, d) in &l.deltas {
                        let mut arr = base.block_values_at(*b);
                        for i in 0..BLOCK_POINTS {
                            if d[i] != 0.0 {
                                arr[i] = (arr[i] - d[i] * eff).clamp(-BAND, BAND);
                            }
                        }
                        base.put_block(*b, arr);
                    }
                }
                st.layer_bases.insert(lvl, base);
            }
        }
        let levels = subtools[active].levels.clone();
        let active_level = subtools[active].active_level;
        let volume = levels[active_level].clone();
        Ok(Self {
            name: name.into(),
            volume,
            symmetry_x: false,
            symmetry_y: false,
            symmetry_z: false,
            radial: 1,
            dyn_topo: DynamicTopology::default(),
            levels,
            active_level,
            subtools,
            active_subtool: active,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            total_steps: 0,
            history_budget: HISTORY_BUDGET_BYTES,
        })
    }

    /// Radial symmetry count clamped to the supported range (1 to 32).
    pub fn radial_count(&self) -> u32 {
        self.radial.clamp(1, 32)
    }

    /// Symmetry settings of the document.
    pub fn symmetry(&self) -> Symmetry {
        Symmetry {
            x: self.symmetry_x,
            y: self.symmetry_y,
            z: self.symmetry_z,
            radial: self.radial_count(),
        }
    }

    /// Replace the document symmetry settings (radial is clamped to 1..=32).
    pub fn set_symmetry(&mut self, sym: Symmetry) {
        self.symmetry_x = sym.x;
        self.symmetry_y = sym.y;
        self.symmetry_z = sym.z;
        self.radial = sym.radial_count();
    }

    /// Replace the active level's volume and refresh the mirror copy (used by paint.rs).
    pub(crate) fn replace_active_volume(&mut self, vol: Volume) {
        let l = self.active_level;
        self.levels[l] = vol;
        self.sync_active();
        if self.subtools[self.active_subtool]
            .layers
            .iter()
            .any(|ly| ly.level == l)
        {
            self.refresh_layer_base(l);
        }
    }

    /// Push one undoable snapshot step on the active level (used by paint.rs).
    pub(crate) fn push_snapshots(
        &mut self,
        label: &str,
        before: BlockSnapshot,
        after: BlockSnapshot,
    ) {
        let lvl = self.active_level;
        self.push_entry(Entry::Snapshots {
            label: label.to_owned(),
            subtool: self.active_subtool,
            level: lvl,
            before,
            after,
            higher: Vec::new(),
        });
        self.total_steps += 1;
    }

    /// Copy the active levels into the active subtool slot so the subtool list is current.
    fn stash_active(&mut self) {
        let i = self.active_subtool;
        self.subtools[i].levels = self.levels.clone();
        self.subtools[i].active_level = self.active_level;
    }

    /// Make subtool `i` active, loading its levels. The caller must have stashed the current one.
    fn load_active(&mut self, i: usize) {
        self.active_subtool = i;
        self.levels = self.subtools[i].levels.clone();
        self.active_level = self.subtools[i].active_level.min(self.levels.len() - 1);
        self.sync_active();
    }

    /// Restore every subtool from a saved state (undo/redo of subtool operations).
    fn apply_state(&mut self, subtools: &[SubTool], active: usize) {
        self.subtools = subtools.to_vec();
        let active = active.min(self.subtools.len() - 1);
        self.load_active(active);
    }

    /// Snapshot of subtool `i` with the live active levels substituted for the active subtool.
    pub fn subtool_snapshot(&self, i: usize) -> Option<SubTool> {
        let mut st = self.subtools.get(i)?.clone();
        if i == self.active_subtool {
            st.levels = self.levels.clone();
            st.active_level = self.active_level;
        }
        Some(st)
    }

    /// Snapshot of all subtools with the active one stashed.
    fn snapshot_subtools(&mut self) -> (Vec<SubTool>, usize) {
        self.stash_active();
        (self.subtools.clone(), self.active_subtool)
    }

    fn change_subtools(
        &mut self,
        label: &str,
        before: Vec<SubTool>,
        before_active: usize,
        memory: usize,
    ) {
        let (after, after_active) = self.snapshot_subtools();
        self.push_entry(Entry::Subtools {
            label: label.to_owned(),
            before,
            before_active,
            after,
            after_active,
            memory,
        });
        self.total_steps += 1;
    }

    /// Number of multires levels.
    pub fn level_count(&self) -> usize {
        self.levels.len()
    }

    /// Index of the active multires level (0 = base).
    pub fn active_level(&self) -> usize {
        self.active_level
    }

    /// The multires level stack, base level first.
    pub fn levels(&self) -> &[Volume] {
        &self.levels
    }

    /// Resolution of each multires level, in voxels per world unit.
    pub fn level_resolutions(&self) -> Vec<f32> {
        self.levels.iter().map(|v| v.res).collect()
    }

    /// Summary of the level stack.
    pub fn levels_info(&self) -> LevelsInfo {
        let levels = self
            .levels
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let st = v.stats();
                LevelInfo {
                    level: i,
                    res: v.res,
                    voxel_size_mm: voxel_mm_for_res(v.res),
                    active_blocks: st.active_blocks,
                    solid_blocks: st.solid_blocks,
                    memory_bytes: st.memory_bytes,
                    active: i == self.active_level,
                }
            })
            .collect();
        LevelsInfo {
            active_level: self.active_level,
            count: self.levels.len(),
            max_levels: MAX_LEVELS,
            levels,
        }
    }

    /// Switch the active level. Not undoable. Returns the new level summary.
    pub fn set_level(&mut self, level: usize) -> Result<LevelsInfo, String> {
        if level >= self.levels.len() {
            return Err(format!(
                "level {level} does not exist (levels 0..{})",
                self.levels.len() - 1
            ));
        }
        self.active_level = level;
        self.volume = self.levels[level].clone();
        Ok(self.levels_info())
    }

    /// Add a new highest level by resampling the current top level at twice its resolution.
    /// The new level becomes active. Undoable.
    pub fn subdivide(&mut self) -> Result<SubdivideStats, String> {
        let top = self.levels.last().expect("at least one level");
        if self.levels.len() >= MAX_LEVELS {
            return Err(format!(
                "cannot subdivide: already at the maximum of {MAX_LEVELS} levels"
            ));
        }
        let new_res = top.res * 2.0;
        if new_res > MAX_LEVEL_RES {
            return Err(format!(
                "cannot subdivide: next resolution {new_res} exceeds the {MAX_LEVEL_RES} voxels/unit limit"
            ));
        }
        let from_level = self.levels.len() - 1;
        let from_res = top.res;
        let before_levels = self.levels.clone();
        let before_active = self.active_level;
        let (before_layers, before_active_layer) = {
            let st = &self.subtools[self.active_subtool];
            (st.layers.clone(), st.active_layer)
        };
        let new_vol = resample_volume(top, new_res);
        let memory = new_vol.stats().memory_bytes;
        let active_blocks = new_vol.block_count();
        self.levels.push(new_vol);
        let new_level = self.levels.len() - 1;
        self.active_level = new_level;
        self.volume = self.levels[new_level].clone();
        self.push_entry(Entry::Levels {
            label: format!("subdivide -> level {new_level}"),
            subtool: self.active_subtool,
            before_levels,
            before_active,
            before_layers,
            before_active_layer,
            action: LevelAction::Subdivide,
            memory,
        });
        self.total_steps += 1;
        Ok(SubdivideStats {
            from_level,
            new_level,
            from_res,
            new_res,
            active_blocks,
            memory_bytes: memory,
        })
    }

    /// Delete every level above the active one. The active level stays active. Undoable.
    pub fn delete_higher_levels(&mut self) -> Result<LevelsInfo, String> {
        if self.active_level + 1 >= self.levels.len() {
            return Err("no higher levels to delete".to_owned());
        }
        let label = format!(
            "delete {} higher level(s)",
            self.levels.len() - 1 - self.active_level
        );
        let before_levels = self.levels.clone();
        let (before_layers, before_active_layer) = {
            let st = &self.subtools[self.active_subtool];
            (st.layers.clone(), st.active_layer)
        };
        let memory: usize = self.levels[self.active_level + 1..]
            .iter()
            .map(|v| v.stats().memory_bytes)
            .sum();
        self.levels.truncate(self.active_level + 1);
        self.prune_layers_from(self.active_level + 1);
        self.volume = self.levels[self.active_level].clone();
        self.push_entry(Entry::Levels {
            label,
            subtool: self.active_subtool,
            before_levels,
            before_active: self.active_level,
            before_layers,
            before_active_layer,
            action: LevelAction::DeleteHigher,
            memory,
        });
        self.total_steps += 1;
        Ok(self.levels_info())
    }

    /// Cut the stack so that old level `active` becomes level 0: lower levels are removed,
    /// layers and layer bases of the kept levels move down with them, and the active level
    /// becomes 0.
    fn cut_lower_levels(&mut self, active: usize) {
        self.levels = self.levels[active.min(self.levels.len() - 1)..].to_vec();
        let st = &mut self.subtools[self.active_subtool];
        let old_active = st.active_layer;
        let mut kept = Vec::new();
        let mut map = vec![None; st.layers.len()];
        for (i, mut layer) in st.layers.drain(..).enumerate() {
            if layer.level >= active {
                layer.level -= active;
                map[i] = Some(kept.len());
                kept.push(layer);
            }
        }
        st.layers = kept;
        st.active_layer = old_active.and_then(|a| map.get(a).copied().flatten());
        let bases = std::mem::take(&mut st.layer_bases);
        st.layer_bases.clear();
        for (lvl, base) in bases.into_iter() {
            if lvl >= active {
                st.layer_bases.insert(lvl - active, base);
            }
        }
        self.active_level = 0;
        self.volume = self.levels[0].clone();
    }

    /// Make the active level the new base level: every level below it is removed and the stack
    /// is renumbered so the active level becomes level 0. Layers below the active level are
    /// dropped, layers above it move down with their level. Undoable.
    pub fn delete_lower_levels(&mut self) -> Result<LevelsInfo, String> {
        let active = self.active_level;
        if active == 0 {
            return Err("no lower levels to delete".to_owned());
        }
        let label = format!("delete {active} lower level(s)");
        let before_levels = self.levels.clone();
        let before_active = active;
        let (before_layers, before_active_layer) = {
            let st = &self.subtools[self.active_subtool];
            (st.layers.clone(), st.active_layer)
        };
        let memory: usize = self.levels[..active]
            .iter()
            .map(|v| v.stats().memory_bytes)
            .sum();
        self.cut_lower_levels(active);
        self.push_entry(Entry::Levels {
            label,
            subtool: self.active_subtool,
            before_levels,
            before_active,
            before_layers,
            before_active_layer,
            action: LevelAction::DeleteLower,
            memory,
        });
        self.total_steps += 1;
        Ok(self.levels_info())
    }

    /// Dynamic topology settings of the document.
    pub fn dynamic_topology(&self) -> &DynamicTopology {
        &self.dyn_topo
    }

    /// Replace the dynamic topology settings. Not undoable (a setting, not a sculpt edit).
    pub fn set_dynamic_topology(
        &mut self,
        opts: DynamicTopology,
    ) -> Result<DynamicTopology, String> {
        opts.validate()?;
        self.dyn_topo = opts.clone();
        Ok(opts)
    }

    /// Dynamic topology: refine the active level in place to twice its resolution.
    ///
    /// The evaluated field is resampled onto the finer grid, the sculpt layers of the active
    /// level keep their deltas (resampled onto the same finer grid, so layers stay editable
    /// and re-evaluable), and higher multires levels are removed like a remesh. The active
    /// level stays at the same stack index. Undoable: one step restores the coarser level, its
    /// layers and the removed higher levels. Returns the new resolution.
    pub fn refine_active_level(&mut self) -> Result<f32, String> {
        let level = self.active_level;
        let before_levels = self.levels.clone();
        let before_active = self.active_level;
        let (before_layers, before_active_layer) = {
            let st = &self.subtools[self.active_subtool];
            (st.layers.clone(), st.active_layer)
        };
        let memory: usize = before_levels[level..]
            .iter()
            .map(|v| v.stats().memory_bytes)
            .sum();
        let new_res = self.refine_in_place(level)?;
        self.push_entry(Entry::Levels {
            label: format!("dynamic topology refine -> res {new_res}"),
            subtool: self.active_subtool,
            before_levels,
            before_active,
            before_layers,
            before_active_layer,
            action: LevelAction::Refine,
            memory,
        });
        self.total_steps += 1;
        Ok(new_res)
    }

    /// In-place refinement body shared by `refine_active_level` and its redo path.
    fn refine_in_place(&mut self, level: usize) -> Result<f32, String> {
        let old = self.levels[level].clone();
        let new_res = old.res * 2.0;
        if new_res > MAX_LEVEL_RES {
            return Err(format!(
                "cannot refine: next resolution {new_res} exceeds the {MAX_LEVEL_RES} voxels/unit limit"
            ));
        }
        let mut new_vol = resample_volume(&old, new_res);
        // Keep masks, polygroups and polypaint on the refined grid.
        carry_attributes(&old, &mut new_vol);
        let scale = old.res / new_res;
        let new_deltas: Vec<(usize, BTreeMap<BCoord, [f32; BLOCK_POINTS]>)> = {
            let st = &self.subtools[self.active_subtool];
            st.layers
                .iter()
                .enumerate()
                .filter(|(_, l)| l.level == level)
                .map(|(i, l)| (i, resample_delta_blocks(&l.deltas, &old, &new_vol, scale)))
                .collect()
        };
        {
            let st = &mut self.subtools[self.active_subtool];
            let old_active = st.active_layer;
            let mut map = vec![None; st.layers.len()];
            let mut kept = Vec::new();
            for (i, layer) in st.layers.drain(..).enumerate() {
                if layer.level <= level {
                    map[i] = Some(kept.len());
                    kept.push(layer);
                }
            }
            st.layers = kept;
            st.active_layer = old_active.and_then(|a| map.get(a).copied().flatten());
            for (i, deltas) in new_deltas {
                if let Some(slot) = map[i] {
                    st.layers[slot].deltas = deltas;
                }
            }
            st.layer_bases.retain(|&l, _| l < level);
        }
        self.levels.truncate(level + 1);
        self.levels[level] = new_vol;
        self.active_level = level;
        self.volume = self.levels[level].clone();
        self.refresh_layer_base(level);
        Ok(new_res)
    }

    /// Dynamic topology hook: before a stroke, refine the active level while the brush radius
    /// covers fewer than `min_radius_voxels` voxels. Mask brushes do not refine. Returns the
    /// number of refinement steps (each doubles the resolution).
    pub fn prepare_dynamic_topology(&mut self, params: &BrushParams) -> Result<u32, String> {
        let opts = self.dyn_topo.clone();
        let excluded = match params.kind {
            BrushKind::Mask | BrushKind::Unmask => true,
            // Only the whole-solid plane cut skips refinement; the stroke mode runs through
            // the dab pipeline and refines like any other brush.
            BrushKind::ClipCurve => params.clip_mode == ClipMode::Plane,
            _ => false,
        };
        if !opts.enabled || excluded {
            return Ok(0);
        }
        let limit = opts.max_res.min(MAX_LEVEL_RES);
        let mut steps = 0u32;
        while steps < opts.max_steps {
            let res = self.volume.res;
            if params.radius * res >= opts.min_radius_voxels {
                break;
            }
            if res * 2.0 > limit + 1e-6 {
                break;
            }
            self.refine_active_level()?;
            steps += 1;
        }
        Ok(steps)
    }

    /// Borrow the active subtool for read (used by the curve and mask helpers).
    pub(crate) fn active_subtool_ref(&self) -> &SubTool {
        &self.subtools[self.active_subtool]
    }

    /// Borrow the active subtool for writes (used by the curve helpers).
    pub(crate) fn active_subtool_mut(&mut self) -> &mut SubTool {
        &mut self.subtools[self.active_subtool]
    }

    /// Push one undoable curve-list change on the active subtool (used by curve.rs).
    pub(crate) fn push_curve_entry(
        &mut self,
        label: &str,
        before: Vec<SplineCurve>,
        after: Vec<SplineCurve>,
    ) {
        self.push_entry(Entry::Curves {
            label: label.to_owned(),
            subtool: self.active_subtool,
            before,
            after,
        });
        self.total_steps += 1;
    }

    /// Non-destructive deformers of the active subtool (bend, twist, taper, squash).
    pub fn deformers(&self) -> &[Deformer] {
        &self.subtools[self.active_subtool].deformers
    }

    /// Non-destructive deformers of subtool `i`.
    pub fn subtool_deformers(&self, i: usize) -> &[Deformer] {
        self.subtools
            .get(i)
            .map(|s| s.deformers.as_slice())
            .unwrap_or(&[])
    }

    /// Add a deformer to the active subtool. Undoable.
    pub fn add_deformer(
        &mut self,
        kind: DeformerKind,
        axis: DeformAxis,
        strength: f32,
    ) -> Result<Vec<Deformer>, String> {
        let d = Deformer {
            kind,
            axis,
            strength,
        };
        d.validate()?;
        let before = self.deformers().to_vec();
        self.subtools[self.active_subtool].deformers.push(d);
        let after = self.deformers().to_vec();
        self.push_entry(Entry::Deformers {
            label: format!("add {kind} deformer"),
            subtool: self.active_subtool,
            before,
            after,
        });
        self.total_steps += 1;
        Ok(self.deformers().to_vec())
    }

    /// Change the kind, axis or strength of deformer `index` on the active subtool. Undoable.
    pub fn set_deformer(
        &mut self,
        index: usize,
        kind: Option<DeformerKind>,
        axis: Option<DeformAxis>,
        strength: Option<f32>,
    ) -> Result<Vec<Deformer>, String> {
        let before = self.deformers().to_vec();
        let cur = before.get(index).ok_or_else(|| {
            format!(
                "deformer {index} does not exist (deformers 0..{})",
                before.len().saturating_sub(1)
            )
        })?;
        let mut d = cur.clone();
        if let Some(k) = kind {
            d.kind = k;
        }
        if let Some(a) = axis {
            d.axis = a;
        }
        if let Some(s) = strength {
            d.strength = s;
        }
        d.validate()?;
        self.subtools[self.active_subtool].deformers[index] = d.clone();
        let after = self.deformers().to_vec();
        self.push_entry(Entry::Deformers {
            label: format!("set {} deformer", d.kind),
            subtool: self.active_subtool,
            before,
            after,
        });
        self.total_steps += 1;
        Ok(self.deformers().to_vec())
    }

    /// Remove deformer `index` from the active subtool. Undoable.
    pub fn remove_deformer(&mut self, index: usize) -> Result<Vec<Deformer>, String> {
        let before = self.deformers().to_vec();
        if index >= before.len() {
            return Err(format!(
                "deformer {index} does not exist (deformers 0..{})",
                before.len().saturating_sub(1)
            ));
        }
        self.subtools[self.active_subtool].deformers.remove(index);
        let after = self.deformers().to_vec();
        self.push_entry(Entry::Deformers {
            label: format!("remove deformer {index}"),
            subtool: self.active_subtool,
            before,
            after,
        });
        self.total_steps += 1;
        Ok(self.deformers().to_vec())
    }

    /// Remove every deformer from the active subtool. Undoable.
    pub fn clear_deformers(&mut self) -> Result<Vec<Deformer>, String> {
        let before = self.deformers().to_vec();
        if before.is_empty() {
            return Ok(before);
        }
        self.subtools[self.active_subtool].deformers.clear();
        let after = self.deformers().to_vec();
        self.push_entry(Entry::Deformers {
            label: "clear deformers".to_owned(),
            subtool: self.active_subtool,
            before,
            after: after.clone(),
        });
        self.total_steps += 1;
        Ok(after)
    }

    /// Bake the deformer list into the subtool: the active level and every higher multires
    /// level are resampled at the inverse-mapped grid points (each on its own grid), their
    /// sculpt layer deltas are resampled the same way, the deformers are cleared and all
    /// higher levels are kept. Undo restores everything in one step.
    pub fn bake_deformers(&mut self) -> Result<DeformerBakeStats, String> {
        let deformers = self.deformers().to_vec();
        if deformers.is_empty() {
            return Err("no deformers to bake".to_owned());
        }
        let level = self.active_level;
        let base = self.volume.clone();
        let (lo, hi) = base
            .bounds()
            .ok_or_else(|| "bake deformers: active level has no surface".to_owned())?;
        let frame = DeformFrame::from_bounds(lo, hi);
        let identity = deformers_are_identity(&deformers);
        let old_levels: Vec<Volume> = self.levels[level..].to_vec();
        let resample = |src: &Volume| -> Volume {
            if identity {
                return src.clone();
            }
            let coords = src.active_coords();
            let results: Vec<(BCoord, [f32; BLOCK_POINTS])> =
                threads::map_chunks(&coords, |chunk| {
                    let mut out = Vec::with_capacity(chunk.len());
                    for &b in chunk {
                        let basep = [b[0] * BLOCK, b[1] * BLOCK, b[2] * BLOCK];
                        let mut arr = [crate::volume::BAND; BLOCK_POINTS];
                        for lx in 0..9 {
                            for ly in 0..9 {
                                for lz in 0..9 {
                                    let p = [basep[0] + lx, basep[1] + ly, basep[2] + lz];
                                    let w = src.grid_to_world(Vec3::new(
                                        p[0] as f32,
                                        p[1] as f32,
                                        p[2] as f32,
                                    ));
                                    let src_p = inverse_deform_point(w, &deformers, &frame);
                                    let v = src
                                        .sample_world(src_p)
                                        .clamp(-crate::volume::BAND, crate::volume::BAND);
                                    arr[li(lx, ly, lz)] = v;
                                }
                            }
                        }
                        if arr.iter().any(|v| *v < crate::volume::BAND) {
                            out.push((b, arr));
                        }
                    }
                    out
                });
            let mut v = Volume::new(src.res, src.origin);
            for (b, arr) in results {
                v.put_block(b, arr);
            }
            v
        };
        let new_levels: Vec<Volume> = old_levels.iter().map(resample).collect();
        // Layers on the baked levels follow the same inverse map; lower-level layers keep
        // their grids untouched.
        let old_layers: Vec<Layer> = self.subtools[self.active_subtool].layers.clone();
        let mut layers_resampled = 0usize;
        let mut new_layers: Vec<Layer> = Vec::with_capacity(old_layers.len());
        for layer in old_layers {
            if layer.level < level || layer.level >= level + old_levels.len() {
                new_layers.push(layer);
                continue;
            }
            let mut nl = layer.clone();
            if !identity {
                let idx = layer.level - level;
                let new_vol = &new_levels[idx];
                let old_vol = &old_levels[idx];
                let mut deltas: BTreeMap<BCoord, [f32; BLOCK_POINTS]> = BTreeMap::new();
                for b in new_vol.active_coords() {
                    let basep = [b[0] * BLOCK, b[1] * BLOCK, b[2] * BLOCK];
                    let mut arr = [0.0f32; BLOCK_POINTS];
                    let mut any = false;
                    for lx in 0..9 {
                        for ly in 0..9 {
                            for lz in 0..9 {
                                let p = [basep[0] + lx, basep[1] + ly, basep[2] + lz];
                                let w = new_vol.grid_to_world(Vec3::new(
                                    p[0] as f32,
                                    p[1] as f32,
                                    p[2] as f32,
                                ));
                                let inv = inverse_deform_point(w, &deformers, &frame);
                                let g = old_vol.world_to_grid(inv);
                                let dv = delta_sample(&layer.deltas, g);
                                if dv != 0.0 {
                                    arr[li(lx, ly, lz)] = dv;
                                    any = true;
                                }
                            }
                        }
                    }
                    if any {
                        deltas.insert(b, arr);
                    }
                }
                nl.deltas = deltas;
            }
            layers_resampled += 1;
            new_layers.push(nl);
        }
        let active_blocks = new_levels[0].block_count();
        let memory: usize = new_levels.iter().map(|v| v.stats().memory_bytes).sum();
        let (before, before_active) = self.snapshot_subtools();
        let level_count = new_levels.len();
        for (k, nv) in new_levels.into_iter().enumerate() {
            self.levels[level + k] = nv;
        }
        {
            let st = &mut self.subtools[self.active_subtool];
            st.deformers.clear();
            st.layers = new_layers;
            st.layer_bases.clear();
        }
        self.active_level = level;
        self.sync_active();
        self.refresh_all_layer_bases();
        self.change_subtools("bake deformers", before, before_active, memory);
        Ok(DeformerBakeStats {
            deformers_baked: deformers.len(),
            active_blocks,
            memory_bytes: memory,
            levels_baked: if identity { 0 } else { level_count },
            higher_levels_kept: level_count.saturating_sub(1),
            layers_resampled,
        })
    }

    /// Cut the active level with a plane through `origin` with normal `normal` (world space).
    /// The positive side is kept when `keep_positive` is true, the negative side otherwise.
    /// One undo step; higher levels receive the propagated delta.
    pub fn clip_plane(
        &mut self,
        origin: Vec3,
        normal: Vec3,
        keep_positive: bool,
    ) -> Result<StrokeStats, String> {
        if normal.length_squared() < 1e-12 {
            return Err("clip plane normal must not be zero".to_owned());
        }
        let normal = normal.normalize();
        let level = self.active_level;
        let base = self.volume.clone();
        let targets = base.active_coords();
        let res = base.res;
        let results: Vec<(BCoord, [f32; BLOCK_POINTS])> = {
            let vol = &base;
            threads::map_chunks(&targets, |chunk| {
                chunk
                    .iter()
                    .map(|&b| {
                        let basep = [b[0] * BLOCK, b[1] * BLOCK, b[2] * BLOCK];
                        let mut arr = vol.block_values_at(b);
                        for lx in 0..9 {
                            for ly in 0..9 {
                                for lz in 0..9 {
                                    let p = [basep[0] + lx, basep[1] + ly, basep[2] + lz];
                                    let w = vol.grid_to_world(Vec3::new(
                                        p[0] as f32,
                                        p[1] as f32,
                                        p[2] as f32,
                                    ));
                                    let s = (w - origin).dot(normal) * res;
                                    let f_old = vol.sample_grid_f(p);
                                    let bound = if keep_positive { -s } else { s };
                                    arr[li(lx, ly, lz)] = f_old
                                        .max(bound)
                                        .clamp(-crate::volume::BAND, crate::volume::BAND);
                                }
                            }
                        }
                        (b, arr)
                    })
                    .collect()
            })
        };
        let (before, after) = {
            let mut ctx = EditCtx::new(&mut self.volume);
            for (b, arr) in &results {
                if !ctx.vol.block_unchanged(*b, arr) {
                    ctx.write_block(*b, *arr);
                }
            }
            ctx.finish()
        };
        let changed = before.blocks.len();
        if changed == 0 {
            return Ok(StrokeStats {
                brush: "clip-curve".to_owned(),
                ..Default::default()
            });
        }
        self.levels[level] = self.volume.clone();
        let changed_low: Vec<BCoord> = before.blocks.iter().map(|(b, _)| *b).collect();
        let mut higher = Vec::new();
        if level + 1 < self.levels.len() {
            let low = self.levels[level].clone();
            for j in (level + 1)..self.levels.len() {
                let snap_before =
                    propagate_delta_changed(&base, &low, Some(&changed_low), &mut self.levels[j]);
                if !snap_before.is_empty() {
                    let coords: Vec<BCoord> = snap_before.blocks.iter().map(|(b, _)| *b).collect();
                    let snap_after = self.levels[j].snapshot(&coords);
                    higher.push((j, snap_before, snap_after));
                }
            }
            if self.active_level > level {
                self.sync_active();
            }
        }
        self.push_entry(Entry::Snapshots {
            label: "clip curve".to_owned(),
            subtool: self.active_subtool,
            level,
            before,
            after,
            higher,
        });
        self.total_steps += 1;
        Ok(StrokeStats {
            brush: "clip-curve".to_owned(),
            blocks_changed: changed,
            ..Default::default()
        })
    }

    /// Clip the active level by the plane fitted to a world-space stroke path (Newell normal).
    /// `strength >= 0` keeps the side the normal points to, negative keeps the other side.
    /// One undo step.
    pub fn clip_curve_points(
        &mut self,
        points: &[Vec3],
        keep_positive: bool,
    ) -> Result<StrokeStats, String> {
        let (c, n) = fit_clip_plane(points)?;
        self.clip_plane(c, n, keep_positive)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub fn undo_depth(&self) -> usize {
        self.undo_stack.len()
    }

    pub fn redo_depth(&self) -> usize {
        self.redo_stack.len()
    }

    pub fn total_steps(&self) -> u64 {
        self.total_steps
    }

    /// History memory budget in bytes. Oldest entries are dropped beyond it.
    pub fn history_budget(&self) -> usize {
        self.history_budget
    }

    /// Set the history memory budget in bytes (clamped to at least 64 KiB). The stacks are
    /// trimmed at once.
    pub fn set_history_budget(&mut self, bytes: usize) {
        self.history_budget = bytes.max(MIN_HISTORY_BUDGET_BYTES);
        self.trim_history();
    }

    pub fn history_bytes(&self) -> usize {
        self.undo_stack
            .iter()
            .map(Entry::memory_bytes)
            .sum::<usize>()
            + self
                .redo_stack
                .iter()
                .map(Entry::memory_bytes)
                .sum::<usize>()
    }

    pub fn next_undo_label(&self) -> Option<&str> {
        self.undo_stack.last().map(|e| e.label())
    }

    pub fn next_redo_label(&self) -> Option<&str> {
        self.redo_stack.last().map(|e| e.label())
    }

    fn push_entry(&mut self, entry: Entry) {
        self.undo_stack.push(entry);
        self.redo_stack.clear();
        self.trim_history();
    }

    fn trim_history(&mut self) {
        while self.undo_stack.len() > MAX_HISTORY_ENTRIES {
            self.undo_stack.remove(0);
        }
        let mut bytes: usize = self.undo_stack.iter().map(Entry::memory_bytes).sum();
        while bytes > self.history_budget && self.undo_stack.len() > 1 {
            let removed = self.undo_stack.remove(0);
            bytes -= removed.memory_bytes();
        }
        // The redo stack is cleared by callers that push; trimming may also be called by
        // set_history_budget, which keeps the redo stack but enforces the budget on it too.
        while self
            .redo_stack
            .iter()
            .map(Entry::memory_bytes)
            .sum::<usize>()
            > self.history_budget
            && !self.redo_stack.is_empty()
        {
            self.redo_stack.remove(0);
        }
    }

    pub(crate) fn sync_active(&mut self) {
        self.volume = self.levels[self.active_level].clone();
    }

    /// Switch to subtool `i` if it is not already active (stashing the current one first).
    fn activate_for(&mut self, i: usize) {
        if i != self.active_subtool && i < self.subtools.len() {
            self.stash_active();
            self.load_active(i);
        }
    }

    /// Undo the last edit. Returns the label of the undone step. The active level switches to
    /// the level the undone step belongs to.
    pub fn undo(&mut self) -> Option<String> {
        let entry = self.undo_stack.pop()?;
        let label = entry.label().to_owned();
        match &entry {
            Entry::Blocks {
                before,
                subtool,
                level,
                higher_before,
                ..
            } => {
                self.activate_for(*subtool);
                self.levels[*level].restore(before);
                for (j, snap) in higher_before {
                    self.levels[*j].restore(snap);
                }
                self.active_level = *level;
                self.sync_active();
            }
            Entry::Remesh {
                subtool,
                level,
                before_levels,
                before_layers,
                before_active_layer,
                ..
            } => {
                self.activate_for(*subtool);
                let mut restored: Vec<Volume> = self.levels[..*level].to_vec();
                restored.extend(before_levels.iter().cloned());
                self.levels = restored;
                self.subtools[*subtool].layers = before_layers.clone();
                self.subtools[*subtool].active_layer = *before_active_layer;
                self.active_level = *level;
                self.sync_active();
            }
            Entry::Levels {
                subtool,
                before_levels,
                before_active,
                before_layers,
                before_active_layer,
                ..
            } => {
                self.activate_for(*subtool);
                self.levels = before_levels.clone();
                self.subtools[*subtool].layers = before_layers.clone();
                self.subtools[*subtool].active_layer = *before_active_layer;
                self.active_level = *before_active;
                self.sync_active();
            }
            Entry::Layers {
                subtool,
                level,
                before_layers,
                before_active_layer,
                before_volume,
                ..
            } => {
                self.activate_for(*subtool);
                self.subtools[*subtool].layers = before_layers.clone();
                self.subtools[*subtool].active_layer = *before_active_layer;
                self.levels[*level] = before_volume.clone();
                if *level == self.active_level {
                    self.sync_active();
                }
            }
            Entry::Snapshots {
                subtool,
                level,
                before,
                higher,
                ..
            } => {
                self.activate_for(*subtool);
                self.levels[*level].restore(before);
                for (j, snap, _) in higher {
                    self.levels[*j].restore(snap);
                }
                if *level == self.active_level {
                    self.sync_active();
                }
            }
            Entry::Deformers {
                subtool, before, ..
            } => {
                self.subtools[*subtool].deformers = before.clone();
            }
            Entry::Uv {
                subtool,
                before,
                before_active,
                ..
            } => {
                self.subtools[*subtool].uv_sets = before.clone();
                self.subtools[*subtool].active_uv_set = *before_active;
            }
            Entry::Seams {
                subtool, before, ..
            } => {
                self.subtools[*subtool].seams = before.clone();
            }
            Entry::Curves {
                subtool, before, ..
            } => {
                self.subtools[*subtool].curves = before.clone();
            }
            Entry::Cage {
                subtool, before, ..
            } => {
                self.subtools[*subtool].cage = before.clone();
            }
            Entry::BakeMargins {
                subtool, before, ..
            } => {
                self.subtools[*subtool].bake_margins = before.clone();
            }
            Entry::Subtools {
                before,
                before_active,
                ..
            } => {
                self.apply_state(before, *before_active);
            }
        }
        self.refresh_all_layer_bases();
        self.redo_stack.push(entry);
        Some(label)
    }

    /// Redo the last undone edit. Returns the label of the redone step.
    pub fn redo(&mut self) -> Option<String> {
        let entry = self.redo_stack.pop()?;
        let label = entry.label().to_owned();
        match &entry {
            Entry::Blocks {
                before,
                subtool,
                dabs,
                level,
                higher_before,
                ..
            } => {
                self.activate_for(*subtool);
                self.levels[*level].restore(before);
                for (j, snap) in higher_before {
                    self.levels[*j].restore(snap);
                }
                {
                    let mut ctx = EditCtx::new(&mut self.levels[*level]);
                    for dab in dabs {
                        apply_dab(&mut ctx, dab);
                    }
                    let _ = ctx.finish_before();
                }
                let mut low_before = self.levels[*level].clone();
                low_before.restore(before);
                let low = self.levels[*level].clone();
                let changed_low: Vec<BCoord> = before.blocks.iter().map(|(b, _)| *b).collect();
                for j in (*level + 1)..self.levels.len() {
                    let _ = propagate_delta_changed(
                        &low_before,
                        &low,
                        Some(&changed_low),
                        &mut self.levels[j],
                    );
                }
                self.active_level = *level;
                self.sync_active();
            }
            Entry::Remesh {
                subtool,
                level,
                before_levels,
                opts,
                ..
            } => {
                self.activate_for(*subtool);
                let old = before_levels[0].clone();
                let vol = remesh_volume(&old, opts).expect("recorded remesh options are valid");
                self.levels[*level] = vol.clone();
                for j in (*level + 1)..self.levels.len() {
                    let _ = propagate_delta(&old, &vol, &mut self.levels[j]);
                }
                self.prune_layers_from(*level);
                self.active_level = *level;
                self.sync_active();
                self.refresh_layer_base_after_edit(*level + 1);
            }
            Entry::Levels {
                subtool,
                action,
                before_active,
                ..
            } => {
                self.activate_for(*subtool);
                match action {
                    LevelAction::Subdivide => {
                        let top = self.levels.last().expect("at least one level");
                        let new_vol = resample_volume(top, top.res * 2.0);
                        self.levels.push(new_vol);
                        self.active_level = self.levels.len() - 1;
                        self.sync_active();
                    }
                    LevelAction::DeleteHigher => {
                        self.levels.truncate(self.active_level + 1);
                        self.prune_layers_from(self.active_level + 1);
                        self.sync_active();
                    }
                    LevelAction::DeleteLower => {
                        self.cut_lower_levels(*before_active);
                    }
                    LevelAction::Refine => {
                        let lvl = (*before_active).min(self.levels.len() - 1);
                        let _ = self.refine_in_place(lvl);
                        self.active_level = lvl;
                        self.sync_active();
                    }
                }
            }
            Entry::Snapshots {
                subtool,
                level,
                after,
                higher,
                ..
            } => {
                self.activate_for(*subtool);
                self.levels[*level].restore(after);
                for (j, _, snap) in higher {
                    self.levels[*j].restore(snap);
                }
                if *level == self.active_level {
                    self.sync_active();
                }
            }
            Entry::Uv {
                subtool,
                after,
                after_active,
                ..
            } => {
                self.subtools[*subtool].uv_sets = after.clone();
                self.subtools[*subtool].active_uv_set = *after_active;
            }
            Entry::Seams { subtool, after, .. } => {
                self.subtools[*subtool].seams = after.clone();
            }
            Entry::Curves { subtool, after, .. } => {
                self.subtools[*subtool].curves = after.clone();
            }
            Entry::Deformers { subtool, after, .. } => {
                self.subtools[*subtool].deformers = after.clone();
            }
            Entry::Cage { subtool, after, .. } => {
                self.subtools[*subtool].cage = after.clone();
            }
            Entry::BakeMargins { subtool, after, .. } => {
                self.subtools[*subtool].bake_margins = after.clone();
            }
            Entry::Subtools {
                after,
                after_active,
                ..
            } => {
                self.apply_state(after, *after_active);
            }
            Entry::Layers {
                subtool,
                level,
                after_layers,
                after_active_layer,
                after_volume,
                ..
            } => {
                self.activate_for(*subtool);
                self.subtools[*subtool].layers = after_layers.clone();
                self.subtools[*subtool].active_layer = *after_active_layer;
                self.levels[*level] = after_volume.clone();
                if *level == self.active_level {
                    self.sync_active();
                }
                self.refresh_layer_base(*level);
            }
        }
        self.refresh_all_layer_bases();
        self.undo_stack.push(entry);
        Some(label)
    }

    /// Snap a world point to the surface when it is close to the band.
    pub fn snap(&self, p: Vec3) -> Vec3 {
        self.volume.snap_world(p).unwrap_or(p)
    }

    /// Apply one stroke as a single undo step. With dynamic topology on, the active level is
    /// refined in place first when the brush radius is finer than the voxel grid.
    pub fn apply_stroke(
        &mut self,
        params: &BrushParams,
        points: &[Vec3],
    ) -> Result<StrokeStats, String> {
        if params.kind == BrushKind::ClipCurve {
            if params.clip_mode == ClipMode::Plane {
                return self.clip_curve_points(points, params.strength >= 0.0);
            }
            // Validate the path up front: the interactive preview tolerates an incomplete
            // path while the mouse is down, a one-shot stroke does not.
            fit_clip_plane(points)?;
        }
        let mut session = self.begin_stroke(params, points)?;
        self.step_stroke(&mut session, points)?;
        Ok(self.finish_stroke(session, points))
    }

    /// Start an interactive stroke. With dynamic topology on, the active level is refined in
    /// place first when the brush radius is finer than the voxel grid. Snapshots the base
    /// volume and generates the first dabs.
    pub fn begin_stroke(
        &mut self,
        params: &BrushParams,
        points: &[Vec3],
    ) -> Result<StrokeSession, String> {
        let refine_steps = self.prepare_dynamic_topology(params)?;
        let dabs = stroke_preview_dabs(&self.volume, params, points)?;
        Ok(StrokeSession {
            label: params.kind.name().to_owned(),
            level: self.active_level,
            params: params.clone(),
            base: self.volume.clone(),
            dabs,
            applied: 0,
            before_blocks: BTreeMap::new(),
            before_masks: BTreeMap::new(),
            refine_steps,
        })
    }

    /// Extend an interactive stroke to a new point list. Only dabs that were not applied yet
    /// touch the volume. Returns the number of blocks changed in this step.
    pub fn step_stroke(
        &mut self,
        session: &mut StrokeSession,
        points: &[Vec3],
    ) -> Result<usize, String> {
        let dabs = stroke_preview_dabs(&session.base, &session.params, points)?;
        let mut changed = 0usize;
        // Grab moves its single dab with the cursor instead of appending dabs: revert the parts
        // already applied and lay the new dab down on the base state.
        if session.params.kind == BrushKind::Grab && session.applied > 0 {
            let snap = BlockSnapshot {
                blocks: session.before_blocks.clone().into_iter().collect(),
                masks: session.before_masks.clone().into_iter().collect(),
                groups: Vec::new(),
                colors: Vec::new(),
                selections: Vec::new(),
            };
            self.volume.restore(&snap);
            session.before_blocks.clear();
            session.before_masks.clear();
            session.applied = 0;
        }
        if dabs.len() > session.applied {
            let before = {
                let mut ctx = EditCtx::new(&mut self.volume);
                for dab in &dabs[session.applied..] {
                    apply_dab(&mut ctx, dab);
                }
                ctx.finish_before()
            };
            for (b, block) in before.blocks {
                changed += 1;
                session.before_blocks.entry(b).or_insert(block);
            }
            for (b, mask) in before.masks {
                if let std::collections::btree_map::Entry::Vacant(slot) =
                    session.before_masks.entry(b)
                {
                    changed += 1;
                    slot.insert(mask);
                }
            }
            session.applied = dabs.len();
            if session.level == self.active_level {
                self.levels[self.active_level] = self.volume.clone();
            }
        }
        session.dabs = dabs;
        Ok(changed)
    }

    /// Commit an interactive stroke as one undo step. `points` is the final point list; any dabs
    /// still missing (the tip dab) are applied here so the result equals `apply_stroke`.
    pub fn finish_stroke(&mut self, mut session: StrokeSession, points: &[Vec3]) -> StrokeStats {
        if session.params.kind == BrushKind::ClipCurve
            && session.params.clip_mode == ClipMode::Plane
        {
            return self
                .clip_curve_points(points, session.params.strength >= 0.0)
                .unwrap_or(StrokeStats {
                    brush: session.label,
                    ..Default::default()
                });
        }
        if let Ok(final_dabs) = stroke_dabs_for(&session.base, &session.params, points) {
            let start = session.applied.min(final_dabs.len());
            if final_dabs.len() > start {
                let before = {
                    let mut ctx = EditCtx::new(&mut self.volume);
                    for dab in &final_dabs[start..] {
                        apply_dab(&mut ctx, dab);
                    }
                    ctx.finish_before()
                };
                for (b, block) in before.blocks {
                    session.before_blocks.entry(b).or_insert(block);
                }
                for (b, mask) in before.masks {
                    session.before_masks.entry(b).or_insert(mask);
                }
            }
            session.dabs = final_dabs;
            session.applied = session.dabs.len();
        }
        let before = BlockSnapshot {
            blocks: session.before_blocks.into_iter().collect(),
            masks: session.before_masks.into_iter().collect(),
            groups: Vec::new(),
            colors: Vec::new(),
            selections: Vec::new(),
        };
        let changed = before.blocks.len().max(before.masks.len());
        let dab_count = session.dabs.len();
        if !before.is_empty() {
            let level = session.level;
            if level == self.active_level {
                self.levels[level] = self.volume.clone();
            }
            // Strokes on a level whose selected layer is unmuted and above zero strength are
            // recorded into that layer instead of the base field.
            let recording = self.subtools[self.active_subtool]
                .active_layer
                .filter(|&li| {
                    self.subtools[self.active_subtool]
                        .layers
                        .get(li)
                        .is_some_and(|l| l.level == level && !l.muted && l.strength > 0.0)
                })
                .filter(|_| !before.blocks.is_empty());
            if let Some(li) = recording {
                let strength = self.subtools[self.active_subtool].layers[li].strength;
                let before_layers = self.subtools[self.active_subtool].layers.clone();
                let before_active_layer = self.subtools[self.active_subtool].active_layer;
                let before_volume = session.base.clone();
                let mut added: BTreeMap<BCoord, [f32; BLOCK_POINTS]> = BTreeMap::new();
                for (b, old) in &before.blocks {
                    let old_vals = match old {
                        Block::Active(d) => **d,
                        Block::Solid => [-BAND; BLOCK_POINTS],
                        Block::Empty => [BAND; BLOCK_POINTS],
                    };
                    let new_vals = self.volume.block_values_at(*b);
                    let mut d = [0.0f32; BLOCK_POINTS];
                    let mut any = false;
                    for i in 0..BLOCK_POINTS {
                        let dv = new_vals[i] - old_vals[i];
                        if dv != 0.0 {
                            d[i] = dv / strength;
                            any = true;
                        }
                    }
                    if any {
                        added.insert(*b, d);
                    }
                }
                {
                    let layer = &mut self.subtools[self.active_subtool].layers[li];
                    for (b, d) in added {
                        let entry = layer.deltas.entry(b).or_insert([0.0f32; BLOCK_POINTS]);
                        for i in 0..BLOCK_POINTS {
                            entry[i] += d[i];
                        }
                    }
                }
                // Layers are level-local: a recorded stroke is not propagated to higher levels.
                self.push_layers_entry(
                    &session.label,
                    before_layers,
                    before_active_layer,
                    before_volume,
                    level,
                );
            } else {
                let changed_low: Vec<BCoord> = before.blocks.iter().map(|(b, _)| *b).collect();
                let higher_before = self.propagate_after_edit(level, &session.base, &changed_low);
                self.refresh_layer_base_after_edit(level);
                self.push_entry(Entry::Blocks {
                    label: session.label.clone(),
                    subtool: self.active_subtool,
                    level,
                    before,
                    dabs: session.dabs,
                    higher_before,
                });
                self.total_steps += 1;
            }
        }
        StrokeStats {
            brush: session.label,
            dabs: dab_count,
            blocks_changed: changed,
            triangles_before: None,
            triangles_after: None,
            dyn_topo_steps: session.refine_steps,
            dyn_topo_res: if session.refine_steps > 0 {
                Some(self.volume.res)
            } else {
                None
            },
        }
    }

    /// Apply a JSON stroke specification. Each path is one undo step.
    pub fn apply_spec(&mut self, spec: &StrokeSpec) -> Result<Vec<StrokeStats>, String> {
        let default_kind = BrushKind::parse(&spec.brush)
            .ok_or_else(|| format!("unknown brush '{}'", spec.brush))?;
        let default_falloff = Falloff::parse(&spec.falloff)
            .ok_or_else(|| format!("unknown falloff '{}'", spec.falloff))?;
        let curve = if spec.falloff_curve.is_empty() {
            FalloffCurve::default()
        } else {
            let pts: Vec<(f32, f32)> = spec.falloff_curve.iter().map(|p| (p[0], p[1])).collect();
            FalloffCurve::from_points(&pts)?
        };
        if default_falloff == Falloff::Curve && spec.falloff_curve.is_empty() {
            return Err(
                "falloff 'curve' needs a falloff_curve with 2 to 16 [x, y] points".to_owned(),
            );
        }
        if spec.strokes.is_empty() {
            return Err("stroke spec has no strokes".to_owned());
        }
        let clip_mode = match &spec.clip_mode {
            Some(name) => ClipMode::parse(name)
                .ok_or_else(|| format!("unknown clip mode '{name}' (plane or stroke)"))?,
            None => ClipMode::Plane,
        };
        let saved = self.symmetry();
        if let Some(sym) = spec.symmetry_x {
            self.symmetry_x = sym;
        }
        if let Some(sym) = spec.symmetry_y {
            self.symmetry_y = sym;
        }
        if let Some(sym) = spec.symmetry_z {
            self.symmetry_z = sym;
        }
        if let Some(count) = spec.radial {
            self.radial = count.clamp(1, 32);
        }
        let mut out = Vec::with_capacity(spec.strokes.len());
        for path in &spec.strokes {
            let kind = match &path.brush {
                Some(name) => {
                    BrushKind::parse(name).ok_or_else(|| format!("unknown brush '{name}'"))?
                }
                None => default_kind,
            };
            let params = BrushParams {
                kind,
                radius: path.radius.unwrap_or(spec.radius),
                strength: path.strength.unwrap_or(spec.strength),
                falloff: default_falloff,
                spacing: spec.spacing,
                symmetry_x: self.symmetry_x,
                symmetry_y: self.symmetry_y,
                symmetry_z: self.symmetry_z,
                radial: self.radial,
                lazy: spec.lazy.unwrap_or(0.0).max(0.0),
                curve,
                clip_mode,
            };
            let pts: Vec<Vec3> = path.points.iter().map(|p| Vec3::from_array(*p)).collect();
            out.push(self.apply_stroke(&params, &pts)?);
        }
        self.set_symmetry(saved);
        Ok(out)
    }

    /// Change the voxel resolution while keeping the shape.
    pub fn remesh(&mut self, new_res: f32) -> Result<RemeshStats, String> {
        self.remesh_with(&RemeshOptions::with_res(new_res))
    }

    /// Add the low-frequency delta of an edit on `level` to every higher level, so that the
    /// detail stored on higher levels is kept. Returns the before-state of the higher-level
    /// blocks that changed.
    fn propagate_after_edit(
        &mut self,
        level: usize,
        low_before: &Volume,
        changed_low: &[BCoord],
    ) -> Vec<(usize, BlockSnapshot)> {
        let mut out = Vec::new();
        if level + 1 >= self.levels.len() || changed_low.is_empty() {
            return out;
        }
        let low = self.levels[level].clone();
        for j in (level + 1)..self.levels.len() {
            let snap =
                propagate_delta_changed(low_before, &low, Some(changed_low), &mut self.levels[j]);
            if !snap.is_empty() {
                out.push((j, snap));
            }
        }
        if self.active_level > level {
            self.sync_active();
        }
        out
    }

    /// Drop every layer whose level index is at or above `from` (those grids no longer exist
    /// or no longer hold the same geometry). Fixes the selected layer index.
    fn prune_layers_from(&mut self, from: usize) {
        let st = &mut self.subtools[self.active_subtool];
        let old_active = st.active_layer;
        let mut map = vec![None; st.layers.len()];
        let mut kept = Vec::new();
        for (i, layer) in st.layers.drain(..).enumerate() {
            if layer.level < from {
                map[i] = Some(kept.len());
                kept.push(layer);
            }
        }
        st.layers = kept;
        st.active_layer = old_active.and_then(|a| map.get(a).copied().flatten());
        st.layer_bases.retain(|&l, _| l < from);
    }

    /// Remesh the active level with explicit options: target resolution or voxel size in mm,
    /// optional smoothing passes, grid snap, detail projection and hole filling. Higher
    /// multires levels are removed because their grids no longer match the new active level.
    /// Undoable.
    pub fn remesh_with(&mut self, opts: &RemeshOptions) -> Result<RemeshStats, String> {
        let level = self.active_level;
        let target = opts.target_res()?.clamp(8.0, 8192.0);
        let smooth = opts.smooth.min(4);
        let old = self.levels[level].clone();
        let old_res = old.res;
        let old_active = old.block_count();
        let (new_volume, holes, hole_blocks) = remesh_volume_detail(&old, opts)?;
        let higher_levels_kept = self.levels.len() - 1 - level;
        let before_levels: Vec<Volume> = self.levels[level..].to_vec();
        let (before_layers, before_active_layer) = {
            let st = &self.subtools[self.active_subtool];
            (st.layers.clone(), st.active_layer)
        };
        let stat = new_volume.stats();
        let stats = RemeshStats {
            old_res,
            new_res: new_volume.res,
            old_active_blocks: old_active,
            new_active_blocks: stat.active_blocks,
            memory_bytes: stat.memory_bytes,
            voxel_size_mm: voxel_mm_for_res(new_volume.res),
            smooth_passes: smooth,
            snapped_grid: opts.snap_grid,
            projected: opts.project,
            holes_filled: holes,
            hole_blocks_filled: hole_blocks,
            removed_higher_levels: 0,
            higher_levels_kept,
            masks_kept: stat.mask_blocks,
            groups_kept: stat.group_blocks,
            colors_kept: stat.color_blocks,
        };
        // Keep higher levels: carry the change of the active level into each one so its own
        // detail survives. Masks, polygroups and polypaint were carried to the new grid by
        // `remesh_volume_detail`. Layers on this level and above no longer match the grid.
        self.levels[level] = new_volume.clone();
        for j in (level + 1)..self.levels.len() {
            let _ = propagate_delta(&old, &new_volume, &mut self.levels[j]);
        }
        self.prune_layers_from(level);
        self.active_level = level;
        self.sync_active();
        self.refresh_layer_base_after_edit(level + 1);
        self.push_entry(Entry::Remesh {
            label: format!("remesh {} -> {}", old_res.round(), target.round()),
            subtool: self.active_subtool,
            level,
            before_levels,
            before_layers,
            before_active_layer,
            opts: opts.clone(),
        });
        self.total_steps += 1;
        Ok(stats)
    }

    // ---------------- Subtools ----------------

    /// Index of the active subtool.
    pub fn active_subtool(&self) -> usize {
        self.active_subtool
    }

    /// Summary of every subtool, including the active one.
    pub fn subtools_info(&mut self) -> SubtoolsInfo {
        self.stash_active();
        let subtools = self
            .subtools
            .iter()
            .enumerate()
            .map(|(i, st)| {
                let vol = &st.levels[st.active_level.min(st.levels.len() - 1)];
                let stat = vol.stats();
                SubToolInfo {
                    index: i,
                    name: st.name.clone(),
                    res: vol.res,
                    active_level: st.active_level,
                    level_count: st.levels.len(),
                    visible: st.visible,
                    material: st.material.clone(),
                    active_blocks: stat.active_blocks,
                    memory_bytes: stat.memory_bytes,
                    active: i == self.active_subtool,
                }
            })
            .collect();
        SubtoolsInfo {
            active: self.active_subtool,
            count: self.subtools.len(),
            subtools,
        }
    }

    /// Active-level volume of subtool `i` (the live active volume for the active subtool).
    pub fn subtool_active_volume(&self, i: usize) -> Option<Volume> {
        if i == self.active_subtool {
            Some(self.volume.clone())
        } else {
            let st = self.subtools.get(i)?;
            Some(st.levels[st.active_level.min(st.levels.len() - 1)].clone())
        }
    }

    /// Name, visibility and material of every subtool in index order.
    pub fn subtool_meta(&self) -> Vec<(String, bool, String)> {
        self.subtools
            .iter()
            .map(|st| (st.name.clone(), st.visible, st.material.clone()))
            .collect()
    }

    /// Switch the active subtool. Not an undo step.
    pub fn switch_subtool(&mut self, index: usize) -> Result<SubtoolsInfo, String> {
        if index >= self.subtools.len() {
            return Err(format!(
                "subtool {index} does not exist (subtools 0..{})",
                self.subtools.len() - 1
            ));
        }
        if index != self.active_subtool {
            self.stash_active();
            self.load_active(index);
        }
        Ok(self.subtools_info())
    }

    /// Add a new subtool from a volume and make it active. Undoable.
    pub fn add_subtool(
        &mut self,
        name: &str,
        volume: Volume,
        material: &str,
    ) -> Result<SubtoolsInfo, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("subtool name must not be empty".to_owned());
        }
        let (before, before_active) = self.snapshot_subtools();
        let memory = volume.stats().memory_bytes;
        self.subtools.push(SubTool {
            name: name.to_owned(),
            levels: vec![volume],
            active_level: 0,
            visible: true,
            material: material.to_owned(),
            layers: Vec::new(),
            active_layer: None,
            uv_sets: Vec::new(),
            active_uv_set: 0,
            seams: Vec::new(),
            curves: Vec::new(),
            deformers: Vec::new(),
            layer_bases: BTreeMap::new(),
            cage: Vec::new(),
            bake_margins: Vec::new(),
        });
        let idx = self.subtools.len() - 1;
        self.load_active(idx);
        self.change_subtools(
            &format!("add subtool {name}"),
            before,
            before_active,
            memory,
        );
        Ok(self.subtools_info())
    }

    /// Add a new subtool from a volume and a set of layers (all on level 0) and make it active.
    /// Undoable in one step.
    pub(crate) fn add_subtool_with_layers(
        &mut self,
        name: &str,
        volume: Volume,
        material: &str,
        layers: Vec<Layer>,
    ) -> Result<SubtoolsInfo, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("subtool name must not be empty".to_owned());
        }
        let (before, before_active) = self.snapshot_subtools();
        let memory: usize = volume.stats().memory_bytes
            + layers
                .iter()
                .map(|l| l.deltas.len() * BLOCK_POINTS * 4 + l.name.len() + 64)
                .sum::<usize>();
        self.subtools.push(SubTool {
            name: name.to_owned(),
            levels: vec![volume],
            active_level: 0,
            visible: true,
            material: material.to_owned(),
            layers,
            active_layer: None,
            uv_sets: Vec::new(),
            active_uv_set: 0,
            seams: Vec::new(),
            curves: Vec::new(),
            deformers: Vec::new(),
            layer_bases: BTreeMap::new(),
            cage: Vec::new(),
            bake_margins: Vec::new(),
        });
        let idx = self.subtools.len() - 1;
        self.load_active(idx);
        self.refresh_all_layer_bases();
        self.change_subtools(
            &format!("add subtool {name}"),
            before,
            before_active,
            memory,
        );
        Ok(self.subtools_info())
    }

    /// Duplicate the active subtool (all levels) and make the copy active. Undoable.
    pub fn duplicate_subtool(&mut self) -> Result<SubtoolsInfo, String> {
        let (before, before_active) = self.snapshot_subtools();
        let src = &self.subtools[self.active_subtool];
        let copy = SubTool {
            name: format!("{} copy", src.name),
            levels: src.levels.clone(),
            active_level: src.active_level,
            visible: src.visible,
            material: src.material.clone(),
            layers: src.layers.clone(),
            active_layer: src.active_layer,
            uv_sets: src.uv_sets.clone(),
            active_uv_set: src.active_uv_set,
            seams: src.seams.clone(),
            curves: src.curves.clone(),
            deformers: src.deformers.clone(),
            layer_bases: src.layer_bases.clone(),
            cage: src.cage.clone(),
            bake_margins: src.bake_margins.clone(),
        };
        let memory: usize = copy.levels.iter().map(|v| v.stats().memory_bytes).sum();
        let name = copy.name.clone();
        self.subtools.push(copy);
        let idx = self.subtools.len() - 1;
        self.load_active(idx);
        self.change_subtools(
            &format!("duplicate subtool {name}"),
            before,
            before_active,
            memory,
        );
        Ok(self.subtools_info())
    }

    /// Remove subtool `index`. The last subtool cannot be removed. Undoable.
    pub fn remove_subtool(&mut self, index: usize) -> Result<SubtoolsInfo, String> {
        if self.subtools.len() <= 1 {
            return Err("cannot remove the last subtool".to_owned());
        }
        if index >= self.subtools.len() {
            return Err(format!(
                "subtool {index} does not exist (subtools 0..{})",
                self.subtools.len() - 1
            ));
        }
        let (before, before_active) = self.snapshot_subtools();
        let removed = self.subtools.remove(index);
        let new_active = if index == self.active_subtool {
            index.min(self.subtools.len() - 1)
        } else if index < self.active_subtool {
            self.active_subtool - 1
        } else {
            self.active_subtool
        };
        self.load_active(new_active);
        self.change_subtools(
            &format!("remove subtool {}", removed.name),
            before,
            before_active,
            0,
        );
        Ok(self.subtools_info())
    }

    /// Rename subtool `index`. Not undoable.
    pub fn rename_subtool(&mut self, index: usize, name: &str) -> Result<SubtoolsInfo, String> {
        if index >= self.subtools.len() {
            return Err(format!("subtool {index} does not exist"));
        }
        let name = name.trim();
        if name.is_empty() {
            return Err("subtool name must not be empty".to_owned());
        }
        self.subtools[index].name = name.to_owned();
        Ok(self.subtools_info())
    }

    /// Show or hide subtool `index`. Not undoable.
    pub fn set_subtool_visible(
        &mut self,
        index: usize,
        visible: bool,
    ) -> Result<SubtoolsInfo, String> {
        if index >= self.subtools.len() {
            return Err(format!("subtool {index} does not exist"));
        }
        self.subtools[index].visible = visible;
        Ok(self.subtools_info())
    }

    /// Set the material name of subtool `index` (clay, stone, terracotta, graphite). Not undoable.
    pub fn set_subtool_material(
        &mut self,
        index: usize,
        material: &str,
    ) -> Result<SubtoolsInfo, String> {
        if index >= self.subtools.len() {
            return Err(format!("subtool {index} does not exist"));
        }
        if !matches!(material, "clay" | "stone" | "terracotta" | "graphite") {
            return Err(format!(
                "unknown material '{material}' (clay, stone, terracotta, graphite)"
            ));
        }
        self.subtools[index].material = material.to_owned();
        Ok(self.subtools_info())
    }

    /// Merge subtool `source` into the active subtool and remove the source. The source's
    /// active level is resampled to the active level's resolution when they differ; the union
    /// is the pointwise minimum of the two fields on the active subtool's active level. Higher
    /// levels of the active subtool are removed because their grids no longer match. Undoable.
    pub fn merge_subtool(&mut self, source: usize) -> Result<MergeStats, String> {
        if source >= self.subtools.len() {
            return Err(format!(
                "subtool {source} does not exist (subtools 0..{})",
                self.subtools.len() - 1
            ));
        }
        if source == self.active_subtool {
            return Err("cannot merge the active subtool into itself".to_owned());
        }
        let (before, before_active) = self.snapshot_subtools();
        let target_name = self.subtools[self.active_subtool].name.clone();
        let source_name = self.subtools[source].name.clone();
        let src_vol = self.subtools[source].levels[self.subtools[source]
            .active_level
            .min(self.subtools[source].levels.len() - 1)]
        .clone();
        let active_vol = self.levels[self.active_level].clone();
        let source_resampled =
            (active_vol.res - src_vol.res).abs() > 1e-4 || active_vol.origin != src_vol.origin;
        let level = self.active_level;
        let union = union_volumes(&active_vol, &src_vol);
        let blocks = union.block_count();
        let memory = union.stats().memory_bytes;
        let before_levels: Vec<Volume> = self.levels[level..].to_vec();
        let removed_higher = before_levels.len() - 1;
        self.levels.truncate(level + 1);
        self.levels[level] = union;
        self.prune_layers_from(level + 1);
        self.sync_active();
        if self.subtools[self.active_subtool]
            .layers
            .iter()
            .any(|ly| ly.level == level)
        {
            self.refresh_layer_base(level);
        }
        if removed_higher > 0 {
            // Part of the same logical operation: keep only the subtool snapshot entry.
        }
        // Remove the source; adjust the active index when the source sits before it.
        let mut new_active = self.active_subtool;
        self.subtools.remove(source);
        if source < new_active {
            new_active -= 1;
        }
        self.subtools[new_active].levels = self.levels.clone();
        self.subtools[new_active].active_level = self.active_level;
        self.active_subtool = new_active;
        self.change_subtools(
            &format!("merge {source_name} into {target_name}"),
            before,
            before_active,
            memory,
        );
        Ok(MergeStats {
            source: source_name,
            target: target_name,
            target_res: active_vol.res,
            source_resampled,
            merged_active_blocks: blocks,
            memory_bytes: memory,
            removed_subtool: true,
        })
    }

    /// Replace the active subtool with `kept_levels` and add a new subtool with
    /// `new_levels`. Used by split by polygroup; both parts keep their full level stack.
    /// Layers are dropped on both parts (their deltas belong to the old geometry). Undoable.
    #[allow(clippy::too_many_arguments)]
    pub fn apply_split_levels(
        &mut self,
        kept_levels: Vec<Volume>,
        kept_active: usize,
        new_name: &str,
        new_levels: Vec<Volume>,
        new_active: usize,
        material: &str,
    ) -> Result<SubtoolsInfo, String> {
        if kept_levels.is_empty() || new_levels.is_empty() {
            return Err("split parts must each have at least one level".to_owned());
        }
        let (before, before_active) = self.snapshot_subtools();
        let memory = kept_levels
            .iter()
            .chain(new_levels.iter())
            .map(|v| v.stats().memory_bytes)
            .sum();
        let active = self.active_subtool;
        let kept_active = kept_active.min(kept_levels.len() - 1);
        let new_active = new_active.min(new_levels.len() - 1);
        self.subtools[active].levels = kept_levels;
        self.subtools[active].active_level = kept_active;
        self.subtools[active].layers.clear();
        self.subtools[active].active_layer = None;
        self.subtools[active].uv_sets.clear();
        self.subtools[active].active_uv_set = 0;
        self.subtools[active].seams.clear();
        self.subtools[active].layer_bases.clear();
        self.subtools.push(SubTool {
            name: new_name.to_owned(),
            levels: new_levels,
            active_level: new_active,
            visible: true,
            material: material.to_owned(),
            layers: Vec::new(),
            active_layer: None,
            uv_sets: Vec::new(),
            active_uv_set: 0,
            seams: Vec::new(),
            curves: Vec::new(),
            deformers: self.subtools[active].deformers.clone(),
            layer_bases: BTreeMap::new(),
            cage: self.subtools[active].cage.clone(),
            bake_margins: self.subtools[active].bake_margins.clone(),
        });
        self.load_active(active);
        self.change_subtools(
            &format!("split off {new_name}"),
            before,
            before_active,
            memory,
        );
        Ok(self.subtools_info())
    }

    // ---------------- Morph layers ----------------

    fn push_layers_entry(
        &mut self,
        label: &str,
        before_layers: Vec<Layer>,
        before_active_layer: Option<usize>,
        before_volume: Volume,
        level: usize,
    ) {
        let subtool = self.active_subtool;
        let after_layers = self.subtools[subtool].layers.clone();
        let after_active_layer = self.subtools[subtool].active_layer;
        let after_volume = self.levels[level].clone();
        self.push_entry(Entry::Layers {
            label: label.to_owned(),
            subtool,
            level,
            before_layers,
            before_active_layer,
            before_volume,
            after_layers,
            after_active_layer,
            after_volume,
        });
        self.total_steps += 1;
    }

    /// Re-evaluate `blocks` of `level` from the stored layer base plus every unmuted layer
    /// of that level: `clamp(base + sum(effective * delta))`. Blocks left with no in-band
    /// sample become solid or empty through `put_block`.
    fn reevaluate_layer_blocks(&mut self, level: usize, blocks: &[BCoord]) {
        let Some(base) = self.subtools[self.active_subtool]
            .layer_bases
            .get(&level)
            .cloned()
        else {
            return;
        };
        let st = &self.subtools[self.active_subtool];
        let vol = &mut self.levels[level];
        for b in blocks {
            let mut arr = base.block_values_at(*b);
            for l in st.layers.iter().filter(|l| l.level == level) {
                let eff = l.effective();
                if eff == 0.0 {
                    continue;
                }
                if let Some(d) = l.deltas.get(b) {
                    for i in 0..BLOCK_POINTS {
                        if d[i] != 0.0 {
                            arr[i] = (arr[i] + d[i] * eff).clamp(-BAND, BAND);
                        }
                    }
                }
            }
            vol.put_block(*b, arr);
        }
        if level == self.active_level {
            self.volume = self.levels[level].clone();
        }
    }

    /// Rebuild the stored base of `level` from its evaluated volume minus the active layer
    /// contributions (`clamp(evaluated - sum(effective * delta))`). Called after edits that
    /// change the evaluated level while layers exist (base strokes, propagation, merge,
    /// paint inserts, undo and redo), and drops the base when the level has no layers.
    fn refresh_layer_base(&mut self, level: usize) {
        let has = self.subtools[self.active_subtool]
            .layers
            .iter()
            .any(|l| l.level == level);
        if level >= self.levels.len() || !has {
            self.subtools[self.active_subtool]
                .layer_bases
                .remove(&level);
            return;
        }
        let mut base = self.levels[level].clone();
        {
            let st = &self.subtools[self.active_subtool];
            for l in st.layers.iter().filter(|l| l.level == level) {
                let eff = l.effective();
                if eff == 0.0 {
                    continue;
                }
                for (b, d) in &l.deltas {
                    let mut arr = base.block_values_at(*b);
                    for i in 0..BLOCK_POINTS {
                        if d[i] != 0.0 {
                            arr[i] = (arr[i] - d[i] * eff).clamp(-BAND, BAND);
                        }
                    }
                    base.put_block(*b, arr);
                }
            }
        }
        self.subtools[self.active_subtool]
            .layer_bases
            .insert(level, base);
    }

    /// Refresh every level of the active subtool that has layers and drop bases of levels
    /// that no longer exist or have no layers. Cheap: only layer delta blocks are visited.
    fn refresh_all_layer_bases(&mut self) {
        let n = self.levels.len();
        {
            let st = &mut self.subtools[self.active_subtool];
            st.layer_bases
                .retain(|&l, _| l < n && st.layers.iter().any(|ly| ly.level == l));
        }
        let with_layers: Vec<usize> = {
            let st = &self.subtools[self.active_subtool];
            (0..n)
                .filter(|&l| st.layers.iter().any(|ly| ly.level == l))
                .collect()
        };
        for l in with_layers {
            self.refresh_layer_base(l);
        }
    }

    /// Rebuild the layer base of `level` after the evaluated volume changed by a non-layer
    /// edit (base stroke, propagation, merge, paint insert).
    fn refresh_layer_base_after_edit(&mut self, level: usize) {
        for j in level..self.levels.len() {
            if self.subtools[self.active_subtool]
                .layers
                .iter()
                .any(|l| l.level == j)
            {
                self.refresh_layer_base(j);
            }
        }
    }

    /// Layers and selected layer index of the active subtool (for file I/O).
    pub fn active_layers(&self) -> (&[Layer], Option<usize>) {
        let st = &self.subtools[self.active_subtool];
        (&st.layers, st.active_layer)
    }

    /// Summary of the morph layers of the active subtool.
    pub fn layers_info(&self) -> LayersInfo {
        let st = &self.subtools[self.active_subtool];
        let layers = st
            .layers
            .iter()
            .enumerate()
            .map(|(i, l)| {
                let selected = st.active_layer == Some(i);
                let on_active_level = l.level == self.active_level;
                LayerInfo {
                    index: i,
                    name: l.name.clone(),
                    level: l.level,
                    strength: l.strength,
                    muted: l.muted,
                    blocks: l.deltas.len(),
                    selected,
                    recording: selected && on_active_level && !l.muted && l.strength > 0.0,
                    on_active_level,
                }
            })
            .collect();
        LayersInfo {
            active_layer: st.active_layer,
            active_level: self.active_level,
            layers,
        }
    }

    /// Add an empty morph layer on the active level and select it. Strokes on that level are
    /// then recorded into the layer until another layer or `none` is selected. Undoable.
    /// An empty `name` gets the default name `layer N`.
    pub fn add_layer(&mut self, name: &str) -> Result<LayersInfo, String> {
        let level = self.active_level;
        if !self.subtools[self.active_subtool]
            .layer_bases
            .contains_key(&level)
        {
            // First layer on this level: the current evaluated volume is the base.
            let base = self.levels[level].clone();
            self.subtools[self.active_subtool]
                .layer_bases
                .insert(level, base);
        }
        let before_layers = self.subtools[self.active_subtool].layers.clone();
        let before_active_layer = self.subtools[self.active_subtool].active_layer;
        let before_volume = self.levels[level].clone();
        let trimmed = name.trim();
        let layer_name = if trimmed.is_empty() {
            format!(
                "layer {}",
                self.subtools[self.active_subtool].layers.len() + 1
            )
        } else {
            trimmed.to_owned()
        };
        let layers = &mut self.subtools[self.active_subtool].layers;
        layers.push(Layer {
            name: layer_name.clone(),
            level,
            strength: 1.0,
            muted: false,
            deltas: BTreeMap::new(),
        });
        let idx = layers.len() - 1;
        self.subtools[self.active_subtool].active_layer = Some(idx);
        self.push_layers_entry(
            &format!("add layer {layer_name}"),
            before_layers,
            before_active_layer,
            before_volume,
            level,
        );
        Ok(self.layers_info())
    }

    /// Select layer `index` of the active subtool, or `None` to edit the base field again.
    /// Not undoable (selection only).
    pub fn select_layer(&mut self, index: Option<usize>) -> Result<LayersInfo, String> {
        if let Some(i) = index {
            let n = self.subtools[self.active_subtool].layers.len();
            if i >= n {
                return Err(format!(
                    "layer {i} does not exist (layers 0..{})",
                    n.saturating_sub(1)
                ));
            }
        }
        self.subtools[self.active_subtool].active_layer = index;
        Ok(self.layers_info())
    }

    /// Set the strength of layer `index` (-1.0 to 1.0) and re-evaluate its level. Undoable.
    pub fn set_layer_strength(
        &mut self,
        index: usize,
        strength: f32,
    ) -> Result<LayersInfo, String> {
        if !(strength.is_finite() && (-1.0..=1.0).contains(&strength)) {
            return Err("layer strength must be between -1.0 and 1.0".to_owned());
        }
        let (level, blocks) = {
            let l = self.subtools[self.active_subtool]
                .layers
                .get(index)
                .ok_or_else(|| format!("layer {index} does not exist"))?;
            (l.level, l.deltas.keys().copied().collect::<Vec<BCoord>>())
        };
        if level >= self.levels.len() {
            return Err(format!("layer {index} is on a level that no longer exists"));
        }
        let before_layers = self.subtools[self.active_subtool].layers.clone();
        let before_active_layer = self.subtools[self.active_subtool].active_layer;
        let before_volume = self.levels[level].clone();
        self.subtools[self.active_subtool].layers[index].strength = strength;
        self.reevaluate_layer_blocks(level, &blocks);
        let layer_name = self.subtools[self.active_subtool].layers[index]
            .name
            .clone();
        self.push_layers_entry(
            &format!("layer strength {layer_name} = {strength}"),
            before_layers,
            before_active_layer,
            before_volume,
            level,
        );
        Ok(self.layers_info())
    }

    /// Mute or unmute layer `index` and re-evaluate its level. Undoable.
    pub fn set_layer_muted(&mut self, index: usize, muted: bool) -> Result<LayersInfo, String> {
        let (level, blocks) = {
            let l = self.subtools[self.active_subtool]
                .layers
                .get(index)
                .ok_or_else(|| format!("layer {index} does not exist"))?;
            (l.level, l.deltas.keys().copied().collect::<Vec<BCoord>>())
        };
        if level >= self.levels.len() {
            return Err(format!("layer {index} is on a level that no longer exists"));
        }
        if self.subtools[self.active_subtool].layers[index].muted == muted {
            return Ok(self.layers_info());
        }
        let before_layers = self.subtools[self.active_subtool].layers.clone();
        let before_active_layer = self.subtools[self.active_subtool].active_layer;
        let before_volume = self.levels[level].clone();
        self.subtools[self.active_subtool].layers[index].muted = muted;
        self.reevaluate_layer_blocks(level, &blocks);
        let layer_name = self.subtools[self.active_subtool].layers[index]
            .name
            .clone();
        self.push_layers_entry(
            &format!(
                "{} layer {layer_name}",
                if muted { "mute" } else { "unmute" }
            ),
            before_layers,
            before_active_layer,
            before_volume,
            level,
        );
        Ok(self.layers_info())
    }

    /// Rename layer `index` (empty names are rejected). Not an edit of the field, so this is
    /// recorded in history for the layer list only. Undoable.
    pub fn rename_layer(&mut self, index: usize, name: &str) -> Result<LayersInfo, String> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err("layer name must not be empty".to_owned());
        }
        let n = self.subtools[self.active_subtool].layers.len();
        if index >= n {
            return Err(format!(
                "layer {index} does not exist (layers 0..{})",
                n.saturating_sub(1)
            ));
        }
        if self.subtools[self.active_subtool].layers[index].name == trimmed {
            return Ok(self.layers_info());
        }
        let level = self.subtools[self.active_subtool].layers[index].level;
        if level >= self.levels.len() {
            return Err(format!("layer {index} is on a level that no longer exists"));
        }
        let before_layers = self.subtools[self.active_subtool].layers.clone();
        let before_active_layer = self.subtools[self.active_subtool].active_layer;
        let before_volume = self.levels[level].clone();
        self.subtools[self.active_subtool].layers[index].name = trimmed.to_owned();
        self.push_layers_entry(
            &format!("rename layer {index} to {trimmed}"),
            before_layers,
            before_active_layer,
            before_volume,
            level,
        );
        Ok(self.layers_info())
    }

    /// Move layer `from` to position `to` in the layer stack (0-based, `to` within the
    /// current layer count). The selected layer follows its layer when it moves. Undoable.
    pub fn move_layer(&mut self, from: usize, to: usize) -> Result<LayersInfo, String> {
        let n = self.subtools[self.active_subtool].layers.len();
        if from >= n {
            return Err(format!(
                "layer {from} does not exist (layers 0..{})",
                n.saturating_sub(1)
            ));
        }
        if to >= n {
            return Err(format!(
                "target position {to} is outside 0..{}",
                n.saturating_sub(1)
            ));
        }
        if from == to {
            return Ok(self.layers_info());
        }
        let level = self.subtools[self.active_subtool].layers[from].level;
        if level >= self.levels.len() {
            return Err(format!("layer {from} is on a level that no longer exists"));
        }
        let before_layers = self.subtools[self.active_subtool].layers.clone();
        let before_active_layer = self.subtools[self.active_subtool].active_layer;
        let before_volume = self.levels[level].clone();
        let layer_name = self.subtools[self.active_subtool].layers[from].name.clone();
        {
            let st = &mut self.subtools[self.active_subtool];
            let layer = st.layers.remove(from);
            st.layers.insert(to, layer);
            st.active_layer = match st.active_layer {
                Some(a) if a == from => Some(to),
                Some(a) => {
                    let mut a = if a > from { a - 1 } else { a };
                    if a >= to {
                        a += 1;
                    }
                    Some(a)
                }
                None => None,
            };
        }
        self.push_layers_entry(
            &format!("move layer {layer_name} to {}", to + 1),
            before_layers,
            before_active_layer,
            before_volume,
            level,
        );
        Ok(self.layers_info())
    }

    /// Remove layer `index` and take its effect out of the level. Undoable.
    pub fn remove_layer(&mut self, index: usize) -> Result<LayersInfo, String> {
        let (level, name, blocks) = {
            let l = self.subtools[self.active_subtool]
                .layers
                .get(index)
                .ok_or_else(|| format!("layer {index} does not exist"))?;
            (
                l.level,
                l.name.clone(),
                l.deltas.keys().copied().collect::<Vec<BCoord>>(),
            )
        };
        if level >= self.levels.len() {
            return Err(format!("layer {index} is on a level that no longer exists"));
        }
        let before_layers = self.subtools[self.active_subtool].layers.clone();
        let before_active_layer = self.subtools[self.active_subtool].active_layer;
        let before_volume = self.levels[level].clone();
        {
            let st = &mut self.subtools[self.active_subtool];
            st.layers.remove(index);
            st.active_layer = match st.active_layer {
                Some(a) if a == index => None,
                Some(a) if a > index => Some(a - 1),
                other => other,
            };
        }
        self.reevaluate_layer_blocks(level, &blocks);
        if !self.subtools[self.active_subtool]
            .layers
            .iter()
            .any(|l| l.level == level)
        {
            self.subtools[self.active_subtool]
                .layer_bases
                .remove(&level);
        }
        self.push_layers_entry(
            &format!("remove layer {name}"),
            before_layers,
            before_active_layer,
            before_volume,
            level,
        );
        Ok(self.layers_info())
    }

    /// Bake layer `index`: its current visible effect becomes part of the base field and the
    /// layer is removed. Undoable.
    pub fn bake_layer(&mut self, index: usize) -> Result<LayersInfo, String> {
        let (level, name, eff, blocks) = {
            let l = self.subtools[self.active_subtool]
                .layers
                .get(index)
                .ok_or_else(|| format!("layer {index} does not exist"))?;
            (
                l.level,
                l.name.clone(),
                l.effective(),
                l.deltas.keys().copied().collect::<Vec<BCoord>>(),
            )
        };
        if level >= self.levels.len() {
            return Err(format!("layer {index} is on a level that no longer exists"));
        }
        let before_layers = self.subtools[self.active_subtool].layers.clone();
        let before_active_layer = self.subtools[self.active_subtool].active_layer;
        let before_volume = self.levels[level].clone();
        // Fold the visible effect into the base first: base += effective * delta.
        if eff != 0.0 {
            if let Some(mut base) = self.subtools[self.active_subtool]
                .layer_bases
                .get(&level)
                .cloned()
            {
                let deltas = &self.subtools[self.active_subtool].layers[index].deltas;
                for (b, d) in deltas {
                    let mut arr = base.block_values_at(*b);
                    for i in 0..BLOCK_POINTS {
                        if d[i] != 0.0 {
                            arr[i] = (arr[i] + d[i] * eff).clamp(-BAND, BAND);
                        }
                    }
                    base.put_block(*b, arr);
                }
                self.subtools[self.active_subtool]
                    .layer_bases
                    .insert(level, base);
            }
        }
        {
            let st = &mut self.subtools[self.active_subtool];
            st.layers.remove(index);
            st.active_layer = match st.active_layer {
                Some(a) if a == index => None,
                Some(a) if a > index => Some(a - 1),
                other => other,
            };
        }
        self.reevaluate_layer_blocks(level, &blocks);
        if !self.subtools[self.active_subtool]
            .layers
            .iter()
            .any(|l| l.level == level)
        {
            self.subtools[self.active_subtool]
                .layer_bases
                .remove(&level);
        }
        self.push_layers_entry(
            &format!("bake layer {name}"),
            before_layers,
            before_active_layer,
            before_volume,
            level,
        );
        Ok(self.layers_info())
    }

    // ---------------- UV sets and seams ----------------

    /// Number of UV sets on the active subtool.
    pub fn uv_set_count(&self) -> usize {
        self.subtools[self.active_subtool].uv_sets.len()
    }

    /// Every UV set of the active subtool.
    pub fn uv_sets(&self) -> &[UvLayout] {
        &self.subtools[self.active_subtool].uv_sets
    }

    /// Index of the active UV set (0 when there is none).
    pub fn active_uv_set(&self) -> usize {
        let st = &self.subtools[self.active_subtool];
        st.active_uv_set.min(st.uv_sets.len().saturating_sub(1))
    }

    /// UV layout of the active UV set of the active subtool, if it has one.
    pub fn uv_layout(&self) -> Option<&UvLayout> {
        let st = &self.subtools[self.active_subtool];
        st.uv_sets.get(st.active_uv_set)
    }

    /// UV layout at a specific set index of the active subtool.
    pub fn uv_layout_at(&self, index: usize) -> Option<&UvLayout> {
        self.subtools[self.active_subtool].uv_sets.get(index)
    }

    /// Summary of every UV set of the active subtool.
    pub fn uv_sets_info(&self) -> UvSetsInfo {
        let st = &self.subtools[self.active_subtool];
        let active = self.active_uv_set();
        UvSetsInfo {
            active,
            count: st.uv_sets.len(),
            sets: st
                .uv_sets
                .iter()
                .enumerate()
                .map(|(index, l)| UvSetInfo {
                    index,
                    active: index == active,
                    islands: l.islands.len(),
                    vertices: l.vertices,
                    triangles: l.triangles,
                    coverage: l.coverage,
                    angle_distortion: l.angle_distortion,
                    texel_density: l.texel_density,
                    tiles: l
                        .tiles_used()
                        .into_iter()
                        .map(crate::uv::udim_label)
                        .collect(),
                    active_tile: l.active_tile,
                })
                .collect(),
        }
    }

    fn push_uv_entry(
        &mut self,
        label: &str,
        before: Vec<UvLayout>,
        before_active: usize,
        after: Vec<UvLayout>,
        after_active: usize,
    ) {
        self.push_entry(Entry::Uv {
            label: label.to_owned(),
            subtool: self.active_subtool,
            before,
            before_active,
            after,
            after_active,
        });
        self.total_steps += 1;
    }

    /// Store a UV layout in the active set of the active subtool (creates set 0 when there is
    /// none, otherwise replaces the active set). Undoable.
    pub fn set_uv_layout(&mut self, layout: UvLayout) -> Result<(), String> {
        if layout.is_empty() {
            return Err("cannot store an empty UV layout".to_owned());
        }
        let subtool = self.active_subtool;
        let before = self.subtools[subtool].uv_sets.clone();
        let before_active = self.subtools[subtool].active_uv_set;
        let mut after = before.clone();
        let mut after_active = before_active;
        if after.is_empty() {
            after.push(layout);
            after_active = 0;
        } else {
            after_active = after_active.min(after.len() - 1);
            after[after_active] = layout;
        }
        self.subtools[subtool].uv_sets = after.clone();
        self.subtools[subtool].active_uv_set = after_active;
        self.push_uv_entry("unwrap UVs", before, before_active, after, after_active);
        Ok(())
    }

    /// Store a UV layout in set `index` of the active subtool, creating it when `index` is the
    /// next free slot. Undoable.
    pub fn set_uv_layout_at(&mut self, index: usize, layout: UvLayout) -> Result<(), String> {
        if layout.is_empty() {
            return Err("cannot store an empty UV layout".to_owned());
        }
        let subtool = self.active_subtool;
        let before = self.subtools[subtool].uv_sets.clone();
        let before_active = self.subtools[subtool].active_uv_set;
        if index > before.len() {
            return Err(format!(
                "UV set {index} is out of range (the subtool has {} set(s))",
                before.len()
            ));
        }
        let mut after = before.clone();
        if index == after.len() {
            after.push(layout);
        } else {
            after[index] = layout;
        }
        let after_active = index;
        self.subtools[subtool].uv_sets = after.clone();
        self.subtools[subtool].active_uv_set = after_active;
        self.push_uv_entry(
            &format!("unwrap UV set {index}"),
            before,
            before_active,
            after,
            after_active,
        );
        Ok(())
    }

    /// Append a new UV set to the active subtool and make it active. Undoable.
    pub fn add_uv_set(&mut self, layout: UvLayout) -> Result<usize, String> {
        if layout.is_empty() {
            return Err("cannot store an empty UV layout".to_owned());
        }
        let subtool = self.active_subtool;
        let before = self.subtools[subtool].uv_sets.clone();
        let before_active = self.subtools[subtool].active_uv_set;
        let index = before.len();
        let mut after = before.clone();
        after.push(layout);
        self.subtools[subtool].uv_sets = after.clone();
        self.subtools[subtool].active_uv_set = index;
        self.push_uv_entry(
            &format!("add UV set {index}"),
            before,
            before_active,
            after,
            index,
        );
        Ok(index)
    }

    /// Make UV set `index` the active set (the set that export and baking use by default).
    /// Returns the previous index. Undoable.
    pub fn activate_uv_set(&mut self, index: usize) -> Result<usize, String> {
        let subtool = self.active_subtool;
        let count = self.subtools[subtool].uv_sets.len();
        if index >= count {
            return Err(format!(
                "UV set {index} is out of range (the subtool has {count} set(s))"
            ));
        }
        let before_active = self.subtools[subtool].active_uv_set;
        if before_active == index {
            return Ok(before_active);
        }
        let before = self.subtools[subtool].uv_sets.clone();
        self.subtools[subtool].active_uv_set = index;
        self.push_uv_entry(
            &format!("activate UV set {index}"),
            before.clone(),
            before_active,
            before,
            index,
        );
        Ok(before_active)
    }

    /// Remove UV set `index` from the active subtool. Undoable.
    pub fn remove_uv_set(&mut self, index: usize) -> Result<(), String> {
        let subtool = self.active_subtool;
        let before = self.subtools[subtool].uv_sets.clone();
        let before_active = self.subtools[subtool].active_uv_set;
        if index >= before.len() {
            return Err(format!(
                "UV set {index} is out of range (the subtool has {} set(s))",
                before.len()
            ));
        }
        let mut after = before.clone();
        after.remove(index);
        let after_active = if after.is_empty() {
            0
        } else if before_active > index {
            before_active - 1
        } else {
            before_active.min(after.len() - 1)
        };
        self.subtools[subtool].uv_sets = after.clone();
        self.subtools[subtool].active_uv_set = after_active;
        self.push_uv_entry(
            &format!("remove UV set {index}"),
            before,
            before_active,
            after,
            after_active,
        );
        Ok(())
    }

    /// Remove every UV set of the active subtool. Undoable.
    pub fn clear_uv_layout(&mut self) -> Result<(), String> {
        let subtool = self.active_subtool;
        if self.subtools[subtool].uv_sets.is_empty() {
            return Ok(());
        }
        let before = self.subtools[subtool].uv_sets.clone();
        let before_active = self.subtools[subtool].active_uv_set;
        self.subtools[subtool].uv_sets.clear();
        self.subtools[subtool].active_uv_set = 0;
        self.push_uv_entry("clear UVs", before, before_active, Vec::new(), 0);
        Ok(())
    }

    /// Replace the active UV set with an edited layout (island move, rotate, scale, pack or
    /// tile assignment) as one undo step. The layout must not be empty and must describe the
    /// same mesh as the set it replaces.
    pub fn replace_active_uv_layout(
        &mut self,
        layout: UvLayout,
        label: &str,
    ) -> Result<(), String> {
        if layout.is_empty() {
            return Err("cannot store an empty UV layout".to_owned());
        }
        let subtool = self.active_subtool;
        let before = self.subtools[subtool].uv_sets.clone();
        let before_active = self.subtools[subtool].active_uv_set;
        let index = self.active_uv_set();
        let Some(current) = before.get(index) else {
            return Err("the active subtool has no UV layout to edit: unwrap first".to_owned());
        };
        if current.triangles != layout.triangles || current.vertices != layout.vertices {
            return Err(format!(
                "edited UV layout ({}/{} vertices/triangles) does not match the active set ({}/{}): unwrap again",
                layout.vertices, layout.triangles, current.vertices, current.triangles
            ));
        }
        let mut after = before.clone();
        after[index] = layout;
        self.subtools[subtool].uv_sets = after.clone();
        self.subtools[subtool].active_uv_set = index;
        self.push_uv_entry(label, before, before_active, after, index);
        Ok(())
    }

    /// Select the active UDIM tile of the active UV set (0 = UDIM 1001, up to 99 = UDIM
    /// 1100). Returns the previous tile. Undoable.
    pub fn activate_uv_tile(&mut self, tile: u32) -> Result<u32, String> {
        if tile >= crate::uv::MAX_UDIM_TILES {
            return Err(format!(
                "tile {tile} is outside 0..{}",
                crate::uv::MAX_UDIM_TILES - 1
            ));
        }
        let subtool = self.active_subtool;
        let index = self.active_uv_set();
        let Some(current) = self.subtools[subtool].uv_sets.get(index) else {
            return Err("the active subtool has no UV layout: unwrap first".to_owned());
        };
        let before_tile = current.active_tile;
        if before_tile == tile {
            return Ok(before_tile);
        }
        let before = self.subtools[subtool].uv_sets.clone();
        let mut after = before.clone();
        after[index].active_tile = tile;
        self.subtools[subtool].uv_sets = after.clone();
        self.push_uv_entry(
            &format!("activate UV tile {}", crate::uv::udim_label(tile)),
            before,
            index,
            after,
            index,
        );
        Ok(before_tile)
    }

    // ---------------- Painted bake margins and editable cage mesh (v1.9.0) ----------------

    /// Painted per-vertex bake margins of the active subtool (`NaN` = unpainted).
    pub fn bake_margins(&self) -> &[f32] {
        &self.subtools[self.active_subtool].bake_margins
    }

    /// Edited cage mesh positions of the active subtool (empty = automatic offset shell).
    pub fn cage_mesh(&self) -> &[[f32; 3]] {
        &self.subtools[self.active_subtool].cage
    }

    /// Summary of the edited cage mesh of the active subtool.
    pub fn cage_info(&self) -> CageInfo {
        let cage = &self.subtools[self.active_subtool].cage;
        CageInfo {
            enabled: !cage.is_empty(),
            vertices: cage.len(),
        }
    }

    /// Summary of the painted bake margins of the active subtool. `fallback` is the margin
    /// that unpainted vertices use.
    pub fn bake_margin_info(&self, fallback: f32) -> BakeMarginInfo {
        let margins = &self.subtools[self.active_subtool].bake_margins;
        let mut painted = 0usize;
        let mut min = f32::INFINITY;
        let mut max = f32::NEG_INFINITY;
        let mut sum = 0.0f64;
        for &m in margins {
            if m.is_nan() {
                continue;
            }
            painted += 1;
            min = min.min(m);
            max = max.max(m);
            sum += m as f64;
        }
        BakeMarginInfo {
            vertices: margins.len(),
            painted,
            unpainted: margins.len() - painted,
            fallback,
            min: if painted > 0 { min } else { 0.0 },
            max: if painted > 0 { max } else { 0.0 },
            mean: if painted > 0 {
                (sum / painted as f64) as f32
            } else {
                0.0
            },
        }
    }

    /// Paint (`value = Some(margin)`) or erase (`value = None`) the per-vertex bake margin
    /// of the active subtool inside the brush: every vertex of `positions` within `radius`
    /// world units of any brush point is blended toward `value` by a quadratic falloff
    /// `(1 - d / radius)^2`; erase sets the vertices inside the brush back to unpainted
    /// (`NaN`, which uses the fallback). `fallback` is the margin unpainted vertices use; it
    /// must stay in `MIN_CAGE_MARGIN..=MAX_CAGE_MARGIN`. The margin vector is resized to the
    /// mesh when the mesh changed since the last paint. Undoable.
    #[allow(clippy::too_many_arguments)]
    pub fn paint_bake_margins(
        &mut self,
        positions: &[[f32; 3]],
        points: &[[f32; 3]],
        radius: f32,
        value: Option<f32>,
        fallback: f32,
    ) -> Result<BakeMarginPaint, String> {
        use crate::bake::{MAX_CAGE_MARGIN, MIN_CAGE_MARGIN};
        if positions.is_empty() {
            return Err("the active subtool has no mesh to paint margins on".to_owned());
        }
        if points.is_empty() {
            return Err("the margin brush needs at least one point".to_owned());
        }
        if !(radius.is_finite() && radius > 0.0) {
            return Err("margin brush radius must be a finite number > 0".to_owned());
        }
        if points.iter().any(|p| p.iter().any(|c| !c.is_finite())) {
            return Err("margin brush points must be finite".to_owned());
        }
        if !(fallback.is_finite() && (MIN_CAGE_MARGIN..=MAX_CAGE_MARGIN).contains(&fallback)) {
            return Err(format!(
                "fallback bake margin {fallback:.3} is outside {MIN_CAGE_MARGIN}..={MAX_CAGE_MARGIN}"
            ));
        }
        if let Some(v) = value {
            if !(v.is_finite() && (MIN_CAGE_MARGIN..=MAX_CAGE_MARGIN).contains(&v)) {
                return Err(format!(
                    "painted bake margin {v:.3} is outside {MIN_CAGE_MARGIN}..={MAX_CAGE_MARGIN}"
                ));
            }
        }
        let subtool = self.active_subtool;
        let before = self.subtools[subtool].bake_margins.clone();
        let mut after = if before.len() == positions.len() {
            before.clone()
        } else {
            vec![f32::NAN; positions.len()]
        };
        let r2 = radius * radius;
        let action = if value.is_some() { "paint" } else { "erase" };
        let mut touched = 0usize;
        let mut erased = 0usize;
        for (v, p) in positions.iter().enumerate() {
            let mut best = 0.0f32;
            for q in points {
                let d2 = (q[0] - p[0]).powi(2) + (q[1] - p[1]).powi(2) + (q[2] - p[2]).powi(2);
                if d2 < r2 {
                    let w = 1.0 - (d2 / r2).sqrt();
                    best = best.max(w * w);
                }
            }
            if best <= 0.01 {
                continue;
            }
            touched += 1;
            match value {
                Some(target) => {
                    let old = if after[v].is_nan() {
                        fallback
                    } else {
                        after[v]
                    };
                    after[v] = (old * (1.0 - best) + target * best)
                        .clamp(MIN_CAGE_MARGIN, MAX_CAGE_MARGIN);
                }
                None => {
                    if !after[v].is_nan() {
                        erased += 1;
                        after[v] = f32::NAN;
                    }
                }
            }
        }
        let painted = after.iter().filter(|m| !m.is_nan()).count();
        let changed = before.len() != after.len()
            || before
                .iter()
                .zip(after.iter())
                .any(|(a, b)| !(a.is_nan() && b.is_nan()) && a != b);
        if changed {
            self.subtools[subtool].bake_margins = after.clone();
            self.push_entry(Entry::BakeMargins {
                label: format!("{action} bake margins"),
                subtool,
                before,
                after,
            });
            self.total_steps += 1;
        }
        Ok(BakeMarginPaint {
            action: action.to_owned(),
            touched,
            painted,
            erased,
            vertices: positions.len(),
        })
    }

    /// Remove every painted bake margin of the active subtool (vertices fall back to the
    /// default margin). Undoable.
    pub fn clear_bake_margins(&mut self) -> Result<BakeMarginPaint, String> {
        let subtool = self.active_subtool;
        let before = self.subtools[subtool].bake_margins.clone();
        let vertices = before.len();
        let erased = before.iter().filter(|m| !m.is_nan()).count();
        if !before.is_empty() {
            self.subtools[subtool].bake_margins.clear();
            self.push_entry(Entry::BakeMargins {
                label: "clear bake margins".to_owned(),
                subtool,
                before,
                after: Vec::new(),
            });
            self.total_steps += 1;
        }
        Ok(BakeMarginPaint {
            action: "clear".to_owned(),
            touched: 0,
            painted: 0,
            erased,
            vertices,
        })
    }

    /// Store an edited cage mesh (one position per low mesh vertex, mesh vertex order) for
    /// the active subtool as one undo step. Undoable.
    pub fn set_cage_mesh(
        &mut self,
        positions: Vec<[f32; 3]>,
        label: &str,
    ) -> Result<CageInfo, String> {
        if positions.is_empty() {
            return Err("a cage mesh needs at least one vertex".to_owned());
        }
        if positions.iter().any(|p| p.iter().any(|c| !c.is_finite())) {
            return Err("the cage mesh has a non-finite vertex position".to_owned());
        }
        let subtool = self.active_subtool;
        let before = self.subtools[subtool].cage.clone();
        if before == positions {
            return Ok(self.cage_info());
        }
        self.subtools[subtool].cage = positions.clone();
        self.push_entry(Entry::Cage {
            label: label.to_owned(),
            subtool,
            before,
            after: positions,
        });
        self.total_steps += 1;
        Ok(self.cage_info())
    }

    /// Reset the cage mesh of the active subtool to the automatic offset shell (clears the
    /// stored cage mesh). Undoable.
    pub fn clear_cage_mesh(&mut self) -> Result<CageInfo, String> {
        let subtool = self.active_subtool;
        let before = self.subtools[subtool].cage.clone();
        if before.is_empty() {
            return Ok(self.cage_info());
        }
        self.subtools[subtool].cage.clear();
        self.push_entry(Entry::Cage {
            label: "reset cage mesh".to_owned(),
            subtool,
            before,
            after: Vec::new(),
        });
        self.total_steps += 1;
        Ok(self.cage_info())
    }

    /// Manually painted seam segments of the active subtool (world space).
    pub fn seams(&self) -> &[[[f32; 3]; 2]] {
        &self.subtools[self.active_subtool].seams
    }

    /// Summary of the painted seams of the active subtool.
    pub fn seams_info(&self) -> SeamInfo {
        let seams = &self.subtools[self.active_subtool].seams;
        let total_length: f32 = seams
            .iter()
            .map(|s| (Vec3::from_array(s[1]) - Vec3::from_array(s[0])).length())
            .sum();
        SeamInfo {
            segments: seams.len(),
            total_length,
        }
    }

    /// Add seam segments to the active subtool, skipping duplicates (same two endpoints in
    /// either order within 1e-3 world units) and zero-length segments. Undoable. Unwrap uses
    /// every painted seam as a cut edge when the unwrap options keep seams (`keep_seams`).
    pub fn add_seams(&mut self, segments: &[[[f32; 3]; 2]]) -> Result<SeamStats, String> {
        let subtool = self.active_subtool;
        let before = self.subtools[subtool].seams.clone();
        let mut after = before.clone();
        let key = |p: [f32; 3]| -> [i64; 3] {
            [
                (p[0] as f64 * 1000.0).round() as i64,
                (p[1] as f64 * 1000.0).round() as i64,
                (p[2] as f64 * 1000.0).round() as i64,
            ]
        };
        let mut seen: std::collections::HashSet<([i64; 3], [i64; 3])> = after
            .iter()
            .map(|s| {
                let (a, b) = (key(s[0]), key(s[1]));
                if a <= b {
                    (a, b)
                } else {
                    (b, a)
                }
            })
            .collect();
        let mut added = 0usize;
        for seg in segments {
            let a = Vec3::from_array(seg[0]);
            let b = Vec3::from_array(seg[1]);
            if !a.is_finite() || !b.is_finite() || (b - a).length() < 1e-5 {
                continue;
            }
            let (ka, kb) = (key(seg[0]), key(seg[1]));
            let k = if ka <= kb { (ka, kb) } else { (kb, ka) };
            if !seen.insert(k) {
                continue;
            }
            after.push(*seg);
            added += 1;
        }
        if added > 0 {
            self.subtools[subtool].seams = after.clone();
            self.push_entry(Entry::Seams {
                label: "paint seams".to_owned(),
                subtool,
                before,
                after,
            });
            self.total_steps += 1;
        }
        let info = self.seams_info();
        Ok(SeamStats {
            action: "paint".to_owned(),
            segments: info.segments,
            added,
            total_length: info.total_length,
        })
    }

    /// Remove every painted seam of the active subtool. Undoable.
    pub fn clear_seams(&mut self) -> Result<SeamStats, String> {
        let subtool = self.active_subtool;
        let before = self.subtools[subtool].seams.clone();
        if before.is_empty() {
            return Ok(SeamStats {
                action: "clear".to_owned(),
                segments: 0,
                added: 0,
                total_length: 0.0,
            });
        }
        let removed = before.len();
        self.subtools[subtool].seams.clear();
        self.push_entry(Entry::Seams {
            label: "clear seams".to_owned(),
            subtool,
            before,
            after: Vec::new(),
        });
        self.total_steps += 1;
        Ok(SeamStats {
            action: "clear".to_owned(),
            segments: 0,
            added: removed,
            total_length: 0.0,
        })
    }

    // ---------------- Lasso and soft selection ----------------

    fn selection_cells_and_blocks(&self) -> (usize, usize, usize) {
        let vol = &self.levels[self.active_level];
        let mut selected = 0usize;
        let mut full = 0usize;
        let mut band = 0usize;
        for b in vol.active_coords() {
            let Some(data) = vol.active_block(b) else {
                continue;
            };
            let sel = vol.selection_block_at(b);
            for lx in 0..8i32 {
                for ly in 0..8i32 {
                    for lz in 0..8i32 {
                        let idx = li(lx, ly, lz);
                        if data[idx].abs() > BAND {
                            continue;
                        }
                        band += 1;
                        if let Some(s) = &sel {
                            let v = s[idx];
                            if v > 0 {
                                selected += 1;
                            }
                            if v == 255 {
                                full += 1;
                            }
                        }
                    }
                }
            }
        }
        let _ = (selected, full, band);
        (selected, full, band)
    }

    /// Summary of the lasso selection of the active level.
    pub fn selection_info(&self) -> SelectionInfo {
        let (selected_cells, full_cells, band_cells) = self.selection_cells_and_blocks();
        SelectionInfo {
            selected_cells,
            full_cells,
            band_cells,
            selection_blocks: self.levels[self.active_level].selection_block_count(),
        }
    }

    /// Apply new selection blocks to the active level as one undo step. Returns the number of
    /// changed cells and blocks. `target` maps a block to its final selection array (all
    /// zeros = no block).
    fn apply_selection_blocks(
        &mut self,
        label: &str,
        target: BTreeMap<BCoord, [u8; BLOCK_POINTS]>,
    ) -> Result<(usize, usize), String> {
        let vol = self.levels[self.active_level].clone();
        let mut coords: Vec<BCoord> = vol.selection_coords();
        for &b in target.keys() {
            if !coords.contains(&b) {
                coords.push(b);
            }
        }
        coords.sort_unstable();
        let mut before = BlockSnapshot::default();
        let mut after = BlockSnapshot::default();
        let mut level = vol.clone();
        let mut cells = 0usize;
        let mut blocks = 0usize;
        for b in coords {
            let old = vol.selection_block_at(b);
            let new_arr = target.get(&b).copied();
            let new_clean = new_arr.filter(|a| a.iter().any(|&v| v != 0));
            let old_arr = old.as_ref().map(|o| **o);
            if old_arr == new_clean {
                continue;
            }
            if let (Some(o), Some(n)) = (old_arr.as_ref(), new_clean.as_ref()) {
                cells += o.iter().zip(n.iter()).filter(|(a, b)| a != b).count();
            } else {
                let arr = old_arr.as_ref().or(new_clean.as_ref());
                if let Some(a) = arr {
                    cells += a.iter().filter(|&&v| v != 0).count();
                }
            }
            before.selections.push((b, old));
            let boxed = new_clean.map(Box::new);
            after.selections.push((b, boxed.clone()));
            level.set_selection_block(b, boxed);
            blocks += 1;
        }
        if blocks > 0 {
            let lvl = self.active_level;
            self.levels[lvl] = level;
            self.sync_active();
            self.push_entry(Entry::Snapshots {
                label: label.to_owned(),
                subtool: self.active_subtool,
                level: lvl,
                before,
                after,
                higher: Vec::new(),
            });
            self.total_steps += 1;
        }
        Ok((cells, blocks))
    }

    /// Lasso select on the active level. `points` is a closed world-space loop (at least three
    /// points); points snap to the surface when a surface is near. The loop is projected on
    /// the plane fitted to it (Newell normal) and every surface-band cell whose projected
    /// position falls inside the polygon is selected. `feather` is the ramp width in world
    /// units from the polygon edge inward (0 = hard edge). `mode` replaces, adds to or
    /// subtracts from the current selection. Undoable. Returns the cells inside the lasso and
    /// the changed cells.
    pub fn lasso_select(
        &mut self,
        points: &[Vec3],
        mode: SelectMode,
        feather: f32,
    ) -> Result<SelectStats, String> {
        if !(feather.is_finite() && feather >= 0.0) {
            return Err("lasso feather must be zero or positive".to_owned());
        }
        let vol = self.levels[self.active_level].clone();
        let snapped: Vec<Vec3> = points
            .iter()
            .map(|&p| vol.snap_world(p).unwrap_or(p))
            .collect();
        let lasso = Lasso::new(&snapped)?;
        let mut coords: Vec<BCoord> = vol.active_coords();
        if mode == SelectMode::Replace {
            for b in vol.selection_coords() {
                if !coords.contains(&b) {
                    coords.push(b);
                }
            }
        }
        coords.sort_unstable();
        let mut target: BTreeMap<BCoord, [u8; BLOCK_POINTS]> = BTreeMap::new();
        let mut inside_cells = 0usize;
        for b in coords {
            let data = vol.active_block(b);
            let old = vol
                .selection_block_at(b)
                .map(|o| *o)
                .unwrap_or([0u8; BLOCK_POINTS]);
            let mut arr = if mode == SelectMode::Replace {
                [0u8; BLOCK_POINTS]
            } else {
                old
            };
            if let Some(data) = data {
                let base = [b[0] * BLOCK, b[1] * BLOCK, b[2] * BLOCK];
                for lx in 0..8i32 {
                    for ly in 0..8i32 {
                        for lz in 0..8i32 {
                            let idx = li(lx, ly, lz);
                            if data[idx].abs() > BAND {
                                continue;
                            }
                            let gw = vol.grid_to_world(Vec3::new(
                                (base[0] + lx) as f32,
                                (base[1] + ly) as f32,
                                (base[2] + lz) as f32,
                            ));
                            let Some(w) = lasso.weight(gw, feather) else {
                                continue;
                            };
                            inside_cells += 1;
                            let w8 = (w * 255.0 + 0.5) as u8;
                            match mode {
                                SelectMode::Replace | SelectMode::Add => {
                                    if w8 > arr[idx] {
                                        arr[idx] = w8;
                                    }
                                }
                                SelectMode::Subtract => {
                                    let keep = old[idx] as f32 * (1.0 - w);
                                    arr[idx] = keep.round().clamp(0.0, 255.0) as u8;
                                }
                            }
                        }
                    }
                }
            }
            if arr.iter().any(|&v| v != 0) {
                target.insert(b, arr);
            }
        }
        // Replace clears selection blocks that lie outside the active band too.
        let (cells, blocks_changed) = self.apply_selection_blocks("lasso select", target)?;
        let info = self.selection_info();
        Ok(SelectStats {
            mode: mode.name().to_owned(),
            inside_cells,
            cells,
            blocks_changed,
            selected_cells: info.selected_cells,
            selection_blocks: info.selection_blocks,
        })
    }

    /// Select every surface-band cell of the active level with the full weight. Undoable.
    pub fn select_all(&mut self) -> Result<SelectionInfo, String> {
        let vol = self.levels[self.active_level].clone();
        let mut target: BTreeMap<BCoord, [u8; BLOCK_POINTS]> = BTreeMap::new();
        for b in vol.active_coords() {
            let Some(data) = vol.active_block(b) else {
                continue;
            };
            let mut arr = [0u8; BLOCK_POINTS];
            let mut any = false;
            for lx in 0..8i32 {
                for ly in 0..8i32 {
                    for lz in 0..8i32 {
                        let idx = li(lx, ly, lz);
                        if data[idx].abs() <= BAND {
                            arr[idx] = 255;
                            any = true;
                        }
                    }
                }
            }
            if any {
                target.insert(b, arr);
            }
        }
        self.apply_selection_blocks("select all", target)?;
        Ok(self.selection_info())
    }

    /// Clear the lasso selection of the active level. Undoable.
    pub fn clear_selection(&mut self) -> Result<SelectionInfo, String> {
        self.apply_selection_blocks("clear selection", BTreeMap::new())?;
        Ok(self.selection_info())
    }

    /// Copy the lasso selection of the active level into the protection mask (mask = selection,
    /// cell for cell; unselected cells become unmasked). Undoable.
    pub fn selection_to_mask(&mut self) -> Result<MaskStats, String> {
        let vol = self.levels[self.active_level].clone();
        let mut coords: Vec<BCoord> = vol.mask_coords();
        for b in vol.selection_coords() {
            if !coords.contains(&b) {
                coords.push(b);
            }
        }
        coords.sort_unstable();
        let mut before = BlockSnapshot::default();
        let mut after = BlockSnapshot::default();
        let mut level = vol.clone();
        let mut protected = 0usize;
        let mut blocks = 0usize;
        for b in coords {
            let old = vol.mask_block_at(b);
            let sel = vol
                .selection_block_at(b)
                .map(|s| *s)
                .unwrap_or([0u8; BLOCK_POINTS]);
            // Only the 8x8x8 surface-cube cells count for masks, like `mask_all`.
            let mut trimmed = [0u8; BLOCK_POINTS];
            for lx in 0..8i32 {
                for ly in 0..8i32 {
                    for lz in 0..8i32 {
                        let idx = li(lx, ly, lz);
                        trimmed[idx] = sel[idx];
                    }
                }
            }
            let new = if trimmed.iter().any(|&v| v != 0) {
                Some(Box::new(trimmed))
            } else {
                None
            };
            let old_arr = old.as_ref().map(|o| **o);
            let new_arr = new.as_ref().map(|n| **n);
            if old_arr == new_arr {
                continue;
            }
            before.masks.push((b, old));
            after.masks.push((b, new.clone()));
            level.set_mask_block(b, new);
            blocks += 1;
        }
        for b in level.mask_coords() {
            let m = level.mask_block_at(b).expect("mask block");
            protected += m.iter().filter(|&&v| v != 0).count();
        }
        if blocks > 0 {
            let lvl = self.active_level;
            self.levels[lvl] = level;
            self.sync_active();
            self.push_entry(Entry::Snapshots {
                label: "selection to mask".to_owned(),
                subtool: self.active_subtool,
                level: lvl,
                before,
                after,
                higher: Vec::new(),
            });
            self.total_steps += 1;
        }
        Ok(MaskStats {
            action: "selection_to_mask".to_owned(),
            protected_cells: protected,
            mask_blocks: blocks,
        })
    }

    /// Copy the protection mask of the active level into the lasso selection (selection = mask,
    /// cell for cell). Undoable.
    pub fn mask_to_selection(&mut self) -> Result<MaskStats, String> {
        let vol = self.levels[self.active_level].clone();
        let mut target: BTreeMap<BCoord, [u8; BLOCK_POINTS]> = BTreeMap::new();
        for b in vol.mask_coords() {
            let m = vol.mask_block_at(b).expect("mask block");
            let mut trimmed = [0u8; BLOCK_POINTS];
            for lx in 0..8i32 {
                for ly in 0..8i32 {
                    for lz in 0..8i32 {
                        let idx = li(lx, ly, lz);
                        trimmed[idx] = m[idx];
                    }
                }
            }
            if trimmed.iter().any(|&v| v != 0) {
                target.insert(b, trimmed);
            }
        }
        self.apply_selection_blocks("mask to selection", target)?;
        let info = self.selection_info();
        Ok(MaskStats {
            action: "mask_to_selection".to_owned(),
            protected_cells: info.selected_cells,
            mask_blocks: info.selection_blocks,
        })
    }

    // ---------------- Polygroups and masks ----------------

    /// Paint polygroup `group` (1..=255) into surface cells within `radius` of each point.
    /// Points snap to the surface and repeat under the document symmetry (mirror planes and
    /// radial copies). Undoable. Returns the number of cells painted.
    pub fn paint_group(
        &mut self,
        points: &[Vec3],
        radius: f32,
        group: u8,
    ) -> Result<GroupStats, String> {
        if group == 0 {
            return Err("polygroup id must be 1 to 255 (0 means ungrouped)".to_owned());
        }
        if points.is_empty() {
            return Err("polygroup stroke has no points".to_owned());
        }
        if !(radius.is_finite() && radius > 0.0) {
            return Err("polygroup radius must be positive".to_owned());
        }
        let vol = self.levels[self.active_level].clone();
        let sym = self.symmetry();
        let mut changed: BTreeMap<BCoord, [u8; BLOCK_POINTS]> = BTreeMap::new();
        let mut cells = 0usize;
        let mut centers: Vec<Vec3> = Vec::with_capacity(points.len());
        for &raw in points {
            let p = vol.snap_world(raw).unwrap_or(raw);
            for q in sym.images(p) {
                centers.push(q);
            }
        }
        for p in centers {
            let g = vol.world_to_grid(p);
            let r = radius * vol.res;
            for b in vol.blocks_in_grid_sphere(g, r) {
                let Some(data) = vol.active_block(b) else {
                    continue;
                };
                let base = [b[0] * BLOCK, b[1] * BLOCK, b[2] * BLOCK];
                let entry = changed.entry(b).or_insert_with(|| {
                    *vol.group_block_at(b)
                        .unwrap_or_else(|| Box::new([0u8; BLOCK_POINTS]))
                });
                for lx in 0..8i32 {
                    for ly in 0..8i32 {
                        for lz in 0..8i32 {
                            let idx = li(lx, ly, lz);
                            if data[idx].abs() > BAND {
                                continue;
                            }
                            if entry[idx] == group {
                                continue;
                            }
                            let gp = [base[0] + lx, base[1] + ly, base[2] + lz];
                            let d = Vec3::new(gp[0] as f32, gp[1] as f32, gp[2] as f32) - g;
                            if d.length_squared() <= r * r {
                                entry[idx] = group;
                                cells += 1;
                            }
                        }
                    }
                }
            }
        }
        let blocks_changed = changed.len();
        if blocks_changed > 0 {
            let mut before = BlockSnapshot::default();
            let mut after = BlockSnapshot::default();
            let mut level = self.levels[self.active_level].clone();
            for (b, arr) in changed {
                before.groups.push((b, vol.group_block_at(b)));
                let boxed = Box::new(arr);
                after.groups.push((b, Some(boxed.clone())));
                level.set_group_block(b, Some(boxed));
            }
            let lvl = self.active_level;
            self.levels[lvl] = level;
            self.sync_active();
            self.push_entry(Entry::Snapshots {
                label: format!("paint polygroup {group}"),
                subtool: self.active_subtool,
                level: lvl,
                before,
                after,
                higher: Vec::new(),
            });
            self.total_steps += 1;
        }
        Ok(GroupStats {
            group,
            cells,
            blocks_changed,
        })
    }

    /// Assign polygroup `group` to every surface cell of the active level (a region fill of
    /// the connected surface). The seed must be near the surface and is snapped to it.
    /// Undoable. Returns the number of cells assigned.
    pub fn fill_group(&mut self, seed: Vec3, group: u8) -> Result<GroupStats, String> {
        if group == 0 {
            return Err("polygroup id must be 1 to 255 (0 means ungrouped)".to_owned());
        }
        let vol = self.levels[self.active_level].clone();
        let snapped = vol
            .snap_world(seed)
            .ok_or_else(|| "fill group: no surface near the seed point".to_owned())?;
        let g = vol.world_to_grid(snapped);
        let near = vol.blocks_in_grid_sphere(g, (BAND + 2.0).sqrt() + 4.0);
        if !near.iter().any(|b| vol.has_active(*b)) {
            return Err("fill group: no surface near the seed point".to_owned());
        }
        let mut before = BlockSnapshot::default();
        let mut after = BlockSnapshot::default();
        let mut level = vol.clone();
        let mut cells = 0usize;
        let mut blocks = 0usize;
        for b in vol.active_coords() {
            let Some(data) = vol.active_block(b) else {
                continue;
            };
            let old = vol.group_block_at(b);
            let mut arr = *old.clone().unwrap_or_else(|| Box::new([0u8; BLOCK_POINTS]));
            let mut any = false;
            for lx in 0..8i32 {
                for ly in 0..8i32 {
                    for lz in 0..8i32 {
                        let idx = li(lx, ly, lz);
                        if data[idx].abs() <= BAND && arr[idx] != group {
                            arr[idx] = group;
                            cells += 1;
                            any = true;
                        }
                    }
                }
            }
            if any || old.is_none() {
                // Only store blocks that hold at least one grouped cell.
                if arr.iter().any(|&v| v != 0) {
                    before.groups.push((b, old));
                    after.groups.push((b, Some(Box::new(arr))));
                    level.set_group_block(b, Some(Box::new(arr)));
                    blocks += 1;
                }
            }
        }
        if blocks > 0 {
            let lvl = self.active_level;
            self.levels[lvl] = level;
            self.sync_active();
            self.push_entry(Entry::Snapshots {
                label: format!("fill polygroup {group}"),
                subtool: self.active_subtool,
                level: lvl,
                before,
                after,
                higher: Vec::new(),
            });
            self.total_steps += 1;
        }
        Ok(GroupStats {
            group,
            cells,
            blocks_changed: blocks,
        })
    }

    /// Remove all polygroup labels on the active level. Undoable.
    pub fn clear_groups(&mut self) -> Result<GroupStats, String> {
        let vol = self.levels[self.active_level].clone();
        let coords = vol.group_coords();
        if coords.is_empty() {
            return Ok(GroupStats {
                group: 0,
                cells: 0,
                blocks_changed: 0,
            });
        }
        let mut before = BlockSnapshot::default();
        let mut after = BlockSnapshot::default();
        let mut level = vol.clone();
        for b in coords {
            before.groups.push((b, vol.group_block_at(b)));
            after.groups.push((b, None));
            level.set_group_block(b, None);
        }
        let blocks = before.groups.len();
        let lvl = self.active_level;
        self.levels[lvl] = level;
        self.sync_active();
        self.push_entry(Entry::Snapshots {
            label: "clear polygroups".to_owned(),
            subtool: self.active_subtool,
            level: lvl,
            before,
            after,
            higher: Vec::new(),
        });
        self.total_steps += 1;
        Ok(GroupStats {
            group: 0,
            cells: 0,
            blocks_changed: blocks,
        })
    }

    /// Count surface cells per polygroup on the active level, sorted by group id.
    pub fn groups_info(&self) -> Vec<GroupInfo> {
        let vol = &self.levels[self.active_level];
        let mut cells: BTreeMap<u8, (usize, usize)> = BTreeMap::new();
        for b in vol.group_coords() {
            let Some(data) = vol.active_block(b) else {
                continue;
            };
            let grp = vol.group_block_at(b).expect("group block exists");
            let mut block_groups: BTreeMap<u8, usize> = BTreeMap::new();
            for lx in 0..8i32 {
                for ly in 0..8i32 {
                    for lz in 0..8i32 {
                        let idx = li(lx, ly, lz);
                        let g = grp[idx];
                        if g != 0 && data[idx].abs() <= BAND {
                            *block_groups.entry(g).or_insert(0) += 1;
                        }
                    }
                }
            }
            for (g, n) in block_groups {
                let e = cells.entry(g).or_insert((0, 0));
                e.0 += n;
                e.1 += 1;
            }
        }
        cells
            .into_iter()
            .map(|(group, (c, b))| GroupInfo {
                group,
                cells: c,
                blocks: b,
            })
            .collect()
    }

    fn count_mask(vol: &Volume) -> (usize, usize) {
        let mut cells = 0usize;
        let coords = vol.active_coords();
        for b in &coords {
            if vol.mask_block_at(*b).is_none() {
                continue;
            }
            let base = [b[0] * BLOCK, b[1] * BLOCK, b[2] * BLOCK];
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
        (cells, vol.mask_block_count())
    }

    pub(crate) fn commit_mask_change(
        &mut self,
        label: &str,
        before: BlockSnapshot,
        after: BlockSnapshot,
        new_vol: Volume,
    ) -> MaskStats {
        let lvl = self.active_level;
        self.levels[lvl] = new_vol;
        self.sync_active();
        let (protected_cells, mask_blocks) = Self::count_mask(&self.levels[lvl]);
        if !(before.masks.is_empty() && after.masks.is_empty()) {
            self.push_entry(Entry::Snapshots {
                label: label.to_owned(),
                subtool: self.active_subtool,
                level: lvl,
                before,
                after,
                higher: Vec::new(),
            });
            self.total_steps += 1;
        }
        MaskStats {
            action: label.to_owned(),
            protected_cells,
            mask_blocks,
        }
    }

    /// Build the protection mask from polygroup `group` on the active level: cells in the group
    /// become fully masked (255), all other cells become 0. With `invert`, every surface cell
    /// not in `group` is masked instead. Undoable.
    pub fn mask_by_group(&mut self, group: u8, invert: bool) -> Result<MaskStats, String> {
        let vol = self.levels[self.active_level].clone();
        let mut before = BlockSnapshot::default();
        let mut after = BlockSnapshot::default();
        let mut level = vol.clone();
        for b in vol.active_coords() {
            let data = vol.active_block(b).expect("active");
            let grp = vol.group_block_at(b);
            let old = vol.mask_block_at(b);
            let mut arr = [0u8; BLOCK_POINTS];
            let mut any = false;
            for lx in 0..8i32 {
                for ly in 0..8i32 {
                    for lz in 0..8i32 {
                        let idx = li(lx, ly, lz);
                        if data[idx].abs() > BAND {
                            continue;
                        }
                        let g = grp.as_ref().map(|g| g[idx]).unwrap_or(0);
                        let in_group = if group == 0 { g == 0 } else { g == group };
                        let protected = if invert { !in_group } else { in_group };
                        if protected {
                            arr[idx] = 255;
                            any = true;
                        }
                    }
                }
            }
            // Keep blocks that already had a mask (so clearing can be undone), drop empty new ones.
            if any || old.is_some() {
                let new = if any { Some(Box::new(arr)) } else { None };
                before.masks.push((b, old));
                after.masks.push((b, new.clone()));
                level.set_mask_block(b, new);
            }
        }
        Ok(self.commit_mask_change("mask by polygroup", before, after, level))
    }

    /// Grow the protection mask by `iterations` cell layers (6-neighbour dilation). Undoable.
    pub fn grow_mask(&mut self, iterations: usize) -> Result<MaskStats, String> {
        self.morph_mask(iterations, true)
    }

    /// Shrink the protection mask by `iterations` cell layers: a cell stays protected only when
    /// it and all six of its neighbours are protected. Undoable.
    pub fn shrink_mask(&mut self, iterations: usize) -> Result<MaskStats, String> {
        self.morph_mask(iterations, false)
    }

    /// Shared grow/shrink implementation. It keeps the mask blocks in a local map so most
    /// neighbour reads hit a block array directly instead of hashing a grid coordinate.
    fn morph_mask(&mut self, iterations: usize, grow: bool) -> Result<MaskStats, String> {
        let iterations = iterations.clamp(1, 32);
        let vol = self.levels[self.active_level].clone();
        let coords = vol.active_coords();
        let mut cur: HashMap<BCoord, Box<[u8; BLOCK_POINTS]>> = HashMap::new();
        for b in &coords {
            if let Some(m) = vol.mask_block_at(*b) {
                cur.insert(*b, m);
            }
        }
        let mut before = BlockSnapshot::default();
        let mut after: BTreeMap<BCoord, Option<Box<[u8; BLOCK_POINTS]>>> = BTreeMap::new();
        for b in &coords {
            let old = vol.mask_block_at(*b);
            before.masks.push((*b, old.clone()));
            after.entry(*b).or_insert(old);
        }
        let label = if grow { "grow mask" } else { "shrink mask" };
        if cur.is_empty() {
            return Ok(MaskStats {
                action: label.to_owned(),
                protected_cells: 0,
                mask_blocks: 0,
            });
        }
        // Padded read: interior cells read the current block array, boundary cells look in the
        // neighbouring mask block. All values are stored at 0 or 255.
        #[inline]
        fn nb(
            cur: &HashMap<BCoord, Box<[u8; BLOCK_POINTS]>>,
            b: BCoord,
            arr: &[u8; BLOCK_POINTS],
            lx: i32,
            ly: i32,
            lz: i32,
        ) -> bool {
            if (0..8).contains(&lx) && (0..8).contains(&ly) && (0..8).contains(&lz) {
                return arr[li(lx, ly, lz)] >= 128;
            }
            let p = [b[0] * BLOCK + lx, b[1] * BLOCK + ly, b[2] * BLOCK + lz];
            let bb = [
                p[0].div_euclid(BLOCK),
                p[1].div_euclid(BLOCK),
                p[2].div_euclid(BLOCK),
            ];
            match cur.get(&bb) {
                Some(d) => {
                    d[li(
                        p[0].rem_euclid(BLOCK),
                        p[1].rem_euclid(BLOCK),
                        p[2].rem_euclid(BLOCK),
                    )] >= 128
                }
                None => false,
            }
        }
        for _ in 0..iterations {
            let mut next: HashMap<BCoord, Box<[u8; BLOCK_POINTS]>> =
                HashMap::with_capacity(cur.len());
            for b in &coords {
                let Some(data) = vol.active_block(*b) else {
                    continue;
                };
                let own = cur.get(b);
                let own_arr: &[u8; BLOCK_POINTS] = match own {
                    Some(a) => a,
                    None => &[0u8; BLOCK_POINTS],
                };
                let mut arr = [0u8; BLOCK_POINTS];
                let mut any = false;
                for lx in 0..8i32 {
                    for ly in 0..8i32 {
                        for lz in 0..8i32 {
                            let idx = li(lx, ly, lz);
                            if data[idx].abs() > BAND {
                                continue;
                            }
                            // Fast path: read the block's own mask array for interior samples.
                            let own_mask = own.is_some() && own_arr[idx] >= 128;
                            let prot = if grow {
                                own_mask
                                    || nb(&cur, *b, own_arr, lx - 1, ly, lz)
                                    || nb(&cur, *b, own_arr, lx + 1, ly, lz)
                                    || nb(&cur, *b, own_arr, lx, ly - 1, lz)
                                    || nb(&cur, *b, own_arr, lx, ly + 1, lz)
                                    || nb(&cur, *b, own_arr, lx, ly, lz - 1)
                                    || nb(&cur, *b, own_arr, lx, ly, lz + 1)
                            } else {
                                own_mask
                                    && nb(&cur, *b, own_arr, lx - 1, ly, lz)
                                    && nb(&cur, *b, own_arr, lx + 1, ly, lz)
                                    && nb(&cur, *b, own_arr, lx, ly - 1, lz)
                                    && nb(&cur, *b, own_arr, lx, ly + 1, lz)
                                    && nb(&cur, *b, own_arr, lx, ly, lz - 1)
                                    && nb(&cur, *b, own_arr, lx, ly, lz + 1)
                            };
                            if prot {
                                arr[idx] = 255;
                                any = true;
                            }
                        }
                    }
                }
                if any {
                    next.insert(*b, Box::new(arr));
                }
            }
            for b in &coords {
                let new = next.get(b).cloned();
                after.insert(*b, new);
            }
            cur = next;
            if cur.is_empty() {
                break;
            }
        }
        let after_snap = BlockSnapshot {
            blocks: Vec::new(),
            masks: after.into_iter().collect(),
            groups: Vec::new(),
            colors: Vec::new(),
            selections: Vec::new(),
        };
        let mut new_vol = vol;
        for b in &coords {
            new_vol.set_mask_block(*b, cur.get(b).cloned());
        }
        Ok(self.commit_mask_change(label, before, after_snap, new_vol))
    }

    /// Paint mask values into grid cells of the active level (used by painted mask import).
    /// Each entry sets one grid cell to `0..=255`; cells set to 0 are cleared. Undoable.
    pub fn paint_mask_cells(&mut self, cells: &[([i32; 3], u8)]) -> Result<MaskStats, String> {
        if cells.is_empty() {
            return Err("no mask cells to import".to_owned());
        }
        let level = self.active_level;
        let mut before = BlockSnapshot::default();
        let mut after = BlockSnapshot::default();
        let mut new_vol = self.levels[level].clone();
        let mut changed: std::collections::BTreeSet<BCoord> = std::collections::BTreeSet::new();
        for &(p, val) in cells {
            let b = crate::volume::block_of(p);
            let l = crate::volume::local_of(p);
            let idx = li(l[0], l[1], l[2]);
            let old = new_vol.mask_block_at(b);
            let mut arr = match &old {
                Some(m) => **m,
                None => {
                    if val == 0 {
                        continue;
                    }
                    [0u8; BLOCK_POINTS]
                }
            };
            if arr[idx] == val {
                continue;
            }
            arr[idx] = val;
            changed.insert(b);
            if arr.iter().all(|&v| v == 0) {
                new_vol.set_mask_block(b, None);
            } else {
                new_vol.set_mask_block(b, Some(Box::new(arr)));
            }
        }
        for &b in &changed {
            before.masks.push((b, self.levels[level].mask_block_at(b)));
            after.masks.push((b, new_vol.mask_block_at(b)));
        }
        Ok(self.commit_mask_change("import mask", before, after, new_vol))
    }

    /// Remove every mask block on the active level. Undoable.
    pub fn clear_mask(&mut self) -> Result<MaskStats, String> {
        let vol = self.levels[self.active_level].clone();
        let coords = vol.mask_coords();
        let mut before = BlockSnapshot::default();
        let mut after = BlockSnapshot::default();
        let mut level = vol.clone();
        for b in coords {
            before.masks.push((b, vol.mask_block_at(b)));
            after.masks.push((b, None));
            level.set_mask_block(b, None);
        }
        Ok(self.commit_mask_change("clear mask", before, after, level))
    }

    /// Mask every surface cell on the active level. Undoable.
    pub fn mask_all(&mut self) -> Result<MaskStats, String> {
        let vol = self.levels[self.active_level].clone();
        let mut before = BlockSnapshot::default();
        let mut after = BlockSnapshot::default();
        let mut level = vol.clone();
        for b in vol.active_coords() {
            let data = vol.active_block(b).expect("active");
            let old = vol.mask_block_at(b);
            let mut arr = [0u8; BLOCK_POINTS];
            for lx in 0..8i32 {
                for ly in 0..8i32 {
                    for lz in 0..8i32 {
                        let idx = li(lx, ly, lz);
                        if data[idx].abs() <= BAND {
                            arr[idx] = 255;
                        }
                    }
                }
            }
            if old.as_deref() == Some(&arr) {
                continue;
            }
            before.masks.push((b, old));
            after.masks.push((b, Some(Box::new(arr))));
            level.set_mask_block(b, Some(Box::new(arr)));
        }
        Ok(self.commit_mask_change("mask all", before, after, level))
    }

    /// Blur the protection mask by `iterations` passes of a 6-neighbour box filter on surface
    /// cells. The mask stays soft (0..255), so brushes fade across its edge. Undoable.
    pub fn blur_mask(&mut self, iterations: usize) -> Result<MaskStats, String> {
        let iterations = iterations.clamp(1, 16);
        let vol = self.levels[self.active_level].clone();
        let coords = vol.active_coords();
        let label = "blur mask";
        let mut cur: HashMap<BCoord, Box<[u8; BLOCK_POINTS]>> = HashMap::new();
        for b in &coords {
            if let Some(m) = vol.mask_block_at(*b) {
                cur.insert(*b, m);
            }
        }
        if cur.is_empty() {
            let (protected_cells, mask_blocks) = Self::count_mask(&vol);
            return Ok(MaskStats {
                action: label.to_owned(),
                protected_cells,
                mask_blocks,
            });
        }
        let mut before = BlockSnapshot::default();
        for b in &coords {
            if let Some(old) = vol.mask_block_at(*b) {
                before.masks.push((*b, Some(old)));
            }
        }
        // 7-point stencil: the cell plus its six neighbours, averaged. Neighbours outside the
        // active blocks or outside the stored mask read 0.
        let read = |map: &HashMap<BCoord, Box<[u8; BLOCK_POINTS]>>, p: [i32; 3]| -> u32 {
            let b = [
                p[0].div_euclid(BLOCK),
                p[1].div_euclid(BLOCK),
                p[2].div_euclid(BLOCK),
            ];
            match map.get(&b) {
                Some(d) => {
                    d[li(
                        p[0].rem_euclid(BLOCK),
                        p[1].rem_euclid(BLOCK),
                        p[2].rem_euclid(BLOCK),
                    )] as u32
                }
                None => 0,
            }
        };
        for _ in 0..iterations {
            let mut next: HashMap<BCoord, Box<[u8; BLOCK_POINTS]>> =
                HashMap::with_capacity(cur.len());
            for b in &coords {
                let Some(data) = vol.active_block(*b) else {
                    continue;
                };
                let base = [b[0] * BLOCK, b[1] * BLOCK, b[2] * BLOCK];
                let mut arr = [0u8; BLOCK_POINTS];
                let mut any = false;
                for lx in 0..8i32 {
                    for ly in 0..8i32 {
                        for lz in 0..8i32 {
                            let idx = li(lx, ly, lz);
                            if data[idx].abs() > BAND {
                                continue;
                            }
                            let p = [base[0] + lx, base[1] + ly, base[2] + lz];
                            let sum = read(&cur, p)
                                + read(&cur, [p[0] + 1, p[1], p[2]])
                                + read(&cur, [p[0] - 1, p[1], p[2]])
                                + read(&cur, [p[0], p[1] + 1, p[2]])
                                + read(&cur, [p[0], p[1] - 1, p[2]])
                                + read(&cur, [p[0], p[1], p[2] + 1])
                                + read(&cur, [p[0], p[1], p[2] - 1]);
                            let avg = ((sum + 3) / 7) as u8;
                            if avg > 0 {
                                arr[idx] = avg;
                                any = true;
                            }
                        }
                    }
                }
                if any {
                    next.insert(*b, Box::new(arr));
                }
            }
            cur = next;
        }
        let mut after_snap = BlockSnapshot::default();
        let mut new_vol = vol;
        for (b, _) in &before.masks {
            let new = cur.get(b).cloned();
            after_snap.masks.push((*b, new.clone()));
            new_vol.set_mask_block(*b, new);
        }
        Ok(self.commit_mask_change(label, before, after_snap, new_vol))
    }

    /// Swap protected and free surface cells on the active level. Undoable.
    pub fn invert_mask(&mut self) -> Result<MaskStats, String> {
        let vol = self.levels[self.active_level].clone();
        let mut before = BlockSnapshot::default();
        let mut after = BlockSnapshot::default();
        let mut level = vol.clone();
        for b in vol.active_coords() {
            let data = vol.active_block(b).expect("active");
            let old = vol.mask_block_at(b);
            let base = [b[0] * BLOCK, b[1] * BLOCK, b[2] * BLOCK];
            let mut arr = [0u8; BLOCK_POINTS];
            let mut any = false;
            for lx in 0..8i32 {
                for ly in 0..8i32 {
                    for lz in 0..8i32 {
                        let idx = li(lx, ly, lz);
                        if data[idx].abs() > BAND {
                            continue;
                        }
                        let p = [base[0] + lx, base[1] + ly, base[2] + lz];
                        if vol.mask_at(p) < 128 {
                            arr[idx] = 255;
                            any = true;
                        }
                    }
                }
            }
            let new = if any { Some(Box::new(arr)) } else { None };
            if new.is_some() || old.is_some() {
                before.masks.push((b, old));
                after.masks.push((b, new.clone()));
                level.set_mask_block(b, new);
            }
        }
        Ok(self.commit_mask_change("invert mask", before, after, level))
    }
}

/// Union of two fields on `base`'s grid: `other` is resampled to `base`'s resolution and origin
/// when needed, then every sample of a block active in either field becomes the minimum of the
/// two fields. Deterministic.
pub fn union_volumes(base: &Volume, other: &Volume) -> Volume {
    let src = if (base.res - other.res).abs() < 1e-4 && base.origin == other.origin {
        other.clone()
    } else {
        resample_volume_opts(other, base.res, base.origin, false)
    };
    let mut out = base.clone();
    for b in src.active_coords() {
        let Some(data) = src.block_data(b) else {
            continue;
        };
        let base_p = [b[0] * BLOCK, b[1] * BLOCK, b[2] * BLOCK];
        let mut merged = [0.0f32; BLOCK_POINTS];
        for lx in 0..9i32 {
            for ly in 0..9i32 {
                for lz in 0..9i32 {
                    let p = [base_p[0] + lx, base_p[1] + ly, base_p[2] + lz];
                    let f0 = out.sample_grid_f(p);
                    let f1 = data[li(lx, ly, lz)];
                    merged[li(lx, ly, lz)] = f0.min(f1);
                }
            }
        }
        out.put_block(b, merged);
    }
    // Polypaint: keep the active subtool's colour; fill unpainted cells from the source.
    for b in src.color_coords() {
        let Some(sc) = src.color_block_at(b) else {
            continue;
        };
        let mut oc = out
            .color_block_at(b)
            .unwrap_or_else(|| Box::new([0u8; crate::volume::COLOR_BLOCK_BYTES]));
        let mut any = false;
        for i in 0..BLOCK_POINTS {
            let k = i * 3;
            if (oc[k] | oc[k + 1] | oc[k + 2]) == 0 && (sc[k] | sc[k + 1] | sc[k + 2]) != 0 {
                oc[k] = sc[k];
                oc[k + 1] = sc[k + 1];
                oc[k + 2] = sc[k + 2];
                any = true;
            }
        }
        if any {
            out.set_color_block(b, Some(oc));
        }
    }
    out
}

/// Build the remeshed volume for `old` with the given options. Pure and deterministic.
fn remesh_volume_detail(
    old: &Volume,
    opts: &RemeshOptions,
) -> Result<(Volume, usize, usize), String> {
    let target = opts.target_res()?.clamp(8.0, 8192.0);
    let smooth = opts.smooth.min(4);
    let mut origin = old.origin;
    if opts.snap_grid {
        let snap = |v: f32| (v * target).round() / target;
        origin = Vec3::new(snap(old.origin.x), snap(old.origin.y), snap(old.origin.z));
    }
    let mut new_volume = resample_volume_opts(old, target, origin, opts.project);
    carry_attributes(old, &mut new_volume);
    for _ in 0..smooth {
        new_volume = smooth_volume(&new_volume);
    }
    let (holes, blocks) = if opts.fill_holes {
        fill_small_holes(&mut new_volume, opts.hole_limit())
    } else {
        (0, 0)
    };
    Ok((new_volume, holes, blocks))
}

fn remesh_volume(old: &Volume, opts: &RemeshOptions) -> Result<Volume, String> {
    remesh_volume_detail(old, opts).map(|(v, _, _)| v)
}

/// Fit the cutting plane to a world-space stroke path: centroid and Newell normal. Needs at
/// least two points and a non-degenerate turn (collinear points are an error).
fn fit_clip_plane(points: &[Vec3]) -> Result<(Vec3, Vec3), String> {
    if points.len() < 2 {
        return Err("clip curve needs at least two points".to_owned());
    }
    let mut c = Vec3::ZERO;
    for p in points {
        c += *p;
    }
    c /= points.len() as f32;
    let mut n = Vec3::ZERO;
    for i in 0..points.len() - 1 {
        n += (points[i] - c).cross(points[i + 1] - c);
    }
    if n.length_squared() < 1e-12 {
        return Err(
            "clip curve points are collinear: draw a curved stroke to define the cutting plane"
                .to_owned(),
        );
    }
    Ok((c, n.normalize()))
}

/// Build the dab list for one stroke (already mirrored for X symmetry).
fn stroke_dabs_for(
    vol: &Volume,
    params: &BrushParams,
    points: &[Vec3],
) -> Result<Vec<Dab>, String> {
    stroke_dabs_impl(vol, params, points, true)
}

/// Dabs for the current point list while a stroke is still being dragged. The step-spaced dabs
/// are the same as in `stroke_dabs_for`, but the tip dab at the last point is left out: it is
/// added in `finish_stroke`, so a growing point list keeps the earlier dab positions unchanged.
fn stroke_preview_dabs(
    vol: &Volume,
    params: &BrushParams,
    points: &[Vec3],
) -> Result<Vec<Dab>, String> {
    stroke_dabs_impl(vol, params, points, false)
}

fn stroke_dabs_impl(
    vol: &Volume,
    params: &BrushParams,
    points: &[Vec3],
    with_tip: bool,
) -> Result<Vec<Dab>, String> {
    if points.is_empty() {
        return Err("stroke has no points".to_owned());
    }
    let clip_plane = if params.kind == BrushKind::ClipCurve {
        if params.clip_mode != ClipMode::Stroke {
            return Ok(Vec::new());
        }
        match fit_clip_plane(points) {
            Ok(plane) => Some(plane),
            Err(e) => {
                // Preview dabs tolerate a growing path (one point at mouse down, two still
                // collinear points before the stroke turns); the finished stroke reports it.
                if with_tip {
                    return Err(e);
                }
                return Ok(Vec::new());
            }
        }
    } else {
        None
    };
    let grid_radius = (params.radius * vol.res).max(1.0);
    let strength = params.strength.clamp(-1.0, 1.0);
    let lazy = params.lazy.max(0.0);
    let sym = params.symmetry();
    // Lazy mouse: the brush follows an anchor that stays `lazy` world units behind the cursor.
    // With zero lazy the raw points are used, so strokes are unchanged from earlier builds.
    let path: Vec<Vec3> = if lazy > 0.0 && params.kind != BrushKind::Grab {
        let step = (lazy * 0.2).max(vol.voxel_size()).max(1e-4);
        lazy_path(points, lazy, step, with_tip)
    } else {
        points.to_vec()
    };
    let snapped: Vec<Vec3> = path
        .iter()
        .map(|&p| vol.snap_world(p).unwrap_or(p))
        .collect();
    let mut dabs: Vec<Dab> = Vec::new();
    // Planar takes one fixed tangent plane from the first point for the whole stroke.
    let (planar_n, planar_k) = if params.kind == BrushKind::Planar {
        let s = snapped[0];
        let n = surface_normal(vol, s);
        (n, s.dot(n))
    } else {
        (Vec3::ZERO, 0.0)
    };

    let push = |dabs: &mut Vec<Dab>, c_world: Vec3, n_world: Vec3, delta_world: Vec3| {
        let n_src = if params.kind == BrushKind::Planar {
            planar_n
        } else if let Some((_, pn)) = clip_plane {
            pn
        } else {
            n_world
        };
        // Mirror and radial copies also mirror the fitted plane for clip-curve dabs.
        let plane_images = clip_plane.map(|(pc, pn)| sym.transform(pc, pn, Vec3::ZERO));
        for (k, (c, n, d)) in sym
            .transform(c_world, n_src, delta_world)
            .into_iter()
            .enumerate()
        {
            let center = vol.world_to_grid(c);
            let normal = if n.length_squared() > 1e-10 {
                n.normalize()
            } else {
                Vec3::Y
            };
            let delta = d * vol.res;
            let plane = if params.kind == BrushKind::Planar {
                let q = normal * planar_k;
                Some((vol.world_to_grid(q), normal))
            } else if let Some((pc, _)) = clip_plane {
                let pp = plane_images
                    .as_ref()
                    .and_then(|v| v.get(k))
                    .map(|x| x.0)
                    .unwrap_or(pc);
                Some((vol.world_to_grid(pp), normal))
            } else {
                None
            };
            dabs.push(Dab {
                kind: params.kind,
                center,
                normal,
                radius: grid_radius,
                strength,
                falloff: params.falloff,
                curve: params.curve,
                delta,
                plane,
            });
        }
    };

    if params.kind == BrushKind::Grab {
        let start = snapped[0];
        let delta_world = *points.last().unwrap() - points[0];
        let n = surface_normal(vol, start);
        push(&mut dabs, start, n, delta_world);
        return Ok(dabs);
    }

    let step = (params.spacing.max(0.02) * params.radius).max(vol.voxel_size() * 0.5);
    let mut samples: Vec<Vec3> = vec![snapped[0]];
    let mut s = 0.0f32;
    let mut next = step;
    let mut prev = snapped[0];
    for &p in &snapped[1..] {
        let seg = p - prev;
        let len = seg.length();
        if len > 1e-9 {
            while next <= s + len + 1e-6 {
                let t = ((next - s) / len).clamp(0.0, 1.0);
                samples.push(prev + seg * t);
                next += step;
            }
            s += len;
        }
        prev = p;
    }
    let last = *snapped.last().unwrap();
    if with_tip {
        if let Some(l) = samples.last() {
            if (*l - last).length() > step * 0.2 {
                samples.push(last);
            }
        }
    }
    for sample in samples {
        let c = vol.snap_world(sample).unwrap_or(sample);
        let n = surface_normal(vol, c);
        push(&mut dabs, c, n, Vec3::ZERO);
    }
    Ok(dabs)
}

/// Lazy mouse path. The raw cursor polyline is walked in fine steps (`step` world units). A
/// moving anchor stays `radius` behind the cursor: it only moves when the cursor leaves the
/// circle of that radius around it, and then it slides to the circle edge. Small cursor jitter
/// inside the circle therefore never reaches the brush. With `catch_up` (the finished stroke)
/// the anchor walks straight to the last cursor point, so the stroke still ends where the
/// cursor stopped. Deterministic for a fixed point list.
fn lazy_path(points: &[Vec3], radius: f32, step: f32, catch_up: bool) -> Vec<Vec3> {
    let mut out: Vec<Vec3> = vec![points[0]];
    let mut anchor = points[0];
    let mut prev = points[0];
    let push_anchor = |anchor: &mut Vec3, out: &mut Vec<Vec3>, p: Vec3| {
        let d = p - *anchor;
        let len = d.length();
        if len > radius {
            *anchor = p - d * (radius / len);
            if (*anchor - *out.last().unwrap()).length_squared() > 1e-12 {
                out.push(*anchor);
            }
        }
    };
    for &p in &points[1..] {
        let seg = p - prev;
        let len = seg.length();
        if len > 1e-9 {
            let n = (len / step).ceil().max(1.0) as usize;
            for i in 1..=n {
                let q = prev + seg * (i as f32 / n as f32);
                push_anchor(&mut anchor, &mut out, q);
            }
        }
        prev = p;
    }
    if catch_up {
        let last = *points.last().unwrap();
        let d = last - anchor;
        let len = d.length();
        if len > 1e-6 {
            let n = (len / step).ceil().max(1.0) as usize;
            for i in 1..=n {
                let q = anchor + d * (i as f32 / n as f32);
                if (q - *out.last().unwrap()).length_squared() > 1e-12 {
                    out.push(q);
                }
            }
        }
    }
    out
}

/// Resample a volume onto a new voxel resolution by trilinear sampling of the old field.
/// Blocks are independent, so the work is split across threads; output is identical for any
/// thread count and identical to the v0.1.0 serial implementation.
pub fn resample_volume(old: &Volume, new_res: f32) -> Volume {
    resample_volume_opts(old, new_res, old.origin, false)
}

/// One light Laplacian smoothing pass over the active band of a volume. Every sample moves
/// half-way toward the average of its six neighbours; the result stays clamped to the band.
/// Used by remesh to soften voxel seams. Deterministic and parallel over active blocks.
pub fn smooth_volume(old: &Volume) -> Volume {
    let coords = old.active_coords();
    let results: Vec<(BCoord, [f32; BLOCK_POINTS])> = threads::map_chunks(&coords, |chunk| {
        let mut out = Vec::with_capacity(chunk.len());
        for &b in chunk {
            let base = [b[0] * BLOCK, b[1] * BLOCK, b[2] * BLOCK];
            let mut arr = [0.0f32; BLOCK_POINTS];
            for lx in 0..9 {
                for ly in 0..9 {
                    for lz in 0..9 {
                        let p = [base[0] + lx, base[1] + ly, base[2] + lz];
                        let f = old.sample_grid_f(p);
                        let avg = (old.sample_grid_f([p[0] + 1, p[1], p[2]])
                            + old.sample_grid_f([p[0] - 1, p[1], p[2]])
                            + old.sample_grid_f([p[0], p[1] + 1, p[2]])
                            + old.sample_grid_f([p[0], p[1] - 1, p[2]])
                            + old.sample_grid_f([p[0], p[1], p[2] + 1])
                            + old.sample_grid_f([p[0], p[1], p[2] - 1]))
                            / 6.0;
                        arr[li(lx, ly, lz)] = (f + (avg - f) * 0.5).clamp(-BAND, BAND);
                    }
                }
            }
            out.push((b, arr));
        }
        out
    });
    let mut out = old.clone();
    for (b, arr) in results {
        out.put_block(b, arr);
    }
    out
}

/// Trilinear sample of a sparse layer delta field at an old-grid point. Points outside the
/// stored delta blocks are zero.
pub(crate) fn delta_sample(deltas: &BTreeMap<BCoord, [f32; BLOCK_POINTS]>, g: Vec3) -> f32 {
    let x0 = g.x.floor();
    let y0 = g.y.floor();
    let z0 = g.z.floor();
    let fx = g.x - x0;
    let fy = g.y - y0;
    let fz = g.z - z0;
    let (xi, yi, zi) = (x0 as i32, y0 as i32, z0 as i32);
    let mut c = [0.0f32; 8];
    for dz in 0..2 {
        for dy in 0..2 {
            for dx in 0..2 {
                let q = [xi + dx, yi + dy, zi + dz];
                let b = crate::volume::block_of(q);
                let l = crate::volume::local_of(q);
                c[(dx + 2 * (dy + 2 * dz)) as usize] =
                    deltas.get(&b).map_or(0.0, |d| d[li(l[0], l[1], l[2])]);
            }
        }
    }
    let c00 = c[0] + (c[1] - c[0]) * fx;
    let c10 = c[2] + (c[3] - c[2]) * fx;
    let c01 = c[4] + (c[5] - c[4]) * fx;
    let c11 = c[6] + (c[7] - c[6]) * fx;
    let c0 = c00 + (c10 - c00) * fy;
    let c1 = c01 + (c11 - c01) * fy;
    c0 + (c1 - c0) * fz
}

/// Resample sparse layer deltas (field offsets in old voxel units) onto a finer grid. The
/// delta field is trilinearly interpolated at the new grid points; offsets are converted to
/// new voxel units (`value / scale`, where `scale = old_res / new_res`). Blocks with no
/// non-zero sample are omitted.
fn resample_delta_blocks(
    deltas: &BTreeMap<BCoord, [f32; BLOCK_POINTS]>,
    old: &Volume,
    new_vol: &Volume,
    scale: f32,
) -> BTreeMap<BCoord, [f32; BLOCK_POINTS]> {
    let mut out = BTreeMap::new();
    if deltas.is_empty() {
        return out;
    }
    for b in new_vol.active_coords() {
        let base = [b[0] * BLOCK, b[1] * BLOCK, b[2] * BLOCK];
        let mut arr = [0.0f32; BLOCK_POINTS];
        let mut any = false;
        for lx in 0..9 {
            for ly in 0..9 {
                for lz in 0..9 {
                    let p = [base[0] + lx, base[1] + ly, base[2] + lz];
                    let w = new_vol.grid_to_world(Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32));
                    let g = old.world_to_grid(w);
                    let v = delta_sample(deltas, g) / scale;
                    if v != 0.0 {
                        any = true;
                        arr[li(lx, ly, lz)] = v;
                    }
                }
            }
        }
        if any {
            out.insert(b, arr);
        }
    }
    out
}
