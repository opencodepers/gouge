//! Brush dabs: field operations on the sparse volume, evaluated per dab against a cached copy
//! of the old field so that every dab is order-independent and deterministic.

use crate::volume::{
    block_of, li, BCoord, Block, BlockSnapshot, Volume, BAND, BLOCK, BLOCK_POINTS,
};
use glam::Vec3;
use std::collections::{BTreeMap, HashMap};

/// Brush types available in v0.1.0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrushKind {
    /// Builds material up with a soft sphere (CSG union).
    Draw,
    /// Pushes the surface outward along the field gradient.
    Inflate,
    /// Relaxes field values toward the neighbourhood average.
    Smooth,
    /// Pulls the field toward the tangent plane at the brush centre.
    Flatten,
    /// Pulls surface points toward the brush centre in the tangent plane.
    Pinch,
    /// Moves the surface with the drag delta.
    Grab,
    /// Paints protection (mask) so other brushes skip the area.
    Mask,
    /// Erases protection.
    Unmask,
}

impl BrushKind {
    pub const ALL: [BrushKind; 8] = [
        BrushKind::Draw,
        BrushKind::Inflate,
        BrushKind::Smooth,
        BrushKind::Flatten,
        BrushKind::Pinch,
        BrushKind::Grab,
        BrushKind::Mask,
        BrushKind::Unmask,
    ];

    pub fn name(self) -> &'static str {
        match self {
            BrushKind::Draw => "draw",
            BrushKind::Inflate => "inflate",
            BrushKind::Smooth => "smooth",
            BrushKind::Flatten => "flatten",
            BrushKind::Pinch => "pinch",
            BrushKind::Grab => "grab",
            BrushKind::Mask => "mask",
            BrushKind::Unmask => "unmask",
        }
    }

    pub fn parse(s: &str) -> Option<BrushKind> {
        BrushKind::ALL.iter().copied().find(|b| b.name() == s)
    }
}

impl std::fmt::Display for BrushKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// Falloff curves for the brush weight over normalised distance `t` in `[0, 1]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Falloff {
    Smooth,
    Linear,
    Dome,
    Sharp,
}

impl Falloff {
    pub const ALL: [Falloff; 4] = [
        Falloff::Smooth,
        Falloff::Linear,
        Falloff::Dome,
        Falloff::Sharp,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Falloff::Smooth => "smooth",
            Falloff::Linear => "linear",
            Falloff::Dome => "dome",
            Falloff::Sharp => "sharp",
        }
    }

    pub fn parse(s: &str) -> Option<Falloff> {
        Falloff::ALL.iter().copied().find(|f| f.name() == s)
    }

    #[inline]
    pub fn weight(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Falloff::Smooth => {
                let s = 1.0 - t * t;
                s * s
            }
            Falloff::Linear => 1.0 - t,
            Falloff::Dome => (1.0 - t * t).max(0.0).sqrt(),
            Falloff::Sharp => {
                let s = 1.0 - t;
                s * s * s
            }
        }
    }
}

impl std::fmt::Display for Falloff {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// Resolved brush parameters (world units).
#[derive(Clone, Debug)]
pub struct BrushParams {
    pub kind: BrushKind,
    pub radius: f32,
    pub strength: f32,
    pub falloff: Falloff,
    pub spacing: f32,
    pub symmetry_x: bool,
}

impl Default for BrushParams {
    fn default() -> Self {
        Self {
            kind: BrushKind::Draw,
            radius: 0.1,
            strength: 0.5,
            falloff: Falloff::Smooth,
            spacing: 0.25,
            symmetry_x: false,
        }
    }
}

/// One brush dab in grid coordinates.
#[derive(Clone, Copy, Debug)]
pub struct Dab {
    pub kind: BrushKind,
    pub center: Vec3,
    pub normal: Vec3,
    pub radius: f32,
    pub strength: f32,
    pub falloff: Falloff,
    /// Drag delta in grid units (Grab only).
    pub delta: Vec3,
}

/// Cached copy of the field as it was at the start of a dab.
pub struct OldField<'a> {
    vol: &'a Volume,
    cache: HashMap<BCoord, Cached>,
}

