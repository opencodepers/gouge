//! Blockout: coarse base volumes from a text prompt or a sketch/image.
//!
//! The offline path has two parts:
//! - a deterministic, curated prompt-to-shape grammar (keywords pick a hand-built recipe of
//!   simple signed-distance primitives; any other prompt gets a deterministic abstract form
//!   derived from a hash of the prompt and the seed);
//! - image blockout: a PNG, PGM or BMP silhouette/grey image is turned into a mask and depth
//!   map, inflated to a rounded slab with thickness scaled by `depth_scale`, optionally
//!   mirrored across X and smoothed, then voxelized into a sparse [`Volume`].
//!
//! The optional hosted provider lives in [`crate::provider`]; the offline path never touches
//! the network.

use crate::doc::smooth_volume;
use crate::threads;
use crate::volume::{classify, li, Block, Volume, BAND, BLOCK, BLOCK_POINTS};
use glam::Vec3;

/// Curated prompt presets exposed by the CLI, MCP and the editor hint list.
pub const PROMPT_PRESETS: [(&str, &str); 10] = [
    ("mushroom-house", "mushroom house"),
    ("dragon-skull", "dragon skull"),
    ("round-vase", "round vase with handles"),
    ("robot-torso", "robot torso"),
    ("stone-tower", "stone tower"),
    ("wooden-boat", "wooden boat"),
    ("old-tree", "old tree"),
    ("chair", "chair"),
    ("table-lamp", "table lamp"),
    ("creature", "small creature"),
];

/// Names of the curated prompt presets.
pub fn preset_names() -> Vec<&'static str> {
    PROMPT_PRESETS.iter().map(|(name, _)| *name).collect()
}

/// Stats and description of one generated blockout.
#[derive(Clone, Debug)]
pub struct BlockoutInfo {
    /// `"prompt"`, `"image"` or `"provider"`.
    pub method: String,
    /// Recognised recipe name (`mushroom-house`, ...), `"grammar"` or `"image"`.
    pub preset: String,
    pub prompt: Option<String>,
    pub seed: u64,
    pub res: f32,
    pub smooth: u32,
    pub mirrored: bool,
    pub depth_scale: f32,
    pub image_width: Option<usize>,
    pub image_height: Option<usize>,
    pub active_blocks: usize,
    pub solid_blocks: usize,
    pub bounds_min: Option<[f32; 3]>,
    pub bounds_max: Option<[f32; 3]>,
    /// Largest side of the world-space bounding box.
    pub bounds_size: [f32; 3],
    pub memory_bytes: usize,
}

impl BlockoutInfo {
    /// Cells in active (surface band) blocks. Each active block stores 8 x 8 x 8 cells.
    pub fn cells(&self) -> usize {
        self.active_blocks * 512
    }
}

/// Tight world-space bounds of the solid part of a volume: the extents of grid points with a
/// negative field over the active blocks. (Block-aligned bounds are up to one block larger.)
pub fn tight_solid_bounds(vol: &Volume) -> Option<(Vec3, Vec3)> {
    let coords = vol.active_coords();
    let res = vol.res;
    let mut lo = Vec3::splat(f32::INFINITY);
    let mut hi = Vec3::splat(f32::NEG_INFINITY);
    let mut any = false;
    for b in coords {
        let base = [b[0] * BLOCK, b[1] * BLOCK, b[2] * BLOCK];
        for lx in 0..9 {
            for ly in 0..9 {
                for lz in 0..9 {
                    let p = [base[0] + lx, base[1] + ly, base[2] + lz];
                    if vol.sample_grid_f(p) < 0.0 {
                        let w = Vec3::new(p[0] as f32 / res, p[1] as f32 / res, p[2] as f32 / res);
                        lo = lo.min(w);
                        hi = hi.max(w);
                        any = true;
                    }
                }
            }
        }
    }
    if any {
        Some((lo, hi))
    } else {
        None
    }
}

fn fill_info(vol: &Volume, info: &mut BlockoutInfo) {
    let st = vol.stats();
    info.active_blocks = st.active_blocks;
    info.solid_blocks = st.solid_blocks;
    info.memory_bytes = st.memory_bytes;
    match tight_solid_bounds(vol) {
        Some((lo, hi)) => {
            info.bounds_min = Some(lo.to_array());
            info.bounds_max = Some(hi.to_array());
            info.bounds_size = (hi - lo).to_array();
        }
        None => {
            info.bounds_min = None;
            info.bounds_max = None;
            info.bounds_size = [0.0; 3];
        }
    }
}

// ---------------------------------------------------------------------------- prompt grammar

#[inline]
fn smin(a: f32, b: f32, k: f32) -> f32 {
    let h = (0.5 + 0.5 * (b - a) / k).clamp(0.0, 1.0);
    b + (a - b) * h - k * h * (1.0 - h)
}

#[inline]
fn smax(a: f32, b: f32, k: f32) -> f32 {
    -smin(-a, -b, k)
}

#[derive(Clone, Copy)]
enum Prim {
    Ell {
        c: Vec3,
        r: Vec3,
    },
    Box {
        c: Vec3,
        half: Vec3,
        round: f32,
    },
    Capsule {
        a: Vec3,
        b: Vec3,
        r: f32,
    },
    Torus {
        c: Vec3,
        major: f32,
        minor: f32,
        /// Ring axis: 0 = X (ring in YZ), 1 = Y (ring in XZ), 2 = Z (ring in XY).
        axis: u8,
    },
}

impl Prim {
    fn eval(&self, p: Vec3) -> f32 {
        match *self {
            Prim::Ell { c, r } => {
                let q = (p - c) / r;
                (q.length() - 1.0) * r.min_element()
            }
            Prim::Box { c, half, round } => {
                let q = (p - c).abs() - half + Vec3::splat(round);
                q.max(Vec3::ZERO).length() + q.max_element().min(0.0) - round
            }
            Prim::Capsule { a, b, r } => {
                let pa = p - a;
                let ba = b - a;
                let h = (pa.dot(ba) / ba.dot(ba).max(1e-9)).clamp(0.0, 1.0);
                (pa - ba * h).length() - r
            }
            Prim::Torus {
                c,
                major,
                minor,
                axis,
            } => {
                let d = p - c;
                let (radial, other) = match axis {
                    0 => ((d.y * d.y + d.z * d.z).sqrt() - major, d.x),
                    1 => ((d.x * d.x + d.z * d.z).sqrt() - major, d.y),
                    _ => ((d.x * d.x + d.y * d.y).sqrt() - major, d.z),
                };
                (radial * radial + other * other).sqrt() - minor
            }
        }
    }

