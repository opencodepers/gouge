//! Sparse voxel SDF volume stored in 8x8x8 cell blocks.
//!
//! Each active block keeps 9x9x9 signed distance samples (one voxel of overlap with its
//! neighbours) measured in voxel units and clamped to `[-BAND, BAND]`. Regions far from the
//! surface are not stored at all: blocks that are fully outside are simply absent, and blocks
//! fully inside are tracked as z-ranges per block column ("solid"), so memory grows with the
//! surface area, not with the volume.

use glam::Vec3;
use std::collections::HashMap;
use std::sync::Arc;

/// Cells per block axis.
pub const BLOCK: i32 = 8;
/// Grid points per block axis (cells plus one shared sample).
pub const BP: i32 = 9;
/// Grid points stored per active block.
pub const BLOCK_POINTS: usize = (BP * BP * BP) as usize;
/// Bytes per polypaint colour block: one RGB triple per grid cell in the block.
pub const COLOR_BLOCK_BYTES: usize = BLOCK_POINTS * 3;
/// Field clamp in voxel units. Blocks with all samples beyond this are not stored.
pub const BAND: f32 = 3.0;

/// Block coordinate.
pub type BCoord = [i32; 3];
/// Per-column solid z-ranges keyed by `(bx, by)` block column.
pub type SolidColumns = Vec<((i32, i32), Vec<(i32, i32)>)>;

#[inline]
pub fn li(lx: i32, ly: i32, lz: i32) -> usize {
    (lx as usize) * 81 + (ly as usize) * 9 + lz as usize
}

#[inline]
pub fn block_of(p: [i32; 3]) -> BCoord {
    [
        p[0].div_euclid(BLOCK),
        p[1].div_euclid(BLOCK),
        p[2].div_euclid(BLOCK),
    ]
}

#[inline]
pub fn local_of(p: [i32; 3]) -> [i32; 3] {
    [
        p[0].rem_euclid(BLOCK),
        p[1].rem_euclid(BLOCK),
        p[2].rem_euclid(BLOCK),
    ]
}

/// State of one block. Active blocks carry data; Solid and Empty blocks are implicit.
/// Active data is reference counted so plain `Clone` of a volume or a snapshot is cheap and
/// snapshots share unchanged blocks with the live volume.
#[derive(Clone, Debug)]
pub enum Block {
    Active(Arc<[f32; BLOCK_POINTS]>),
    Solid,
    Empty,
}

impl Block {
    pub fn label(&self) -> &'static str {
        match self {
            Block::Active(_) => "active",
            Block::Solid => "solid",
            Block::Empty => "empty",
        }
    }
}

/// Sparse snapshot of block and mask states, used for undo/redo and transactions.
#[derive(Clone, Debug, Default)]
pub struct BlockSnapshot {
    pub blocks: Vec<(BCoord, Block)>,
    pub masks: Vec<(BCoord, Option<Box<[u8; BLOCK_POINTS]>>)>,
    /// Polygroup blocks: `None` means the block had no group data.
    pub groups: Vec<(BCoord, Option<Box<[u8; BLOCK_POINTS]>>)>,
    /// Polypaint colour blocks: `None` means the block had no colour data.
    pub colors: Vec<(BCoord, Option<Box<[u8; COLOR_BLOCK_BYTES]>>)>,
    /// Lasso selection blocks (v1.7.0): `None` means the block had no selection data.
    pub selections: Vec<(BCoord, Option<Box<[u8; BLOCK_POINTS]>>)>,
}

impl BlockSnapshot {
    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
            && self.masks.is_empty()
            && self.groups.is_empty()
            && self.colors.is_empty()
            && self.selections.is_empty()
    }

    pub fn memory_bytes(&self) -> usize {
        let mut bytes = 0;
        for (_, block) in &self.blocks {
            if let Block::Active(data) = block {
                bytes += std::mem::size_of_val(&**data);
            }
        }
        for (_, mask) in &self.masks {
            if let Some(m) = mask {
                bytes += std::mem::size_of_val(&**m);
            }
        }
        for (_, grp) in &self.groups {
            if let Some(g) = grp {
                bytes += std::mem::size_of_val(&**g);
            }
        }
        for (_, col) in &self.colors {
            if let Some(c) = col {
                bytes += std::mem::size_of_val(&**c);
            }
        }
        for (_, sel) in &self.selections {
            if let Some(s) = sel {
                bytes += std::mem::size_of_val(&**s);
            }
        }
        bytes
    }
}

