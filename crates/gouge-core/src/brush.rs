//! Brush dabs: field operations on the sparse volume, evaluated per block against a cached copy
//! of the old field so that every dab is order-independent and deterministic.
//!
//! Blocks inside one dab's reach are independent, so they are split across worker threads
//! (`crate::threads`). The per-block arithmetic does not depend on the thread count, so results
//! are bit-identical for one thread and for many.

use crate::threads;
use crate::volume::{
    block_of, li, local_of, BCoord, Block, BlockSnapshot, Volume, BAND, BLOCK, BLOCK_POINTS,
};
use glam::Vec3;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

/// Brush types.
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
    /// Builds a planar layer of material toward a plane in front of the surface (ZBrush Clay).
    /// Negative strength cuts the same plane into the surface.
    Clay,
    /// Cuts every peak above the tangent plane through the brush centre (TrimDynamic).
    /// Negative strength fills valleys up to the plane instead.
    Trim,
    /// Trims peaks toward the tangent plane and relaxes the field toward its neighbours,
    /// rounding hard edges (Polish / hPolish). Negative strength rounds inward.
    Polish,
    /// Pulls surface points toward the brush centre in the tangent plane.
    Pinch,
    /// Moves the surface with the drag delta.
    Grab,
    /// Paints protection (mask) so other brushes skip the area.
    Mask,
    /// Erases protection.
    Unmask,
    /// Hard polish: clamps peaks and valleys hard to the tangent plane, then barely relaxes.
    HPolish,
    /// Planar: pulls the surface toward one fixed plane taken at the stroke start.
    Planar,
    /// Trim outer: cuts every peak above the tangent plane through the brush.
    TrimOuter,
    /// Trim inner: fills every valley below the tangent plane through the brush.
    TrimInner,
    /// Clip curve: cuts the solid along the plane fitted to the stroke path (one half-space).
    ClipCurve,
    /// Flatten by plane: pulls both sides of the surface to the exact tangent plane through
    /// the brush centre (no averaged offset).
    FlattenPlane,
}

impl BrushKind {
    pub const ALL: [BrushKind; 17] = [
        BrushKind::Draw,
        BrushKind::Inflate,
        BrushKind::Smooth,
        BrushKind::Flatten,
        BrushKind::Clay,
        BrushKind::Trim,
        BrushKind::Polish,
        BrushKind::Pinch,
        BrushKind::Grab,
        BrushKind::Mask,
        BrushKind::Unmask,
        BrushKind::HPolish,
        BrushKind::Planar,
        BrushKind::TrimOuter,
        BrushKind::TrimInner,
        BrushKind::ClipCurve,
        BrushKind::FlattenPlane,
    ];

    pub fn name(self) -> &'static str {
        match self {
            BrushKind::Draw => "draw",
            BrushKind::Inflate => "inflate",
            BrushKind::Smooth => "smooth",
            BrushKind::Flatten => "flatten",
            BrushKind::Clay => "clay",
            BrushKind::Trim => "trim",
            BrushKind::Polish => "polish",
            BrushKind::Pinch => "pinch",
            BrushKind::Grab => "grab",
            BrushKind::Mask => "mask",
            BrushKind::Unmask => "unmask",
            BrushKind::HPolish => "hpolish",
            BrushKind::Planar => "planar",
            BrushKind::TrimOuter => "trim-outer",
            BrushKind::TrimInner => "trim-inner",
            BrushKind::ClipCurve => "clip-curve",
            BrushKind::FlattenPlane => "flatten-plane",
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

/// How the clip-curve brush cuts the solid. `Plane` cuts the whole solid along the half-space
/// of the plane fitted to the stroke path (the original v1.5 behaviour). `Stroke` applies dabs
/// along the path: only the cells inside each dab radius are pulled to the same fitted plane,
/// with the brush falloff and the protection mask, so it works with dynamic topology, layers,
/// symmetry and the normal stroke pipeline.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ClipMode {
    #[default]
    Plane,
    Stroke,
}

impl ClipMode {
    pub const ALL: [ClipMode; 2] = [ClipMode::Plane, ClipMode::Stroke];