    fn grow_bounds(&self, lo: &mut Vec3, hi: &mut Vec3) {
        let (a, b) = match *self {
            Prim::Ell { c, r } => (c - r, c + r),
            Prim::Box { c, half, round } => {
                (c - half - Vec3::splat(round), c + half + Vec3::splat(round))
            }
            Prim::Capsule { a, b, r } => (a.min(b) - Vec3::splat(r), a.max(b) + Vec3::splat(r)),
            Prim::Torus {
                c,
                major,
                minor,
                axis,
            } => {
                let explore = |x: bool, y: bool, z: bool| {
                    Vec3::new(
                        if x { major + minor } else { minor },
                        if y { major + minor } else { minor },
                        if z { major + minor } else { minor },
                    )
                };
                let e = match axis {
                    0 => explore(false, true, true),
                    1 => explore(true, false, true),
                    _ => explore(true, true, false),
                };
                (c - e, c + e)
            }
        };
        *lo = lo.min(a);
        *hi = hi.max(b);
    }
}

fn ell(c: [f32; 3], r: [f32; 3]) -> Prim {
    Prim::Ell {
        c: Vec3::from(c),
        r: Vec3::from(r),
    }
}

fn ell_pair(c: [f32; 3], r: [f32; 3]) -> [Prim; 2] {
    let v = Vec3::from(c);
    [
        Prim::Ell {
            c: Vec3::new(v.x, v.y, v.z),
            r: Vec3::from(r),
        },
        Prim::Ell {
            c: Vec3::new(-v.x, v.y, v.z),
            r: Vec3::from(r),
        },
    ]
}

fn boxx(c: [f32; 3], half: [f32; 3], round: f32) -> Prim {
    Prim::Box {
        c: Vec3::from(c),
        half: Vec3::from(half),
        round,
    }
}

fn capsule(a: [f32; 3], b: [f32; 3], r: f32) -> Prim {
    Prim::Capsule {
        a: Vec3::from(a),
        b: Vec3::from(b),
        r,
    }
}

fn capsule_pair(a: [f32; 3], b: [f32; 3], r: f32) -> [Prim; 2] {
    let (va, vb) = (Vec3::from(a), Vec3::from(b));
    [
        Prim::Capsule { a: va, b: vb, r },
        Prim::Capsule {
            a: Vec3::new(-va.x, va.y, va.z),
            b: Vec3::new(-vb.x, vb.y, vb.z),
            r,
        },
    ]
}

fn torus(c: [f32; 3], major: f32, minor: f32, axis: u8) -> Prim {
    Prim::Torus {
        c: Vec3::from(c),
        major,
        minor,
        axis,
    }
}

struct Recipe {
    add: Vec<Prim>,
    sub: Vec<Prim>,
    k: f32,
    /// Yaw rotation around Y in radians (applied after scale).
    rot_y: f32,
    /// Anisotropic scale applied before rotation.
    scale: Vec3,
}

impl Recipe {
    fn new(k: f32) -> Self {
        Self {
            add: Vec::new(),
            sub: Vec::new(),
            k,
            rot_y: 0.0,
            scale: Vec3::ONE,
        }
    }
    fn add(&mut self, p: Prim) -> &mut Self {
        self.add.push(p);
        self
    }
    fn add2(&mut self, p: [Prim; 2]) -> &mut Self {
        self.add.extend(p);
        self
    }
    fn sub(&mut self, p: Prim) -> &mut Self {
        self.sub.push(p);
        self
    }
    fn sub2(&mut self, p: [Prim; 2]) -> &mut Self {
        self.sub.extend(p);
        self
    }
    fn eval(&self, p: Vec3) -> f32 {
        let (s, c) = self.rot_y.sin_cos();
        // Inverse yaw rotation.
        let q = Vec3::new(p.x * c - p.z * s, p.y, p.x * s + p.z * c) / self.scale;
        let mut d = f32::INFINITY;
        for prim in &self.add {
            let v = prim.eval(q);
            d = if d.is_infinite() {
                v
            } else {
                smin(d, v, self.k)
            };
        }
        for prim in &self.sub {
            d = smax(d, -prim.eval(q), self.k * 0.45);
        }
        d * self.scale.min_element()
    }
    fn bounds(&self) -> (Vec3, Vec3) {
        let mut lo = Vec3::splat(f32::INFINITY);
        let mut hi = Vec3::splat(f32::NEG_INFINITY);
        for prim in &self.add {
            prim.grow_bounds(&mut lo, &mut hi);
        }
        for prim in &self.sub {
            prim.grow_bounds(&mut lo, &mut hi);
        }
        // Transform the 8 corners of the local box.
        let (s, c) = self.rot_y.sin_cos();
        let mut tlo = Vec3::splat(f32::INFINITY);
        let mut thi = Vec3::splat(f32::NEG_INFINITY);
        for i in 0..8 {
            let corner = Vec3::new(
                if i & 1 == 0 { lo.x } else { hi.x },
                if i & 2 == 0 { lo.y } else { hi.y },
                if i & 4 == 0 { lo.z } else { hi.z },
            ) * self.scale;
            let r = Vec3::new(
                corner.x * c + corner.z * s,
                corner.y,
                -corner.x * s + corner.z * c,
            );
            tlo = tlo.min(r);
            thi = thi.max(r);
        }
        (tlo, thi)
    }
}

fn splitmix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = x;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

