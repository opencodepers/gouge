//! Polypaint, cavity masking and insert mesh for `SculptDoc`.
//!
//! Polypaint is stored per grid cell in sparse RGB blocks on each volume level, next to masks
//! and polygroups. The extracted mesh samples these values at its vertices. Painted blocks
//! live only where colour was applied, so unpainted documents keep their old file size.

use crate::doc::{MaskStats, RemeshOptions, RemeshStats, SculptDoc};
use crate::shapes::build_shape;
use crate::threads;
use crate::volume::{
    li, BCoord, BlockSnapshot, Volume, BAND, BLOCK, BLOCK_POINTS, COLOR_BLOCK_BYTES,
};
use glam::{Quat, Vec3};
use serde::Serialize;
use std::collections::BTreeMap;

/// Colour shown for unpainted surface cells (matches the clay look closely enough that a fresh
/// painted view does not jump).
pub const PAINT_BASE: [f32; 3] = [0.70, 0.65, 0.57];

/// Result of a paint or fill operation.
#[derive(Clone, Debug, Serialize)]
pub struct ColorStats {
    pub action: String,
    pub cells: usize,
    pub blocks_changed: usize,
    /// Target colour in 0..1 RGB.
    pub color: [f32; 3],
}

/// Summary of polypaint on the active level.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ColorInfo {
    pub color_blocks: usize,
    pub painted_cells: usize,
    /// True when at least one cell has a stored colour.
    pub painted: bool,
}

/// Result of inserting a shape or mesh volume into the active level.
#[derive(Clone, Debug, Serialize)]
pub struct InsertStats {
    pub source: String,
    pub mirrored: bool,
    pub scale: f32,
    pub target_res: f32,
    pub merged_active_blocks: usize,
    /// Remesh statistics when the join was remeshed.
    pub remesh: Option<RemeshStats>,
}

#[inline]
fn color_to_u8(color: [f32; 3]) -> [u8; 3] {
    [
        (color[0].clamp(0.0, 1.0) * 255.0).round() as u8,
        (color[1].clamp(0.0, 1.0) * 255.0).round() as u8,
        (color[2].clamp(0.0, 1.0) * 255.0).round() as u8,
    ]
}

fn base_u8() -> [f32; 3] {
    [
        PAINT_BASE[0] * 255.0,
        PAINT_BASE[1] * 255.0,
        PAINT_BASE[2] * 255.0,
    ]
}

/// One mask block change: block coordinate, old block, new block.
type MaskChange = (
    BCoord,
    Option<Box<[u8; BLOCK_POINTS]>>,
    Option<Box<[u8; BLOCK_POINTS]>>,
);

/// Cells on the active level that carry a stored colour.
pub fn painted_cells(vol: &Volume) -> usize {
    let mut n = 0;
    for b in vol.color_coords() {
        let Some(c) = vol.color_block_at(b) else {
            continue;
        };
        for i in 0..BLOCK_POINTS {
            let k = i * 3;
            if (c[k] | c[k + 1] | c[k + 2]) != 0 {
                n += 1;
            }
        }
    }
    n
}

/// Copy polypaint from `src` to `dst` where a surface cell of `dst` has no colour yet. Used by
/// split by polygroup so both parts keep the paint of the source surface.
pub fn transfer_colors(src: &Volume, dst: &mut Volume) {
    if src.color_block_count() == 0 {
        return;
    }
    let mut blocks: BTreeMap<BCoord, Box<[u8; COLOR_BLOCK_BYTES]>> = BTreeMap::new();
    for b in dst.active_coords() {
        let Some(data) = dst.active_block(b) else {
            continue;
        };
        let base = [b[0] * BLOCK, b[1] * BLOCK, b[2] * BLOCK];
        let mut entry: Option<Box<[u8; COLOR_BLOCK_BYTES]>> = None;
        for lx in 0..8i32 {
            for ly in 0..8i32 {
                for lz in 0..8i32 {
                    let idx = li(lx, ly, lz);
                    if data[idx].abs() > BAND {
                        continue;
                    }
                    let p = [base[0] + lx, base[1] + ly, base[2] + lz];
                    let c = src.color_at(p);
                    if (c[0] | c[1] | c[2]) == 0 {
                        continue;
                    }
                    let arr = entry.get_or_insert_with(|| Box::new([0u8; COLOR_BLOCK_BYTES]));
                    let k = idx * 3;
                    arr[k] = c[0];
                    arr[k + 1] = c[1];
                    arr[k + 2] = c[2];
                }
            }
        }
        if let Some(arr) = entry {
            blocks.insert(b, arr);
        }
    }
    for (b, arr) in blocks {
        dst.set_color_block(b, Some(arr));
    }
}