enum Cached {
    Active(Box<[f32; BLOCK_POINTS]>),
    Solid,
    Empty,
}

impl<'a> OldField<'a> {
    pub fn new(vol: &'a Volume) -> Self {
        Self {
            vol,
            cache: HashMap::new(),
        }
    }

    fn load(&mut self, b: BCoord) {
        let vol = self.vol;
        self.cache
            .entry(b)
            .or_insert_with(|| match vol.block_at(b) {
                Block::Active(d) => Cached::Active(d),
                Block::Solid => Cached::Solid,
                Block::Empty => Cached::Empty,
            });
    }

    pub fn preload(&mut self, coords: &[BCoord]) {
        for &b in coords {
            self.load(b);
        }
    }

    #[inline]
    pub fn point(&mut self, p: [i32; 3]) -> f32 {
        let b = block_of(p);
        if !self.cache.contains_key(&b) {
            self.load(b);
        }
        let l = crate::volume::local_of(p);
        let i = li(l[0], l[1], l[2]);
        match &self.cache[&b] {
            Cached::Active(d) => d[i],
            Cached::Solid => -BAND,
            Cached::Empty => BAND,
        }
    }

    #[inline]
    fn point_cached(&self, p: [i32; 3]) -> f32 {
        let b = block_of(p);
        let l = crate::volume::local_of(p);
        let i = li(l[0], l[1], l[2]);
        match self.cache.get(&b) {
            Some(Cached::Active(d)) => d[i],
            Some(Cached::Solid) => -BAND,
            _ => BAND,
        }
    }