#[derive(Clone, Debug, Default)]
pub struct VolumeStats {
    pub res: f32,
    pub voxel_size: f32,
    pub active_blocks: usize,
    pub solid_blocks: usize,
    pub mask_blocks: usize,
    pub group_blocks: usize,
    pub color_blocks: usize,
    /// Lasso selection blocks (v1.7.0).
    pub selection_blocks: usize,
    pub active_grid_points: usize,
    pub memory_bytes: usize,
}

fn solid_add(cols: &mut HashMap<(i32, i32), Vec<(i32, i32)>>, x: i32, y: i32, z: i32) {
    let list = cols.entry((x, y)).or_default();
    // Insert [z, z+1), merging with every range that overlaps or touches it. Adding a z that is
    // already solid leaves the list unchanged.
    let pos = list.partition_point(|&(_, b)| b < z);
    let mut lo = z;
    let mut hi = z + 1;
    let mut end = pos;
    while end < list.len() && list[end].0 <= hi {
        lo = lo.min(list[end].0);
        hi = hi.max(list[end].1);
        end += 1;
    }
    list.splice(pos..end, [(lo, hi)]);
}

fn solid_remove(cols: &mut HashMap<(i32, i32), Vec<(i32, i32)>>, x: i32, y: i32, z: i32) {
    let Some(list) = cols.get_mut(&(x, y)) else {
        return;
    };
    let pos = list.partition_point(|&(a, _)| a <= z);
    if pos == 0 {
        return;
    }
    let idx = pos - 1;
    let (a, b) = list[idx];
    if z < a || z >= b {
        return;
    }
    let mut replacement: Vec<(i32, i32)> = Vec::with_capacity(2);
    if a < z {
        replacement.push((a, z));
    }
    if z + 1 < b {
        replacement.push((z + 1, b));
    }
    list.splice(idx..idx + 1, replacement);
    if list.is_empty() {
        cols.remove(&(x, y));
    }
}

fn solid_contains(cols: &HashMap<(i32, i32), Vec<(i32, i32)>>, x: i32, y: i32, z: i32) -> bool {
    let Some(list) = cols.get(&(x, y)) else {
        return false;
    };
    let pos = list.partition_point(|&(a, _)| a <= z);
    pos > 0 && z < list[pos - 1].1
}

/// Classify a clamped block's samples.
pub fn classify(data: &[f32; BLOCK_POINTS]) -> Block {
    let mut lo = f32::INFINITY;
    let mut hi = f32::NEG_INFINITY;
    for &v in data.iter() {
        lo = lo.min(v);
        hi = hi.max(v);
    }
    if hi <= -BAND {
        Block::Solid
    } else if lo >= BAND {
        Block::Empty
    } else {
        Block::Active(Arc::new(*data))
    }
}

/// Sparse signed-distance volume.
#[derive(Clone)]
pub struct Volume {
    /// Voxels per world unit.
    pub res: f32,
    /// World position of grid point (0, 0, 0).
    pub origin: Vec3,
    blocks: HashMap<BCoord, Arc<[f32; BLOCK_POINTS]>>,
    solid: HashMap<(i32, i32), Vec<(i32, i32)>>,
    mask: HashMap<BCoord, Box<[u8; BLOCK_POINTS]>>,
    /// Sparse polygroup labels per grid cell: 0 = ungrouped, 1..=255 = group id.
    group: HashMap<BCoord, Box<[u8; BLOCK_POINTS]>>,
    /// Sparse polypaint colours per grid cell: RGB bytes, stored only where painted.
    color: HashMap<BCoord, Box<[u8; COLOR_BLOCK_BYTES]>>,
    /// Sparse soft lasso selection per grid cell (v1.7.0): 0 = unselected, 255 = fully
    /// selected. Kept separate from the protection mask so either can be copied to the other.
    selection: HashMap<BCoord, Box<[u8; BLOCK_POINTS]>>,
}

