//! Sculpt document: volume plus symmetry, brush strokes, undo/redo history and remesh.
//!
//! History is local to keep large sculpts light:
//! - A stroke entry stores only the first-touch state of the SDF blocks and mask blocks the
//!   stroke changed, plus its dab list. Redo replays the dab list from that state, which is
//!   deterministic and bit-identical to the original application.
//! - A remesh entry stores only the volume before the remesh and the target settings. Redo
//!   resamples that volume again, which is deterministic.

use crate::brush::{apply_dab, surface_normal, BrushKind, BrushParams, Dab, EditCtx, Falloff};
use crate::remesh::{fill_small_holes, propagate_delta, resample_volume_opts};
use crate::threads;
use crate::volume::{li, BCoord, Block, BlockSnapshot, Volume, BAND, BLOCK, BLOCK_POINTS};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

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
    /// Number of higher multires levels removed by this remesh.
    pub removed_higher_levels: usize,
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

/// Level-stack operation recorded in history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LevelAction {
    Subdivide,
    DeleteHigher,
}

#[derive(Clone)]
enum Entry {
    /// One stroke on `level`. `higher_before` holds the before-state of higher-level blocks
    /// changed by propagation of the low-frequency delta.
    Blocks {
        label: String,
        level: usize,
        before: BlockSnapshot,
        dabs: Vec<Dab>,
        higher_before: Vec<(usize, BlockSnapshot)>,
    },
    /// Remesh of `level`; `before_levels` holds `levels[level..]` before the remesh (higher
    /// levels are removed by a remesh).
    Remesh {
        label: String,
        level: usize,
        before_levels: Vec<Volume>,
        opts: RemeshOptions,
    },
    /// Stack change: subdivide or delete higher levels. `before_levels` holds the whole stack.
    Levels {
        label: String,
        before_levels: Vec<Volume>,
        before_active: usize,
        action: LevelAction,
        memory: usize,
    },
}

