//! Editable cage mesh operations (v1.9.0).
//!
//! A cage mesh has one position per vertex of the low mesh (same vertex order and topology),
//! so the cage bake can interpolate a cage position with the same barycentric weights as the
//! low surface point. The automatic cage is the v1.8.0 offset shell: every low vertex pushed
//! along its smoothed normal by `envelope + margin`. The user can then push regions, smooth
//! (Laplacian), inflate or deflate it, or reset it back to the automatic shell.

use crate::Mesh;
use glam::Vec3;
use gouge_core::bake::{MAX_CAGE_MARGIN, MIN_CAGE_MARGIN};

fn vertex_normals(mesh: &Mesh) -> Vec<Vec3> {
    if mesh.normals.len() == mesh.positions.len() {
        return mesh
            .normals
            .iter()
            .map(|n| {
                let v = Vec3::from_array(*n);
                if v.length_squared() > 1e-20 {
                    v.normalize()
                } else {
                    Vec3::Y
                }
            })
            .collect();
    }
    Mesh::compute_normals(&mesh.positions, &mesh.indices)
        .into_iter()
        .map(|n| {
            let v = Vec3::from_array(n);
            if v.length_squared() > 1e-20 {
                v.normalize()
            } else {
                Vec3::Y
            }
        })
        .collect()
}

/// Effective margin of low vertex `v`: the painted value when present and finite, otherwise
/// the fallback, clamped to the supported range.
fn margin_of(v: usize, vertex_margin: Option<&[f32]>, fallback: f32) -> f32 {
    let m = vertex_margin
        .and_then(|m| m.get(v).copied())
        .filter(|m| !m.is_nan())
        .unwrap_or(fallback);
    if m.is_finite() {
        m.clamp(MIN_CAGE_MARGIN, MAX_CAGE_MARGIN)
    } else {
        0.0
    }
}

/// Automatic cage = v1.8.0 offset shell: `p + normal * (envelope + margin)` per low vertex.
/// Painted per-vertex margins are used when present; `fallback` applies to unpainted vertices.
pub fn auto_cage(
    low: &Mesh,
    envelope: f32,
    vertex_margin: Option<&[f32]>,
    fallback: f32,
) -> Vec<[f32; 3]> {
    let n = vertex_normals(low);
    low.positions
        .iter()
        .enumerate()
        .map(|(v, p)| {
            let m = margin_of(v, vertex_margin, fallback);
            let off = (envelope + m).max(0.0);
            (Vec3::from_array(*p) + n[v] * off).to_array()
        })
        .collect()
}

/// Move every cage vertex along the low vertex normal by `delta` (positive inflates, negative
/// deflates).
pub fn cage_inflate(cage: &[[f32; 3]], low: &Mesh, delta: f32) -> Vec<[f32; 3]> {
    let n = vertex_normals(low);
    cage.iter()
        .enumerate()
        .map(|(v, p)| {
            let nn = n.get(v).copied().unwrap_or(Vec3::Y);
            (Vec3::from_array(*p) + nn * delta).to_array()
        })
        .collect()
}

/// Laplacian smooth of the cage over the low mesh adjacency: `iterations` passes, each moving
/// every cage vertex toward the mean of its edge neighbours by `factor` (clamped 0..1).
pub fn cage_smooth(cage: &[[f32; 3]], low: &Mesh, iterations: u32, factor: f32) -> Vec<[f32; 3]> {
    let nv = cage.len().min(low.positions.len());
    if nv == 0 || iterations == 0 {
        return cage.to_vec();
    }
    let factor = if factor.is_finite() {
        factor.clamp(0.0, 1.0)
    } else {
        0.5
    };
    let mut adj: Vec<Vec<u32>> = vec![Vec::new(); nv];
    for tri in low.indices.as_chunks::<3>().0 {
        let a = tri[0] as usize;
        let b = tri[1] as usize;
        let c = tri[2] as usize;
        if a >= nv || b >= nv || c >= nv {
            continue;
        }
        for (x, y) in [(a, b), (b, c), (c, a)] {
            adj[x].push(y as u32);
            adj[y].push(x as u32);
        }
    }
    for list in adj.iter_mut() {
        list.sort_unstable();
        list.dedup();
    }
    let mut pts: Vec<Vec3> = cage.iter().map(|p| Vec3::from_array(*p)).collect();
    for _ in 0..iterations.min(64) {
        let prev = pts.clone();
        for v in 0..nv {
            if adj[v].is_empty() {
                continue;
            }
            let mut avg = Vec3::ZERO;
            for &w in &adj[v] {
                avg += prev[w as usize];
            }
            avg /= adj[v].len() as f32;
            pts[v] = prev[v] + (avg - prev[v]) * factor;
        }
    }
    pts.into_iter().map(|p| p.to_array()).collect()
}

/// Push the cage along the low vertex normal by `delta` in every vertex within `radius`
/// world units of any of `points`, with a quadratic falloff `(1 - d / radius)^2`. Returns the
/// number of vertices moved.
pub fn cage_push(
    cage: &[[f32; 3]],
    low: &Mesh,
    points: &[[f32; 3]],
    radius: f32,
    delta: f32,
) -> (Vec<[f32; 3]>, usize) {
    let mut out = cage.to_vec();
    let nv = out.len().min(low.positions.len());
    if nv == 0 || points.is_empty() || !(radius.is_finite() && radius > 0.0) || !delta.is_finite() {
        return (out, 0);
    }
    let n = vertex_normals(low);
    let r2 = radius * radius;
    let mut moved = 0usize;
    for v in 0..nv {
        let p = Vec3::from_array(low.positions[v]);
        let mut best = 0.0f32;
        for q in points {
            let d2 = (Vec3::from_array(*q) - p).length_squared();
            if d2 < r2 {
                let w = 1.0 - (d2 / r2).sqrt();
                best = best.max(w * w);
            }
        }
        if best > 0.0 {
            let nn = n.get(v).copied().unwrap_or(Vec3::Y);
            out[v] = (Vec3::from_array(out[v]) + nn * (delta * best)).to_array();
            moved += 1;
        }
    }
    (out, moved)
}

/// True when `cage` has exactly one finite position per low mesh vertex.
pub fn cage_valid(cage: &[[f32; 3]], low: &Mesh) -> bool {
    cage.len() == low.positions.len() && cage.iter().all(|p| p.iter().all(|c| c.is_finite()))
}
