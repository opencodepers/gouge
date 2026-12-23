//! Lasso and soft selection types: a selection is a sparse per-cell weight grid on the active
//! level (`Volume::selection`), separate from the protection mask so either can be copied to
//! the other. A lasso is a closed world-space path; it is projected onto the plane fitted to
//! the path (Newell normal) and every surface-band cell whose projected position falls inside
//! the polygon is selected, with an optional feather ramp from the polygon edge inward.

use glam::Vec3;
use serde::{Deserialize, Serialize};

/// How a lasso stroke combines with the current selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SelectMode {
    /// Replace the selection with the lasso region.
    Replace,
    /// Add the lasso region to the selection.
    Add,
    /// Remove the lasso region from the selection.
    Subtract,
}

impl SelectMode {
    pub const ALL: [SelectMode; 3] = [SelectMode::Replace, SelectMode::Add, SelectMode::Subtract];

    pub fn name(self) -> &'static str {
        match self {
            SelectMode::Replace => "replace",
            SelectMode::Add => "add",
            SelectMode::Subtract => "subtract",
        }
    }

    pub fn parse(s: &str) -> Option<SelectMode> {
        SelectMode::ALL
            .iter()
            .copied()
            .find(|m| m.name().eq_ignore_ascii_case(s.trim()))
    }
}

impl std::fmt::Display for SelectMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// Result of one lasso selection operation.
#[derive(Clone, Debug, Serialize)]
pub struct SelectStats {
    pub mode: String,
    /// Surface-band cells inside the lasso polygon.
    pub inside_cells: usize,
    /// Selection cells whose value changed.
    pub cells: usize,
    /// Selection blocks that changed.
    pub blocks_changed: usize,
    /// Selected cells on the active level after the operation (weight > 0).
    pub selected_cells: usize,
    pub selection_blocks: usize,
}

/// Summary of the selection on the active level.
#[derive(Clone, Debug, Serialize)]
pub struct SelectionInfo {
    /// Cells with a weight above zero.
    pub selected_cells: usize,
    /// Cells with the full weight 255.
    pub full_cells: usize,
    /// Cells in the surface band, selected or not.
    pub band_cells: usize,
    pub selection_blocks: usize,
}

/// Summary of the painted seams on the active subtool.
#[derive(Clone, Debug, Serialize)]
pub struct SeamInfo {
    pub segments: usize,
    pub total_length: f32,
}

/// A lasso polygon projected onto its fitted plane.
pub(crate) struct Lasso {
    origin: Vec3,
    u: Vec3,
    v: Vec3,
    poly: Vec<(f32, f32)>,
    bbox: (f32, f32, f32, f32),
}

/// Fit a plane to a world-space path (centroid + Newell normal). Needs at least three points
/// and a non-degenerate turn.
pub(crate) fn fit_path_plane(points: &[Vec3]) -> Result<(Vec3, Vec3), String> {
    if points.len() < 3 {
        return Err("lasso needs at least three points".to_owned());
    }
    let mut c = Vec3::ZERO;
    for p in points {
        c += *p;
    }
    c /= points.len() as f32;
    let mut n = Vec3::ZERO;
    for i in 0..points.len() {
        let a = points[i] - c;
        let b = points[(i + 1) % points.len()] - c;
        n += a.cross(b);
    }
    if n.length_squared() < 1e-12 {
        return Err("lasso points are collinear: draw a closed loop around the region".to_owned());
    }
    Ok((c, n.normalize()))
}

impl Lasso {
    pub(crate) fn new(points: &[Vec3]) -> Result<Self, String> {
        let (origin, n) = fit_path_plane(points)?;
        let helper = if n.x.abs() < 0.9 { Vec3::X } else { Vec3::Y };
        let u = n.cross(helper).normalize_or_zero();
        let v = n.cross(u);
        let poly: Vec<(f32, f32)> = points
            .iter()
            .map(|p| {
                let d = *p - origin;
                (d.dot(u), d.dot(v))
            })
            .collect();
        let mut bbox = (
            f32::INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
        );
        for &(x, y) in &poly {
            bbox.0 = bbox.0.min(x);
            bbox.1 = bbox.1.min(y);
            bbox.2 = bbox.2.max(x);
            bbox.3 = bbox.3.max(y);
        }
        Ok(Self {
            origin,
            u,
            v,
            poly,
            bbox,
        })
    }

    /// Soft weight in `0..=1` when `p` projects inside the lasso, `None` outside. `feather`
    /// is the ramp width in world units from the polygon edge inward (0 = hard edge).
    pub(crate) fn weight(&self, p: Vec3, feather: f32) -> Option<f32> {
        let d = p - self.origin;
        let (x, y) = (d.dot(self.u), d.dot(self.v));
        if x < self.bbox.0 || x > self.bbox.2 || y < self.bbox.1 || y > self.bbox.3 {
            return None;
        }
        let mut inside = false;
        let n = self.poly.len();
        let mut edge_dist = f32::INFINITY;
        for i in 0..n {
            let (ax, ay) = self.poly[i];
            let (bx, by) = self.poly[(i + 1) % n];
            // Even-odd crossing test.
            if (ay > y) != (by > y) {
                let t = (y - ay) / (by - ay);
                if x < ax + t * (bx - ax) {
                    inside = !inside;
                }
            }
            edge_dist = edge_dist.min(seg_dist_2d(x, y, ax, ay, bx, by));
        }
        if !inside {
            return None;
        }
        if feather <= 1e-6 {
            Some(1.0)
        } else {
            Some((edge_dist / feather).clamp(0.0, 1.0))
        }
    }
}

fn seg_dist_2d(x: f32, y: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let (dx, dy) = (bx - ax, by - ay);
    let len2 = dx * dx + dy * dy;
    let t = if len2 > 1e-20 {
        (((x - ax) * dx + (y - ay) * dy) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (px, py) = (ax + dx * t - x, ay + dy * t - y);
    (px * px + py * py).sqrt()
}