fn prompt_hash(norm: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in norm.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

fn normalize_prompt(prompt: &str) -> Result<String, String> {
    let norm = prompt
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase();
    if !norm.chars().any(|c| c.is_ascii_alphanumeric()) {
        return Err("blockout: prompt must contain at least one word".to_owned());
    }
    Ok(norm)
}

fn has(norm: &str, words: &[&str]) -> bool {
    norm.split(|c: char| !c.is_ascii_alphanumeric())
        .any(|w| words.contains(&w))
}

fn recipe_mushroom_house() -> Recipe {
    let mut r = Recipe::new(0.07);
    r.add(capsule([0.0, -0.48, 0.0], [0.0, 0.02, 0.0], 0.17));
    r.add(ell([0.0, 0.22, 0.0], [0.48, 0.24, 0.46]));
    r.add(ell([0.0, 0.31, 0.0], [0.30, 0.19, 0.30]));
    r.add(boxx([0.0, -0.33, 0.145], [0.10, 0.17, 0.06], 0.04));
    r.add2(ell_pair([0.15, -0.15, 0.15], [0.06, 0.07, 0.05]));
    r.add(capsule([0.24, 0.36, -0.12], [0.28, 0.52, -0.15], 0.06));
    r.add(ell([0.0, -0.56, 0.16], [0.16, 0.05, 0.10]));
    r
}

fn recipe_dragon_skull() -> Recipe {
    let mut r = Recipe::new(0.06);
    r.add(ell([0.0, 0.10, -0.12], [0.28, 0.26, 0.30]));
    r.add(boxx([0.0, -0.04, 0.28], [0.16, 0.11, 0.30], 0.07));
    r.add(ell([0.0, 0.0, 0.54], [0.12, 0.10, 0.10]));
    r.add(ell([0.0, -0.20, 0.20], [0.16, 0.07, 0.30]));
    r.add2(ell_pair([0.19, 0.0, 0.05], [0.09, 0.12, 0.20]));
    r.add2(capsule_pair(
        [0.18, 0.28, -0.18],
        [0.36, 0.58, -0.38],
        0.065,
    ));
    r.add2(ell_pair([0.17, 0.16, 0.22], [0.12, 0.06, 0.12]));
    r.sub2(ell_pair([0.15, 0.10, 0.28], [0.085, 0.075, 0.10]));
    r.sub2(ell_pair([0.055, 0.02, 0.60], [0.035, 0.03, 0.06]));
    r.sub(boxx([0.0, -0.13, 0.32], [0.13, 0.025, 0.26], 0.02));
    r
}

fn recipe_vase(handles: bool) -> Recipe {
    let mut r = Recipe::new(0.08);
    r.add(ell([0.0, -0.42, 0.0], [0.26, 0.10, 0.26]));
    r.add(ell([0.0, -0.10, 0.0], [0.36, 0.32, 0.36]));
    r.add(ell([0.0, 0.18, 0.0], [0.27, 0.15, 0.27]));
    r.add(capsule([0.0, 0.22, 0.0], [0.0, 0.42, 0.0], 0.10));
    r.add(torus([0.0, 0.45, 0.0], 0.125, 0.04, 1));
    if handles {
        r.add(torus([0.34, 0.06, 0.0], 0.15, 0.045, 2));
        r.add(torus([-0.34, 0.06, 0.0], 0.15, 0.045, 2));
    }
    r
}

fn recipe_robot_torso() -> Recipe {
    let mut r = Recipe::new(0.05);
    r.add(boxx([0.0, 0.22, 0.0], [0.32, 0.22, 0.19], 0.06));
    r.add(boxx([0.0, -0.08, 0.0], [0.22, 0.18, 0.15], 0.05));
    r.add(boxx([0.0, -0.34, 0.0], [0.27, 0.11, 0.17], 0.05));
    r.add(capsule([0.0, 0.44, 0.0], [0.0, 0.54, 0.0], 0.07));
    r.add(boxx([0.0, 0.66, 0.0], [0.15, 0.13, 0.13], 0.04));
    r.add2(ell_pair([0.40, 0.38, 0.0], [0.14, 0.14, 0.14]));
    r.add2(capsule_pair([0.46, 0.34, 0.0], [0.48, -0.06, 0.0], 0.095));
    r.add2(capsule_pair([0.48, -0.08, 0.0], [0.48, -0.40, 0.0], 0.08));
    r.add2(ell_pair([0.48, -0.44, 0.0], [0.09, 0.08, 0.09]));
    r.sub(boxx([0.0, 0.68, 0.12], [0.10, 0.03, 0.035], 0.015));
    r.sub(boxx([0.0, 0.20, 0.185], [0.14, 0.03, 0.03], 0.012));
    r.sub(boxx([0.0, -0.34, 0.16], [0.12, 0.025, 0.035], 0.012));
    r
}

fn recipe_tower() -> Recipe {
    let mut r = Recipe::new(0.06);
    r.add(capsule([0.0, -0.42, 0.0], [0.0, 0.24, 0.0], 0.25));
    r.add(ell([0.0, 0.42, 0.0], [0.32, 0.22, 0.32]));
    r.add(narrow_tip());
    for sx in [-1.0f32, 1.0] {
        for sz in [-1.0f32, 1.0] {
            r.add(boxx([0.17 * sx, 0.20, 0.17 * sz], [0.07, 0.07, 0.07], 0.02));
        }
    }
    r.add(boxx([0.0, -0.44, 0.23], [0.09, 0.14, 0.05], 0.03));
    r
}

fn narrow_tip() -> Prim {
    capsule([0.0, 0.50, 0.0], [0.0, 0.66, 0.0], 0.035)
}

fn recipe_boat() -> Recipe {
    let mut r = Recipe::new(0.06);
    r.add(ell([0.0, -0.30, 0.0], [0.62, 0.16, 0.22]));
    r.add(boxx([0.0, -0.18, 0.0], [0.44, 0.04, 0.18], 0.03));
    r.add(capsule([0.0, -0.18, 0.0], [0.0, 0.52, 0.0], 0.035));
    r.add(boxx([0.02, 0.20, 0.02], [0.24, 0.26, 0.02], 0.015));
    r
}

fn recipe_tree() -> Recipe {
    let mut r = Recipe::new(0.10);
    r.add(capsule([0.0, -0.52, 0.0], [0.0, -0.05, 0.0], 0.12));
    r.add(ell([0.0, 0.22, 0.0], [0.34, 0.30, 0.32]));
    r.add(ell([0.22, 0.05, 0.06], [0.24, 0.22, 0.24]));
    r.add(ell([-0.20, 0.10, -0.08], [0.24, 0.22, 0.24]));
    r.add(ell([0.02, 0.44, 0.02], [0.20, 0.16, 0.20]));
    r
}

fn recipe_chair() -> Recipe {
    let mut r = Recipe::new(0.04);
    r.add(boxx([0.0, -0.15, 0.0], [0.26, 0.05, 0.24], 0.03));
    r.add(boxx([0.0, 0.15, -0.22], [0.26, 0.28, 0.05], 0.03));
    for sx in [-1.0f32, 1.0] {
        for sz in [-1.0f32, 1.0] {
            r.add(capsule(
                [0.21 * sx, -0.52, 0.19 * sz],
                [0.21 * sx, -0.19, 0.19 * sz],
                0.035,
            ));
        }
    }
    r
}

fn recipe_lamp() -> Recipe {
    let mut r = Recipe::new(0.05);
    r.add(ell([0.0, -0.45, 0.0], [0.20, 0.07, 0.20]));
    r.add(capsule([0.0, -0.42, 0.0], [0.0, 0.12, 0.0], 0.045));
    r.add(ell([0.0, 0.28, 0.0], [0.30, 0.22, 0.30]));
    r.add(capsule([0.0, 0.46, 0.0], [0.0, 0.53, 0.0], 0.05));
    r
}

fn recipe_creature() -> Recipe {
    let mut r = Recipe::new(0.08);
    r.add(ell([0.0, -0.10, 0.0], [0.40, 0.22, 0.22]));
    r.add(ell([0.38, 0.10, 0.0], [0.20, 0.19, 0.19]));
    r.add2(ell_pair([0.45, 0.00, 0.12], [0.06, 0.10, 0.05]));
    r.add(capsule([-0.36, -0.12, 0.0], [-0.55, 0.10, 0.0], 0.045));
    for x in [-0.24f32, 0.22] {
        for z in [-0.13f32, 0.13] {
            r.add(capsule([x, -0.24, z], [x, -0.48, z], 0.055));
        }
    }
    r
}

/// Deterministic abstract form from the prompt hash and seed. Different prompts pick
/// different silhouette families and proportions.
fn recipe_grammar(norm: &str, seed: u64) -> Recipe {
    let h = prompt_hash(norm) ^ (seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
    let mut s = splitmix(h);
    let mut next = || {
        s = splitmix(s);
        ((s >> 11) as f32) / ((1u64 << 53) as f32)
    };
    let family = (prompt_hash(norm) % 6) as usize;
    let mut r = Recipe::new(0.08);
    match family {
        0 => {
            // Stacked form.
            let r0 = 0.32 + next() * 0.14;
            r.add(ell([0.0, -0.30, 0.0], [r0, 0.18, r0]));
            r.add(ell(
                [(next() - 0.5) * 0.16, 0.02, (next() - 0.5) * 0.16],
                [0.22 + next() * 0.14, 0.22, 0.22 + next() * 0.12],
            ));
            r.add(ell(
                [(next() - 0.5) * 0.2, 0.34, (next() - 0.5) * 0.2],
                [0.14 + next() * 0.12, 0.20, 0.14 + next() * 0.12],
            ));
        }
        1 => {
            // Arch.
            let w = 0.22 + next() * 0.12;
            let h = 0.34 + next() * 0.12;
            r.add(capsule([-w, -0.50, 0.0], [-w, 0.10, 0.0], 0.12));
            r.add(capsule([w, -0.50, 0.0], [w, 0.10, 0.0], 0.12));
            r.add(capsule([-w - 0.05, 0.18, 0.0], [w + 0.05, 0.18, 0.0], 0.13));
            r.add(ell([0.0, 0.26 + h * 0.2, 0.0], [w * 0.8, 0.14, 0.20]));
        }
        2 => {
            // Ring with a rising lobe.
            let major = 0.26 + next() * 0.10;
            r.add(torus([0.0, -0.18, 0.0], major, 0.10 + next() * 0.05, 1));
            r.add(ell(
                [(next() - 0.5) * 0.2, 0.28, (next() - 0.5) * 0.2],
                [0.16 + next() * 0.10, 0.24, 0.16 + next() * 0.10],
            ));
        }
        3 => {
            // Spire with crossbar.
            let h = 0.36 + next() * 0.16;
            r.add(ell([0.0, -0.42, 0.0], [0.30, 0.15, 0.28]));
            r.add(capsule([0.0, -0.34, 0.0], [0.0, h + 0.18, 0.0], 0.075));
            let y = 0.05 + next() * 0.20;
            r.add(capsule(
                [-0.26 - next() * 0.1, y, 0.0],
                [0.26 + next() * 0.1, y + 0.05, 0.0],
                0.06,
            ));
            r.add(ell([0.0, h + 0.22, 0.0], [0.06, 0.10, 0.06]));
        }
        4 => {
            // Twin lobes with a bridge.
            let r1 = 0.24 + next() * 0.10;
            let r2 = 0.22 + next() * 0.10;
            let off = 0.20 + next() * 0.12;
            r.add(ell([-off, -0.10, 0.0], [r1, r1 * (0.9 + next() * 0.3), r1]));
            r.add(ell([off, -0.02 + (next() - 0.5) * 0.16, 0.0], [r2, r2, r2]));
            r.add(capsule([-off, 0.0, 0.0], [off, 0.0, 0.0], 0.09));
            r.add(ell([0.0, -0.40, 0.0], [0.26, 0.10, 0.22]));
        }
        _ => {
            // Ascending steps.
            let mut x = -0.32;
            let mut y = -0.36;
            for i in 0..3 {
                let w = 0.10 + next() * 0.08;
                let h = 0.16 + i as f32 * (0.10 + next() * 0.06);
                r.add(boxx([x, y, 0.0], [w, h, 0.16 + next() * 0.10], 0.03));
                x += w * 1.8;
                y += h * 0.45;
            }
        }
    }
    // Each fallback prompt gets its own yaw and anisotropic proportions so two unknown prompts
    // never produce the same silhouette family.
    r.rot_y = (next() - 0.5) * 1.5;
    r.scale = Vec3::new(
        0.82 + next() * 0.42,
        0.85 + next() * 0.35,
        0.82 + next() * 0.42,
    );
    r
}

fn key_of(prompt: &str) -> (String, Recipe) {
    let norm = prompt;
    if has(norm, &["mushroom", "toadstool", "fungus"]) {
        return ("mushroom-house".to_owned(), recipe_mushroom_house());
    }
    if has(norm, &["dragon", "skull"]) {
        return ("dragon-skull".to_owned(), recipe_dragon_skull());
    }
    if has(norm, &["vase", "pot", "urn", "amphora", "jug"]) {
        let handles = has(norm, &["handle", "handles", "handled", "two", "twin"]);
        return ("round-vase".to_owned(), recipe_vase(handles));
    }
    if has(norm, &["robot", "mech", "android", "torso", "golem"]) {
        return ("robot-torso".to_owned(), recipe_robot_torso());
    }
    if has(norm, &["tower", "castle", "fort", "keep", "turret"]) {
        return ("stone-tower".to_owned(), recipe_tower());
    }
    if has(norm, &["boat", "ship", "yacht", "canoe", "sailboat"]) {
        return ("wooden-boat".to_owned(), recipe_boat());
    }
    if has(norm, &["tree", "oak", "pine"]) {
        return ("old-tree".to_owned(), recipe_tree());
    }
    if has(norm, &["chair", "stool", "throne"]) {
        return ("chair".to_owned(), recipe_chair());
    }
    if has(norm, &["lamp", "lantern"]) {
        return ("table-lamp".to_owned(), recipe_lamp());
    }
    if has(
        norm,
        &[
            "creature", "animal", "cat", "dog", "bear", "fox", "mouse", "rabbit", "bunny",
        ],
    ) {
        return ("creature".to_owned(), recipe_creature());
    }
    ("grammar".to_owned(), recipe_grammar(norm, 0))
}

/// Build a volume from an analytic SDF over the sparse block grid around `bounds`.
fn build_volume_from_sdf<F>(res: f32, lo: Vec3, hi: Vec3, eval: F) -> Volume
where
    F: Fn(Vec3) -> f32 + Sync,
{
    let res = res.clamp(8.0, 512.0);
    let mut vol = Volume::new(res, Vec3::ZERO);
    let margin = 3.0f32;
    let b0 = [
        ((lo.x * res - margin) / BLOCK as f32).floor() as i32,
        ((lo.y * res - margin) / BLOCK as f32).floor() as i32,
        ((lo.z * res - margin) / BLOCK as f32).floor() as i32,
    ];
    let b1 = [
        ((hi.x * res + margin) / BLOCK as f32).floor() as i32,
        ((hi.y * res + margin) / BLOCK as f32).floor() as i32,
        ((hi.z * res + margin) / BLOCK as f32).floor() as i32,
    ];
    let mut coords: Vec<[i32; 3]> = Vec::new();
    for bx in b0[0]..=b1[0] {
        for by in b0[1]..=b1[1] {
            for bz in b0[2]..=b1[2] {
                coords.push([bx, by, bz]);
            }
        }
    }
    // Half diagonal of a block in voxels, inflated for non-exact SDFs, plus the band.
    let bound = 1.6 * 4.0 * 3.0f32.sqrt() + BAND;
    let results: Vec<([i32; 3], Option<Block>)> = threads::map_chunks(&coords, |chunk| {
        let mut out = Vec::with_capacity(chunk.len());
        for &b in chunk {
            let c = Vec3::new(
                (b[0] * BLOCK + 4) as f32 / res,
                (b[1] * BLOCK + 4) as f32 / res,
                (b[2] * BLOCK + 4) as f32 / res,
            );
            let fc = eval(c) * res;
            if fc > bound {
                out.push((b, None));
                continue;
            }
            if fc < -bound {
                out.push((b, Some(Block::Solid)));
                continue;
            }
            let mut arr = [0.0f32; BLOCK_POINTS];
            for lx in 0..9 {
                for ly in 0..9 {
                    for lz in 0..9 {
                        let p = Vec3::new(
                            (b[0] * BLOCK + lx) as f32 / res,
                            (b[1] * BLOCK + ly) as f32 / res,
                            (b[2] * BLOCK + lz) as f32 / res,
                        );
                        arr[li(lx, ly, lz)] = (eval(p) * res).clamp(-BAND, BAND);
                    }
                }
            }
            out.push((b, Some(classify(&arr))));
        }
        out
    });
    for (b, blk) in results {
        match blk {
            Some(Block::Active(data)) => vol.insert_active_block(b, data),
            Some(Block::Solid) => vol.mark_solid(b),
            _ => {}
        }
    }
    vol
}

fn apply_smooth(mut vol: Volume, passes: u32) -> Volume {
    for _ in 0..passes.min(4) {
        vol = smooth_volume(&vol);
    }
    vol
}

/// Generate a coarse base volume from a text prompt with the offline shape grammar.
/// Deterministic for a given `(prompt, seed, res, smooth)`.
pub fn prompt_blockout(
    prompt: &str,
    seed: u64,
    res: f32,
    smooth: u32,
) -> Result<(Volume, BlockoutInfo), String> {
    let norm = normalize_prompt(prompt)?;
    let (preset, mut recipe) = key_of(&norm);
    if preset == "grammar" {
        recipe = recipe_grammar(&norm, seed);
    }
    // Seed-driven gentle non-uniform scale on the whole recipe: same seed is identical,
    // different seeds change proportions a little.
    let sh = splitmix(seed ^ prompt_hash(&norm));
    let a = ((sh & 0xffff) as f32 / 65535.0 - 0.5) * 0.10;
    let b = (((sh >> 16) & 0xffff) as f32 / 65535.0 - 0.5) * 0.06;
    let scale = Vec3::new(1.0 + a, 1.0 - a * 0.5, 1.0 + b);
    let (rlo, rhi) = recipe.bounds();
    let lo = rlo * scale;
    let hi = rhi * scale;
    let eval = move |p: Vec3| -> f32 {
        let q = p / scale;
        // Dividing by a non-uniform scale distorts distance; scale back by the smallest factor
        // so the field stays a conservative distance bound for meshing.
        recipe.eval(q) * scale.min_element()
    };
    let vol = build_volume_from_sdf(res, lo, hi, eval);
    let vol = apply_smooth(vol, smooth);
    let mut info = BlockoutInfo {
        method: "prompt".to_owned(),
        preset,
        prompt: Some(norm),
        seed,
        res: vol.res,
        smooth: smooth.min(4),
        mirrored: false,
        depth_scale: 0.0,
        image_width: None,
        image_height: None,
        active_blocks: 0,
        solid_blocks: 0,
        bounds_min: None,
        bounds_max: None,
        bounds_size: [0.0; 3],
        memory_bytes: 0,
    };
    fill_info(&vol, &mut info);
    Ok((vol, info))
}

// ---------------------------------------------------------------------------- image blockout

/// A decoded greyscale image: foreground mask and 0..1 depth per pixel.
#[derive(Clone, Debug)]
pub struct BlockoutImage {
    pub width: usize,
    pub height: usize,
    pub mask: Vec<f32>,
    pub depth: Vec<f32>,
    pub source: String,
}

struct Rgba {
    w: usize,
    h: usize,
    px: Vec<[u8; 4]>,
}

fn read_png(bytes: &[u8]) -> Result<Rgba, String> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
    dec.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = dec
        .read_info()
        .map_err(|e| format!("PNG decode failed: {e}"))?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|e| format!("PNG decode failed: {e}"))?;
    let data = &buf[..info.buffer_size()];
    let (w, h) = (info.width as usize, info.height as usize);
    let mut px = Vec::with_capacity(w * h);
    match info.color_type {
        png::ColorType::Rgb => {
            for i in 0..w * h {
                px.push([data[i * 3], data[i * 3 + 1], data[i * 3 + 2], 255]);
            }
        }
        png::ColorType::Rgba => {
            for i in 0..w * h {
                px.push([
                    data[i * 4],
                    data[i * 4 + 1],
                    data[i * 4 + 2],
                    data[i * 4 + 3],
                ]);
            }
        }
        png::ColorType::Grayscale => {
            for &g in data {
                px.push([g, g, g, 255]);
            }
        }
        png::ColorType::GrayscaleAlpha => {
            for i in 0..w * h {
                px.push([data[i * 2], data[i * 2], data[i * 2], data[i * 2 + 1]]);
            }
        }
        other => {
            return Err(format!(
                "PNG colour type {other:?} is not supported (expected 8-bit grey or RGB)"
            ))
        }
    }
    Ok(Rgba { w, h, px })
}

