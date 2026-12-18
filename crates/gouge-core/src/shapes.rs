//! Built-in starter shapes. Each shape is an analytic signed distance function in world units.

use crate::volume::Volume;
use crate::volume::{classify, li, BAND, BLOCK, BLOCK_POINTS};
use glam::Vec3;

/// Names of the built-in starter shapes.
pub const SHAPE_NAMES: [&str; 7] = [
    "sphere", "cube", "cylinder", "cone", "torus", "head", "blob",
];

#[inline]
fn smin(a: f32, b: f32, k: f32) -> f32 {
    let h = (0.5 + 0.5 * (b - a) / k).clamp(0.0, 1.0);
    b + (a - b) * h - k * h * (1.0 - h)
}

#[inline]
fn ellipsoid(p: Vec3, c: Vec3, r: Vec3) -> f32 {
    let q = (p - c) / r;
    (q.length() - 1.0) * r.min_element()
}

#[inline]
fn capsule(p: Vec3, a: Vec3, b: Vec3, r: f32) -> f32 {
    let pa = p - a;
    let ba = b - a;
    let h = (pa.dot(ba) / ba.dot(ba)).clamp(0.0, 1.0);
    (pa - ba * h).length() - r
}

fn sphere_sdf(p: Vec3) -> f32 {
    p.length() - 0.5
}

fn cube_sdf(p: Vec3) -> f32 {
    let q = p.abs();
    let d = q.max_element() - 0.42;
    // Small rounding so dual contouring has clean normals along the edges.
    d - 0.02
}

fn cylinder_sdf(p: Vec3) -> f32 {
    // Rounded cylinder: radius 0.36, half height 0.46, edge rounding 0.05.
    let r = 0.36;
    let h = 0.46;
    let q = Vec3::new((p.x * p.x + p.z * p.z).sqrt() - r, p.y.abs() - h, 0.0);
    q.x.max(q.y).min(0.0) + Vec3::new(q.x.max(0.0), q.y.max(0.0), 0.0).length() - 0.05
}

fn cone_sdf(p: Vec3) -> f32 {
    // Truncated cone: base radius 0.44 at y = -0.5, tip radius 0.06 at y = 0.5, rounded.
    let h = 1.0f32;
    let t = ((p.y + 0.5) / h).clamp(0.0, 1.0);
    let rr = 0.44 + (0.06 - 0.44) * t - 0.04;
    let radial = (p.x * p.x + p.z * p.z).sqrt() - rr;
    let dy = p.y.abs() - 0.5;
    radial.max(dy).min(0.0) + Vec3::new(radial.max(0.0), dy.max(0.0), 0.0).length() - 0.04
}

fn torus_sdf(p: Vec3) -> f32 {
    // Torus around the Y axis: major radius 0.34, tube radius 0.16.
    let q = Vec3::new((p.x * p.x + p.z * p.z).sqrt() - 0.34, p.y, 0.0);
    q.length() - 0.16
}

fn blob_sdf(p: Vec3) -> f32 {
    let a = ellipsoid(p, Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.46, 0.40, 0.42));
    let b = ellipsoid(p, Vec3::new(0.20, 0.22, 0.04), Vec3::new(0.32, 0.30, 0.30));
    let c = ellipsoid(
        p,
        Vec3::new(-0.24, 0.08, -0.08),
        Vec3::new(0.32, 0.28, 0.30),
    );
    let d = ellipsoid(p, Vec3::new(0.04, -0.26, 0.12), Vec3::new(0.30, 0.26, 0.32));
    smin(smin(smin(a, b, 0.16), c, 0.16), d, 0.16)
}

fn head_sdf(p: Vec3) -> f32 {
    // Stylised clay head: cranium, face, jaw, brow, nose, ears and neck.
    let skull = ellipsoid(p, Vec3::new(0.0, 0.14, -0.02), Vec3::new(0.44, 0.48, 0.46));
    let face = ellipsoid(p, Vec3::new(0.0, -0.14, 0.05), Vec3::new(0.36, 0.42, 0.40));
    let jaw = ellipsoid(p, Vec3::new(0.0, -0.36, 0.09), Vec3::new(0.27, 0.23, 0.30));
    let chin = ellipsoid(p, Vec3::new(0.0, -0.50, 0.14), Vec3::new(0.16, 0.13, 0.16));
    let neck = capsule(
        p,
        Vec3::new(0.0, -0.46, -0.06),
        Vec3::new(0.0, -0.82, -0.08),
        0.19,
    );
    let base = smin(
        smin(smin(smin(skull, face, 0.10), jaw, 0.10), chin, 0.08),
        neck,
        0.09,
    );
    let brow_l = ellipsoid(p, Vec3::new(0.17, 0.07, 0.36), Vec3::new(0.15, 0.055, 0.09));
    let brow_r = ellipsoid(
        p,
        Vec3::new(-0.17, 0.07, 0.36),
        Vec3::new(0.15, 0.055, 0.09),
    );
    let cheek_l = ellipsoid(p, Vec3::new(0.19, -0.14, 0.33), Vec3::new(0.13, 0.11, 0.10));
    let cheek_r = ellipsoid(
        p,
        Vec3::new(-0.19, -0.14, 0.33),
        Vec3::new(0.13, 0.11, 0.10),
    );
    let nose = capsule(
        p,
        Vec3::new(0.0, 0.02, 0.42),
        Vec3::new(0.0, -0.17, 0.50),
        0.065,
    );
    let nose_tip = ellipsoid(
        p,
        Vec3::new(0.0, -0.17, 0.50),
        Vec3::new(0.075, 0.06, 0.075),
    );
    let lips = ellipsoid(p, Vec3::new(0.0, -0.31, 0.37), Vec3::new(0.13, 0.055, 0.07));
    let ear_l = ellipsoid(
        p,
        Vec3::new(0.43, -0.03, -0.02),
        Vec3::new(0.055, 0.15, 0.09),
    );
    let ear_r = ellipsoid(
        p,
        Vec3::new(-0.43, -0.03, -0.02),
        Vec3::new(0.055, 0.15, 0.09),
    );
    let mut d = smin(base, brow_l, 0.05);
    d = smin(d, brow_r, 0.05);
    d = smin(d, cheek_l, 0.07);
    d = smin(d, cheek_r, 0.07);
    d = smin(d, nose, 0.04);
    d = smin(d, nose_tip, 0.03);
    d = smin(d, lips, 0.04);
    d = smin(d, ear_l, 0.035);
    d = smin(d, ear_r, 0.035);
    d
}