impl std::fmt::Debug for Volume {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Volume")
            .field("res", &self.res)
            .field("origin", &self.origin)
            .field("active_blocks", &self.blocks.len())
            .field("mask_blocks", &self.mask.len())
            .field("group_blocks", &self.group.len())
            .field("color_blocks", &self.color.len())
            .field("selection_blocks", &self.selection.len())
            .finish()
    }
}

impl Volume {
    pub fn new(res: f32, origin: Vec3) -> Self {
        Self {
            res: res.max(1.0),
            origin,
            blocks: HashMap::new(),
            solid: HashMap::new(),
            mask: HashMap::new(),
            group: HashMap::new(),
            color: HashMap::new(),
            selection: HashMap::new(),
        }
    }

    #[inline]
    pub fn voxel_size(&self) -> f32 {
        1.0 / self.res
    }

    #[inline]
    pub fn world_to_grid(&self, w: Vec3) -> Vec3 {
        (w - self.origin) * self.res
    }

    #[inline]
    pub fn grid_to_world(&self, g: Vec3) -> Vec3 {
        self.origin + g / self.res
    }

    /// Field value at an integer grid point, in voxel units, clamped to `[-BAND, BAND]`.
    #[inline]
    pub fn sample_grid_f(&self, p: [i32; 3]) -> f32 {
        let b = block_of(p);
        if let Some(data) = self.blocks.get(&b) {
            let l = local_of(p);
            data[li(l[0], l[1], l[2])]
        } else if solid_contains(&self.solid, b[0], b[1], b[2]) {
            -BAND
        } else {
            BAND
        }
    }