    pub fn name(self) -> &'static str {
        match self {
            ClipMode::Plane => "plane",
            ClipMode::Stroke => "stroke",
        }
    }

    pub fn parse(s: &str) -> Option<ClipMode> {
        ClipMode::ALL
            .iter()
            .copied()
            .find(|m| m.name().eq_ignore_ascii_case(s.trim()))
    }
}

impl std::fmt::Display for ClipMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// Number of samples in a custom falloff curve table. The table is piecewise linear, so a
/// curve given as points evaluates to the same weight in the core, the CLI, the MCP server and
/// the editor.
pub const CURVE_SAMPLES: usize = 33;

/// Control points allowed in one custom falloff curve.
pub const CURVE_MAX_POINTS: usize = 16;

/// Custom falloff curve: a fixed table of weights over normalised distance `t` in `[0, 1]`.
/// Build it from control points with [`FalloffCurve::from_points`]; the points are sampled
/// linearly into [`CURVE_SAMPLES`] values and evaluated with linear interpolation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FalloffCurve {
    pub samples: [f32; CURVE_SAMPLES],
}

impl FalloffCurve {
    /// Build a curve from `(x, y)` control points. Needs 2 to 16 points, strictly increasing
    /// `x` from exactly 0 to exactly 1, and `y` in `0..=1`. An error names the bad point.
    pub fn from_points(points: &[(f32, f32)]) -> Result<Self, String> {
        if points.len() < 2 || points.len() > CURVE_MAX_POINTS {
            return Err(format!(
                "falloff curve needs 2 to {CURVE_MAX_POINTS} points, got {}",
                points.len()
            ));
        }
        for (i, &(x, y)) in points.iter().enumerate() {
            if !x.is_finite() || !y.is_finite() {
                return Err(format!("falloff curve point {i} is not a finite number"));
            }
            if !(0.0..=1.0).contains(&x) || !(0.0..=1.0).contains(&y) {
                return Err(format!(
                    "falloff curve point {i} ({x:.3}, {y:.3}) must be inside 0..=1 on both axes"
                ));
            }
            if i > 0 && x <= points[i - 1].0 {
                return Err(format!(
                    "falloff curve point {i} must have a larger x than point {}",
                    i - 1
                ));
            }
        }
        if points[0].0 != 0.0 {
            return Err("falloff curve must start at x = 0".to_owned());
        }
        if points[points.len() - 1].0 != 1.0 {
            return Err("falloff curve must end at x = 1".to_owned());
        }
        Ok(Self::from_points_unchecked(points))
    }

    fn from_points_unchecked(points: &[(f32, f32)]) -> Self {
        let mut samples = [0.0f32; CURVE_SAMPLES];
        for (i, s) in samples.iter_mut().enumerate() {
            let x = i as f32 / (CURVE_SAMPLES - 1) as f32;
            let mut seg = 0usize;
            while seg + 2 < points.len() && x > points[seg + 1].0 {
                seg += 1;
            }
            let (x0, y0) = points[seg];
            let (x1, y1) = points[seg + 1];
            let f = if x1 > x0 {
                ((x - x0) / (x1 - x0)).clamp(0.0, 1.0)
            } else {
                0.0
            };
            *s = (y0 + (y1 - y0) * f).clamp(0.0, 1.0);
        }
        Self { samples }
    }

    /// Sample any weight function into the curve table.
    pub fn from_fn(f: impl Fn(f32) -> f32) -> Self {
        let mut samples = [0.0f32; CURVE_SAMPLES];
        for (i, s) in samples.iter_mut().enumerate() {
            let x = i as f32 / (CURVE_SAMPLES - 1) as f32;
            *s = f(x).clamp(0.0, 1.0);
        }
        Self { samples }
    }

