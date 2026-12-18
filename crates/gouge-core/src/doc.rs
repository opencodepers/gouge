//! Sculpt document: volume plus symmetry, brush strokes, undo/redo history and remesh.

use crate::brush::{apply_dab, surface_normal, BrushKind, BrushParams, Dab, EditCtx, Falloff};
use crate::volume::{BlockSnapshot, Volume, BAND};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::Arc;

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
}

#[derive(Clone)]
enum Entry {
    Blocks {
        label: String,
        before: BlockSnapshot,
        after: BlockSnapshot,
    },
    Volume {
        label: String,
        before: Arc<Volume>,
        after: Arc<Volume>,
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
            Entry::Blocks { before, after, .. } => before.memory_bytes() + after.memory_bytes(),
            Entry::Volume { before, after, .. } => {
                before.stats().memory_bytes + after.stats().memory_bytes
            }
        }
    }
}

/// Maximum number of history entries kept.
pub const MAX_HISTORY_ENTRIES: usize = 64;
/// History memory budget in bytes. Oldest entries are dropped beyond this.
pub const HISTORY_BUDGET_BYTES: usize = 1 << 30;

/// A sculpt document: the sparse volume, symmetry setting, and undo/redo stacks.
#[derive(Clone)]
pub struct SculptDoc {
    pub name: String,
    pub volume: Volume,
    pub symmetry_x: bool,
    undo_stack: Vec<Entry>,
    redo_stack: Vec<Entry>,
    total_steps: u64,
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
        while bytes > HISTORY_BUDGET_BYTES && self.undo_stack.len() > 1 {
            let removed = self.undo_stack.remove(0);
            bytes -= removed.memory_bytes();
        }
        self.redo_stack.clear();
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
            Entry::Blocks { after, .. } => self.volume.restore(after),
            Entry::Volume { after, .. } => self.volume = (**after).clone(),
        }
        self.undo_stack.push(entry);
        Some(label)
    }

    /// Snap a world point to the surface when it is close to the band.
    pub fn snap(&self, p: Vec3) -> Vec3 {
        self.volume.snap_world(p).unwrap_or(p)
    }

    /// Build the dab list for one stroke (already mirrored for X symmetry).
    fn stroke_dabs(&self, params: &BrushParams, points: &[Vec3]) -> Result<Vec<Dab>, String> {
        if points.is_empty() {
            return Err("stroke has no points".to_owned());
        }
        let vol = &self.volume;
        let grid_radius = (params.radius * vol.res).max(1.0);
        let strength = params.strength.clamp(-1.0, 1.0);
        let snapped: Vec<Vec3> = points.iter().map(|&p| self.snap(p)).collect();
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
        if let Some(l) = samples.last() {
            if (*l - last).length() > step * 0.2 {
                samples.push(last);
            }
        }
        for sample in samples {
            let c = vol.snap_world(sample).unwrap_or(sample);
            let n = surface_normal(vol, c);
            push(&mut dabs, c, n, Vec3::ZERO);
        }
        Ok(dabs)
    }

    /// Apply one stroke as a single undo step.
    pub fn apply_stroke(
        &mut self,
        params: &BrushParams,
        points: &[Vec3],
    ) -> Result<StrokeStats, String> {
        let dabs = self.stroke_dabs(params, points)?;
        let (before, after) = {
            let mut ctx = EditCtx::new(&mut self.volume);
            for dab in &dabs {
                apply_dab(&mut ctx, dab);
            }
            ctx.finish()
        };
        let changed = before.blocks.len().max(before.masks.len());
        if !before.is_empty() {
            self.push_entry(Entry::Blocks {
                label: params.kind.name().to_owned(),
                before,
                after,
            });
            self.total_steps += 1;
        }
        Ok(StrokeStats {
            brush: params.kind.name().to_owned(),
            dabs: dabs.len(),
            blocks_changed: changed,
            triangles_before: None,
            triangles_after: None,
        })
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
        let new_res = new_res.clamp(8.0, 8192.0);
        let old_res = self.volume.res;
        let old_active = self.volume.block_count();
        let old = self.volume.clone();
        let new_volume = resample_volume(&old, new_res);
        let stats = RemeshStats {
            old_res,
            new_res: new_volume.res,
            old_active_blocks: old_active,
            new_active_blocks: new_volume.block_count(),
            memory_bytes: new_volume.stats().memory_bytes,
        };
        self.volume = new_volume;
        self.push_entry(Entry::Volume {
            label: format!("remesh {} -> {}", old_res.round(), new_res.round()),
            before: Arc::new(old),
            after: Arc::new(self.volume.clone()),
        });
        self.total_steps += 1;
        Ok(stats)
    }
}

/// Resample a volume onto a new voxel resolution by trilinear sampling of the old field.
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

    for b in cand {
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
        let mut arr = [0.0f32; crate::volume::BLOCK_POINTS];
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
                        arr[crate::volume::li(lx, ly, lz)] = (v / scale).clamp(-BAND, BAND);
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
                        arr[crate::volume::li(lx, ly, lz)] =
                            (old.sample_trilinear(g) / scale).clamp(-BAND, BAND);
                    }
                }
            }
        }
        out.put_block(b, arr);
    }
    out
}