    pub fn trilinear(&mut self, g: Vec3) -> f32 {
        let x0 = g.x.floor();
        let y0 = g.y.floor();
        let z0 = g.z.floor();
        let fx = g.x - x0;
        let fy = g.y - y0;
        let fz = g.z - z0;
        let (xi, yi, zi) = (x0 as i32, y0 as i32, z0 as i32);
        // Make sure every touched block is cached before reading.
        for dz in 0..2 {
            for dy in 0..2 {
                for dx in 0..2 {
                    let b = block_of([xi + dx, yi + dy, zi + dz]);
                    if !self.cache.contains_key(&b) {
                        self.load(b);
                    }
                }
            }
        }
        let mut c = [0.0f32; 8];
        for dz in 0..2 {
            for dy in 0..2 {
                for dx in 0..2 {
                    c[(dx + 2 * (dy + 2 * dz)) as usize] =
                        self.point_cached([xi + dx, yi + dy, zi + dz]);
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
}

/// Records the first-touch state of every block and mask block that a transaction changes.
pub struct EditCtx<'a> {
    pub vol: &'a mut Volume,
    before_blocks: BTreeMap<BCoord, Block>,
    before_masks: BTreeMap<BCoord, Option<Box<[u8; BLOCK_POINTS]>>>,
}

impl<'a> EditCtx<'a> {
    pub fn new(vol: &'a mut Volume) -> Self {
        Self {
            vol,
            before_blocks: BTreeMap::new(),
            before_masks: BTreeMap::new(),
        }
    }

    pub fn write_block(&mut self, b: BCoord, data: [f32; BLOCK_POINTS]) {
        if !self.before_blocks.contains_key(&b) {
            let before = self.vol.block_at(b);
            self.before_blocks.insert(b, before);
        }
        self.vol.put_block(b, data);
    }

    pub fn write_mask(&mut self, b: BCoord, data: Option<Box<[u8; BLOCK_POINTS]>>) {
        if !self.before_masks.contains_key(&b) {
            let before = self.vol.mask_block_at(b);
            self.before_masks.insert(b, before);
        }
        self.vol.set_mask_block(b, data);
    }

    /// Close the transaction: returns (before, after) snapshots of every touched block.
    pub fn finish(self) -> (BlockSnapshot, BlockSnapshot) {
        let mut before = BlockSnapshot::default();
        let mut after = BlockSnapshot::default();
        for (b, block) in &self.before_blocks {
            before.blocks.push((*b, block.clone()));
            after.blocks.push((*b, self.vol.block_at(*b)));
        }
        for (b, mask) in &self.before_masks {
            before.masks.push((*b, mask.clone()));
            after.masks.push((*b, self.vol.mask_block_at(*b)));
        }
        (before, after)
    }
}

/// Apply one dab to the volume inside an edit context.
pub fn apply_dab(ctx: &mut EditCtx<'_>, dab: &Dab) {
    let radius = dab.radius.max(1.0);
    let center = dab.center;

    // Mask brushes edit the protection mask only.
    if matches!(dab.kind, BrushKind::Mask | BrushKind::Unmask) {
        let blocks = ctx.vol.blocks_in_grid_sphere(center, radius);
        let strength = dab.strength.clamp(0.0, 1.0);
        for b in blocks {
            let mut data: [u8; BLOCK_POINTS] = match ctx.vol.mask_block_at(b) {
                Some(d) => *d,
                None => [0u8; BLOCK_POINTS],
            };
            let base = [b[0] * BLOCK, b[1] * BLOCK, b[2] * BLOCK];
            let mut changed = false;
            for lx in 0..9 {
                for ly in 0..9 {
                    for lz in 0..9 {
                        let p = [base[0] + lx, base[1] + ly, base[2] + lz];
                        let pv = Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32);
                        let d = (pv - center).length();
                        if d > radius {
                            continue;
                        }
                        let w = dab.falloff.weight(d / radius) * strength;
                        if w <= 0.0 {
                            continue;
                        }
                        let i = li(lx, ly, lz);
                        let old = data[i] as f32;
                        let new = match dab.kind {
                            BrushKind::Mask => old + (255.0 - old) * w,
                            BrushKind::Unmask => old * (1.0 - w),
                            _ => old,
                        };
                        let new = new.round().clamp(0.0, 255.0) as u8;
                        if new != data[i] {
                            data[i] = new;
                            changed = true;
                        }
                    }
                }
            }
            if changed {
                if data.iter().all(|&v| v == 0) {
                    ctx.write_mask(b, None);
                } else {
                    ctx.write_mask(b, Some(Box::new(data)));
                }
            }
        }
        return;
    }

    // Gather target blocks first so the old-field cache sees pre-dab data everywhere.
    let reach = if dab.kind == BrushKind::Grab {
        radius + dab.delta.length()
    } else {
        radius
    };
    let targets = ctx.vol.blocks_in_grid_sphere(center, reach);
    let mut old = OldField::new(ctx.vol);
    old.preload(&targets);

    // Flatten moves the surface toward the average surface height under the brush.
    let mut flatten_offset = 0.0f32;
    if dab.kind == BrushKind::Flatten {
        let mut sum = 0.0f64;
        let mut wsum = 0.0f64;
        for b in &targets {
            let base = [b[0] * BLOCK, b[1] * BLOCK, b[2] * BLOCK];
            for lx in 0..9 {
                for ly in 0..9 {
                    for lz in 0..9 {
                        let p = [base[0] + lx, base[1] + ly, base[2] + lz];
                        let pv = Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32);
                        let d = (pv - center).length();
                        if d > radius {
                            continue;
                        }
                        let w = dab.falloff.weight(d / radius) as f64;
                        sum += old.point(p) as f64 * w;
                        wsum += w;
                    }
                }
            }
        }
        if wsum > 0.0 {
            flatten_offset = (sum / wsum) as f32;
        }
    }

    let mut new_data: Vec<(BCoord, [f32; BLOCK_POINTS])> = Vec::with_capacity(targets.len());
    for b in &targets {
        let base = [b[0] * BLOCK, b[1] * BLOCK, b[2] * BLOCK];
        let mut arr = [0.0f32; BLOCK_POINTS];
        for lx in 0..9 {
            for ly in 0..9 {
                for lz in 0..9 {
                    let p = [base[0] + lx, base[1] + ly, base[2] + lz];
                    let pv = Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32);
                    let d = (pv - center).length();
                    let i = li(lx, ly, lz);
                    let f_old = old.point(p);
                    if d > radius {
                        arr[i] = f_old;
                        continue;
                    }
                    let t = d / radius;
                    let fall = dab.falloff.weight(t);
                    if dab.kind == BrushKind::Grab {
                        let mask = ctx.vol.mask_at(p) as f32 / 255.0;
                        let w = fall * dab.strength * (1.0 - mask);
                        if w <= 0.0 {
                            arr[i] = f_old;
                            continue;
                        }
                        let src = pv - dab.delta * w;
                        arr[i] = old.trilinear(src).clamp(-BAND, BAND);
                        continue;
                    }
                    let mask = ctx.vol.mask_at(p) as f32 / 255.0;
                    let w = fall * dab.strength * (1.0 - mask);
                    let f_new = match dab.kind {
                        BrushKind::Draw => {
                            if mask > 0.6 {
                                f_old
                            } else {
                                let ball_r = radius * (0.30 + 0.35 * dab.strength.clamp(0.0, 1.0));
                                let d_ball = d - ball_r;
                                let k = 0.2 * radius;
                                crate::volume::smooth_min(f_old, d_ball, k)
                            }
                        }
                        BrushKind::Inflate => {
                            let disp = (dab.strength * radius * 0.12).min(1.6);
                            f_old - disp * fall * (1.0 - mask)
                        }
                        BrushKind::Smooth => {
                            let avg = (old.point([p[0] + 1, p[1], p[2]])
                                + old.point([p[0] - 1, p[1], p[2]])
                                + old.point([p[0], p[1] + 1, p[2]])
                                + old.point([p[0], p[1] - 1, p[2]])
                                + old.point([p[0], p[1], p[2] + 1])
                                + old.point([p[0], p[1], p[2] - 1]))
                                / 6.0;
                            let k = (w * 0.9).clamp(0.0, 0.9);
                            f_old + (avg - f_old) * k
                        }
                        BrushKind::Flatten => {
                            let plane = flatten_offset + (pv - center).dot(dab.normal);
                            let k = (w * 0.8).clamp(0.0, 0.95);
                            f_old + (plane - f_old) * k
                        }
                        BrushKind::Pinch => {
                            let v = center - pv;
                            let vt = v - dab.normal * v.dot(dab.normal);
                            let shift = vt * (w * 0.5).clamp(0.0, 0.75);
                            old.trilinear(pv + shift).clamp(-BAND, BAND)
                        }
                        BrushKind::Grab | BrushKind::Mask | BrushKind::Unmask => f_old,
                    };
                    arr[i] = f_new.clamp(-BAND, BAND);
                }
            }
        }
        new_data.push((*b, arr));
    }
    for (b, arr) in new_data {
        ctx.write_block(b, arr);
    }
}

/// Compute the unit normal at a world position, falling back to a radial direction.
pub fn surface_normal(vol: &Volume, world: Vec3) -> Vec3 {
    let g = vol.gradient_world(world);
    if g.length_squared() > 1e-10 {
        return g.normalize();
    }
    let fb = vol
        .bounds()
        .map(|(a, b)| (a + b) * 0.5)
        .unwrap_or(Vec3::ZERO);
    let d = world - fb;
    if d.length_squared() > 1e-10 {
        d.normalize()
    } else {
        Vec3::Y
    }
}