impl Entry {
    fn label(&self) -> &str {
        match self {
            Entry::Blocks { label, .. } => label,
            Entry::Remesh { label, .. } => label,
            Entry::Levels { label, .. } => label,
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
    /// Multires stack: `levels[0]` is the base field, each next level doubles the resolution.
    levels: Vec<Volume>,
    active_level: usize,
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
            levels: vec![volume],
            active_level: 0,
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
        Ok(Self {
            name: name.into(),
            volume,
            symmetry_x: false,
            levels,
            active_level,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            total_steps: 0,
            history_budget: HISTORY_BUDGET_BYTES,
        })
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
        let new_vol = resample_volume(top, new_res);
        let memory = new_vol.stats().memory_bytes;
        let active_blocks = new_vol.block_count();
        self.levels.push(new_vol);
        let new_level = self.levels.len() - 1;
        self.active_level = new_level;
        self.volume = self.levels[new_level].clone();
        self.push_entry(Entry::Levels {
            label: format!("subdivide -> level {new_level}"),
            before_levels,
            before_active,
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
        let memory: usize = self.levels[self.active_level + 1..]
            .iter()
            .map(|v| v.stats().memory_bytes)
            .sum();
        self.levels.truncate(self.active_level + 1);
        self.volume = self.levels[self.active_level].clone();
        self.push_entry(Entry::Levels {
            label,
            before_levels,
            before_active: self.active_level,
            action: LevelAction::DeleteHigher,
            memory,
        });
        self.total_steps += 1;
        Ok(self.levels_info())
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

    fn sync_active(&mut self) {
        self.volume = self.levels[self.active_level].clone();
    }

    /// Undo the last edit. Returns the label of the undone step. The active level switches to
    /// the level the undone step belongs to.
    pub fn undo(&mut self) -> Option<String> {
        let entry = self.undo_stack.pop()?;
        let label = entry.label().to_owned();
        match &entry {
            Entry::Blocks {
                before,
                level,
                higher_before,
                ..
            } => {
                self.levels[*level].restore(before);
                for (j, snap) in higher_before {
                    self.levels[*j].restore(snap);
                }
                self.active_level = *level;
                self.sync_active();
            }
            Entry::Remesh {
                level,
                before_levels,
                ..
            } => {
                let mut restored: Vec<Volume> = self.levels[..*level].to_vec();
                restored.extend(before_levels.iter().cloned());
                self.levels = restored;
                self.active_level = *level;
                self.sync_active();
            }
            Entry::Levels {
                before_levels,
                before_active,
                ..
            } => {
                self.levels = before_levels.clone();
                self.active_level = *before_active;
                self.sync_active();
            }
        }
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
                dabs,
                level,
                higher_before,
                ..
            } => {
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
                for j in (*level + 1)..self.levels.len() {
                    let _ = propagate_delta(&low_before, &low, &mut self.levels[j]);
                }
                self.active_level = *level;
                self.sync_active();
            }
            Entry::Remesh {
                level,
                before_levels,
                opts,
                ..
            } => {
                let vol = remesh_volume(&before_levels[0], opts)
                    .expect("recorded remesh options are valid");
                self.levels.truncate(*level + 1);
                self.levels[*level] = vol;
                self.active_level = *level;
                self.sync_active();
            }
            Entry::Levels { action, .. } => match action {
                LevelAction::Subdivide => {
                    let top = self.levels.last().expect("at least one level");
                    let new_vol = resample_volume(top, top.res * 2.0);
                    self.levels.push(new_vol);
                    self.active_level = self.levels.len() - 1;
                    self.sync_active();
                }
                LevelAction::DeleteHigher => {
                    self.levels.truncate(self.active_level + 1);
                    self.sync_active();
                }
            },
        }
        self.undo_stack.push(entry);
        Some(label)
    }

    /// Snap a world point to the surface when it is close to the band.
    pub fn snap(&self, p: Vec3) -> Vec3 {
        self.volume.snap_world(p).unwrap_or(p)
    }

    /// Apply one stroke as a single undo step.
    pub fn apply_stroke(
        &mut self,
        params: &BrushParams,
        points: &[Vec3],
    ) -> Result<StrokeStats, String> {
        let mut session = self.begin_stroke(params, points)?;
        self.step_stroke(&mut session, points)?;
        Ok(self.finish_stroke(session, points))
    }

    /// Start an interactive stroke. Snapshots the base volume and generates the first dabs.
    pub fn begin_stroke(
        &self,
        params: &BrushParams,
        points: &[Vec3],
    ) -> Result<StrokeSession, String> {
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
        };
        let changed = before.blocks.len().max(before.masks.len());
        let dab_count = session.dabs.len();
        if !before.is_empty() {
            let level = session.level;
            if level == self.active_level {
                self.levels[level] = self.volume.clone();
            }
            let higher_before = self.propagate_after_edit(level, &session.base);
            self.push_entry(Entry::Blocks {
                label: session.label.clone(),
                level,
                before,
                dabs: session.dabs,
                higher_before,
            });
            self.total_steps += 1;
        }
        StrokeStats {
            brush: session.label,
            dabs: dab_count,
            blocks_changed: changed,
            triangles_before: None,
            triangles_after: None,
        }
    }

    /// Apply a JSON stroke specification. Each path is one undo step.
    pub fn apply_spec(&mut self, spec: &StrokeSpec) -> Result<Vec<StrokeStats>, String> {
        let default_kind = BrushKind::parse(&spec.brush)
            .ok_or_else(|| format!("unknown brush '{}'", spec.brush))?;
        let default_falloff = Falloff::parse(&spec.falloff)
            .ok_or_else(|| format!("unknown falloff '{}'", spec.falloff))?;
        if spec.strokes.is_empty() {
            return Err("stroke spec has no strokes".to_owned());
        }
        let saved_sym = self.symmetry_x;
        if let Some(sym) = spec.symmetry_x {
            self.symmetry_x = sym;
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
            };
            let pts: Vec<Vec3> = path.points.iter().map(|p| Vec3::from_array(*p)).collect();
            out.push(self.apply_stroke(&params, &pts)?);
        }
        self.symmetry_x = saved_sym;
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
    ) -> Vec<(usize, BlockSnapshot)> {
        let mut out = Vec::new();
        if level + 1 >= self.levels.len() {
            return out;
        }
        let low = self.levels[level].clone();
        for j in (level + 1)..self.levels.len() {
            let snap = propagate_delta(low_before, &low, &mut self.levels[j]);
            if !snap.is_empty() {
                out.push((j, snap));
            }
        }
        if self.active_level > level {
            self.sync_active();
        }
        out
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
        let before_levels: Vec<Volume> = self.levels[level..].to_vec();
        let removed_higher_levels = before_levels.len() - 1;
        let stats = RemeshStats {
            old_res,
            new_res: new_volume.res,
            old_active_blocks: old_active,
            new_active_blocks: new_volume.block_count(),
            memory_bytes: new_volume.stats().memory_bytes,
            voxel_size_mm: voxel_mm_for_res(new_volume.res),
            smooth_passes: smooth,
            snapped_grid: opts.snap_grid,
            projected: opts.project,
            holes_filled: holes,
            hole_blocks_filled: hole_blocks,
            removed_higher_levels,
        };
        self.levels.truncate(level + 1);
        self.levels[level] = new_volume;
        self.active_level = level;
        self.sync_active();
        self.push_entry(Entry::Remesh {
            label: format!("remesh {} -> {}", old_res.round(), target.round()),
            level,
            before_levels,
            opts: opts.clone(),
        });
        self.total_steps += 1;
        Ok(stats)
    }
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
    let grid_radius = (params.radius * vol.res).max(1.0);
    let strength = params.strength.clamp(-1.0, 1.0);
    let snapped: Vec<Vec3> = points
        .iter()
        .map(|&p| vol.snap_world(p).unwrap_or(p))
        .collect();
    let mut dabs: Vec<Dab> = Vec::new();
    let sym = params.symmetry_x;

    let push = |dabs: &mut Vec<Dab>, c_world: Vec3, n_world: Vec3, delta_world: Vec3| {
        let center = vol.world_to_grid(c_world);
        let normal = if n_world.length_squared() > 1e-10 {
            n_world.normalize()
        } else {
            Vec3::Y
        };
        let delta = delta_world * vol.res;
        dabs.push(Dab {
            kind: params.kind,
            center,
            normal,
            radius: grid_radius,
            strength,
            falloff: params.falloff,
            delta,
        });
        if sym && c_world.x.abs() > 1e-6 {
            let m_world = Vec3::new(-c_world.x, c_world.y, c_world.z);
            let m_normal = Vec3::new(-normal.x, normal.y, normal.z);
            dabs.push(Dab {
                kind: params.kind,
                center: vol.world_to_grid(m_world),
                normal: m_normal,
                radius: grid_radius,
                strength,
                falloff: params.falloff,
                delta: Vec3::new(-delta.x, delta.y, delta.z),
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