fn pgm_tokens(bytes: &[u8]) -> (Vec<String>, usize) {
    let mut toks = Vec::new();
    let mut i = 0;
    while i < bytes.len() && toks.len() < 4 {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < bytes.len() && bytes[i] == b'#' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        let start = i;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'#' {
            i += 1;
        }
        if i > start {
            toks.push(String::from_utf8_lossy(&bytes[start..i]).to_string());
        }
    }
    (toks, i)
}

fn read_pgm(bytes: &[u8]) -> Result<Rgba, String> {
    let (toks, mut i) = pgm_tokens(bytes);
    if toks.len() < 4 {
        return Err("PGM header is incomplete".to_owned());
    }
    let magic = toks[0].as_str();
    if magic != "P2" && magic != "P5" {
        return Err(format!("unsupported PGM magic '{magic}'"));
    }
    let w: usize = toks[1]
        .parse()
        .map_err(|_| "PGM width is not a number".to_owned())?;
    let h: usize = toks[2]
        .parse()
        .map_err(|_| "PGM height is not a number".to_owned())?;
    let maxval: u32 = toks[3]
        .parse()
        .map_err(|_| "PGM maxval is not a number".to_owned())?;
    if w == 0 || h == 0 || w > 4096 || h > 4096 || maxval == 0 || maxval > 65535 {
        return Err("PGM dimensions or maxval are out of range".to_owned());
    }
    let mut px = Vec::with_capacity(w * h);
    if magic == "P2" {
        let text = String::from_utf8_lossy(&bytes[i.min(bytes.len())..]);
        let vals: Vec<u32> = text
            .split_whitespace()
            .filter(|t| !t.starts_with('#'))
            .take(w * h)
            .filter_map(|t| t.parse().ok())
            .collect();
        if vals.len() != w * h {
            return Err(format!(
                "PGM P2 has {} samples, expected {}",
                vals.len(),
                w * h
            ));
        }
        for v in vals {
            let g = ((v.min(maxval) as f32) * 255.0 / maxval as f32).round() as u8;
            px.push([g, g, g, 255]);
        }
    } else {
        // Skip the single whitespace byte after the maxval token.
        if i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let bps = if maxval > 255 { 2 } else { 1 };
        let need = w * h * bps;
        if bytes.len() < i + need {
            return Err(format!(
                "PGM P5 payload is too short: {} bytes, expected {need}",
                bytes.len().saturating_sub(i)
            ));
        }
        for n in 0..w * h {
            let v = if bps == 1 {
                bytes[i + n] as u32
            } else {
                ((bytes[i + n * 2] as u32) << 8) | bytes[i + n * 2 + 1] as u32
            };
            let g = ((v.min(maxval) as f32) * 255.0 / maxval as f32).round() as u8;
            px.push([g, g, g, 255]);
        }
    }
    Ok(Rgba { w, h, px })
}

