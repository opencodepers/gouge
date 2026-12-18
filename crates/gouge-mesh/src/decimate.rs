//! Quadric-error-metric mesh decimation.
//!
//! Greedy edge collapse with a per-vertex quadric (Garland and Heckbert): each vertex stores the
//! sum of the plane error functions of its adjacent faces. An edge collapse moves the merged
//! vertex to the point that minimises the combined quadric (or to the best of the edge
//! endpoints and midpoint when the system is ill-conditioned), removes the two triangles that
//! shared the edge and rejects any collapse that would flip or flatten another triangle.
//!
//! Boundary and seam awareness: vertices on open boundary edges get extra plane quadrics
//! perpendicular to the face along each boundary edge, and interior edges that touch a
//! boundary vertex are never collapsed. Boundary edges may collapse along themselves, which
//! keeps the boundary loop on its original polyline and never increases the boundary edge count.
//!
//! Determinism: the ready list is a binary heap ordered by `(cost bits, lower vertex, higher
//! vertex)` and every round recomputes the cost before a collapse, so stale entries are
//! discarded or refreshed. No hash-map iteration order reaches the result.

use super::mesh::Mesh;
use glam::Vec3;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

/// Result of a decimation pass.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DecimateStats {
    pub before_triangles: usize,
    pub after_triangles: usize,
}

/// Weight of the boundary constraint planes. Large enough that the boundary wins over the
/// surface quadrics, small enough to leave the interior free.
const BOUNDARY_WEIGHT: f64 = 100.0;

#[derive(Clone, Copy, Default)]
struct Quadric {
    // Symmetric 3x3 A: a00, a01, a02, a11, a12, a22; vector b; scalar c.
    a00: f64,
    a01: f64,
    a02: f64,
    a11: f64,
    a12: f64,
    a22: f64,
    b0: f64,
    b1: f64,
    b2: f64,
    c: f64,
}

impl Quadric {
    fn add_plane(&mut self, n: Vec3, d: f64, w: f64) {
        let (x, y, z) = (n.x as f64, n.y as f64, n.z as f64);
        self.a00 += w * x * x;
        self.a01 += w * x * y;
        self.a02 += w * x * z;
        self.a11 += w * y * y;
        self.a12 += w * y * z;
        self.a22 += w * z * z;
        self.b0 += w * d * x;
        self.b1 += w * d * y;
        self.b2 += w * d * z;
        self.c += w * d * d;
    }

    fn add(&mut self, o: &Quadric) {
        self.a00 += o.a00;
        self.a01 += o.a01;
        self.a02 += o.a02;
        self.a11 += o.a11;
        self.a12 += o.a12;
        self.a22 += o.a22;
        self.b0 += o.b0;
        self.b1 += o.b1;
        self.b2 += o.b2;
        self.c += o.c;
    }

    fn eval(&self, p: Vec3) -> f64 {
        let (x, y, z) = (p.x as f64, p.y as f64, p.z as f64);
        self.a00 * x * x
            + 2.0 * self.a01 * x * y
            + 2.0 * self.a02 * x * z
            + self.a11 * y * y
            + 2.0 * self.a12 * y * z
            + self.a22 * z * z
            + 2.0 * (self.b0 * x + self.b1 * y + self.b2 * z)
            + self.c
    }