/// Evaluate a starter shape at a world position (returns `None` for an unknown name).
pub fn shape_sdf(name: &str, p: Vec3) -> Option<f32> {
    match name {
        "sphere" => Some(sphere_sdf(p)),
        "cube" => Some(cube_sdf(p)),
        "cylinder" => Some(cylinder_sdf(p)),
        "cone" => Some(cone_sdf(p)),
        "torus" => Some(torus_sdf(p)),
        "head" => Some(head_sdf(p)),
        "blob" => Some(blob_sdf(p)),
        _ => None,
    }
}

fn shape_bounds(name: &str) -> (Vec3, Vec3) {
    match name {
        "sphere" => (Vec3::splat(-0.55), Vec3::splat(0.55)),
        "cube" => (Vec3::splat(-0.46), Vec3::splat(0.46)),
        "cylinder" => (Vec3::new(-0.45, -0.55, -0.45), Vec3::new(0.45, 0.55, 0.45)),
        "cone" => (Vec3::new(-0.5, -0.55, -0.5), Vec3::new(0.5, 0.55, 0.5)),
        "torus" => (Vec3::new(-0.54, -0.2, -0.54), Vec3::new(0.54, 0.2, 0.54)),
        "head" => (Vec3::new(-0.55, -1.06, -0.56), Vec3::new(0.55, 0.68, 0.62)),
        _ => (Vec3::splat(-0.62), Vec3::splat(0.62)),
    }
}

/// Build a sparse volume for a starter shape at `res` voxels per world unit.
/// The world origin is the grid origin, so the X = 0 mirror plane is exact.
pub fn build_shape(name: &str, res: f32) -> Result<Volume, String> {
    let res = res.clamp(8.0, 8192.0);
    if !SHAPE_NAMES.contains(&name) {
        return Err(format!(
            "unknown shape '{name}' (expected one of: {})",
            SHAPE_NAMES.join(", ")
        ));
    }
    let (lo, hi) = shape_bounds(name);
    let mut vol = Volume::new(res, Vec3::ZERO);
    let margin = 3.0f32;
    let bx0 = ((lo.x * res - margin) / BLOCK as f32).floor() as i32;
    let by0 = ((lo.y * res - margin) / BLOCK as f32).floor() as i32;
    let bz0 = ((lo.z * res - margin) / BLOCK as f32).floor() as i32;
    let bx1 = ((hi.x * res + margin) / BLOCK as f32).floor() as i32;
    let by1 = ((hi.y * res + margin) / BLOCK as f32).floor() as i32;
    let bz1 = ((hi.z * res + margin) / BLOCK as f32).floor() as i32;
    // Half diagonal of a block in voxels, times 1.6 for non-exact SDFs, plus the band.
    let bound = 1.6 * 4.0 * 3.0f32.sqrt() + BAND;
    for bx in bx0..=bx1 {
        for by in by0..=by1 {
            for bz in bz0..=bz1 {
                let b = [bx, by, bz];
                let c = Vec3::new(
                    (bx * BLOCK + 4) as f32,
                    (by * BLOCK + 4) as f32,
                    (bz * BLOCK + 4) as f32,
                ) / res;
                let fc = shape_sdf(name, c).unwrap() * res;
                if fc > bound {
                    continue;
                }
                if fc < -bound {
                    vol.mark_solid(b);
                    continue;
                }
                let mut arr = [0.0f32; BLOCK_POINTS];
                for lx in 0..9 {
                    for ly in 0..9 {
                        for lz in 0..9 {
                            let p = Vec3::new(
                                (bx * BLOCK + lx) as f32,
                                (by * BLOCK + ly) as f32,
                                (bz * BLOCK + lz) as f32,
                            ) / res;
                            let v = shape_sdf(name, p).unwrap() * res;
                            arr[li(lx, ly, lz)] = v.clamp(-BAND, BAND);
                        }
                    }
                }
                if let crate::volume::Block::Active(data) = classify(&arr) {
                    vol.insert_active_block(b, data);
                } else if let crate::volume::Block::Solid = classify(&arr) {
                    vol.mark_solid(b);
                }
            }
        }
    }
    Ok(vol)
}
