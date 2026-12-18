//! Curvature- and guide-weighted quad-dominant retopology.
//!
//! Pipeline (deterministic, single-threaded):
//! 1. Pick a working resolution from the target quad count and the active level's block count.
//! 2. Resample the active level's field to that resolution (trilinear, same origin).
//! 3. Extract the dual-contouring triangle mesh at the working resolution.
//! 4. Compute a per-vertex weight from surface curvature (and from proximity to guide curves):
//!    curved vertices and guide vertices get a smaller weight, so the QEM edge collapse spends
//!    its triangle budget on flat regions first and keeps detail and guide lines longer.
//! 5. Decimate with the weighted QEM collapse (boundary aware) to about `2 * target_quads`
//!    triangles, then pair coplanar triangles into quads with `quad_faces`.
//!
//! This is a quad-dominant mesh driven by curvature and guides. It does not build explicit
//! edge loops or a curvature-aligned quad layout: edges come from the dual-contouring grid and
//! from the collapse, so edge flow follows curvature statistically (more edges where curvature
//! is high) and bends toward guide curves, not along designed loops.

use super::{decimate_mesh_weighted, extract_mesh, quad_faces, Mesh};
use glam::Vec3;
use gouge_core::remesh::resample_volume_opts;
use gouge_core::Volume;

/// Retopology settings.
#[derive(Clone, Debug, Default)]
pub struct RetopoOptions {
    /// Target quad count. The final quad count is approximate (usually 80% to 100% of this).
    pub target_quads: usize,
    /// Guide polylines in world space. Vertices near a guide are kept longer by the collapse.
    pub guides: Vec<Vec<[f32; 3]>>,
    /// Curvature weighting, 0.0 (uniform) to 1.0 (strong). Default 0.5.
    pub curvature: f32,
}

/// Measured result of one retopology run.
#[derive(Clone, Debug)]
pub struct RetopoStats {
    pub target_quads: usize,
    /// 4-sided faces in the result.
    pub quads: usize,
    /// 3-sided faces in the result (the unpaired remainder).
    pub triangles: usize,
    /// All faces: quads + triangles.
    pub faces: usize,
    /// `quads / faces` as a percentage.
    pub quad_percent: f32,
    /// Vertices in the result mesh.
    pub vertices: usize,
    /// Resolution of the source (active) level, in voxels per world unit.
    pub source_res: f32,
    /// Working resolution used for extraction, in voxels per world unit.
    pub retopo_res: f32,
    /// Triangles after extraction and before the weighted collapse.
    pub extracted_triangles: usize,
    /// Mean distance from output vertices and face centres to the active level's SDF surface,
    /// in world units (1 unit = 100 mm).
    pub mean_surface_distance: f32,
    /// Largest such distance, in world units.
    pub max_surface_distance: f32,
    /// Open boundary edges in the result (edges used by one face).
    pub boundary_edges: usize,
    /// Number of guide polylines that were used.
    pub guides: usize,
    /// Curvature weight used (0 to 1).
    pub curvature: f32,
}

/// Result of retopology: the triangle mesh plus face pairing stats.
pub struct RetopoResult {
    pub mesh: Mesh,
    pub stats: RetopoStats,
}

/// Estimate the working resolution for a target quad count. A dual-contouring band has about
/// 40 quads per active block on sculpt shapes, and the active block count scales with the
/// square of the resolution.
fn working_res(vol: &Volume, target_quads: usize) -> f32 {
    let blocks = vol.block_count().max(1) as f32;
    let ratio = target_quads as f32 / (40.0 * blocks);
    let est = vol.res * ratio.sqrt();
    est.clamp(8.0, vol.res.max(8.0))
}