    /// Solve A x = -b. Returns `None` when A is (near) singular.
    fn solve(&self) -> Option<Vec3> {
        let m = [
            [self.a00, self.a01, self.a02],
            [self.a01, self.a11, self.a12],
            [self.a02, self.a12, self.a22],
        ];
        let rhs = [-self.b0, -self.b1, -self.b2];
        let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
            - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
            + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
        let trace = m[0][0] + m[1][1] + m[2][2];
        if !det.is_finite() || det.abs() <= 1e-9 * trace.abs().powi(3).max(1e-30) {
            return None;
        }
        let inv_det = 1.0 / det;
        let c00 = (m[1][1] * m[2][2] - m[1][2] * m[2][1]) * inv_det;
        let c01 = (m[0][2] * m[2][1] - m[0][1] * m[2][2]) * inv_det;
        let c02 = (m[0][1] * m[1][2] - m[0][2] * m[1][1]) * inv_det;
        let c10 = (m[1][2] * m[2][0] - m[1][0] * m[2][2]) * inv_det;
        let c11 = (m[0][0] * m[2][2] - m[0][2] * m[2][0]) * inv_det;
        let c12 = (m[0][2] * m[1][0] - m[0][0] * m[1][2]) * inv_det;
        let c20 = (m[1][0] * m[2][1] - m[1][1] * m[2][0]) * inv_det;
        let c21 = (m[0][1] * m[2][0] - m[0][0] * m[2][1]) * inv_det;
        let c22 = (m[0][0] * m[1][1] - m[0][1] * m[1][0]) * inv_det;
        let x = c00 * rhs[0] + c01 * rhs[1] + c02 * rhs[2];
        let y = c10 * rhs[0] + c11 * rhs[1] + c12 * rhs[2];
        let z = c20 * rhs[0] + c21 * rhs[1] + c22 * rhs[2];
        if x.is_finite() && y.is_finite() && z.is_finite() {
            Some(Vec3::new(x as f32, y as f32, z as f32))
        } else {
            None
        }
    }

    /// Best point on the segment from `pa` to `pb` (used for boundary edges).
    fn best_on_segment(&self, pa: Vec3, pb: Vec3) -> Vec3 {
        let d = pb - pa;
        let (dx, dy, dz) = (d.x as f64, d.y as f64, d.z as f64);
        let (px, py, pz) = (pa.x as f64, pa.y as f64, pa.z as f64);
        let apex = self.a00 * px + self.a01 * py + self.a02 * pz + self.b0;
        let apey = self.a01 * px + self.a11 * py + self.a12 * pz + self.b1;
        let apez = self.a02 * px + self.a12 * py + self.a22 * pz + self.b2;
        let num = -(dx * apex + dy * apey + dz * apez);
        let ad = self.a00 * dx * dx
            + 2.0 * self.a01 * dx * dy
            + 2.0 * self.a02 * dx * dz
            + self.a11 * dy * dy
            + 2.0 * self.a12 * dy * dz
            + self.a22 * dz * dz;
        if ad.abs() < 1e-18 {
            return pa;
        }
        let t = (num / ad).clamp(0.0, 1.0) as f32;
        pa + d * t
    }
}

fn face_normal(pos: &[Vec3], t: &[u32; 3]) -> Option<Vec3> {
    let (a, b, c) = (pos[t[0] as usize], pos[t[1] as usize], pos[t[2] as usize]);
    let n = (b - a).cross(c - a);
    if n.length_squared() > 1e-24 {
        Some(n.normalize())
    } else {
        None
    }
}

struct Decimator {
    pos: Vec<Vec3>,
    /// Per-vertex collapse weight: cost is divided by the mean weight of the edge ends, so a
    /// larger weight collapses earlier. 1.0 is the plain QEM cost.
    weight: Vec<f64>,
    alive: Vec<bool>,
    boundary: Vec<bool>,
    quadric: Vec<Quadric>,
    /// Optional per-vertex attributes carried across collapses (averaged on merge).
    colors: Option<Vec<[f32; 3]>>,
    masks: Option<Vec<f32>>,
    groups: Option<Vec<u8>>,
    tris: Vec<[u32; 3]>,
    face_alive: Vec<bool>,
    faces_of: Vec<Vec<u32>>,
    live_faces: usize,
}