impl SculptDoc {
    fn commit_colors(
        &mut self,
        label: &str,
        color: [u8; 3],
        cells: usize,
        before: BlockSnapshot,
        after: BlockSnapshot,
        new_vol: Volume,
    ) -> ColorStats {
        let blocks_changed = after.colors.len();
        self.replace_active_volume(new_vol);
        if !(before.colors.is_empty() && after.colors.is_empty()) {
            self.push_snapshots(label, before, after);
        }
        ColorStats {
            action: label.to_owned(),
            cells,
            blocks_changed,
            color: [
                color[0] as f32 / 255.0,
                color[1] as f32 / 255.0,
                color[2] as f32 / 255.0,
            ],
        }
    }

    /// Paint polypaint colour along world points (each point snaps to the surface). Surface
    /// cells within `radius` blend from their current colour toward `color` by falloff and
    /// `strength` (0..1). The protection mask weakens the blend by `1 - mask / 255`, so a
    /// fully masked cell takes no colour. Document symmetry applies: each point is repeated
    /// on the enabled mirror planes and in radial copies around the Y axis. Undoable as one
    /// step.
    pub fn paint_color(
        &mut self,
        points: &[Vec3],
        radius: f32,
        color: [f32; 3],
        strength: f32,
    ) -> Result<ColorStats, String> {
        if points.is_empty() {
            return Err("paint stroke has no points".to_owned());
        }
        if !(radius.is_finite() && radius > 0.0) {
            return Err("paint radius must be positive".to_owned());
        }
        let target = color_to_u8(color);
        let target_f = [target[0] as f32, target[1] as f32, target[2] as f32];
        let strength = strength.clamp(0.0, 1.0);
        let vol = self.volume.clone();
        let mut changed: BTreeMap<BCoord, Box<[u8; COLOR_BLOCK_BYTES]>> = BTreeMap::new();
        let mut cells = 0usize;
        let sym = self.symmetry();
        let mut centers: Vec<Vec3> = Vec::with_capacity(points.len() * 2);
        for &raw in points {
            let p = vol.snap_world(raw).unwrap_or(raw);
            for q in sym.images(p) {
                centers.push(q);
            }
        }
        let base = base_u8();
        for p in centers {
            let g = vol.world_to_grid(p);
            let r = radius * vol.res;
            for b in vol.blocks_in_grid_sphere(g, r) {
                let Some(data) = vol.active_block(b) else {
                    continue;
                };
                let block_base = [b[0] * BLOCK, b[1] * BLOCK, b[2] * BLOCK];
                for lx in 0..8i32 {
                    for ly in 0..8i32 {
                        for lz in 0..8i32 {
                            let idx = li(lx, ly, lz);
                            if data[idx].abs() > BAND {
                                continue;
                            }
                            let gp = [block_base[0] + lx, block_base[1] + ly, block_base[2] + lz];
                            let d = Vec3::new(gp[0] as f32, gp[1] as f32, gp[2] as f32) - g;
                            let d2 = d.length_squared();
                            if d2 > r * r {
                                continue;
                            }
                            let mask = vol.mask_at(gp) as f32 / 255.0;
                            let t = 1.0 - d2.sqrt() / r;
                            let w = strength * t * t * (3.0 - 2.0 * t) * (1.0 - mask);
                            if w <= 0.0 {
                                continue;
                            }
                            let entry = changed.entry(b).or_insert_with(|| {
                                vol.color_block_at(b)
                                    .unwrap_or_else(|| Box::new([0u8; COLOR_BLOCK_BYTES]))
                            });
                            let k = idx * 3;
                            let has = (entry[k] | entry[k + 1] | entry[k + 2]) != 0;
                            let old = if has {
                                [entry[k] as f32, entry[k + 1] as f32, entry[k + 2] as f32]
                            } else {
                                base
                            };
                            let mut new = [0u8; 3];
                            let mut diff = false;
                            for c in 0..3 {
                                let v = (old[c] + (target_f[c] - old[c]) * w)
                                    .round()
                                    .clamp(0.0, 255.0)
                                    as u8;
                                new[c] = v;
                                if v != entry[k + c] {
                                    diff = true;
                                }
                            }
                            if diff {
                                entry[k] = new[0];
                                entry[k + 1] = new[1];
                                entry[k + 2] = new[2];
                                cells += 1;
                            }
                        }
                    }
                }
            }
        }
        let mut before = BlockSnapshot::default();
        let mut after = BlockSnapshot::default();
        let mut level = vol.clone();
        for (b, arr) in changed {
            if arr.iter().all(|&v| v == 0) {
                continue;
            }
            let old = vol.color_block_at(b);
            if old.as_deref() == Some(&arr) {
                continue;
            }
            before.colors.push((b, old));
            let boxed = Box::new(*arr);
            after.colors.push((b, Some(boxed.clone())));
            level.set_color_block(b, Some(boxed));
        }
        Ok(self.commit_colors("paint colour", target, cells, before, after, level))
    }

