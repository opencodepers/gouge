//! Viewport overlay geometry for v1.7.0: seam edge picks from a painted stroke, the cage
//! wireframe (low mesh pushed out along vertex normals by the cage envelope) and per-vertex
//! colours for the `select` view mode.

use crate::Mesh;
use glam::Vec3;
use gouge_core::volume::Volume;
use std::collections::HashSet;

fn point_segment_distance(p: Vec3, a: Vec3, b: Vec3) -> f32 {
    let ab = b - a;
    let len2 = ab.length_squared();
    let t = if len2 > 1e-20 {
        ((p - a).dot(ab) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p - (a + ab * t)).length()
}

/// Distance from a point to a polyline (0 when `points` is empty).
fn polyline_distance(p: Vec3, points: &[Vec3]) -> f32 {
    if points.is_empty() {
        return f32::INFINITY;
    }
    if points.len() == 1 {
        return (p - points[0]).length();
    }
    let mut best = f32::INFINITY;
    for w in points.windows(2) {
        best = best.min(point_segment_distance(p, w[0], w[1]));
    }
    best
}

/// Pick seam edges along a world-space stroke: every mesh edge whose two endpoints both lie
/// within `radius` world units of the polyline becomes a seam segment. Segments are returned
/// once per edge and ready for `SculptDoc::add_seams`. Deterministic in edge order.
pub fn seam_segments(mesh: &Mesh, points: &[Vec3], radius: f32) -> Vec<[[f32; 3]; 2]> {
    if points.is_empty() || !(radius.is_finite() && radius > 0.0) {
        return Vec::new();
    }
    let mut seen: HashSet<(u32, u32)> = HashSet::new();
    let mut out = Vec::new();
    let n = mesh.positions.len();
    for tri in mesh.indices.as_chunks::<3>().0 {
        let (a, b, c) = (tri[0], tri[1], tri[2]);
        for (x, y) in [(a, b), (b, c), (c, a)] {
            if x as usize >= n || y as usize >= n || x == y {
                continue;
            }
            let key = if x < y { (x, y) } else { (y, x) };
            if !seen.insert(key) {
                continue;
            }
            let (px, py) = (
                Vec3::from_array(mesh.positions[x as usize]),
                Vec3::from_array(mesh.positions[y as usize]),
            );
            if (py - px).length() < 1e-6 {
                continue;
            }
            if polyline_distance(px, points) <= radius && polyline_distance(py, points) <= radius {
                out.push([px.to_array(), py.to_array()]);
            }
        }
    }
    out
}

/// Cage wireframe lines: every triangle edge of `mesh` with both endpoints pushed outward
/// along their vertex normals by `envelope` world units. Used for the cage preview overlay
/// (the cage must match the low mesh and envelope of a cage bake).
pub fn cage_wire(mesh: &Mesh, envelope: f32) -> Vec<[[f32; 3]; 2]> {
    if !(envelope.is_finite() && envelope > 0.0) || mesh.positions.is_empty() {
        return Vec::new();
    }
    let normals: Vec<[f32; 3]> = if mesh.normals.len() == mesh.positions.len() {
        mesh.normals.clone()
    } else {
        Mesh::compute_normals(&mesh.positions, &mesh.indices)
    };
    let n = mesh.positions.len();
    let pushed: Vec<Vec3> = (0..n)
        .map(|i| {
            let p = Vec3::from_array(mesh.positions[i]);
            let nv = Vec3::from_array(normals[i]);
            let nn = nv.normalize_or_zero();
            p + nn * envelope
        })
        .collect();
    let mut seen: HashSet<(u32, u32)> = HashSet::new();
    let mut out = Vec::new();
    for tri in mesh.indices.as_chunks::<3>().0 {
        let (a, b, c) = (tri[0], tri[1], tri[2]);
        for (x, y) in [(a, b), (b, c), (c, a)] {
            if x as usize >= n || y as usize >= n || x == y {
                continue;
            }
            let key = if x < y { (x, y) } else { (y, x) };
            if seen.insert(key) {
                out.push([pushed[x as usize].to_array(), pushed[y as usize].to_array()]);
            }
        }
    }
    out
}

/// Per-vertex overlay colours for the `select` view mode: the unpainted paint base colour
/// blended toward selection blue by the soft lasso selection weight at each vertex (nearest
/// grid cell of `vol`).
pub fn selection_colors(vol: &Volume, mesh: &Mesh) -> Vec<[f32; 3]> {
    let base = [0.70f32, 0.65, 0.57];
    let blue = [0.24f32, 0.52, 0.95];
    let g = |w: [f32; 3]| -> Vec3 {
        let p = vol.world_to_grid(Vec3::from_array(w));
        Vec3::new(p.x.round(), p.y.round(), p.z.round())
    };
    mesh.positions
        .iter()
        .map(|w| {
            let p = g(*w);
            let sel = vol.selection_at([p.x as i32, p.y as i32, p.z as i32]) as f32 / 255.0;
            [
                base[0] * (1.0 - sel) + blue[0] * sel,
                base[1] * (1.0 - sel) + blue[1] * sel,
                base[2] * (1.0 - sel) + blue[2] * sel,
            ]
        })
        .collect()
}
