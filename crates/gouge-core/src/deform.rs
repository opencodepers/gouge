//! Non-destructive deformers on a subtool mesh: bend, twist, taper and squash.
//!
//! A deformer list belongs to a subtool and is stored in `.gouge` format v9. The list is
//! applied to mesh positions at extraction time (viewport, exports and renders), so the field
//! itself is never changed until the list is baked into the level. Every mapping has an exact
//! or iterative inverse, so baking resamples the field at the inverse-mapped points and the
//! baked surface matches the deformed mesh.
//!
//! Reference frame: the bounds of the subtool's active level volume (center and half extent).
//! All three axes are normalized by the half extent along the deformer axis, so the strength
//! is dimensionless and the mapping is deterministic.

use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Largest absolute strength a deformer accepts. Bend stays fold-free for |strength| <= 1.
pub const DEFORM_MAX_STRENGTH: f32 = 1.0;

/// Deformer kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DeformerKind {
    Bend,
    Twist,
    Taper,
    Squash,
}

impl DeformerKind {
    pub const ALL: [DeformerKind; 4] = [
        DeformerKind::Bend,
        DeformerKind::Twist,
        DeformerKind::Taper,
        DeformerKind::Squash,
    ];

    pub fn name(self) -> &'static str {
        match self {
            DeformerKind::Bend => "bend",
            DeformerKind::Twist => "twist",
            DeformerKind::Taper => "taper",
            DeformerKind::Squash => "squash",
        }
    }

    pub fn parse(s: &str) -> Option<DeformerKind> {
        DeformerKind::ALL
            .iter()
            .copied()
            .find(|k| k.name().eq_ignore_ascii_case(s.trim()))
    }
}

impl std::fmt::Display for DeformerKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// Main axis of a deformer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DeformAxis {
    X,
    Y,
    Z,
}

impl DeformAxis {
    pub const ALL: [DeformAxis; 3] = [DeformAxis::X, DeformAxis::Y, DeformAxis::Z];

    pub fn name(self) -> &'static str {
        match self {
            DeformAxis::X => "x",
            DeformAxis::Y => "y",
            DeformAxis::Z => "z",
        }
    }

    pub fn index(self) -> usize {
        match self {
            DeformAxis::X => 0,
            DeformAxis::Y => 1,
            DeformAxis::Z => 2,
        }
    }

    pub fn parse(s: &str) -> Option<DeformAxis> {
        DeformAxis::ALL
            .iter()
            .copied()
            .find(|a| a.name().eq_ignore_ascii_case(s.trim()))
    }
}

impl std::fmt::Display for DeformAxis {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// One non-destructive deformer. `strength` is in -1..=1; 0 is the identity.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Deformer {
    pub kind: DeformerKind,
    pub axis: DeformAxis,
    pub strength: f32,
}

impl Deformer {
    /// Check the ranges of the fields.
    pub fn validate(&self) -> Result<(), String> {
        if !(self.strength.is_finite()
            && (-DEFORM_MAX_STRENGTH..=DEFORM_MAX_STRENGTH).contains(&self.strength))
        {
            return Err(format!(
                "deformer strength must be between -{DEFORM_MAX_STRENGTH} and {DEFORM_MAX_STRENGTH}"
            ));
        }
        Ok(())
    }
}

/// Reference frame of a deformer list: center and half extent (world units) of the volume
/// bounds the deformation is defined around.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DeformFrame {
    pub center: Vec3,
    pub half: Vec3,
}

impl DeformFrame {
    pub fn from_bounds(lo: Vec3, hi: Vec3) -> Self {
        let half = ((hi - lo) * 0.5).max(Vec3::splat(1e-4));
        Self {
            center: (lo + hi) * 0.5,
            half,
        }
    }
}

fn rot2(x: f32, y: f32, ang: f32) -> (f32, f32) {
    let (s, c) = ang.sin_cos();
    (x * c - y * s, x * s + y * c)
}