    /// Fill every surface cell of the active level with `color`. Undoable.
    pub fn fill_color(&mut self, color: [f32; 3]) -> Result<ColorStats, String> {
        let target = color_to_u8(color);
        let vol = self.volume.clone();
        let mut before = BlockSnapshot::default();
        let mut after = BlockSnapshot::default();
        let mut level = vol.clone();
        let mut cells = 0usize;
        for b in vol.active_coords() {
            let Some(data) = vol.active_block(b) else {
                continue;
            };
            let old = vol.color_block_at(b);
            let mut arr = *old
                .clone()
                .unwrap_or_else(|| Box::new([0u8; COLOR_BLOCK_BYTES]));
            let mut changed = false;
            for lx in 0..8i32 {
                for ly in 0..8i32 {
                    for lz in 0..8i32 {
                        let idx = li(lx, ly, lz);
                        if data[idx].abs() > BAND {
                            continue;
                        }
                        let k = idx * 3;
                        if arr[k] != target[0] || arr[k + 1] != target[1] || arr[k + 2] != target[2]
                        {
                            arr[k] = target[0];
                            arr[k + 1] = target[1];
                            arr[k + 2] = target[2];
                            cells += 1;
                            changed = true;
                        }
                    }
                }
            }
            if changed {
                if arr.iter().all(|&v| v == 0) {
                    before.colors.push((b, old));
                    after.colors.push((b, None));
                    level.set_color_block(b, None);
                } else {
                    before.colors.push((b, old));
                    let boxed = Box::new(arr);
                    after.colors.push((b, Some(boxed.clone())));
                    level.set_color_block(b, Some(boxed));
                }
            }
        }
        Ok(self.commit_colors("fill colour", target, cells, before, after, level))
    }