    /// Curve weight at normalised distance `t` (clamped to `0..=1`).
    #[inline]
    pub fn eval(&self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0) * (CURVE_SAMPLES - 1) as f32;
        let i = (t.floor() as usize).min(CURVE_SAMPLES - 2);
        let f = t - i as f32;
        self.samples[i] + (self.samples[i + 1] - self.samples[i]) * f
    }

    /// The curve table as `(x, y)` points for display and serialisation.
    pub fn to_points(&self) -> Vec<(f32, f32)> {
        (0..CURVE_SAMPLES)
            .map(|i| (i as f32 / (CURVE_SAMPLES - 1) as f32, self.samples[i]))
            .collect()
    }
}

impl Default for FalloffCurve {
    /// The smooth falloff table, so a default curve equals `Falloff::Smooth`.
    fn default() -> Self {
        Self::from_fn(|t| {
            let s = 1.0 - t * t;
            s * s
        })
    }
}

/// Falloff curves for the brush weight over normalised distance `t` in `[0, 1]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Falloff {
    Smooth,
    Linear,
    Dome,
    Sharp,
    /// Custom curve from a [`FalloffCurve`] table (dabs use `Dab::weight`).
    Curve,
}

impl Falloff {
    pub const ALL: [Falloff; 5] = [
        Falloff::Smooth,
        Falloff::Linear,
        Falloff::Dome,
        Falloff::Sharp,
        Falloff::Curve,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Falloff::Smooth => "smooth",
            Falloff::Linear => "linear",
            Falloff::Dome => "dome",
            Falloff::Sharp => "sharp",
            Falloff::Curve => "curve",
        }
    }

    pub fn parse(s: &str) -> Option<Falloff> {
        Falloff::ALL.iter().copied().find(|f| f.name() == s)
    }

    /// Falloff weight without a custom curve. `Falloff::Curve` uses the default (smooth)
    /// table here; dabs and mask strokes carry their own curve and call `Dab::weight`.
    #[inline]
    pub fn weight(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Falloff::Smooth | Falloff::Curve => {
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

/// Symmetry settings shared by strokes and paint: mirror planes X, Y and Z, and radial
/// copies around the Y axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Symmetry {
    pub x: bool,
    pub y: bool,
    pub z: bool,
    /// Number of copies around the Y axis (1 = off, 2 to 32).
    pub radial: u32,
}

impl Default for Symmetry {
    fn default() -> Self {
        Self {
            x: false,
            y: false,
            z: false,
            radial: 1,
        }
    }
}

impl Symmetry {
    /// Radial count clamped to the supported range (1 to 32).
    pub fn radial_count(self) -> u32 {
        self.radial.clamp(1, 32)
    }

    /// True when no mirror plane is on and the radial count is 1.
    pub fn is_off(self) -> bool {
        !self.x && !self.y && !self.z && self.radial_count() <= 1
    }

    /// All distinct images of a point, normal and drag delta. Mirror combinations come in X,
    /// Y, Z order (none first), then radial rotations about the Y axis. An image that lands
    /// on the same world point as an earlier one (a point on a mirror plane or on the Y
    /// axis) is listed once.
    pub fn transform(&self, p: Vec3, n: Vec3, d: Vec3) -> Vec<(Vec3, Vec3, Vec3)> {
        let mut mirrors: Vec<[f32; 3]> = vec![[1.0, 1.0, 1.0]];
        for (axis, on) in [(0usize, self.x), (1, self.y), (2, self.z)] {
            if on {
                let base = mirrors.clone();
                for mut s in base {
                    s[axis] = -s[axis];
                    mirrors.push(s);
                }
            }
        }
        let count = self.radial_count();
        let mut out: Vec<(Vec3, Vec3, Vec3)> = Vec::new();
        let mut seen: Vec<Vec3> = Vec::new();
        for s in mirrors {
            let mp = Vec3::new(p.x * s[0], p.y * s[1], p.z * s[2]);
            let mn = Vec3::new(n.x * s[0], n.y * s[1], n.z * s[2]);
            let md = Vec3::new(d.x * s[0], d.y * s[1], d.z * s[2]);
            for k in 0..count {
                let (q, qn, qd) = if k == 0 {
                    (mp, mn, md)
                } else {
                    let a = k as f32 / count as f32 * std::f32::consts::TAU;
                    let (sin, cos) = a.sin_cos();
                    let rot =
                        |v: Vec3| Vec3::new(v.x * cos + v.z * sin, v.y, -v.x * sin + v.z * cos);
                    (rot(mp), rot(mn), rot(md))
                };
                // Duplicates only when the images land on the same world point (1e-6 world
                // units), which keeps strokes that sit a hair off a mirror plane identical to
                // the pre-v1.1.0 single-axis mirror.
                if seen.iter().any(|&c| (c - q).length_squared() < 1e-12) {
                    continue;
                }
                seen.push(q);
                out.push((q, qn, qd));
            }
        }
        out
    }

    /// All distinct world-space images of one point.
    pub fn images(&self, p: Vec3) -> Vec<Vec3> {
        self.transform(p, Vec3::ZERO, Vec3::ZERO)
            .into_iter()
            .map(|(q, _, _)| q)
            .collect()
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
    /// Mirror strokes across the Y = 0 plane.
    pub symmetry_y: bool,
    /// Mirror strokes across the Z = 0 plane.
    pub symmetry_z: bool,
    /// Radial symmetry: copies around the Y axis (1 = off, 2 to 32).
    pub radial: u32,
    /// Lazy mouse radius in world units (0 = off). The brush stays this far behind the cursor.
    pub lazy: f32,
    /// Custom falloff table used when `falloff` is [`Falloff::Curve`].
    pub curve: FalloffCurve,
    /// Clip-curve mode: whole-solid plane cut (`Plane`, default) or dabs along the path
    /// (`Stroke`). Ignored by every other brush.
    pub clip_mode: ClipMode,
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
            symmetry_y: false,
            symmetry_z: false,
            radial: 1,
            lazy: 0.0,
            curve: FalloffCurve::default(),
            clip_mode: ClipMode::Plane,
        }
    }
}