impl Decimator {
    /// Count live faces that contain both `a` and `b`, and return the count.
    fn edge_face_count(&self, a: u32, b: u32) -> u32 {
        let mut count = 0;
        for &fi in &self.faces_of[a as usize] {
            let i = fi as usize;
            if self.face_alive[i] && self.tris[i].contains(&b) {
                count += 1;
            }
        }
        count
    }

    /// Cost and collapse target for edge (a, b) with a < b, or `None` when the edge must not
    /// collapse (missing, non-manifold, or touching the boundary from the interior).
    fn edge_cost(&self, a: u32, b: u32) -> Option<(u64, Vec3)> {
        if !self.alive[a as usize] || !self.alive[b as usize] {
            return None;
        }
        let count = self.edge_face_count(a, b);
        let ba = self.boundary[a as usize];
        let bb = self.boundary[b as usize];
        let pa = self.pos[a as usize];
        let pb = self.pos[b as usize];
        let target = match count {
            2 => {
                // Interior edge: never collapse if a boundary vertex is involved.
                if ba || bb {
                    return None;
                }
                let q = {
                    let mut q = self.quadric[a as usize];
                    q.add(&self.quadric[b as usize]);
                    q
                };
                let mid = (pa + pb) * 0.5;
                let max_shift = (pb - pa).length() * 10.0 + 1e-9;
                match q.solve() {
                    Some(p) if (p - mid).length() <= max_shift => p,
                    _ => {
                        // Ill-conditioned: pick the cheapest of both ends and the midpoint.
                        let mut best = pa;
                        let mut best_e = q.eval(pa);
                        for cand in [pb, mid] {
                            let e = q.eval(cand);
                            if e < best_e {
                                best = cand;
                                best_e = e;
                            }
                        }
                        best
                    }
                }
            }
            1 => {
                // Boundary edge: allowed only between two boundary vertices, along the loop.
                if !(ba && bb) {
                    return None;
                }
                let mut q = self.quadric[a as usize];
                q.add(&self.quadric[b as usize]);
                q.best_on_segment(pa, pb)
            }
            _ => return None,
        };
        let mut q = self.quadric[a as usize];
        q.add(&self.quadric[b as usize]);
        let cost = q.eval(target);
        let cost = if cost.is_finite() && cost > 0.0 {
            cost
        } else if cost.is_finite() {
            0.0
        } else {
            f64::MAX
        };
        let w = 0.5 * (self.weight[a as usize] + self.weight[b as usize]);
        let cost = if cost == f64::MAX {
            cost
        } else {
            cost / w.max(1e-6)
        };
        Some((cost.to_bits(), target))
    }