    /// Fill surface cells that belong to polygroup `group` (1..=255) with `color`. Undoable.
    pub fn fill_group_color(&mut self, group: u8, color: [f32; 3]) -> Result<ColorStats, String> {
        if group == 0 {
            return Err("polygroup id must be 1 to 255 (0 means ungrouped)".to_owned());
        }
        let target = color_to_u8(color);
        let vol = self.volume.clone();
        let mut before = BlockSnapshot::default();
        let mut after = BlockSnapshot::default();
        let mut level = vol.clone();
        let mut cells = 0usize;
        for b in vol.active_coords() {
            let Some(data) = vol.active_block(b) else {
                continue;
            };
            let Some(grp) = vol.group_block_at(b) else {
                continue;
            };
            let old = vol.color_block_at(b);
            let mut arr = *old
                .clone()
                .unwrap_or_else(|| Box::new([0u8; COLOR_BLOCK_BYTES]));
            let mut changed = false;
            for lx in 0..8i32 {
                for ly in 0..8i32 {
                    for lz in 0..8i32 {
                        let idx = li(lx, ly, lz);
                        if data[idx].abs() > BAND || grp[idx] != group {
                            continue;
                        }
                        let k = idx * 3;
                        if arr[k] != target[0] || arr[k + 1] != target[1] || arr[k + 2] != target[2]
                        {
                            arr[k] = target[0];
                            arr[k + 1] = target[1];
                            arr[k + 2] = target[2];
                            cells += 1;
                            changed = true;
                        }
                    }
                }
            }
            if changed {
                if arr.iter().all(|&v| v == 0) {
                    before.colors.push((b, old));
                    after.colors.push((b, None));
                    level.set_color_block(b, None);
                } else {
                    before.colors.push((b, old));
                    let boxed = Box::new(arr);
                    after.colors.push((b, Some(boxed.clone())));
                    level.set_color_block(b, Some(boxed));
                }
            }
        }
        Ok(self.commit_colors("fill group colour", target, cells, before, after, level))
    }

    /// Remove every polypaint colour block on the active level. Undoable.
    pub fn clear_color(&mut self) -> Result<ColorStats, String> {
        let vol = self.volume.clone();
        let coords = vol.color_coords();
        let mut before = BlockSnapshot::default();
        let mut after = BlockSnapshot::default();
        let mut level = vol.clone();
        for b in coords {
            before.colors.push((b, vol.color_block_at(b)));
            after.colors.push((b, None));
            level.set_color_block(b, None);
        }
        Ok(self.commit_colors("clear colour", [0, 0, 0], 0, before, after, level))
    }

    /// Summary of polypaint on the active level.
    pub fn color_info(&self) -> ColorInfo {
        let vol = &self.volume;
        let blocks = vol.color_block_count();
        ColorInfo {
            color_blocks: blocks,
            painted_cells: painted_cells(vol),
            painted: blocks > 0,
        }
    }

    /// Colour at a world point on the surface: returns `(r, g, b)` in 0..1 and whether the cell
    /// was painted. The point snaps to the surface; an error is returned when no surface is near.
    pub fn pick_color(&self, point: Vec3) -> Result<([f32; 3], bool), String> {
        let vol = &self.volume;
        let p = vol
            .snap_world(point)
            .ok_or_else(|| "pick colour: no surface near the point".to_owned())?;
        let c = vol.color_at_world(p);
        let painted = (c[0] | c[1] | c[2]) != 0;
        if painted {
            Ok((
                [
                    c[0] as f32 / 255.0,
                    c[1] as f32 / 255.0,
                    c[2] as f32 / 255.0,
                ],
                true,
            ))
        } else {
            Ok((PAINT_BASE, false))
        }
    }