impl BrushParams {
    /// Symmetry settings carried by these parameters.
    pub fn symmetry(&self) -> Symmetry {
        Symmetry {
            x: self.symmetry_x,
            y: self.symmetry_y,
            z: self.symmetry_z,
            radial: self.radial,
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
    /// Custom falloff table (used when `falloff` is `Falloff::Curve`).
    pub curve: FalloffCurve,
    /// Drag delta in grid units (Grab only).
    pub delta: Vec3,
    /// Fixed plane for Planar: `(grid point on the plane, unit plane normal in grid space)`.
    pub plane: Option<(Vec3, Vec3)>,
}

impl Dab {
    /// Falloff weight at normalised distance `t`: the custom curve for `Falloff::Curve`,
    /// otherwise the named preset.
    #[inline]
    pub fn weight(&self, t: f32) -> f32 {
        match self.falloff {
            Falloff::Curve => self.curve.eval(t),
            other => other.weight(t),
        }
    }
}

/// Cached copy of the field as it was at the start of a dab. Read-only during parallel edits.
pub struct OldField<'a> {
    vol: &'a Volume,
    cache: HashMap<BCoord, Cached>,
}

enum Cached {
    Active(Arc<[f32; BLOCK_POINTS]>),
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
        self.cache.reserve(coords.len());
        for &b in coords {
            self.load(b);
        }
    }