fn read_bmp(bytes: &[u8]) -> Result<Rgba, String> {
    if bytes.len() < 54 || &bytes[0..2] != b"BM" {
        return Err("BMP file is too short or has no BM signature".to_owned());
    }
    let off = u32::from_le_bytes([bytes[10], bytes[11], bytes[12], bytes[13]]) as usize;
    let dib = u32::from_le_bytes([bytes[14], bytes[15], bytes[16], bytes[17]]) as usize;
    if dib < 40 {
        return Err("BMP header is not BITMAPINFOHEADER or newer".to_owned());
    }
    let w = i32::from_le_bytes([bytes[18], bytes[19], bytes[20], bytes[21]]);
    let h_raw = i32::from_le_bytes([bytes[22], bytes[23], bytes[24], bytes[25]]);
    let planes = u16::from_le_bytes([bytes[26], bytes[27]]);
    let bpp = u16::from_le_bytes([bytes[28], bytes[29]]);
    let comp = u32::from_le_bytes([bytes[30], bytes[31], bytes[32], bytes[33]]);
    if planes != 1 || comp != 0 || w <= 0 || h_raw == 0 {
        return Err("BMP must be uncompressed (BI_RGB) with a positive width".to_owned());
    }
    if bpp != 24 && bpp != 32 && bpp != 8 {
        return Err(format!(
            "BMP bit depth {bpp} is not supported (expected 8, 24 or 32)"
        ));
    }
    let w = w as usize;
    let h = h_raw.unsigned_abs() as usize;
    if w > 4096 || h > 4096 {
        return Err("BMP dimensions are out of range".to_owned());
    }
    let top_down = h_raw < 0;
    let stride = (w * bpp as usize).div_ceil(32) * 4;
    if bounds_len(bytes, off, stride * h) {
        return Err("BMP pixel data is truncated".to_owned());
    }
    let palette = if bpp == 8 {
        let n = if dib >= 40 {
            let used = u32::from_le_bytes([bytes[46], bytes[47], bytes[48], bytes[49]]) as usize;
            if used == 0 {
                256
            } else {
                used.min(256)
            }
        } else {
            256
        };
        let p0 = 14 + dib;
        if bounds_len(bytes, p0, n * 4) {
            return Err("BMP palette is truncated".to_owned());
        }
        Some((0..n).map(|k| bytes[p0 + k * 4]).collect::<Vec<u8>>())
    } else {
        None
    };
    let mut px = vec![[0u8; 4]; w * h];
    for row in 0..h {
        let dst_row = if top_down { row } else { h - 1 - row };
        let base = off + row * stride;
        for x in 0..w {
            let c = match bpp {
                8 => {
                    let idx = bytes[base + x] as usize;
                    let g = palette
                        .as_ref()
                        .and_then(|p| p.get(idx).copied())
                        .unwrap_or(0);
                    [g, g, g, 255]
                }
                24 => [
                    bytes[base + x * 3 + 2],
                    bytes[base + x * 3 + 1],
                    bytes[base + x * 3],
                    255,
                ],
                _ => [
                    bytes[base + x * 4 + 2],
                    bytes[base + x * 4 + 1],
                    bytes[base + x * 4],
                    bytes[base + x * 4 + 3],
                ],
            };
            px[dst_row * w + x] = c;
        }
    }
    Ok(Rgba { w, h, px })
}