/// Apply one deformer to a world point.
fn apply_one(p: Vec3, d: &Deformer, f: &DeformFrame) -> Vec3 {
    let a = d.axis.index();
    let b = (a + 1) % 3;
    let c = (a + 2) % 3;
    let k = d.strength;
    if k == 0.0 {
        return p;
    }
    let r = f.half[a].max(1e-4);
    let mut q = p;
    match d.kind {
        DeformerKind::Twist => {
            let t = (p[a] - f.center[a]) / r;
            let ang = k * std::f32::consts::FRAC_PI_2 * t;
            let (nb, nc) = rot2(p[b] - f.center[b], p[c] - f.center[c], ang);
            q[b] = f.center[b] + nb;
            q[c] = f.center[c] + nc;
        }
        DeformerKind::Taper => {
            let t = (p[a] - f.center[a]) / r;
            let scale = (1.0 + k * t).max(0.05);
            q[b] = f.center[b] + (p[b] - f.center[b]) * scale;
            q[c] = f.center[c] + (p[c] - f.center[c]) * scale;
        }
        DeformerKind::Squash => {
            let fa = (1.0 + k).max(0.05);
            let fp = 1.0 / fa.sqrt();
            q[a] = f.center[a] + (p[a] - f.center[a]) * fa;
            q[b] = f.center[b] + (p[b] - f.center[b]) * fp;
            q[c] = f.center[c] + (p[c] - f.center[c]) * fp;
        }
        DeformerKind::Bend => {
            let t = (p[a] - f.center[a]) / r;
            let u = (p[b] - f.center[b]) / r;
            let kk = k.abs();
            let u0 = if k < 0.0 { -u } else { u };
            let (t2, u2) = if kk < 1e-3 {
                let u2 = u0 + 0.5 * kk * t * t - 0.5 * kk * kk * u0 * t * t;
                let t2 = t - u0 * kk * t - kk * kk * t * t * t / 6.0;
                (t2, u2)
            } else {
                let rr = 1.0 / kk;
                let ang = kk * t;
                let (s, co) = ang.sin_cos();
                ((rr - u0) * s, rr - (rr - u0) * co)
            };
            let u2 = if k < 0.0 { -u2 } else { u2 };
            q[a] = f.center[a] + t2 * r;
            q[b] = f.center[b] + u2 * r;
        }
    }
    q
}

/// Inverse of one deformer: maps a deformed world point back to the undeformed point.
fn inverse_one(p: Vec3, d: &Deformer, f: &DeformFrame) -> Vec3 {
    let a = d.axis.index();
    let b = (a + 1) % 3;
    let c = (a + 2) % 3;
    let k = d.strength;
    if k == 0.0 {
        return p;
    }
    let r = f.half[a].max(1e-4);
    let mut q = p;
    match d.kind {
        DeformerKind::Twist => {
            let t = (p[a] - f.center[a]) / r;
            let ang = -k * std::f32::consts::FRAC_PI_2 * t;
            let (nb, nc) = rot2(p[b] - f.center[b], p[c] - f.center[c], ang);
            q[b] = f.center[b] + nb;
            q[c] = f.center[c] + nc;
        }
        DeformerKind::Taper => {
            let t = (p[a] - f.center[a]) / r;
            let scale = (1.0 + k * t).max(0.05);
            q[b] = f.center[b] + (p[b] - f.center[b]) / scale;
            q[c] = f.center[c] + (p[c] - f.center[c]) / scale;
        }
        DeformerKind::Squash => {
            let fa = (1.0 + k).max(0.05);
            let fp = 1.0 / fa.sqrt();
            q[a] = f.center[a] + (p[a] - f.center[a]) / fa;
            q[b] = f.center[b] + (p[b] - f.center[b]) / fp;
            q[c] = f.center[c] + (p[c] - f.center[c]) / fp;
        }
        DeformerKind::Bend => {
            let ta = (p[a] - f.center[a]) / r;
            let ub = (p[b] - f.center[b]) / r;
            let kk = k.abs();
            let u0 = if k < 0.0 { -ub } else { ub };
            let (t, u2) = if kk < 1e-3 {
                // Small-angle series: solve the coupled equations by fixed-point iteration.
                let (mut t, mut u) = (ta, u0);
                for _ in 0..8 {
                    let rt = (t - u * kk * t - kk * kk * t * t * t / 6.0) - ta;
                    let ru = (u + 0.5 * kk * t * t - 0.5 * kk * kk * u * t * t) - u0;
                    t -= rt;
                    u -= ru;
                }
                (t, u)
            } else {
                let rr = 1.0 / kk;
                let dx = ta;
                let dy = rr - u0;
                let rad = (dx * dx + dy * dy).sqrt();
                let ang = dx.atan2(dy);
                (ang * rr, rr - rad)
            };
            let u2 = if k < 0.0 { -u2 } else { u2 };
            q[a] = f.center[a] + t * r;
            q[b] = f.center[b] + u2 * r;
        }
    }
    q
}

/// Apply a deformer list to a world point, in list order.
pub fn deform_point(p: Vec3, deformers: &[Deformer], frame: &DeformFrame) -> Vec3 {
    let mut q = p;
    for d in deformers {
        q = apply_one(q, d, frame);
    }
    q
}

/// Map a deformed world point back through the deformer list (inverse order).
pub fn inverse_deform_point(p: Vec3, deformers: &[Deformer], frame: &DeformFrame) -> Vec3 {
    let mut q = p;
    for d in deformers.iter().rev() {
        q = inverse_one(q, d, frame);
    }
    q
}

/// True when the list has no effect (empty or every strength is zero).
pub fn deformers_are_identity(deformers: &[Deformer]) -> bool {
    deformers.iter().all(|d| d.strength == 0.0)
}
