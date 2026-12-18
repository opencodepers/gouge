//! Curvature- and guide-weighted quad-dominant retopology with edge-loop guidance.
//!
//! Pipeline (deterministic, single-threaded):
//! 1. Pick a working resolution from the target quad count and the active level's block count.
//! 2. Resample the active level's field to that resolution (trilinear, same origin).
//! 3. Extract the dual-contouring triangle mesh at the working resolution.
//! 4. Compute a per-vertex weight from surface curvature (and from proximity to guide curves):
//!    curved vertices and guide vertices get a smaller weight, so the QEM edge collapse spends
//!    its triangle budget on flat regions first and keeps detail and guide lines longer.
//! 5. Decimate with the weighted QEM collapse (boundary aware) to about `2 * target_quads`
//!    triangles.
//! 6. Edge-loop guidance (`loops`, on by default): compute a smooth per-vertex tangent
//!    direction field seeded by the guide polylines (their tangent projected onto the surface)
//!    and, away from guides, by the direction of largest normal change (curvature). Pair
//!    triangles into quads with `quad_faces_guided`, preferring shared diagonals whose quad
//!    edges line up with that field, so quad strips follow the field in long loops instead of
//!    forming in arbitrary patches. Trace the straight-through graph of the quads to report
//!    loop count, mean loop length and the share of quads on loops of at least four quads.
//!
//! Honest limits: this is still a triangle-pairing retopology on a decimated dual-contouring
//! mesh. Loops follow guides and curvature; it does not build a curvature-aligned quad layout
//! from scratch and loops can branch or stop at irregular vertices. The quad percentage with
//! plain pairing is reported next to the loop-guided one, and the surface distance of the
//! extracted mesh is reported next to the distance after retopology.

use super::{decimate_mesh_weighted, extract_mesh, quad_faces, quad_faces_guided, Mesh};
use glam::Vec3;
use gouge_core::remesh::resample_volume_opts;
use gouge_core::Volume;

/// Retopology settings.
#[derive(Clone, Debug)]
pub struct RetopoOptions {
    /// Target quad count. The final quad count is approximate (usually 80% to 100% of this).
    pub target_quads: usize,
    /// Guide polylines in world space. Vertices near a guide are kept longer by the collapse
    /// and the loop direction field takes the guide tangent near a guide.
    pub guides: Vec<Vec<[f32; 3]>>,
    /// Curvature weighting, 0.0 (uniform) to 1.0 (strong).
    pub curvature: f32,
    /// Edge-loop guidance for quad pairing (default true). When false the plain greedy
    /// pairing of `quad_faces` is used.
    pub loops: bool,
}

impl Default for RetopoOptions {
    fn default() -> Self {
        Self {
            target_quads: 0,
            guides: Vec::new(),
            curvature: 0.0,
            loops: true,
        }
    }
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
    /// Quad percentage of plain greedy pairing on the same decimated mesh, without loop
    /// guidance (equal to `quad_percent` when `loops` is false).
    pub quad_percent_baseline: f32,
    /// Vertices in the result mesh.
    pub vertices: usize,
    /// Resolution of the source (active) level, in voxels per world unit.
    pub source_res: f32,
    /// Working resolution used for extraction, in voxels per world unit.
    pub retopo_res: f32,
    /// Triangles after extraction and before the weighted collapse.
    pub extracted_triangles: usize,
    /// Mean distance from output vertices and face centres to the active level's SDF surface,
    /// in world units (1 unit = 100 mm), after retopology.
    pub mean_surface_distance: f32,
    /// Largest such distance, in world units, after retopology.
    pub max_surface_distance: f32,
    /// Mean distance of the extracted (pre-retopology) mesh to the active level's SDF surface,
    /// in world units, before retopology.
    pub mean_surface_distance_before: f32,
    /// Largest such distance before retopology, in world units.
    pub max_surface_distance_before: f32,
    /// Open boundary edges in the result (edges used by one face).
    pub boundary_edges: usize,
    /// Number of guide polylines that were used.
    pub guides: usize,
    /// Curvature weight used (0 to 1).
    pub curvature: f32,
    /// True when edge-loop guidance was on.
    pub edge_loops: bool,
    /// Traced quad loops: chains and cycles of at least two quads in the straight-through
    /// graph of the paired quads.
    pub loops: usize,
    /// Mean number of quads per traced loop.
    pub mean_loop_length: f32,
    /// Percentage of quads that lie on a traced loop of at least four quads.
    pub loop_quad_percent: f32,
}