fn bounds_len(bytes: &[u8], off: usize, len: usize) -> bool {
    off.checked_add(len)
        .map(|e| e > bytes.len())
        .unwrap_or(true)
}

/// Decode PNG, PGM or BMP bytes into a mask and depth map. The format is detected from the
/// bytes first and the file name hint second.
pub fn decode_blockout_image(bytes: &[u8], source: &str) -> Result<BlockoutImage, String> {
    if bytes.is_empty() {
        return Err("image file is empty".to_owned());
    }
    let lower = source.to_ascii_lowercase();
    let rgba = if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]) {
        read_png(bytes)?
    } else if bytes.starts_with(b"BM") {
        read_bmp(bytes)?
    } else if bytes.starts_with(b"P5") || bytes.starts_with(b"P2") {
        read_pgm(bytes)?
    } else if lower.ends_with(".png") {
        return Err("image file has a .png name but no PNG signature".to_owned());
    } else if lower.ends_with(".pgm") {
        return Err("image file has a .pgm name but no P2/P5 signature".to_owned());
    } else if lower.ends_with(".bmp") {
        return Err("image file has a .bmp name but no BM signature".to_owned());
    } else {
        return Err("unsupported image format (expected PNG, PGM or BMP)".to_owned());
    };
    let BaseImage { w, h, lum, alpha } = rgba_to_maps(&rgba);
    let n = w * h;
    let alpha_present = alpha.iter().any(|&a| a < 0.99);
    let mut mask = vec![0.0f32; n];
    let mut depth = vec![0.0f32; n];
    if alpha_present {
        // Alpha channel defines the silhouette; luminance inside gives depth when it varies.
        let mut inside_min = f32::INFINITY;
        let mut inside_max = f32::NEG_INFINITY;
        for i in 0..n {
            if alpha[i] > 0.5 {
                inside_min = inside_min.min(lum[i]);
                inside_max = inside_max.max(lum[i]);
            }
        }
        let varying = (inside_max - inside_min) > 0.12;
        for i in 0..n {
            if alpha[i] > 0.5 {
                mask[i] = 1.0;
                depth[i] = if varying {
                    ((lum[i] - inside_min) / (inside_max - inside_min).max(1e-6)).clamp(0.0, 1.0)
                } else {
                    1.0
                };
            }
        }
    } else {
        // Pixels that differ from the border tone form the silhouette; the difference gives depth.
        let mut bg = 0.0f32;
        let mut cnt = 0.0f32;
        for x in 0..w {
            bg += lum[x] + lum[(h - 1) * w + x];
            cnt += 2.0;
        }
        for y in 1..h.saturating_sub(1) {
            bg += lum[y * w] + lum[y * w + w - 1];
            cnt += 2.0;
        }
        let bg = bg / cnt.max(1.0);
        let maxdiff = lum.iter().map(|l| (l - bg).abs()).fold(0.0f32, f32::max);
        if maxdiff < 0.06 {
            return Err("image has no visible shape: all pixels are one tone".to_owned());
        }
        for i in 0..n {
            let c = ((lum[i] - bg).abs() / maxdiff).clamp(0.0, 1.0);
            if c > 0.2 {
                mask[i] = 1.0;
                depth[i] = c;
            }
        }
    }
    if !mask.iter().any(|&m| m > 0.5) {
        return Err("image silhouette is empty: no foreground pixels found".to_owned());
    }
    Ok(BlockoutImage {
        width: w,
        height: h,
        mask,
        depth,
        source: source.to_owned(),
    })
}