/// Mean squared distance from a point to a polyline guide. Used only for weighting.
fn dist2_to_polylines(p: Vec3, guides: &[Vec<[f32; 3]>]) -> f32 {
    let mut best = f32::INFINITY;
    for g in guides {
        for w in g.windows(2) {
            let a = Vec3::from_array(w[0]);
            let b = Vec3::from_array(w[1]);
            let ab = b - a;
            let len2 = ab.length_squared();
            let t = if len2 > 1e-16 {
                ((p - a).dot(ab) / len2).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let q = a + ab * t;
            best = best.min((p - q).length_squared());
        }
    }
    best
}

/// Per-vertex collapse weight: 1.0 normally, smaller for curved or guide-adjacent vertices.
fn vertex_weights(mesh: &Mesh, opts: &RetopoOptions) -> Vec<f32> {
    let nverts = mesh.positions.len();
    let pos: Vec<Vec3> = mesh
        .positions
        .iter()
        .map(|p| Vec3::from_array(*p))
        .collect();
    let tris: Vec<[u32; 3]> = mesh.indices.as_chunks::<3>().0.to_vec();
    let normals: Vec<Vec3> = tris
        .iter()
        .map(|t| {
            (pos[t[1] as usize] - pos[t[0] as usize])
                .cross(pos[t[2] as usize] - pos[t[0] as usize])
                .normalize_or_zero()
        })
        .collect();
    let mut faces_of: Vec<Vec<usize>> = vec![Vec::new(); nverts];
    let mut mean_edge = 0.0f64;
    for (fi, t) in tris.iter().enumerate() {
        for k in 0..3 {
            faces_of[t[k] as usize].push(fi);
            mean_edge += (pos[t[(k + 1) % 3] as usize] - pos[t[k] as usize]).length() as f64;
        }
    }
    mean_edge /= (tris.len() * 3).max(1) as f64;
    let mut raw = vec![0.0f32; nverts];
    for v in 0..nverts {
        let fs = &faces_of[v];
        if fs.len() < 2 {
            continue;
        }
        let mut sum = 0.0f32;
        let mut pairs = 0usize;
        for i in 0..fs.len() {
            for j in (i + 1)..fs.len() {
                let d = normals[fs[i]].dot(normals[fs[j]]).clamp(-1.0, 1.0);
                sum += 1.0 - d;
                pairs += 1;
            }
        }
        raw[v] = if pairs > 0 { sum / pairs as f32 } else { 0.0 };
    }
    let max_raw = raw.iter().copied().fold(0.0f32, f32::max);
    let curv = opts.curvature.clamp(0.0, 1.0);
    let guide_radius2 = (2.0 * mean_edge as f32).powi(2);
    let mut out = vec![1.0f32; nverts];
    for v in 0..nverts {
        let c = if max_raw > 1e-9 {
            raw[v] / max_raw
        } else {
            0.0
        };
        let mut w = 1.0 / (1.0 + 6.0 * curv * c);
        if !opts.guides.is_empty() && dist2_to_polylines(pos[v], &opts.guides) <= guide_radius2 {
            w *= 0.05;
        }
        out[v] = w;
    }
    out
}

fn boundary_edges(mesh: &Mesh) -> usize {
    let mut edges: std::collections::BTreeMap<(u32, u32), u32> = std::collections::BTreeMap::new();
    for t in mesh.indices.as_chunks::<3>().0 {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            let key = if a < b { (a, b) } else { (b, a) };
            *edges.entry(key).or_insert(0) += 1;
        }
    }
    edges.values().filter(|&&n| n == 1).count()
}

/// Build a retopology mesh from the field `vol` (the active level of a subtool).
pub fn retopo_volume(vol: &Volume, opts: &RetopoOptions) -> Result<RetopoResult, String> {
    if opts.target_quads < 50 || opts.target_quads > 500_000 {
        return Err(format!(
            "target quads must be between 50 and 500000 (got {})",
            opts.target_quads
        ));
    }
    if opts.target_quads > 2_000_000 {
        return Err("target quads is too large".to_owned());
    }
    let retopo_res = working_res(vol, opts.target_quads);
    let resampled = resample_volume_opts(vol, retopo_res, vol.origin, false);
    let extracted = extract_mesh(&resampled);
    let extracted_triangles = extracted.triangle_count();
    if extracted_triangles == 0 {
        return Err("retopology: the active level has no surface to retopologize".to_owned());
    }
    let target_tris = (opts.target_quads * 2).max(8);
    let mesh = if extracted_triangles > target_tris {
        let weights = vertex_weights(&extracted, opts);
        let ratio = target_tris as f32 / extracted_triangles as f32;
        decimate_mesh_weighted(&extracted, ratio, &weights).0
    } else {
        extracted
    };
    let mut mesh = mesh;
    // Polypaint is carried across: every output vertex samples the source level's colour.
    if vol.color_block_count() > 0 {
        mesh.colors = Some(
            mesh.positions
                .iter()
                .map(|p| {
                    let c = vol.color_at_world(glam::Vec3::from_array(*p));
                    if (c[0] | c[1] | c[2]) == 0 {
                        gouge_core::PAINT_BASE
                    } else {
                        [
                            c[0] as f32 / 255.0,
                            c[1] as f32 / 255.0,
                            c[2] as f32 / 255.0,
                        ]
                    }
                })
                .collect(),
        );
    }
    let faces = quad_faces(&mesh, 30.0);
    let quads = faces.iter().filter(|f| f.len() == 4).count();
    let triangles = faces.iter().filter(|f| f.len() == 3).count();
    let total_faces = faces.len();
    let quad_percent = if total_faces > 0 {
        quads as f32 * 100.0 / total_faces as f32
    } else {
        0.0
    };
    // Distance of every output vertex and face centre to the source level's SDF surface.
    let mut sum = 0.0f64;
    let mut count = 0usize;
    let mut max_d = 0.0f32;
    let mut acc = |p: Vec3| {
        let d = vol.sample_world(p).abs() / vol.res;
        sum += d as f64;
        count += 1;
        max_d = max_d.max(d);
    };
    for p in &mesh.positions {
        acc(Vec3::from_array(*p));
    }
    for t in mesh.indices.as_chunks::<3>().0 {
        let a = Vec3::from_array(mesh.positions[t[0] as usize]);
        let b = Vec3::from_array(mesh.positions[t[1] as usize]);
        let c = Vec3::from_array(mesh.positions[t[2] as usize]);
        acc((a + b + c) / 3.0);
    }
    let mean_surface_distance = if count > 0 {
        (sum / count as f64) as f32
    } else {
        0.0
    };
    let stats = RetopoStats {
        target_quads: opts.target_quads,
        quads,
        triangles,
        faces: total_faces,
        quad_percent,
        vertices: mesh.positions.len(),
        source_res: vol.res,
        retopo_res,
        extracted_triangles,
        mean_surface_distance,
        max_surface_distance: max_d,
        boundary_edges: boundary_edges(&mesh),
        guides: opts.guides.len(),
        curvature: opts.curvature.clamp(0.0, 1.0),
    };
    Ok(RetopoResult { mesh, stats })
}