    /// Try to collapse edge (a, b) with a < b into vertex `a` at `new_pos`.
    /// Returns the number of faces removed, or `None` when the collapse is rejected.
    fn collapse(&mut self, a: u32, b: u32, new_pos: Vec3) -> Option<usize> {
        if !self.alive[a as usize] || !self.alive[b as usize] {
            return None;
        }
        // Collect the live faces touching either endpoint, with their old normals.
        let mut touched: Vec<(u32, Vec3)> = Vec::new();
        for &fi in self.faces_of[a as usize]
            .iter()
            .chain(self.faces_of[b as usize].iter())
        {
            let i = fi as usize;
            if !self.face_alive[i] || touched.iter().any(|(f, _)| *f == fi) {
                continue;
            }
            let t = &self.tris[i];
            if !t.contains(&a) && !t.contains(&b) {
                continue;
            }
            // Faces that contain both a and b disappear in the collapse.
            if t.contains(&a) && t.contains(&b) {
                continue;
            }
            let n = face_normal(&self.pos, t)?;
            touched.push((fi, n));
        }
        // Validate every surviving face with the new position in place.
        for &(fi, old_n) in &touched {
            let t = self.tris[fi as usize];
            let mut new_t = t;
            for v in new_t.iter_mut() {
                if *v == b || *v == a {
                    *v = u32::MAX;
                }
            }
            // Distinct vertex ids stay distinct; a face with both endpoints was skipped above.
            let p = |v: u32| {
                if v == u32::MAX {
                    new_pos
                } else {
                    self.pos[v as usize]
                }
            };
            let p0 = p(new_t[0]);
            let p1 = p(new_t[1]);
            let p2 = p(new_t[2]);
            let n = (p1 - p0).cross(p2 - p0);
            if n.length_squared() <= 1e-24 {
                return None;
            }
            let new_n = n.normalize();
            if old_n.dot(new_n) <= 0.1 {
                return None;
            }
        }

        // Commit.
        let removed = self.edge_face_count(a, b) as usize;
        for &fi in self.faces_of[b as usize].iter() {
            let i = fi as usize;
            if !self.face_alive[i] {
                continue;
            }
            let t = &mut self.tris[i];
            if !t.contains(&b) {
                continue;
            }
            for v in t.iter_mut() {
                if *v == b {
                    *v = a;
                }
            }
            if t[0] == t[1] || t[1] == t[2] || t[0] == t[2] {
                self.face_alive[i] = false;
            }
        }
        // Faces on a that also contain b (the edge faces) may live in a's list.
        for &fi in self.faces_of[a as usize].iter() {
            let i = fi as usize;
            if !self.face_alive[i] {
                continue;
            }
            let t = &self.tris[i];
            if t[0] == t[1] || t[1] == t[2] || t[0] == t[2] {
                self.face_alive[i] = false;
            }
        }
        let dead: Vec<u32> = self.faces_of[b as usize].clone();
        for fi in dead {
            let i = fi as usize;
            if self.face_alive[i] {
                self.faces_of[a as usize].push(fi);
            }
        }
        self.faces_of[b as usize].clear();
        let qb = self.quadric[b as usize];
        self.quadric[a as usize].add(&qb);
        self.weight[a as usize] = self.weight[a as usize].min(self.weight[b as usize]);
        self.pos[a as usize] = new_pos;
        if let Some(c) = &mut self.colors {
            let (ca, cb) = (c[a as usize], c[b as usize]);
            c[a as usize] = [
                0.5 * (ca[0] + cb[0]),
                0.5 * (ca[1] + cb[1]),
                0.5 * (ca[2] + cb[2]),
            ];
        }
        if let Some(m) = &mut self.masks {
            m[a as usize] = m[a as usize].max(m[b as usize]);
        }
        self.boundary[a as usize] = self.boundary[a as usize] || self.boundary[b as usize];
        self.alive[b as usize] = false;
        self.live_faces -= removed.min(self.live_faces);
        Some(removed)
    }