struct BaseImage {
    w: usize,
    h: usize,
    lum: Vec<f32>,
    alpha: Vec<f32>,
}

fn rgba_to_maps(r: &Rgba) -> BaseImage {
    let n = r.w * r.h;
    let mut lum = Vec::with_capacity(n);
    let mut alpha = Vec::with_capacity(n);
    for p in &r.px {
        let l = (0.2126 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.0722 * p[2] as f32) / 255.0;
        lum.push(l);
        alpha.push(p[3] as f32 / 255.0);
    }
    BaseImage {
        w: r.w,
        h: r.h,
        lum,
        alpha,
    }
}

/// Load and decode an image file from disk.
pub fn load_blockout_image(path: &std::path::Path) -> Result<BlockoutImage, String> {
    let bytes =
        std::fs::read(path).map_err(|e| format!("cannot read image '{}': {e}", path.display()))?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| path.display().to_string());
    decode_blockout_image(&bytes, &name)
}

/// Mirror mask and depth left-right about the image centre (X = 0 symmetry).
fn mirror_maps(mask: &mut [f32], depth: &mut [f32], w: usize, h: usize) {
    for y in 0..h {
        for x in 0..w / 2 {
            let a = y * w + x;
            let b = y * w + (w - 1 - x);
            mask[a] = mask[a].max(mask[b]);
            mask[b] = mask[a];
            let d = depth[a].max(depth[b]);
            depth[a] = d;
            depth[b] = d;
        }
    }
}

/// 8-neighbour chamfer distance transform: distance to the nearest pixel where `seed` is true.
fn chamfer_distance(seed: &[bool], w: usize, h: usize) -> Vec<f32> {
    let inf = 1.0e9f32;
    let mut d = vec![inf; w * h];
    let diag = std::f32::consts::SQRT_2;
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if seed[i] {
                d[i] = 0.0;
            } else {
                let mut best = inf;
                if x > 0 {
                    best = best.min(d[i - 1] + 1.0);
                }
                if y > 0 {
                    best = best.min(d[i - w] + 1.0);
                    if x > 0 {
                        best = best.min(d[i - w - 1] + diag);
                    }
                    if x + 1 < w {
                        best = best.min(d[i - w + 1] + diag);
                    }
                }
                d[i] = best;
            }
        }
    }
    for y in (0..h).rev() {
        for x in (0..w).rev() {
            let i = y * w + x;
            if seed[i] {
                continue;
            }
            let mut best = d[i];
            if x + 1 < w {
                best = best.min(d[i + 1] + 1.0);
            }
            if y + 1 < h {
                best = best.min(d[i + w] + 1.0);
                if x + 1 < w {
                    best = best.min(d[i + w + 1] + diag);
                }
                if x > 0 {
                    best = best.min(d[i + w - 1] + diag);
                }
            }
            d[i] = best;
        }
    }
    d
}