    /// Trilinear sample of the field at a fractional grid position, in voxel units.
    pub fn sample_trilinear(&self, g: Vec3) -> f32 {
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
                    c[(dx + 2 * (dy + 2 * dz)) as usize] =
                        self.sample_grid_f([xi + dx, yi + dy, zi + dz]);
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

    /// Field gradient at a fractional grid position, in voxel units per voxel.
    pub fn gradient_grid(&self, g: Vec3) -> Vec3 {
        let x0 = g.x.floor();
        let y0 = g.y.floor();
        let z0 = g.z.floor();
        let fx = g.x - x0;
        let fy = g.y - y0;
        let fz = g.z - z0;
        let (xi, yi, zi) = (x0 as i32, y0 as i32, z0 as i32);
        let mut grads = [Vec3::ZERO; 8];
        for dz in 0..2 {
            for dy in 0..2 {
                for dx in 0..2 {
                    let px = xi + dx;
                    let py = yi + dy;
                    let pz = zi + dz;
                    let gx = (self.sample_grid_f([px + 1, py, pz])
                        - self.sample_grid_f([px - 1, py, pz]))
                        * 0.5;
                    let gy = (self.sample_grid_f([px, py + 1, pz])
                        - self.sample_grid_f([px, py - 1, pz]))
                        * 0.5;
                    let gz = (self.sample_grid_f([px, py, pz + 1])
                        - self.sample_grid_f([px, py, pz - 1]))
                        * 0.5;
                    grads[(dx + 2 * (dy + 2 * dz)) as usize] = Vec3::new(gx, gy, gz);
                }
            }
        }
        let lerp = |a: Vec3, b: Vec3, t: f32| a + (b - a) * t;
        let g00 = lerp(grads[0], grads[1], fx);
        let g10 = lerp(grads[2], grads[3], fx);
        let g01 = lerp(grads[4], grads[5], fx);
        let g11 = lerp(grads[6], grads[7], fx);
        let g0 = lerp(g00, g10, fy);
        let g1 = lerp(g01, g11, fy);
        lerp(g0, g1, fz)
    }

    /// Signed distance at a world position, in world units.
    pub fn sample_world(&self, w: Vec3) -> f32 {
        self.sample_trilinear(self.world_to_grid(w)) * self.voxel_size()
    }

    /// Gradient at a world position in world units (points outward, magnitude ~1).
    pub fn gradient_world(&self, w: Vec3) -> Vec3 {
        self.gradient_grid(self.world_to_grid(w)) * self.res
    }

    /// Project a world point onto the zero level set. Returns `None` when the point is too far
    /// from the stored band to converge.
    pub fn snap_world(&self, w: Vec3) -> Option<Vec3> {
        let mut g = self.world_to_grid(w);
        for _ in 0..24 {
            let f = self.sample_trilinear(g);
            if !f.is_finite() || f.abs() > BAND * 2.0 {
                return None;
            }
            if f.abs() < 2e-3 {
                return Some(self.grid_to_world(g));
            }
            let grad = self.gradient_grid(g);
            let denom = grad.length_squared();
            if denom < 1e-8 {
                return None;
            }
            let step = (f / denom).clamp(-1.5, 1.5);
            g -= grad * step;
        }
        if self.sample_trilinear(g).abs() < 0.05 {
            Some(self.grid_to_world(g))
        } else {
            None
        }
    }

    /// Sphere-trace a ray (world space) against the field. Returns the first hit distance,
    /// hit position, and outward unit normal. The ray starts outside the surface.
    pub fn raycast(&self, origin: Vec3, dir: Vec3, max_t: f32) -> Option<(f32, Vec3, Vec3)> {
        let dir = dir.normalize_or_zero();
        if dir == Vec3::ZERO {
            return None;
        }
        let voxel = self.voxel_size();
        let mut t = 0.0f32;
        let mut prev_t = 0.0f32;
        let mut prev_f = self.sample_world(origin);
        if prev_f <= 0.0 {
            let n = self.gradient_world(origin);
            let n = if n.length_squared() > 1e-12 {
                n.normalize()
            } else {
                -dir
            };
            return Some((0.0, origin, n));
        }
        let mut steps = 0;
        while t < max_t && steps < 4096 {
            let p = origin + dir * t;
            let f = self.sample_world(p);
            if f <= 0.0 {
                // Bisect between prev_t (outside) and t (inside).
                let (mut a, mut b) = (prev_t, t);
                for _ in 0..20 {
                    let m = 0.5 * (a + b);
                    let fm = self.sample_world(origin + dir * m);
                    if fm > 0.0 {
                        a = m;
                    } else {
                        b = m;
                    }
                }
                let hit_t = 0.5 * (a + b);
                let hit = origin + dir * hit_t;
                let mut n = self.gradient_world(hit);
                if n.length_squared() > 1e-12 {
                    n = n.normalize();
                } else {
                    n = -dir;
                }
                return Some((hit_t, hit, n));
            }
            prev_t = t;
            prev_f = f;
            // Far from the surface the field is clamped, so use a coarse step there.
            let step = if f > BAND * voxel * 2.0 {
                voxel * 4.0
            } else {
                (f * 0.8).max(voxel * 0.5)
            };
            t += step;
            steps += 1;
        }
        let _ = prev_f;
        None
    }

    pub fn block_count(&self) -> usize {
        self.blocks.len()
    }

    pub fn mask_block_count(&self) -> usize {
        self.mask.len()
    }

    /// Current state of a block (clones active data).
    pub fn block_at(&self, b: BCoord) -> Block {
        if let Some(data) = self.blocks.get(&b) {
            Block::Active(data.clone())
        } else if solid_contains(&self.solid, b[0], b[1], b[2]) {
            Block::Solid
        } else {
            Block::Empty
        }
    }

    pub fn has_active(&self, b: BCoord) -> bool {
        self.blocks.contains_key(&b)
    }

    /// Store a block's clamped samples and update the solid column ranges.
    pub fn put_block(&mut self, b: BCoord, data: [f32; BLOCK_POINTS]) {
        match classify(&data) {
            Block::Active(boxed) => {
                solid_remove(&mut self.solid, b[0], b[1], b[2]);
                self.blocks.insert(b, boxed);
            }
            Block::Solid => {
                self.blocks.remove(&b);
                solid_add(&mut self.solid, b[0], b[1], b[2]);
            }
            Block::Empty => {
                self.blocks.remove(&b);
                solid_remove(&mut self.solid, b[0], b[1], b[2]);
            }
        }
    }

    /// Store an explicit block state (used by undo and file loading).
    pub fn set_block(&mut self, b: BCoord, block: Block) {
        match block {
            Block::Active(data) => {
                solid_remove(&mut self.solid, b[0], b[1], b[2]);
                self.blocks.insert(b, data);
            }
            Block::Solid => {
                self.blocks.remove(&b);
                solid_add(&mut self.solid, b[0], b[1], b[2]);
            }
            Block::Empty => {
                self.blocks.remove(&b);
                solid_remove(&mut self.solid, b[0], b[1], b[2]);
            }
        }
    }

    /// Mark a block as fully inside (solid) without storing samples.
    pub fn mark_solid(&mut self, b: BCoord) {
        self.blocks.remove(&b);
        solid_add(&mut self.solid, b[0], b[1], b[2]);
    }

    /// Insert an active block directly (used by shape builders and file loading).
    pub fn insert_active_block(&mut self, b: BCoord, data: impl Into<Arc<[f32; BLOCK_POINTS]>>) {
        solid_remove(&mut self.solid, b[0], b[1], b[2]);
        self.blocks.insert(b, data.into());
    }

    pub fn is_solid_block(&self, b: BCoord) -> bool {
        solid_contains(&self.solid, b[0], b[1], b[2])
    }

    pub fn active_coords(&self) -> Vec<BCoord> {
        let mut coords: Vec<BCoord> = self.blocks.keys().copied().collect();
        coords.sort_unstable();
        coords
    }

    pub fn iter_active(&self) -> impl Iterator<Item = (BCoord, &[f32; BLOCK_POINTS])> {
        self.blocks.iter().map(|(k, v)| (*k, &**v))
    }

    pub fn active_block(&self, b: BCoord) -> Option<&[f32; BLOCK_POINTS]> {
        self.blocks.get(&b).map(|d| &**d)
    }

    /// Copy of an active block's samples.
    pub fn block_data(&self, b: BCoord) -> Option<[f32; BLOCK_POINTS]> {
        self.blocks.get(&b).map(|d| **d)
    }

    /// Samples of any block as a plain field array (Active data, Solid = -BAND, Empty = +BAND).
    pub fn block_values_at(&self, b: BCoord) -> [f32; BLOCK_POINTS] {
        match self.block_at(b) {
            Block::Active(d) => *d,
            Block::Solid => [-BAND; BLOCK_POINTS],
            Block::Empty => [BAND; BLOCK_POINTS],
        }
    }

    pub fn mask_block_at(&self, b: BCoord) -> Option<Box<[u8; BLOCK_POINTS]>> {
        self.mask.get(&b).cloned()
    }

    pub fn set_mask_block(&mut self, b: BCoord, data: Option<Box<[u8; BLOCK_POINTS]>>) {
        match data {
            Some(d) => {
                self.mask.insert(b, d);
            }
            None => {
                self.mask.remove(&b);
            }
        }
    }

    /// Protection mask at a grid point: 0 = free, 255 = fully protected.
    pub fn mask_at(&self, p: [i32; 3]) -> u8 {
        let b = block_of(p);
        match self.mask.get(&b) {
            Some(d) => {
                let l = local_of(p);
                d[li(l[0], l[1], l[2])]
            }
            None => 0,
        }
    }

    pub fn mask_coords(&self) -> Vec<BCoord> {
        let mut coords: Vec<BCoord> = self.mask.keys().copied().collect();
        coords.sort_unstable();
        coords
    }

    pub fn group_block_at(&self, b: BCoord) -> Option<Box<[u8; BLOCK_POINTS]>> {
        self.group.get(&b).cloned()
    }

    pub fn set_group_block(&mut self, b: BCoord, data: Option<Box<[u8; BLOCK_POINTS]>>) {
        match data {
            Some(d) => {
                self.group.insert(b, d);
            }
            None => {
                self.group.remove(&b);
            }
        }
    }

    /// Polygroup id at a grid point (cell corner). 0 = ungrouped.
    pub fn group_at(&self, p: [i32; 3]) -> u8 {
        let b = block_of(p);
        match self.group.get(&b) {
            Some(d) => {
                let l = local_of(p);
                d[li(l[0], l[1], l[2])]
            }
            None => 0,
        }
    }

    pub fn group_coords(&self) -> Vec<BCoord> {
        let mut coords: Vec<BCoord> = self.group.keys().copied().collect();
        coords.sort_unstable();
        coords
    }

    pub fn group_block_count(&self) -> usize {
        self.group.len()
    }

    pub fn color_block_at(&self, b: BCoord) -> Option<Box<[u8; COLOR_BLOCK_BYTES]>> {
        self.color.get(&b).cloned()
    }

    pub fn set_color_block(&mut self, b: BCoord, data: Option<Box<[u8; COLOR_BLOCK_BYTES]>>) {
        match data {
            Some(d) => {
                self.color.insert(b, d);
            }
            None => {
                self.color.remove(&b);
            }
        }
    }

    /// Polypaint colour (RGB, 0..255, or 0,0,0 when unpainted) at a grid cell.
    pub fn color_at(&self, p: [i32; 3]) -> [u8; 3] {
        let b = block_of(p);
        match self.color.get(&b) {
            Some(d) => {
                let l = local_of(p);
                let i = li(l[0], l[1], l[2]) * 3;
                [d[i], d[i + 1], d[i + 2]]
            }
            None => [0, 0, 0],
        }
    }

    /// Polypaint colour at a world position (nearest cell).
    pub fn color_at_world(&self, w: Vec3) -> [u8; 3] {
        let g = self.world_to_grid(w);
        self.color_at([g.x.round() as i32, g.y.round() as i32, g.z.round() as i32])
    }

    pub fn color_coords(&self) -> Vec<BCoord> {
        let mut coords: Vec<BCoord> = self.color.keys().copied().collect();
        coords.sort_unstable();
        coords
    }

    pub fn color_block_count(&self) -> usize {
        self.color.len()
    }

    pub fn selection_block_at(&self, b: BCoord) -> Option<Box<[u8; BLOCK_POINTS]>> {
        self.selection.get(&b).cloned()
    }

    pub fn set_selection_block(&mut self, b: BCoord, data: Option<Box<[u8; BLOCK_POINTS]>>) {
        match data {
            Some(d) => {
                self.selection.insert(b, d);
            }
            None => {
                self.selection.remove(&b);
            }
        }
    }

    /// Soft selection weight at a grid point: 0 = unselected, 255 = fully selected.
    pub fn selection_at(&self, p: [i32; 3]) -> u8 {
        let b = block_of(p);
        match self.selection.get(&b) {
            Some(d) => {
                let l = local_of(p);
                d[li(l[0], l[1], l[2])]
            }
            None => 0,
        }
    }

    pub fn selection_coords(&self) -> Vec<BCoord> {
        let mut coords: Vec<BCoord> = self.selection.keys().copied().collect();
        coords.sort_unstable();
        coords
    }

    pub fn selection_block_count(&self) -> usize {
        self.selection.len()
    }

    pub fn solid_columns(&self) -> SolidColumns {
        let mut cols: SolidColumns = self.solid.iter().map(|(k, v)| (*k, v.clone())).collect();
        cols.sort_unstable();
        cols
    }

    /// Bounding box of the allocated band, in world units.
    pub fn bounds(&self) -> Option<(Vec3, Vec3)> {
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        let mut any = false;
        for b in self.blocks.keys() {
            any = true;
            for a in 0..3 {
                let lo = (b[a] * BLOCK) as f32;
                let hi = ((b[a] + 1) * BLOCK) as f32;
                min[a] = min[a].min(lo);
                max[a] = max[a].max(hi);
            }
        }
        if !any {
            return None;
        }
        Some((
            self.grid_to_world(Vec3::from(min)),
            self.grid_to_world(Vec3::from(max)),
        ))
    }

    /// Classify a clamped block array without allocating.
    pub fn block_kind(data: &[f32; BLOCK_POINTS]) -> u8 {
        let mut lo = f32::INFINITY;
        let mut hi = f32::NEG_INFINITY;
        for &v in data.iter() {
            lo = lo.min(v);
            hi = hi.max(v);
        }
        if hi <= -BAND {
            0
        } else if lo >= BAND {
            1
        } else {
            2
        }
    }

    /// True when storing `data` for block `b` would not change the volume.
    pub fn block_unchanged(&self, b: BCoord, data: &[f32; BLOCK_POINTS]) -> bool {
        match self.blocks.get(&b) {
            Some(cur) => cur
                .iter()
                .zip(data.iter())
                .all(|(a, b)| a.to_bits() == b.to_bits()),
            None => {
                let solid = self.is_solid_block(b);
                match Self::block_kind(data) {
                    0 => solid,
                    1 => !solid,
                    _ => false,
                }
            }
        }
    }

    /// Sparse snapshot of the given blocks (and their mask blocks).
    pub fn snapshot(&self, coords: &[BCoord]) -> BlockSnapshot {
        let mut sorted: Vec<BCoord> = coords.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        let mut snap = BlockSnapshot::default();
        for b in sorted {
            snap.blocks.push((b, self.block_at(b)));
            snap.masks.push((b, self.mask_block_at(b)));
            snap.groups.push((b, self.group_block_at(b)));
            snap.colors.push((b, self.color_block_at(b)));
            snap.selections.push((b, self.selection_block_at(b)));
        }
        snap
    }

    /// Restore a snapshot in place.
    pub fn restore(&mut self, snap: &BlockSnapshot) {
        for (b, block) in &snap.blocks {
            self.set_block(*b, block.clone());
        }
        for (b, mask) in &snap.masks {
            self.set_mask_block(*b, mask.clone());
        }
        for (b, grp) in &snap.groups {
            self.set_group_block(*b, grp.clone());
        }
        for (b, col) in &snap.colors {
            self.set_color_block(*b, col.clone());
        }
        for (b, sel) in &snap.selections {
            self.set_selection_block(*b, sel.clone());
        }
    }

    pub fn stats(&self) -> VolumeStats {
        let solid_blocks: usize = self
            .solid
            .values()
            .map(|list| list.iter().map(|&(a, b)| (b - a) as usize).sum::<usize>())
            .sum();
        let memory_bytes = self.blocks.len() * BLOCK_POINTS * 4
            + self.mask.len() * BLOCK_POINTS
            + self.group.len() * BLOCK_POINTS
            + self.color.len() * COLOR_BLOCK_BYTES
            + self.selection.len() * BLOCK_POINTS
            + solid_blocks * 8
            + self.solid.len() * 48;
        VolumeStats {
            res: self.res,
            voxel_size: self.voxel_size(),
            active_blocks: self.blocks.len(),
            solid_blocks,
            mask_blocks: self.mask.len(),
            group_blocks: self.group.len(),
            color_blocks: self.color.len(),
            selection_blocks: self.selection.len(),
            active_grid_points: self.blocks.len() * BLOCK_POINTS,
            memory_bytes,
        }
    }

    /// All block coordinates whose grid-point hull touches the given world-space sphere.
    pub fn blocks_in_sphere(&self, center_world: Vec3, radius_world: f32) -> Vec<BCoord> {
        let c = self.world_to_grid(center_world);
        let r = radius_world * self.res;
        self.blocks_in_grid_sphere(c, r)
    }

    pub fn blocks_in_grid_sphere(&self, c: Vec3, r: f32) -> Vec<BCoord> {
        let lo = [c.x - r, c.y - r, c.z - r];
        let hi = [c.x + r, c.y + r, c.z + r];
        let mut out = Vec::new();
        let bx0 = (lo[0] / 8.0).floor() as i32 - 1;
        let by0 = (lo[1] / 8.0).floor() as i32 - 1;
        let bz0 = (lo[2] / 8.0).floor() as i32 - 1;
        let bx1 = (hi[0] / 8.0).floor() as i32 + 1;
        let by1 = (hi[1] / 8.0).floor() as i32 + 1;
        let bz1 = (hi[2] / 8.0).floor() as i32 + 1;
        let r2 = r * r;
        for bx in bx0..=bx1 {
            for by in by0..=by1 {
                for bz in bz0..=bz1 {
                    // Distance from the sphere centre to the block's grid-point AABB.
                    let mut d2 = 0.0f32;
                    for (a, ba) in [bx, by, bz].iter().enumerate() {
                        let lo = (*ba * BLOCK) as f32;
                        let hi = ((*ba + 1) * BLOCK) as f32;
                        let v = match a {
                            0 => c.x,
                            1 => c.y,
                            _ => c.z,
                        };
                        if v < lo {
                            d2 += (lo - v) * (lo - v);
                        } else if v > hi {
                            d2 += (v - hi) * (v - hi);
                        }
                    }
                    if d2 <= r2 {
                        out.push([bx, by, bz]);
                    }
                }
            }
        }
        out
    }
}

/// Smooth minimum used for CSG brush blending.
#[inline]
pub fn smooth_min(a: f32, b: f32, k: f32) -> f32 {
    if k <= 1e-6 {
        return a.min(b);
    }
    let h = (0.5 + 0.5 * (b - a) / k).clamp(0.0, 1.0);
    b + (a - b) * h - k * h * (1.0 - h)
}