    /// Neighbour vertices of `v` along live faces, sorted and deduplicated.
    fn neighbours(&self, v: u32) -> Vec<u32> {
        let mut out: Vec<u32> = Vec::new();
        for &fi in &self.faces_of[v as usize] {
            let i = fi as usize;
            if !self.face_alive[i] {
                continue;
            }
            for &w in &self.tris[i] {
                if w != v {
                    out.push(w);
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    fn push_edge(&self, heap: &mut BinaryHeap<Reverse<(u64, u32, u32)>>, a: u32, b: u32) {
        let (lo, hi) = if a < b { (a, b) } else { (b, a) };
        if let Some((bits, _)) = self.edge_cost(lo, hi) {
            heap.push(Reverse((bits, lo, hi)));
        }
    }
}

/// Decimate a triangle mesh with quadric-error-metric edge collapses.
///
/// `target_ratio` is the fraction of triangles to keep (clamped to `0.01..=1.0`). Returns a new
/// mesh with compacted vertices and recomputed smooth normals, plus triangle counts. The input
/// is never modified. Non-manifold edges (more than two faces) and open-boundary interiors are
/// left untouched, so a closed mesh stays closed and an open mesh keeps its boundary loop.
pub fn decimate_mesh(mesh: &Mesh, target_ratio: f32) -> (Mesh, DecimateStats) {
    decimate_mesh_weighted(mesh, target_ratio, &[])
}

/// Decimate like `decimate_mesh`, with an optional per-vertex weight (indexed by input vertex
/// id). Edge collapse cost is divided by the mean weight of the two endpoints: a weight above
/// 1.0 collapses earlier, below 1.0 later. Missing weights count as 1.0. Used by retopology to
/// keep more edges in curved regions and near guide curves.
pub fn decimate_mesh_weighted(
    mesh: &Mesh,
    target_ratio: f32,
    weights: &[f32],
) -> (Mesh, DecimateStats) {
    let before = mesh.triangle_count();
    let ratio = if target_ratio.is_finite() {
        target_ratio.clamp(0.01, 1.0)
    } else {
        1.0
    };
    if before == 0 || ratio >= 0.999 {
        return (
            mesh.clone(),
            DecimateStats {
                before_triangles: before,
                after_triangles: before,
            },
        );
    }
    let target = ((before as f64 * ratio as f64).round() as usize).max(4);

    let nverts = mesh.positions.len();
    let pos: Vec<Vec3> = mesh
        .positions
        .iter()
        .map(|p| Vec3::from_array(*p))
        .collect();
    let tris: Vec<[u32; 3]> = mesh
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .copied()
        .filter(|t| {
            t[0] != t[1] && t[1] != t[2] && t[0] != t[2] && t.iter().all(|&v| (v as usize) < nverts)
        })
        .collect();
    let nfaces = tris.len();
    if nfaces == 0 {
        return (
            mesh.clone(),
            DecimateStats {
                before_triangles: before,
                after_triangles: before,
            },
        );
    }

    // Vertex quadrics and adjacency.
    let mut quadric = vec![Quadric::default(); nverts];
    let mut faces_of: Vec<Vec<u32>> = vec![Vec::new(); nverts];
    let mut edge_faces: HashMap<(u32, u32), u32> = HashMap::new();
    for (i, t) in tris.iter().enumerate() {
        for k in 0..3 {
            faces_of[t[k] as usize].push(i as u32);
            let (a, b) = (t[k], t[(k + 1) % 3]);
            let key = if a < b { (a, b) } else { (b, a) };
            *edge_faces.entry(key).or_insert(0) += 1;
        }
        if let Some(n) = face_normal(&pos, t) {
            let d = -(n.dot(pos[t[0] as usize]) as f64);
            let q = &mut quadric[t[0] as usize];
            q.add_plane(n, d, 1.0);
            let q = &mut quadric[t[1] as usize];
            q.add_plane(n, d, 1.0);
            let q = &mut quadric[t[2] as usize];
            q.add_plane(n, d, 1.0);
        }
    }

    // Boundary flags and perpendicular boundary constraints.
    let mut boundary = vec![false; nverts];
    for t in tris.iter() {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            let key = if a < b { (a, b) } else { (b, a) };
            if edge_faces.get(&key).copied().unwrap_or(0) == 1 {
                boundary[a as usize] = true;
                boundary[b as usize] = true;
            }
        }
    }
    // Perpendicular boundary constraint planes, one per boundary edge.
    for t in tris.iter() {
        let Some(nf) = face_normal(&pos, t) else {
            continue;
        };
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            let key = if a < b { (a, b) } else { (b, a) };
            if edge_faces.get(&key).copied().unwrap_or(0) == 1 {
                let e = (pos[b as usize] - pos[a as usize]).normalize_or_zero();
                let m = e.cross(nf);
                if m.length_squared() > 1e-12 {
                    let m = m.normalize();
                    let d = -(m.dot(pos[a as usize]) as f64);
                    let q = &mut quadric[a as usize];
                    q.add_plane(m, d, BOUNDARY_WEIGHT);
                    let q = &mut quadric[b as usize];
                    q.add_plane(m, d, BOUNDARY_WEIGHT);
                }
            }
        }
    }

    let vweight: Vec<f64> = (0..nverts)
        .map(|i| {
            let w = weights.get(i).copied().unwrap_or(1.0);
            if w.is_finite() && w > 0.0 {
                w as f64
            } else {
                1.0
            }
        })
        .collect();
    let colors = mesh.colors.as_ref().filter(|c| c.len() == nverts).cloned();
    let masks = mesh.masks.as_ref().filter(|m| m.len() == nverts).cloned();
    let groups = mesh.groups.as_ref().filter(|g| g.len() == nverts).cloned();
    let mut dec = Decimator {
        pos,
        weight: vweight,
        alive: vec![true; nverts],
        boundary,
        quadric,
        colors,
        masks,
        groups,
        tris,
        face_alive: vec![true; nfaces],
        faces_of,
        live_faces: nfaces,
    };

    // Initial edge list: every undirected edge, sorted by (cost, a, b).
    let mut heap: BinaryHeap<Reverse<(u64, u32, u32)>> = BinaryHeap::new();
    for &(a, b) in edge_faces.keys() {
        dec.push_edge(&mut heap, a, b);
    }
    while dec.live_faces > target {
        let Some(Reverse((bits, a, b))) = heap.pop() else {
            break;
        };
        if !dec.alive[a as usize] || !dec.alive[b as usize] {
            continue;
        }
        if dec.edge_face_count(a, b) == 0 {
            continue;
        }
        let Some((cur_bits, target_pos)) = dec.edge_cost(a, b) else {
            continue;
        };
        if cur_bits != bits {
            // Stale entry: refresh it with the current cost.
            heap.push(Reverse((cur_bits, a, b)));
            continue;
        }
        if dec.collapse(a, b, target_pos).is_none() {
            continue;
        }
        for w in dec.neighbours(a) {
            if w != a {
                dec.push_edge(&mut heap, a, w);
            }
        }
    }

    // Compact live faces and used vertices, keeping original order for determinism.
    let mut remap = vec![u32::MAX; nverts];
    let mut new_positions: Vec<[f32; 3]> = Vec::new();
    let mut new_colors: Option<Vec<[f32; 3]>> = dec.colors.as_ref().map(|_| Vec::new());
    let mut new_masks: Option<Vec<f32>> = dec.masks.as_ref().map(|_| Vec::new());
    let mut new_groups: Option<Vec<u8>> = dec.groups.as_ref().map(|_| Vec::new());
    let mut new_indices: Vec<u32> = Vec::with_capacity(dec.live_faces * 3);
    for (i, t) in dec.tris.iter().enumerate() {
        if !dec.face_alive[i] {
            continue;
        }
        if t[0] == t[1] || t[1] == t[2] || t[0] == t[2] {
            continue;
        }
        for &v in t {
            if remap[v as usize] == u32::MAX {
                remap[v as usize] = new_positions.len() as u32;
                let p = dec.pos[v as usize];
                new_positions.push([p.x, p.y, p.z]);
                if let (Some(dst), Some(src)) = (&mut new_colors, &dec.colors) {
                    dst.push(src[v as usize]);
                }
                if let (Some(dst), Some(src)) = (&mut new_masks, &dec.masks) {
                    dst.push(src[v as usize]);
                }
                if let (Some(dst), Some(src)) = (&mut new_groups, &dec.groups) {
                    dst.push(src[v as usize]);
                }
            }
            new_indices.push(remap[v as usize]);
        }
    }
    let after = new_indices.len() / 3;
    let normals = Mesh::compute_normals(&new_positions, &new_indices);
    let out = Mesh {
        positions: new_positions,
        normals,
        colors: new_colors,
        masks: new_masks,
        groups: new_groups,
        indices: new_indices,
    };
    (
        out,
        DecimateStats {
            before_triangles: before,
            after_triangles: after,
        },
    )
}