/// Build a blockout volume from a decoded image. The largest image dimension maps to 1 world
/// unit; `depth_scale` is the full thickness at depth 1 as a fraction of that unit.
pub fn image_blockout(
    img: &BlockoutImage,
    res: f32,
    depth_scale: f32,
    smooth: u32,
    mirror_x: bool,
) -> Result<(Volume, BlockoutInfo), String> {
    if !(depth_scale.is_finite() && depth_scale > 0.0 && depth_scale <= 4.0) {
        return Err("blockout: depth scale must be between 0 and 4".to_owned());
    }
    let (w, h) = (img.width, img.height);
    if w == 0 || h == 0 {
        return Err("blockout: image has no pixels".to_owned());
    }
    if img.mask.len() != w * h || img.depth.len() != w * h {
        return Err("blockout: image mask and depth size do not match the dimensions".to_owned());
    }
    if !img.mask.iter().any(|&m| m > 0.5) {
        return Err("blockout: image silhouette is empty: no foreground pixels found".to_owned());
    }
    let mut mask = img.mask.clone();
    let mut depth = img.depth.clone();
    if mirror_x {
        mirror_maps(&mut mask, &mut depth, w, h);
    }
    let inside: Vec<bool> = mask.iter().map(|&m| m > 0.5).collect();
    let outside: Vec<bool> = inside.iter().map(|&b| !b).collect();
    let din = chamfer_distance(&outside, w, h);
    let dout = chamfer_distance(&inside, w, h);
    // Signed distance in pixel units: negative inside.
    let mut sdf = vec![0.0f32; w * h];
    for i in 0..w * h {
        sdf[i] = if inside[i] {
            -(din[i] - 0.5)
        } else {
            dout[i] - 0.5
        };
    }
    let max_dim = w.max(h) as f32;
    let s = 1.0 / max_dim; // world units per pixel
    let half_max = 0.5 * depth_scale;
    let rim_px = (0.14 / s).max(1.0);

    let sample = |grid: &[f32], x: f32, y: f32| -> f32 {
        if x < 0.0 || y < 0.0 || x > (w - 1) as f32 || y > (h - 1) as f32 {
            return 0.0;
        }
        let x0 = x.floor() as usize;
        let y0 = y.floor() as usize;
        let x1 = (x0 + 1).min(w - 1);
        let y1 = (y0 + 1).min(h - 1);
        let tx = x - x0 as f32;
        let ty = y - y0 as f32;
        let v00 = grid[y0 * w + x0];
        let v10 = grid[y0 * w + x1];
        let v01 = grid[y1 * w + x0];
        let v11 = grid[y1 * w + x1];
        (v00 * (1.0 - tx) + v10 * tx) * (1.0 - ty) + (v01 * (1.0 - tx) + v11 * tx) * ty
    };
    let to_px = |x: f32, y: f32| -> (f32, f32) {
        (x / s + w as f32 * 0.5 - 0.5, h as f32 * 0.5 - 0.5 - y / s)
    };
    let sdf2d = |x: f32, y: f32| -> f32 {
        let (fx, fy) = to_px(x, y);
        if fx < -0.5 || fx > (w - 1) as f32 + 0.5 || fy < -0.5 || fy > (h - 1) as f32 + 0.5 {
            let dx = if fx < -0.5 {
                -0.5 - fx
            } else if fx > (w - 1) as f32 + 0.5 {
                fx - ((w - 1) as f32 + 0.5)
            } else {
                0.0
            };
            let dy = if fy < -0.5 {
                -0.5 - fy
            } else if fy > (h - 1) as f32 + 0.5 {
                fy - ((h - 1) as f32 + 0.5)
            } else {
                0.0
            };
            return ((dx * dx + dy * dy).sqrt() + 0.5) * s;
        }
        sample(
            &sdf,
            fx.clamp(0.0, (w - 1) as f32),
            fy.clamp(0.0, (h - 1) as f32),
        ) * s
    };
    let half_thickness = |x: f32, y: f32| -> f32 {
        let (fx, fy) = to_px(x, y);
        if fx < 0.0 || fy < 0.0 || fx > (w - 1) as f32 || fy > (h - 1) as f32 {
            return 0.0;
        }
        let d = sample(&depth, fx, fy).clamp(0.0, 1.0);
        let ds = sample(&sdf, fx, fy);
        // ds is negative inside the silhouette; use the distance inside for the rounded rim.
        let rim = ((-ds).max(0.0) / rim_px).clamp(0.0, 1.0).sqrt();
        half_max * d.powf(0.7) * rim
    };
    let eval = move |p: Vec3| -> f32 {
        let d2 = sdf2d(p.x, p.y);
        let ht = half_thickness(p.x, p.y);
        d2.max(p.z.abs() - ht)
    };
    let lo = Vec3::new(
        -(w as f32) * s * 0.5 - 0.02,
        -(h as f32) * s * 0.5 - 0.02,
        -half_max - 0.02,
    );
    let hi = Vec3::new(
        w as f32 * s * 0.5 + 0.02,
        h as f32 * s * 0.5 + 0.02,
        half_max + 0.02,
    );
    let vol = build_volume_from_sdf(res, lo, hi, eval);
    let vol = apply_smooth(vol, smooth);
    let mut info = BlockoutInfo {
        method: "image".to_owned(),
        preset: "image".to_owned(),
        prompt: None,
        seed: 0,
        res: vol.res,
        smooth: smooth.min(4),
        mirrored: mirror_x,
        depth_scale,
        image_width: Some(w),
        image_height: Some(h),
        active_blocks: 0,
        solid_blocks: 0,
        bounds_min: None,
        bounds_max: None,
        bounds_size: [0.0; 3],
        memory_bytes: 0,
    };
    fill_info(&vol, &mut info);
    Ok((vol, info))
}