    /// Mask by cavity (curvature): protect surface cells whose concave curvature exceeds
    /// `threshold` (curvature in inverse world units; 1.0 means a concave radius of 1 unit).
    /// With `invert`, every other surface cell is masked instead. Undoable.
    pub fn mask_by_cavity(&mut self, threshold: f32, invert: bool) -> Result<MaskStats, String> {
        if !(threshold.is_finite() && threshold >= 0.0) {
            return Err("cavity threshold must be zero or positive".to_owned());
        }
        let vol = self.volume.clone();
        let coords = vol.active_coords();
        let cut = threshold;
        let res = vol.res;
        let results: Vec<MaskChange> = threads::map_chunks(&coords, |chunk| {
            let mut out = Vec::with_capacity(chunk.len());
            for &b in chunk {
                let Some(data) = vol.active_block(b) else {
                    continue;
                };
                let old = vol.mask_block_at(b);
                let base_p = [b[0] * BLOCK, b[1] * BLOCK, b[2] * BLOCK];
                let mut arr = [0u8; BLOCK_POINTS];
                let mut any = false;
                for lx in 0..8i32 {
                    for ly in 0..8i32 {
                        for lz in 0..8i32 {
                            let idx = li(lx, ly, lz);
                            let f = data[idx];
                            if f.abs() > BAND {
                                continue;
                            }
                            let p = [base_p[0] + lx, base_p[1] + ly, base_p[2] + lz];
                            let sum = vol.sample_grid_f([p[0] + 1, p[1], p[2]])
                                + vol.sample_grid_f([p[0] - 1, p[1], p[2]])
                                + vol.sample_grid_f([p[0], p[1] + 1, p[2]])
                                + vol.sample_grid_f([p[0], p[1] - 1, p[2]])
                                + vol.sample_grid_f([p[0], p[1], p[2] + 1])
                                + vol.sample_grid_f([p[0], p[1], p[2] - 1]);
                            // Discrete Laplacian of the field; concave cells have L < 0.
                            // Scale to world curvature: -L * res / 2.
                            let cavity = -(sum - 6.0 * f) * res * 0.5;
                            let hit = cavity > cut;
                            if hit != invert {
                                arr[idx] = 255;
                                any = true;
                            }
                        }
                    }
                }
                let new = if any { Some(Box::new(arr)) } else { None };
                if new.is_some() || old.is_some() {
                    out.push((b, old, new));
                }
            }
            out
        });
        let mut before = BlockSnapshot::default();
        let mut after = BlockSnapshot::default();
        let mut level = vol.clone();
        for (b, old, new) in results {
            if old == new {
                continue;
            }
            before.masks.push((b, old));
            after.masks.push((b, new.clone()));
            level.set_mask_block(b, new);
        }
        Ok(self.commit_mask_change("mask by cavity", before, after, level))
    }

