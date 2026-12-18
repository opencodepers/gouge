//! Sculpt document: volume plus symmetry, brush strokes, undo/redo history and remesh.
//!
//! History is local to keep large sculpts light:
//! - A stroke entry stores only the first-touch state of the SDF blocks and mask blocks the
//!   stroke changed, plus its dab list. Redo replays the dab list from that state, which is
//!   deterministic and bit-identical to the original application.
//! - A remesh entry stores only the volume before the remesh and the target settings. Redo
//!   resamples that volume again, which is deterministic.

use crate::brush::{apply_dab, surface_normal, BrushKind, BrushParams, Dab, EditCtx, Falloff};
use crate::threads;
use crate::volume::{li, BCoord, Block, BlockSnapshot, Volume, BAND, BLOCK, BLOCK_POINTS};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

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
}

/// Remesh settings. Pass `res` (voxels per world unit) or `voxel_size_mm`, plus optional
/// smoothing passes.
#[derive(Clone, Debug, Default)]
pub struct RemeshOptions {
    pub res: Option<f32>,
    pub voxel_size_mm: Option<f32>,
    pub smooth: u32,
}

impl RemeshOptions {
    pub fn with_res(res: f32) -> Self {
        Self {
            res: Some(res),
            voxel_size_mm: None,
            smooth: 0,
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

#[derive(Clone)]
enum Entry {
    Blocks {
        label: String,
        before: BlockSnapshot,
        dabs: Vec<Dab>,
    },
    Volume {
        label: String,
        before: Arc<Volume>,
        new_res: f32,
        smooth: u32,
    },
}

impl Entry {
    fn label(&self) -> &str {
        match self {
            Entry::Blocks { label, .. } => label,
            Entry::Volume { label, .. } => label,
        }
    }

    fn memory_bytes(&self) -> usize {
        match self {
            Entry::Blocks { before, dabs, .. } => {
                before.memory_bytes() + dabs.len() * std::mem::size_of::<Dab>()
            }
            Entry::Volume { before, .. } => before.stats().memory_bytes,
        }
    }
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
    pub volume: Volume,
    pub symmetry_x: bool,
    undo_stack: Vec<Entry>,
    redo_stack: Vec<Entry>,
    total_steps: u64,
    history_budget: usize,
}

impl SculptDoc {
    pub fn new(name: impl Into<String>, volume: Volume) -> Self {
        Self {
            name: name.into(),
            volume,
            symmetry_x: false,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            total_steps: 0,
            history_budget: HISTORY_BUDGET_BYTES,
        }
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

    /// Undo the last edit. Returns the label of the undone step.
    pub fn undo(&mut self) -> Option<String> {
        let entry = self.undo_stack.pop()?;
        let label = entry.label().to_owned();
        match &entry {
            Entry::Blocks { before, .. } => self.volume.restore(before),
            Entry::Volume { before, .. } => self.volume = (**before).clone(),
        }
        self.redo_stack.push(entry);
        Some(label)
    }

    /// Redo the last undone edit. Returns the label of the redone step.
    pub fn redo(&mut self) -> Option<String> {
        let entry = self.redo_stack.pop()?;
        let label = entry.label().to_owned();
        match &entry {
            Entry::Blocks { before, dabs, .. } => {
                self.volume.restore(before);
                let mut ctx = EditCtx::new(&mut self.volume);
                for dab in dabs {
                    apply_dab(&mut ctx, dab);
                }
                let _ = ctx.finish_before();
            }
            Entry::Volume {
                before,
                new_res,
                smooth,
                ..
            } => {
                let mut vol = resample_volume(before, *new_res);
                for _ in 0..*smooth {
                    vol = smooth_volume(&vol);
                }
                self.volume = vol;
            }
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
            self.push_entry(Entry::Blocks {
                label: session.label.clone(),
                before,
                dabs: session.dabs,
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

    /// Remesh with explicit options: target resolution or voxel size in mm, plus optional
    /// smoothing passes applied to the resampled field.
    pub fn remesh_with(&mut self, opts: &RemeshOptions) -> Result<RemeshStats, String> {
        let target = opts.target_res()?.clamp(8.0, 8192.0);
        let smooth = opts.smooth.min(4);
        let old_res = self.volume.res;
        let old_active = self.volume.block_count();
        let old = Arc::new(self.volume.clone());
        let mut new_volume = resample_volume(&old, target);
        for _ in 0..smooth {
            new_volume = smooth_volume(&new_volume);
        }
        let stats = RemeshStats {
            old_res,
            new_res: new_volume.res,
            old_active_blocks: old_active,
            new_active_blocks: new_volume.block_count(),
            memory_bytes: new_volume.stats().memory_bytes,
            voxel_size_mm: voxel_mm_for_res(new_volume.res),
            smooth_passes: smooth,
        };
        self.volume = new_volume;
        self.push_entry(Entry::Volume {
            label: format!("remesh {} -> {}", old_res.round(), target.round()),
            before: old,
            new_res: target,
            smooth,
        });
        self.total_steps += 1;
        Ok(stats)
    }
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

/// Resample one block of the new grid from the old volume. Pure function of `old`.
fn resample_block(old: &Volume, b: BCoord, scale: f32) -> [f32; BLOCK_POINTS] {
    // Old grid patch needed for trilinear samples of all 9^3 new points.
    let mut lo = [0i32; 3];
    let mut hi = [0i32; 3];
    for a in 0..3 {
        let first = (b[a] * 8) as f64 * scale as f64;
        let last = ((b[a] + 1) * 8) as f64 * scale as f64;
        lo[a] = first.floor() as i32 - 1;
        hi[a] = last.ceil() as i32 + 1;
    }
    let dims = [
        (hi[0] - lo[0] + 1) as usize,
        (hi[1] - lo[1] + 1) as usize,
        (hi[2] - lo[2] + 1) as usize,
    ];
    let patch_volume = dims[0] * dims[1] * dims[2];
    let mut arr = [0.0f32; BLOCK_POINTS];
    if patch_volume <= 4_000_000 {
        let mut patch = vec![0.0f32; patch_volume];
        for px in 0..dims[0] {
            for py in 0..dims[1] {
                for pz in 0..dims[2] {
                    patch[(px * dims[1] + py) * dims[2] + pz] = old.sample_grid_f([
                        lo[0] + px as i32,
                        lo[1] + py as i32,
                        lo[2] + pz as i32,
                    ]);
                }
            }
        }
        let at = |px: usize, py: usize, pz: usize| patch[(px * dims[1] + py) * dims[2] + pz];
        for lx in 0..9 {
            for ly in 0..9 {
                for lz in 0..9 {
                    let gx = (b[0] * 8 + lx) as f32 * scale - lo[0] as f32;
                    let gy = (b[1] * 8 + ly) as f32 * scale - lo[1] as f32;
                    let gz = (b[2] * 8 + lz) as f32 * scale - lo[2] as f32;
                    let x0 = (gx.floor() as usize).min(dims[0] - 2);
                    let y0 = (gy.floor() as usize).min(dims[1] - 2);
                    let z0 = (gz.floor() as usize).min(dims[2] - 2);
                    let fx = (gx - x0 as f32).clamp(0.0, 1.0);
                    let fy = (gy - y0 as f32).clamp(0.0, 1.0);
                    let fz = (gz - z0 as f32).clamp(0.0, 1.0);
                    let c00 = at(x0, y0, z0) + (at(x0 + 1, y0, z0) - at(x0, y0, z0)) * fx;
                    let c10 =
                        at(x0, y0 + 1, z0) + (at(x0 + 1, y0 + 1, z0) - at(x0, y0 + 1, z0)) * fx;
                    let c01 =
                        at(x0, y0, z0 + 1) + (at(x0 + 1, y0, z0 + 1) - at(x0, y0, z0 + 1)) * fx;
                    let c11 = at(x0, y0 + 1, z0 + 1)
                        + (at(x0 + 1, y0 + 1, z0 + 1) - at(x0, y0 + 1, z0 + 1)) * fx;
                    let c0 = c00 + (c10 - c00) * fy;
                    let c1 = c01 + (c11 - c01) * fy;
                    let v = c0 + (c1 - c0) * fz;
                    arr[li(lx, ly, lz)] = (v / scale).clamp(-BAND, BAND);
                }
            }
        }
    } else {
        for lx in 0..9 {
            for ly in 0..9 {
                for lz in 0..9 {
                    let g = Vec3::new(
                        (b[0] * 8 + lx) as f32 * scale,
                        (b[1] * 8 + ly) as f32 * scale,
                        (b[2] * 8 + lz) as f32 * scale,
                    );
                    arr[li(lx, ly, lz)] = (old.sample_trilinear(g) / scale).clamp(-BAND, BAND);
                }
            }
        }
    }
    arr
}

/// Resample a volume onto a new voxel resolution by trilinear sampling of the old field.
/// Blocks are independent, so the work is split across threads; output is identical for any
/// thread count and identical to the v0.1.0 serial implementation.
pub fn resample_volume(old: &Volume, new_res: f32) -> Volume {
    let new_res = new_res.clamp(8.0, 8192.0);
    let mut out = Volume::new(new_res, old.origin);
    let scale = old.res / new_res; // old voxels per new voxel
    let mut candidates: HashSet<[i32; 3]> = HashSet::new();
    for b in old.active_coords() {
        let mut lo = [0.0f32; 3];
        let mut hi = [0.0f32; 3];
        for a in 0..3 {
            // Old band hull in new grid coordinates.
            lo[a] = (b[a] as f32 * 8.0 - 1.0) / scale;
            hi[a] = ((b[a] + 1) as f32 * 8.0 + 1.0) / scale;
        }
        let b0 = [
            (lo[0] / 8.0).floor() as i32 - 1,
            (lo[1] / 8.0).floor() as i32 - 1,
            (lo[2] / 8.0).floor() as i32 - 1,
        ];
        let b1 = [
            (hi[0] / 8.0).floor() as i32 + 1,
            (hi[1] / 8.0).floor() as i32 + 1,
            (hi[2] / 8.0).floor() as i32 + 1,
        ];
        for bx in b0[0]..=b1[0] {
            for by in b0[1]..=b1[1] {
                for bz in b0[2]..=b1[2] {
                    candidates.insert([bx, by, bz]);
                }
            }
        }
    }
    let mut cand: Vec<[i32; 3]> = candidates.into_iter().collect();
    cand.sort_unstable();

    let results: Vec<(BCoord, [f32; BLOCK_POINTS])> = threads::map_chunks(&cand, |chunk| {
        chunk
            .iter()
            .map(|&b| (b, resample_block(old, b, scale)))
            .collect()
    });
    for (b, arr) in results {
        out.put_block(b, arr);
    }
    out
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