    /// Field value at an integer grid point from the pre-dab state.
    #[inline]
    pub fn point(&self, p: [i32; 3]) -> f32 {
        let b = block_of(p);
        match self.cache.get(&b) {
            Some(Cached::Active(d)) => {
                let l = local_of(p);
                d[li(l[0], l[1], l[2])]
            }
            Some(Cached::Solid) => -BAND,
            Some(Cached::Empty) => BAND,
            // Blocks outside the preloaded set are untouched by the dab: read the volume.
            None => self.vol.sample_grid_f(p),
        }
    }

    #[inline]
    pub fn trilinear(&self, g: Vec3) -> f32 {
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
                    c[(dx + 2 * (dy + 2 * dz)) as usize] = self.point([xi + dx, yi + dy, zi + dz]);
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

    /// Close the transaction keeping only the before state (used by history snapshots).
    pub fn finish_before(self) -> BlockSnapshot {
        let mut before = BlockSnapshot::default();
        for (b, block) in self.before_blocks {
            before.blocks.push((b, block));
        }
        for (b, mask) in self.before_masks {
            before.masks.push((b, mask));
        }
        before
    }
}

/// Apply one dab to the volume inside an edit context.
pub fn apply_dab(ctx: &mut EditCtx<'_>, dab: &Dab) {
    let radius = dab.radius.max(1.0);
    let center = dab.center;

    // Mask brushes edit the protection mask only.
    if matches!(dab.kind, BrushKind::Mask | BrushKind::Unmask) {
        apply_mask_dab(ctx, dab, radius, center);
        return;
    }

    // Gather target blocks first so the old-field cache sees pre-dab data everywhere.
    let reach = if dab.kind == BrushKind::Grab {
        radius + dab.delta.length()
    } else {
        radius
    };
    let targets = ctx.vol.blocks_in_grid_sphere(center, reach);

    let results: Vec<(BCoord, [f32; BLOCK_POINTS])> = {
        let vol: &Volume = ctx.vol;
        let mut old = OldField::new(vol);
        old.preload(&targets);

        // Flatten moves the surface toward the average surface height under the brush.
        let mut flatten_offset = 0.0f32;
        if matches!(dab.kind, BrushKind::Flatten | BrushKind::Clay) {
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
                            let w = dab.weight(d / radius) as f64;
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

        let old = &old;
        threads::map_chunks(&targets, |chunk| {
            chunk
                .iter()
                .map(|&b| {
                    (
                        b,
                        compute_block(vol, old, dab, b, radius, center, flatten_offset),
                    )
                })
                .collect()
        })
    };

    for (b, arr) in results {
        if !ctx.vol.block_unchanged(b, &arr) {
            ctx.write_block(b, arr);
        }
    }
}

/// Compute one block's new samples for a dab. Pure function of the pre-dab field.
#[allow(clippy::too_many_arguments)]
fn compute_block(
    vol: &Volume,
    old: &OldField<'_>,
    dab: &Dab,
    b: BCoord,
    radius: f32,
    center: Vec3,
    flatten_offset: f32,
) -> [f32; BLOCK_POINTS] {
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
                let fall = dab.weight(t);
                if dab.kind == BrushKind::Grab {
                    // Mask-aware deformation: the pull blends by a soft protection field
                    // (mask blurred over one ring), so the mask edge stretches smoothly and
                    // the interior of a masked area stays pinned.
                    let mask = soft_mask(vol, p);
                    let w = fall * dab.strength * (1.0 - mask);
                    if w <= 0.0 {
                        arr[i] = f_old;
                        continue;
                    }
                    let src = pv - dab.delta * w;
                    arr[i] = old.trilinear(src).clamp(-BAND, BAND);
                    continue;
                }
                let mask = vol.mask_at(p) as f32 / 255.0;
                let w = fall * dab.strength * (1.0 - mask);
                let f_new = match dab.kind {
                    BrushKind::Draw => {
                        let ball_r = radius * (0.30 + 0.35 * dab.strength.clamp(0.0, 1.0));
                        let d_ball = d - ball_r;
                        let k = 0.2 * radius;
                        // Mask-aware: partially masked cells get a proportional share of the
                        // deposit instead of a hard cutoff.
                        let built = crate::volume::smooth_min(f_old, d_ball, k);
                        if mask <= 0.0 {
                            built
                        } else if mask >= 1.0 {
                            f_old
                        } else {
                            f_old + (built - f_old) * (1.0 - mask)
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
                    BrushKind::Clay => {
                        // Plane parallel to the tangent plane, shifted outward by strength; the
                        // field is pulled toward it so the brush builds a flat layer of material.
                        let plane = flatten_offset + (pv - center).dot(dab.normal)
                            - radius * 0.22 * dab.strength;
                        let k = (fall * dab.strength.abs() * 0.7 * (1.0 - mask)).clamp(0.0, 0.85);
                        f_old + (plane - f_old) * k
                    }
                    BrushKind::Trim => {
                        // Tangent plane through the brush centre: peaks above it are cut back,
                        // negative strength fills valleys up to it.
                        let plane = (pv - center).dot(dab.normal);
                        let target = if dab.strength >= 0.0 {
                            f_old.max(plane)
                        } else {
                            f_old.min(plane)
                        };
                        let k = (fall * dab.strength.abs() * 0.9 * (1.0 - mask)).clamp(0.0, 0.9);
                        f_old + (target - f_old) * k
                    }
                    BrushKind::Polish => {
                        let plane = (pv - center).dot(dab.normal);
                        let target = if dab.strength >= 0.0 {
                            f_old.max(plane)
                        } else {
                            f_old.min(plane)
                        };
                        let cut = f_old
                            + (target - f_old)
                                * (fall * dab.strength.abs() * 0.65 * (1.0 - mask))
                                    .clamp(0.0, 0.85);
                        let avg = (old.point([p[0] + 1, p[1], p[2]])
                            + old.point([p[0] - 1, p[1], p[2]])
                            + old.point([p[0], p[1] + 1, p[2]])
                            + old.point([p[0], p[1] - 1, p[2]])
                            + old.point([p[0], p[1], p[2] + 1])
                            + old.point([p[0], p[1], p[2] - 1]))
                            / 6.0;
                        let k = (fall * 0.4 * (1.0 - mask)).clamp(0.0, 0.4);
                        cut + (avg - cut) * k
                    }
                    BrushKind::Pinch => {
                        let v = center - pv;
                        let vt = v - dab.normal * v.dot(dab.normal);
                        // Mask-aware deformation: soft protection field blends the pinch
                        // across the mask edge.
                        let m_soft = soft_mask(vol, p);
                        let w = fall * dab.strength * (1.0 - m_soft);
                        let shift = vt * (w * 0.5).clamp(0.0, 0.75);
                        old.trilinear(pv + shift).clamp(-BAND, BAND)
                    }
                    BrushKind::HPolish => {
                        // Hard polish: clamp both sides hard to the tangent plane, then a
                        // light relax pass so the cut edge does not stair-step.
                        let plane = (pv - center).dot(dab.normal);
                        let k = (fall * dab.strength.abs() * 0.95 * (1.0 - mask)).clamp(0.0, 0.98);
                        let cut = f_old + (plane - f_old) * k;
                        let avg = (old.point([p[0] + 1, p[1], p[2]])
                            + old.point([p[0] - 1, p[1], p[2]])
                            + old.point([p[0], p[1] + 1, p[2]])
                            + old.point([p[0], p[1] - 1, p[2]])
                            + old.point([p[0], p[1], p[2] + 1])
                            + old.point([p[0], p[1], p[2] - 1]))
                            / 6.0;
                        let relax = (fall * 0.12 * (1.0 - mask)).clamp(0.0, 0.15);
                        cut + (avg - cut) * relax
                    }
                    BrushKind::Planar => {
                        // One fixed plane for the whole stroke (captured at the start point).
                        let plane = match dab.plane {
                            Some((po, pn)) => (pv - po).dot(pn),
                            None => (pv - center).dot(dab.normal),
                        };
                        let k = (fall * dab.strength.abs() * 0.9 * (1.0 - mask)).clamp(0.0, 0.95);
                        f_old + (plane - f_old) * k
                    }
                    BrushKind::TrimOuter => {
                        // Cut every peak above the tangent plane through the brush centre.
                        let plane = (pv - center).dot(dab.normal);
                        let target = f_old.max(plane);
                        let k = (fall * dab.strength.abs() * 0.95 * (1.0 - mask)).clamp(0.0, 1.0);
                        f_old + (target - f_old) * k
                    }
                    BrushKind::TrimInner => {
                        // Fill every valley below the tangent plane through the brush centre.
                        let plane = (pv - center).dot(dab.normal);
                        let target = f_old.min(plane);
                        let k = (fall * dab.strength.abs() * 0.95 * (1.0 - mask)).clamp(0.0, 1.0);
                        f_old + (target - f_old) * k
                    }
                    BrushKind::FlattenPlane => {
                        // Pull both sides to the exact tangent plane through the dab centre.
                        let plane = (pv - center).dot(dab.normal);
                        let k = (fall * dab.strength.abs() * 0.85 * (1.0 - mask)).clamp(0.0, 0.95);
                        f_old + (plane - f_old) * k
                    }
                    BrushKind::ClipCurve => {
                        // Cut to the half-space of the plane fitted to the whole stroke path,
                        // only inside the dab reach: full cut at the centre, fading to no cut
                        // at the rim, and blocked by the protection mask. Positive strength
                        // keeps the side the fitted normal points to; negative keeps the other.
                        let Some((po, pn)) = dab.plane else {
                            arr[i] = f_old;
                            continue;
                        };
                        let s = (pv - po).dot(pn);
                        let bound = if dab.strength >= 0.0 { -s } else { s };
                        let clipped = f_old.max(bound);
                        let k = (fall * (1.0 - mask)).clamp(0.0, 1.0);
                        f_old + (clipped - f_old) * k
                    }
                    BrushKind::Grab | BrushKind::Mask | BrushKind::Unmask => f_old,
                };
                arr[i] = f_new.clamp(-BAND, BAND);
            }
        }
    }
    arr
}

/// Mask-aware protection at grid point `p`: the average of the stored mask over the point and
/// its six axis neighbours (0 = free, 1 = fully protected). Blurring the protection over one
/// ring lets deforming brushes blend the pull smoothly across a mask edge while the interior
/// of a masked area stays pinned.
#[inline]
fn soft_mask(vol: &Volume, p: [i32; 3]) -> f32 {
    let mut sum = vol.mask_at(p) as u32;
    for a in 0..3 {
        for s in [-1i32, 1] {
            let mut q = p;
            q[a] += s;
            sum += vol.mask_at(q) as u32;
        }
    }
    sum as f32 / (7.0 * 255.0)
}

fn apply_mask_dab(ctx: &mut EditCtx<'_>, dab: &Dab, radius: f32, center: Vec3) {
    let blocks = ctx.vol.blocks_in_grid_sphere(center, radius);
    let strength = dab.strength.clamp(0.0, 1.0);
    let results: Vec<(BCoord, Option<Box<[u8; BLOCK_POINTS]>>)> = {
        let vol: &Volume = ctx.vol;
        threads::map_chunks(&blocks, |chunk| {
            let mut out = Vec::with_capacity(chunk.len());
            for &b in chunk {
                let mut data: [u8; BLOCK_POINTS] = match vol.mask_block_at(b) {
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
                            let w = dab.weight(d / radius) * strength;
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
                        out.push((b, None));
                    } else {
                        out.push((b, Some(Box::new(data))));
                    }
                }
            }
            out
        })
    };
    for (b, data) in results {
        ctx.write_mask(b, data);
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