    /// Insert a volume (`src`, for example a starter shape or a voxelized OBJ) into the active
    /// level at `center` world position. `size` scales the largest source dimension to that
    /// many world units (None keeps the source size). `rotation_deg` is XYZ Euler rotation in
    /// degrees. With `mirror_x`, a second copy mirrored across X = 0 is inserted too. The
    /// volumes are merged by a boolean union on the active level; with `remesh_join` the
    /// merged level is then remeshed at the same resolution (with detail projection) to clean
    /// the join; that remesh is a second undo step and drops higher levels, masks, polygroups
    /// and polypaint of the active level. Undoable.
    #[allow(clippy::too_many_arguments)]
    pub fn insert_volume(
        &mut self,
        src: &Volume,
        source_name: &str,
        center: Vec3,
        size: Option<f32>,
        rotation_deg: [f32; 3],
        mirror_x: bool,
        remesh_join: bool,
    ) -> Result<InsertStats, String> {
        let base = self.volume.clone();
        if src.block_count() == 0 {
            return Err("insert mesh: source has no surface".to_owned());
        }
        let (lo, hi) = src
            .bounds()
            .ok_or_else(|| "insert mesh: source has no bounds".to_owned())?;
        let ext = hi - lo;
        let max_ext = ext.max_element().max(1e-6);
        let scale = match size {
            Some(s) => {
                if !(s.is_finite() && s > 0.0) {
                    return Err("insert mesh: size must be positive".to_owned());
                }
                s / max_ext
            }
            None => 1.0,
        };
        let src_center = (lo + hi) * 0.5;
        let rot = Quat::from_euler(
            glam::EulerRot::XYZ,
            rotation_deg[0].to_radians(),
            rotation_deg[1].to_radians(),
            rotation_deg[2].to_radians(),
        );
        let inv_rot = rot.inverse();
        let eval_into = |dst: &mut Volume, mirror: bool| {
            // World-space AABB of the (possibly mirrored) transformed copy.
            let half = ext * 0.5 * scale;
            let mut alo = Vec3::splat(f32::INFINITY);
            let mut ahi = Vec3::splat(f32::NEG_INFINITY);
            for &sx in &[-1.0f32, 1.0] {
                for &sy in &[-1.0f32, 1.0] {
                    for &sz in &[-1.0f32, 1.0] {
                        let corner = Vec3::new(half.x * sx, half.y * sy, half.z * sz);
                        let w = rot * corner + center;
                        let w = if mirror { Vec3::new(-w.x, w.y, w.z) } else { w };
                        alo = alo.min(w);
                        ahi = ahi.max(w);
                    }
                }
            }
            let glo = base.world_to_grid(alo) - Vec3::splat(BAND + 2.0);
            let ghi = base.world_to_grid(ahi) + Vec3::splat(BAND + 2.0);
            let b0 = [
                (glo.x / BLOCK as f32).floor() as i32,
                (glo.y / BLOCK as f32).floor() as i32,
                (glo.z / BLOCK as f32).floor() as i32,
            ];
            let b1 = [
                (ghi.x / BLOCK as f32).floor() as i32,
                (ghi.y / BLOCK as f32).floor() as i32,
                (ghi.z / BLOCK as f32).floor() as i32,
            ];
            let bound = 1.6 * 4.0 * 3.0f32.sqrt() + BAND;
            let eval = |p_world: Vec3| -> f32 {
                let p = if mirror {
                    Vec3::new(-p_world.x, p_world.y, p_world.z)
                } else {
                    p_world
                };
                let q = src_center + (inv_rot * (p - center)) / scale;
                let f = src.sample_world(q);
                // Convert the world-space distance to voxel units of the target grid.
                (f * scale * base.res).clamp(-BAND, BAND)
            };
            for bx in b0[0]..=b1[0] {
                for by in b0[1]..=b1[1] {
                    for bz in b0[2]..=b1[2] {
                        let b = [bx, by, bz];
                        let c = base.grid_to_world(Vec3::new(
                            (bx * BLOCK + 4) as f32,
                            (by * BLOCK + 4) as f32,
                            (bz * BLOCK + 4) as f32,
                        ));
                        let fc = eval(c);
                        if fc > bound {
                            continue;
                        }
                        if fc < -bound {
                            dst.put_block(b, [-BAND; BLOCK_POINTS]);
                            continue;
                        }
                        let mut arr = dst.block_data(b).unwrap_or([BAND; BLOCK_POINTS]);
                        for lx in 0..9i32 {
                            for ly in 0..9i32 {
                                for lz in 0..9i32 {
                                    let p = base.grid_to_world(Vec3::new(
                                        (bx * BLOCK + lx) as f32,
                                        (by * BLOCK + ly) as f32,
                                        (bz * BLOCK + lz) as f32,
                                    ));
                                    let v = eval(p);
                                    let i = li(lx, ly, lz);
                                    arr[i] = arr[i].min(v);
                                }
                            }
                        }
                        dst.put_block(b, arr);
                    }
                }
            }
        };
        let mut added = base.clone();
        eval_into(&mut added, false);
        if mirror_x {
            eval_into(&mut added, true);
        }
        let mut coords = base.active_coords();
        coords.extend(added.active_coords());
        coords.sort_unstable();
        coords.dedup();
        let merged = added;
        let merged_blocks = merged.block_count();
        let before = base.snapshot(&coords);
        let after = merged.snapshot(&coords);
        self.replace_active_volume(merged);
        self.push_snapshots("insert mesh", before, after);
        let mut remesh = None;
        if remesh_join {
            let opts = RemeshOptions {
                res: Some(base.res),
                voxel_size_mm: None,
                smooth: 0,
                snap_grid: false,
                project: true,
                fill_holes: false,
                hole_limit_blocks: 0,
            };
            remesh = Some(self.remesh_with(&opts)?);
        }
        Ok(InsertStats {
            source: source_name.to_owned(),
            mirrored: mirror_x,
            scale,
            target_res: base.res,
            merged_active_blocks: merged_blocks,
            remesh,
        })
    }

    /// Build starter shape `shape` at the active level resolution and insert it. See
    /// `insert_volume` for placement, mirror and remesh behaviour.
    #[allow(clippy::too_many_arguments)]
    pub fn insert_shape(
        &mut self,
        shape: &str,
        center: Vec3,
        size: Option<f32>,
        rotation_deg: [f32; 3],
        mirror_x: bool,
        remesh_join: bool,
    ) -> Result<InsertStats, String> {
        let res = self.volume.res;
        let src = build_shape(shape, res.max(32.0))?;
        self.insert_volume(
            &src,
            shape,
            center,
            size,
            rotation_deg,
            mirror_x,
            remesh_join,
        )
    }
}