/// Result of retopology: the triangle mesh, the paired faces chosen for it (quads and leftover
/// triangles, loop-guided when `loops` is on) and the face pairing stats.
pub struct RetopoResult {
    pub mesh: Mesh,
    pub faces: Vec<Vec<u32>>,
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

/// Smooth per-vertex tangent direction field for loop-guided quad pairing.
///
/// Seeds: the tangent of the nearest guide segment (projected onto the vertex tangent plane)
/// for vertices within two mean edges of a guide; otherwise the projected direction to the
/// neighbour with the largest normal change (curvature direction). Six smoothing passes
/// average neighbour directions (sign-aligned) and re-project them onto the tangent plane.
fn direction_field(mesh: &Mesh, opts: &RetopoOptions) -> Vec<Vec3> {
    let nverts = mesh.positions.len();
    let pos: Vec<Vec3> = mesh
        .positions
        .iter()
        .map(|p| Vec3::from_array(*p))
        .collect();
    let tris: Vec<[u32; 3]> = mesh.indices.as_chunks::<3>().0.to_vec();
    if nverts == 0 || tris.is_empty() {
        return vec![Vec3::ZERO; nverts];
    }
    let normals: Vec<Vec3> = if mesh.normals.len() == nverts {
        mesh.normals
            .iter()
            .map(|n| Vec3::from_array(*n).normalize_or_zero())
            .collect()
    } else {
        Mesh::compute_normals(&mesh.positions, &mesh.indices)
            .iter()
            .map(|n| Vec3::from_array(*n).normalize_or_zero())
            .collect()
    };
    let mut nbrs: Vec<Vec<u32>> = vec![Vec::new(); nverts];
    let mut mean_edge = 0.0f64;
    for t in &tris {
        for k in 0..3 {
            let a = t[k] as usize;
            let b = t[(k + 1) % 3] as usize;
            if !nbrs[a].contains(&(b as u32)) {
                nbrs[a].push(b as u32);
            }
            mean_edge += (pos[b] - pos[a]).length() as f64;
        }
    }
    mean_edge /= (tris.len() * 3).max(1) as f64;
    let mut dirs = vec![Vec3::ZERO; nverts];
    let mut seeded = vec![false; nverts];
    if !opts.guides.is_empty() {
        let guide_r2 = (2.0 * mean_edge as f32).powi(2);
        for v in 0..nverts {
            let p = pos[v];
            let n = normals[v];
            let mut best_d2 = guide_r2;
            let mut best_dir = Vec3::ZERO;
            for g in &opts.guides {
                for w in g.windows(2) {
                    let a = Vec3::from_array(w[0]);
                    let b = Vec3::from_array(w[1]);
                    let ab = b - a;
                    let len2 = ab.length_squared();
                    if len2 <= 1e-16 {
                        continue;
                    }
                    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
                    let q = a + ab * t;
                    let d2 = (p - q).length_squared();
                    if d2 <= best_d2 {
                        let dir = ab - n * ab.dot(n);
                        if dir.length_squared() > 1e-12 {
                            best_d2 = d2;
                            best_dir = dir.normalize();
                        }
                    }
                }
            }
            if best_dir != Vec3::ZERO {
                dirs[v] = best_dir;
                seeded[v] = true;
            }
        }
    }
    for v in 0..nverts {
        if seeded[v] {
            continue;
        }
        let n = normals[v];
        let mut best = 0.0f32;
        let mut best_dir = Vec3::ZERO;
        for &q in &nbrs[v] {
            let qu = q as usize;
            let change = 1.0 - n.dot(normals[qu]).clamp(-1.0, 1.0);
            let d = pos[qu] - pos[v];
            let dt = d - n * d.dot(n);
            if change > best && dt.length_squared() > 1e-12 {
                best = change;
                best_dir = dt.normalize();
            }
        }
        if best > 1e-6 {
            dirs[v] = best_dir;
        }
    }
    for _ in 0..6 {
        let prev = dirs.clone();
        for v in 0..nverts {
            let n = normals[v];
            let mut sum = prev[v] * 0.5;
            for &q in &nbrs[v] {
                let d = prev[q as usize];
                sum += if d.dot(prev[v]) < 0.0 { -d } else { d };
            }
            let mut proj = sum - n * sum.dot(n);
            if proj.length_squared() > 1e-12 {
                proj = proj.normalize();
                if proj.dot(prev[v]) < 0.0 && prev[v] != Vec3::ZERO {
                    proj = -proj;
                }
                dirs[v] = proj;
            }
        }
    }
    for v in 0..nverts {
        if dirs[v] == Vec3::ZERO {
            let n = normals[v];
            let helper = if n.x.abs() < 0.9 { Vec3::X } else { Vec3::Y };
            let t = helper - n * helper.dot(n);
            dirs[v] = t.normalize_or_zero();
        }
    }
    dirs
}

/// Trace the straight-through graph of the quad faces. A state is `(quad, entry edge)`: the
/// loop enters the quad at that edge and leaves through the opposite edge; the successor is
/// the neighbour across the exit edge, entered at its shared edge. Returns
/// `(loops, mean_loop_length, loop_quad_percent)`; chains and cycles shorter than two quads
/// are ignored, and each geometric loop appears twice (once per direction).
fn trace_quad_loops(faces: &[Vec<u32>]) -> (usize, f32, f32) {
    let quad_ids: Vec<usize> = faces
        .iter()
        .enumerate()
        .filter(|(_, f)| f.len() == 4)
        .map(|(i, _)| i)
        .collect();
    let nq = quad_ids.len();
    if nq == 0 {
        return (0, 0.0, 0.0);
    }
    let mut edge_map: std::collections::BTreeMap<(u32, u32), Vec<(usize, usize)>> =
        std::collections::BTreeMap::new();
    for (q, &fi) in quad_ids.iter().enumerate() {
        let f = &faces[fi];
        for i in 0..4 {
            let (a, b) = (f[i], f[(i + 1) % 4]);
            let key = if a < b { (a, b) } else { (b, a) };
            edge_map.entry(key).or_default().push((q, i));
        }
    }
    let total = nq * 4;
    let mut parent: Vec<usize> = (0..total).collect();
    fn find(parent: &mut [usize], mut x: usize) -> usize {
        while parent[x] != x {
            parent[x] = parent[parent[x]];
            x = parent[x];
        }
        x
    }
    for q in 0..nq {
        let f = &faces[quad_ids[q]];
        for i in 0..4 {
            let (a, b) = (f[(i + 2) % 4], f[(i + 3) % 4]);
            let key = if a < b { (a, b) } else { (b, a) };
            let Some(list) = edge_map.get(&key) else {
                continue;
            };
            if list.len() != 2 {
                continue;
            }
            let other = if list[0].0 == q {
                &list[1]
            } else if list[1].0 == q {
                &list[0]
            } else {
                continue;
            };
            let s = q * 4 + i;
            let t = other.0 * 4 + other.1;
            let (ra, rb) = (find(&mut parent, s), find(&mut parent, t));
            if ra != rb {
                parent[ra] = rb;
            }
        }
    }
    let mut size: Vec<usize> = vec![0; total];
    for s in 0..total {
        let r = find(&mut parent, s);
        size[r] += 1;
    }
    let mut comps = 0usize;
    let mut comp_states = 0usize;
    for (r, &sz) in size.iter().enumerate() {
        if sz >= 2 && find(&mut parent, r) == r {
            comps += 1;
            comp_states += sz;
        }
    }
    if comps == 0 {
        return (0, 0.0, 0.0);
    }
    let mut on_long = vec![false; nq];
    for s in 0..total {
        let r = find(&mut parent, s);
        if size[r] >= 4 {
            on_long[s / 4] = true;
        }
    }
    let long_quads = on_long.iter().filter(|&&b| b).count();
    let loops = comps / 2;
    let mean_len = comp_states as f32 / comps as f32;
    (loops, mean_len, long_quads as f32 * 100.0 / nq as f32)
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

/// Mean and max distance of mesh vertices and face centres to the SDF surface of `vol`,
/// in world units.
fn surface_distance(vol: &Volume, mesh: &Mesh) -> (f32, f32) {
    let mut sum = 0.0f64;
    let mut count = 0usize;
    let mut max_d = 0.0f32;
    let mut acc = |p: Vec3| {
        // `sample_world` is already the signed distance in world units (grid units / res).
        let d = vol.sample_world(p).abs();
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
    let mean = if count > 0 {
        (sum / count as f64) as f32
    } else {
        0.0
    };
    (mean, max_d)
}

/// Build a retopology mesh from the field `vol` (the active level of a subtool).
pub fn retopo_volume(vol: &Volume, opts: &RetopoOptions) -> Result<RetopoResult, String> {
    if opts.target_quads < 50 || opts.target_quads > 500_000 {
        return Err(format!(
            "target quads must be between 50 and 500000 (got {})",
            opts.target_quads
        ));
    }
    let retopo_res = working_res(vol, opts.target_quads);
    let resampled = resample_volume_opts(vol, retopo_res, vol.origin, false);
    let extracted = extract_mesh(&resampled);
    let extracted_triangles = extracted.triangle_count();
    if extracted_triangles == 0 {
        return Err("retopology: the active level has no surface to retopologize".to_owned());
    }
    let (mean_before, max_before) = surface_distance(vol, &extracted);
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
    let baseline = quad_faces(&mesh, 30.0);
    let baseline_quads = baseline.iter().filter(|f| f.len() == 4).count();
    let baseline_percent = if baseline.is_empty() {
        0.0
    } else {
        baseline_quads as f32 * 100.0 / baseline.len() as f32
    };
    let dirs = if opts.loops {
        Some(direction_field(&mesh, opts))
    } else {
        None
    };
    let faces = if opts.loops {
        quad_faces_guided(&mesh, 30.0, dirs.as_deref())
    } else {
        baseline
    };
    let quads = faces.iter().filter(|f| f.len() == 4).count();
    let triangles = faces.iter().filter(|f| f.len() == 3).count();
    let total_faces = faces.len();
    let quad_percent = if total_faces > 0 {
        quads as f32 * 100.0 / total_faces as f32
    } else {
        0.0
    };
    let (loops, mean_loop_length, loop_quad_percent) = if opts.loops {
        trace_quad_loops(&faces)
    } else {
        (0, 0.0, 0.0)
    };
    // Distance of every output vertex and face centre to the source level's SDF surface.
    let (mean_surface_distance, max_surface_distance) = surface_distance(vol, &mesh);
    let stats = RetopoStats {
        target_quads: opts.target_quads,
        quads,
        triangles,
        faces: total_faces,
        quad_percent,
        quad_percent_baseline: baseline_percent,
        vertices: mesh.positions.len(),
        source_res: vol.res,
        retopo_res,
        extracted_triangles,
        mean_surface_distance,
        max_surface_distance,
        mean_surface_distance_before: mean_before,
        max_surface_distance_before: max_before,
        boundary_edges: boundary_edges(&mesh),
        guides: opts.guides.len(),
        curvature: opts.curvature.clamp(0.0, 1.0),
        edge_loops: opts.loops,
        loops,
        mean_loop_length,
        loop_quad_percent,
    };
    Ok(RetopoResult { mesh, faces, stats })
}
