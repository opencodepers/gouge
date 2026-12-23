//! Automatic UV unwrap for extracted Gouge meshes.
//!
//! Pipeline (all deterministic):
//! 1. Seams by dihedral angle: an interior manifold edge whose two triangles differ by more
//!    than `UvOptions::angle_deg` is a seam; charts grow across the remaining edges.
//! 2. Chart cuts: non-disk charts, charts over `MAX_CHART_TRIS` (8,000) triangles and charts
//!    whose flatten fails are split with a plane through the centroid along the longest
//!    bounding-box axis and solved recursively.
//! 3. Every disk chart is flattened with Least Squares Conformal Maps (LSCM): the conformal
//!    energy is two linear equations per triangle, solved as a sparse least-squares system on
//!    the normal equations with an incomplete-Cholesky (IC(0)) preconditioned conjugate
//!    gradient (CGLS fallback when the factorisation is not positive definite), warm-started
//!    from a planar projection, with the two farthest boundary vertices pinned. A solve that
//!    does not converge, collapses or has mean distortion above 1.5 is cut in two and the
//!    halves are solved instead; a planar-projection fallback remains only for charts of 32
//!    triangles or fewer that still fail (`fallback = true`).
//! 4. Islands are rotated to their minimum-area bounding rectangle and shelf-packed into
//!    `[0,1]^2` with uniform scale and `padding_px` spacing; the scale is found by binary
//!    search so the atlas is filled as far as the islands allow.
//! 5. Distortion and texel density are measured from the packed UVs: per-triangle angular
//!    distortion `s1/s2 - 1` from the singular values of the UV Jacobian (sliver triangles
//!    below the area thresholds are left out), and texel density
//!    `atlas_size * sqrt(uv_area / world_area)` pixels per world unit.

use crate::Mesh;
use glam::{Vec2, Vec3};
use gouge_core::{UvIsland, UvLayout, UvOptions};
use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Instant;

/// Edge key with the smaller vertex index first.
#[inline]
fn edge_key(a: u32, b: u32) -> (u32, u32) {
    if a < b {
        (a, b)
    } else {
        (b, a)
    }
}

struct Chart {
    tris: Vec<u32>,
    /// Local vertex index per triangle corner, aligned with `tris`.
    local: Vec<[u32; 3]>,
    /// Raw UV per local vertex.
    uv: Vec<[f32; 2]>,
    fallback: bool,
}

/// What we need from a mesh for the unwrap: positions and triangle indices.
struct Geo<'a> {
    pos: &'a [[f32; 3]],
    indices: &'a [u32],
    tri_n: Vec<Vec3>,
    tri_area: Vec<f32>,
}

impl<'a> Geo<'a> {
    fn new(mesh: &'a Mesh) -> Self {
        let ntri = mesh.indices.len() / 3;
        let mut tri_n = Vec::with_capacity(ntri);
        let mut tri_area = Vec::with_capacity(ntri);
        for tri in mesh.indices.as_chunks::<3>().0 {
            let (a, b, c) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
            let pa = Vec3::from_array(mesh.positions[a]);
            let pb = Vec3::from_array(mesh.positions[b]);
            let pc = Vec3::from_array(mesh.positions[c]);
            let cr = (pb - pa).cross(pc - pa);
            let area = 0.5 * cr.length();
            let n = if cr.length_squared() > 1e-24 {
                cr.normalize()
            } else {
                Vec3::ZERO
            };
            tri_n.push(n);
            tri_area.push(area);
        }
        Self {
            pos: &mesh.positions,
            indices: &mesh.indices,
            tri_n,
            tri_area,
        }
    }

    #[inline]
    fn p(&self, v: u32) -> Vec3 {
        Vec3::from_array(self.pos[v as usize])
    }

    fn tri(&self, t: usize) -> [u32; 3] {
        let i = t * 3;
        [self.indices[i], self.indices[i + 1], self.indices[i + 2]]
    }

    fn tri_centroid(&self, t: usize) -> Vec3 {
        let [a, b, c] = self.tri(t);
        (self.p(a) + self.p(b) + self.p(c)) / 3.0
    }

    fn tri_count(&self) -> usize {
        self.indices.len() / 3
    }
}

/// Edge adjacency: `(min,max)` vertex key -> triangles using the edge, with the edge slot
/// (0 = v0-v1, 1 = v1-v2, 2 = v2-v0).
type EdgeMap = HashMap<(u32, u32), Vec<(u32, u8)>>;

fn build_edges(geo: &Geo, tris: impl Iterator<Item = (u32, bool)>) -> EdgeMap {
    let mut map: EdgeMap = HashMap::new();
    for (t, use_sides) in tris {
        let sides = use_sides && geo.tri_area[t as usize] > 1e-18;
        let [a, b, c] = geo.tri(t as usize);
        let pairs = [(a, b, 0u8), (b, c, 1), (c, a, 2)];
        for (x, y, slot) in pairs {
            let key = edge_key(x, y);
            if sides {
                map.entry(key).or_default().push((t, slot));
            } else {
                // Degenerate triangles never share a chart edge.
                map.entry(key).or_default();
            }
        }
    }
    map
}

/// True when edge `key` is a seam for adjacency purposes.
fn is_seam(geo: &Geo, edge: &[(u32, u8)], angle_deg: f32) -> bool {
    if edge.len() != 2 {
        return true;
    }
    let (t0, _) = edge[0];
    let (t1, _) = edge[1];
    if t0 == t1 {
        return true;
    }
    let a = geo.tri_n[t0 as usize];
    let b = geo.tri_n[t1 as usize];
    if a == Vec3::ZERO || b == Vec3::ZERO {
        return true;
    }
    let cos = a.dot(b).clamp(-1.0, 1.0);
    cos.acos().to_degrees() > angle_deg
}

type SeamKey = ([i64; 3], [i64; 3]);

fn seam_key(p: Vec3) -> [i64; 3] {
    [
        (p.x as f64 * 1000.0).round() as i64,
        (p.y as f64 * 1000.0).round() as i64,
        (p.z as f64 * 1000.0).round() as i64,
    ]
}

fn ordered_seam_key(a: [i64; 3], b: [i64; 3]) -> SeamKey {
    if a <= b {
        (a, b)
    } else {
        (b, a)
    }
}

fn painted_seam_set(seams: &[[[f32; 3]; 2]]) -> HashSet<SeamKey> {
    seams
        .iter()
        .map(|s| {
            ordered_seam_key(
                seam_key(Vec3::from_array(s[0])),
                seam_key(Vec3::from_array(s[1])),
            )
        })
        .collect()
}

/// Grow charts across every non-seam manifold edge. An edge is a seam when its two faces
/// differ by more than `angle_deg`, or when it is a painted seam (same two world endpoints
/// as a segment in `painted`).
fn grow_charts(
    geo: &Geo,
    edges: &EdgeMap,
    angle_deg: f32,
    painted: &HashSet<SeamKey>,
) -> Vec<Vec<u32>> {
    let ntri = geo.tri_count();
    let mut chart_of = vec![u32::MAX; ntri];
    let mut charts: Vec<Vec<u32>> = Vec::new();
    // Neighbour lists over non-seam edges.
    let mut neighbours: Vec<Vec<u32>> = vec![Vec::new(); ntri];
    for (key, edge) in edges {
        if edge.len() != 2 {
            continue;
        }
        let is_painted = !painted.is_empty()
            && painted.contains(&ordered_seam_key(
                seam_key(geo.p(key.0)),
                seam_key(geo.p(key.1)),
            ));
        if !is_painted && !is_seam(geo, edge, angle_deg) {
            let (a, b) = (edge[0].0 as usize, edge[1].0 as usize);
            neighbours[a].push(edge[1].0);
            neighbours[b].push(edge[0].0);
        }
    }
    for start in 0..ntri {
        if chart_of[start] != u32::MAX {
            continue;
        }
        if geo.tri_area[start] <= 1e-18 {
            // Degenerate triangles get no chart.
            chart_of[start] = u32::MAX - 1;
            continue;
        }
        let id = charts.len() as u32;
        let mut tris = Vec::new();
        let mut queue = VecDeque::new();
        chart_of[start] = id;
        queue.push_back(start as u32);
        while let Some(t) = queue.pop_front() {
            tris.push(t);
            for &nb in &neighbours[t as usize] {
                let nbu = nb as usize;
                if chart_of[nbu] == u32::MAX {
                    chart_of[nbu] = id;
                    queue.push_back(nb);
                }
            }
        }
        tris.sort_unstable();
        charts.push(tris);
    }
    charts
}

/// Local edge counts for one triangle set, built from its triangle list.
fn local_edge_counts(geo: &Geo, tris: &[u32]) -> HashMap<(u32, u32), u32> {
    let mut counts: HashMap<(u32, u32), u32> = HashMap::new();
    for &t in tris {
        let [a, b, c] = geo.tri(t as usize);
        for (x, y) in [(a, b), (b, c), (c, a)] {
            *counts.entry(edge_key(x, y)).or_insert(0) += 1;
        }
    }
    counts
}

/// Split a chart with a plane through its vertex centroid. Prefers the longest bounding-box
/// axis and, among the axes that give a real split, the most balanced one. Deterministic.
fn split_chart(geo: &Geo, tris: &[u32]) -> Option<(Vec<u32>, Vec<u32>)> {
    if tris.len() < 2 {
        return None;
    }
    let mut lo = Vec3::splat(f32::INFINITY);
    let mut hi = Vec3::splat(f32::NEG_INFINITY);
    let mut sum = Vec3::ZERO;
    let mut nv = 0.0f32;
    for &t in tris {
        let [a, b, c] = geo.tri(t as usize);
        for v in [a, b, c] {
            let p = geo.p(v);
            lo = lo.min(p);
            hi = hi.max(p);
            sum += p;
            nv += 1.0;
        }
    }
    if nv == 0.0 {
        return None;
    }
    let center = sum / nv;
    let ext = hi - lo;
    let mut axes = [Vec3::X, Vec3::Y, Vec3::Z];
    axes.sort_by(|a, b| {
        let ea = ext.dot(*a).abs();
        let eb = ext.dot(*b).abs();
        eb.partial_cmp(&ea).unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut best: Option<(f32, Vec<u32>, Vec<u32>)> = None;
    for axis in axes {
        if ext.dot(axis).abs() < 1e-9 {
            continue;
        }
        let mut pos = Vec::new();
        let mut neg = Vec::new();
        for &t in tris {
            let d = (geo.tri_centroid(t as usize) - center).dot(axis);
            if d >= 0.0 {
                pos.push(t);
            } else {
                neg.push(t);
            }
        }
        if pos.is_empty() || neg.is_empty() {
            continue;
        }
        let major = pos.len().max(neg.len()) as f32 / tris.len() as f32;
        if best.as_ref().is_none_or(|(m, _, _)| major < *m) {
            best = Some((major, pos, neg));
        }
        if major <= 0.6 {
            break;
        }
    }
    best.map(|(_, mut pos, mut neg)| {
        pos.sort_unstable();
        neg.sort_unstable();
        (pos, neg)
    })
}

/// Planar projection of a chart along its average normal.
fn planar_project(geo: &Geo, tris: &[u32]) -> (Vec<u32>, Vec<[f32; 2]>) {
    let mut index: HashMap<u32, u32> = HashMap::new();
    let mut verts: Vec<u32> = Vec::new();
    for &t in tris {
        for v in geo.tri(t as usize) {
            index.entry(v).or_insert_with(|| {
                let i = verts.len() as u32;
                verts.push(v);
                i
            });
        }
    }
    let mut n = Vec3::ZERO;
    for &t in tris {
        n += geo.tri_n[t as usize] * geo.tri_area[t as usize];
    }
    let n = if n.length_squared() > 1e-20 {
        n.normalize()
    } else {
        Vec3::Z
    };
    let helper = if n.x.abs() < 0.9 { Vec3::X } else { Vec3::Y };
    let x = n.cross(helper).normalize();
    let y = n.cross(x);
    let mut lo = Vec2::splat(f32::INFINITY);
    let mut raw: Vec<Vec2> = Vec::with_capacity(verts.len());
    for &v in &verts {
        let p = geo.p(v);
        let q = Vec2::new(p.dot(x), p.dot(y));
        lo = lo.min(q);
        raw.push(q);
    }
    // Normalise to start near the origin so numbers stay small.
    let uv = raw
        .into_iter()
        .map(|q| [(q.x - lo.x), (q.y - lo.y)])
        .collect();
    (verts, uv)
}

/// One linear equation of the LSCM least-squares system: up to six free unknowns plus a
/// right-hand side that holds the pinned-vertex contributions.
struct Row {
    cols: [i32; 6],
    vals: [f32; 6],
    rhs: f32,
}

/// Lower triangle (including the diagonal separately) of the symmetric positive definite
/// normal-equations matrix `M = A^T A`.
struct SymCsr {
    n: usize,
    /// Strictly lower columns of each row, ascending.
    cols: Vec<Vec<u32>>,
    /// Matching matrix entries `M_ij`.
    vals: Vec<Vec<f32>>,
    diag: Vec<f32>,
}

impl SymCsr {
    fn assemble(rows: &[Row], n: usize) -> Option<SymCsr> {
        let mut lower: Vec<HashMap<u32, f64>> = vec![HashMap::new(); n];
        let mut diag = vec![0.0f64; n];
        for row in rows {
            let mut idx = [0usize; 6];
            let mut cv = [0.0f64; 6];
            let mut k = 0usize;
            for s in 0..6 {
                let c = row.cols[s];
                if c >= 0 {
                    idx[k] = c as usize;
                    cv[k] = row.vals[s] as f64;
                    k += 1;
                }
            }
            for a in 0..k {
                let (ca, va) = (idx[a], cv[a]);
                diag[ca] += va * va;
                for b in 0..a {
                    let (cb, vb) = (idx[b], cv[b]);
                    let (hi, lo) = if ca >= cb { (ca, cb) } else { (cb, ca) };
                    *lower[hi].entry(lo as u32).or_insert(0.0) += va * vb;
                }
            }
        }
        if n == 0 || diag.iter().any(|&d| d <= 0.0 || !d.is_finite()) {
            return None;
        }
        let mut cols = Vec::with_capacity(n);
        let mut vals = Vec::with_capacity(n);
        let mut diag_f = Vec::with_capacity(n);
        for i in 0..n {
            let mut entries: Vec<(u32, f32)> = lower[i]
                .iter()
                .filter(|(&c, _)| (c as usize) < i)
                .map(|(&c, &v)| (c, v as f32))
                .collect();
            entries.sort_unstable_by_key(|e| e.0);
            cols.push(entries.iter().map(|e| e.0).collect::<Vec<u32>>());
            vals.push(entries.iter().map(|e| e.1).collect::<Vec<f32>>());
            diag_f.push(diag[i] as f32);
        }
        Some(SymCsr {
            n,
            cols,
            vals,
            diag: diag_f,
        })
    }

    /// Multiply by the (symmetric) matrix `M`.
    fn matvec(&self, x: &[f32], out: &mut [f32]) {
        out.fill(0.0);
        for i in 0..self.n {
            let mut s = self.diag[i] * x[i];
            for (k, &j) in self.cols[i].iter().enumerate() {
                let v = self.vals[i][k];
                let j = j as usize;
                s += v * x[j];
                out[j] += v * x[i];
            }
            out[i] += s;
        }
    }
}

/// Lower-triangular incomplete Cholesky factor (IC(0)) of `SymCsr`: same sparsity, no fill.
struct Ic0 {
    n: usize,
    cols: Vec<Vec<u32>>,
    vals: Vec<Vec<f32>>,
    /// Diagonal entries `L_ii`.
    diag: Vec<f32>,
}

impl Ic0 {
    /// Factor `m` without fill. Returns `None` when a pivot is not positive (caller falls back
    /// to CGLS).
    fn factor(m: &SymCsr) -> Option<Ic0> {
        let n = m.n;
        let mut cols: Vec<Vec<u32>> = Vec::with_capacity(n);
        let mut vals: Vec<Vec<f32>> = Vec::with_capacity(n);
        let mut ldiag = vec![0.0f32; n];
        for i in 0..n {
            let mut ci: Vec<u32> = Vec::with_capacity(m.cols[i].len());
            let mut vi: Vec<f32> = Vec::with_capacity(m.cols[i].len());
            let mut sum_sq = 0.0f64;
            for (e, &j32) in m.cols[i].iter().enumerate() {
                let j = j32 as usize;
                let mut s = m.vals[i][e] as f64;
                let mut p = 0usize;
                let mut q = 0usize;
                while p < ci.len() && q < cols[j].len() {
                    let ck_i = ci[p];
                    let ck_j = cols[j][q];
                    if ck_i < ck_j {
                        p += 1;
                    } else if ck_j < ck_i {
                        q += 1;
                    } else {
                        s -= vi[p] as f64 * vals[j][q] as f64;
                        p += 1;
                        q += 1;
                    }
                }
                let lval = (s / ldiag[j] as f64) as f32;
                if !lval.is_finite() {
                    return None;
                }
                ci.push(j32);
                vi.push(lval);
                sum_sq += (lval as f64) * (lval as f64);
            }
            let d = m.diag[i] as f64 - sum_sq;
            if d <= 1e-12 * m.diag[i] as f64 || !d.is_finite() {
                return None;
            }
            ldiag[i] = d.sqrt() as f32;
            cols.push(ci);
            vals.push(vi);
        }
        Some(Ic0 {
            n,
            cols,
            vals,
            diag: ldiag,
        })
    }

    /// Solve `L L^T z = r` in place through `out` (forward solve, then back substitution).
    fn solve(&self, r: &[f32], out: &mut [f32]) {
        let n = self.n;
        for i in 0..n {
            let mut s = r[i];
            for (k, &j) in self.cols[i].iter().enumerate() {
                s -= self.vals[i][k] * out[j as usize];
            }
            out[i] = s / self.diag[i];
        }
        for i in (0..n).rev() {
            let zi = out[i] / self.diag[i];
            out[i] = zi;
            for (k, &j) in self.cols[i].iter().enumerate() {
                out[j as usize] -= self.vals[i][k] * zi;
            }
        }
    }
}

/// Preconditioned conjugate gradients on `M x = A^T b` starting from the warm start in `x`.
/// Returns true when the relative residual reached `1e-5`.
fn pcg_solve(rows: &[Row], sym: &SymCsr, ic: &Ic0, x: &mut [f32], iterations: u32) -> bool {
    let n = x.len();
    let mut b = vec![0.0f32; n];
    for row in rows {
        for k in 0..6 {
            let c = row.cols[k];
            if c >= 0 {
                b[c as usize] += row.vals[k] * row.rhs;
            }
        }
    }
    let bnorm: f32 = b.iter().map(|v| v * v).sum();
    if bnorm <= 1e-24 {
        return true;
    }
    let tol2 = 1e-10f32 * bnorm;
    let mut ax = vec![0.0f32; n];
    sym.matvec(x, &mut ax);
    let mut r: Vec<f32> = (0..n).map(|i| b[i] - ax[i]).collect();
    let mut rnorm: f32 = r.iter().map(|v| v * v).sum();
    if rnorm <= tol2 {
        return true;
    }
    let mut z = vec![0.0f32; n];
    let mut p = vec![0.0f32; n];
    let mut q = vec![0.0f32; n];
    let mut rz = 0.0f32;
    for it in 0..iterations {
        ic.solve(&r, &mut z);
        let rz_new: f32 = r.iter().zip(z.iter()).map(|(a, b)| a * b).sum();
        if !rz_new.is_finite() || rz_new <= 0.0 {
            return rnorm <= 1e-8 * bnorm;
        }
        if it == 0 {
            p.copy_from_slice(&z);
        } else {
            let beta = rz_new / rz;
            for i in 0..n {
                p[i] = z[i] + beta * p[i];
            }
        }
        rz = rz_new;
        sym.matvec(&p, &mut q);
        let pq: f32 = p.iter().zip(q.iter()).map(|(a, b)| a * b).sum();
        if pq <= 1e-30 || !pq.is_finite() {
            return rnorm <= 1e-8 * bnorm;
        }
        let alpha = rz / pq;
        for i in 0..n {
            x[i] += alpha * p[i];
            r[i] -= alpha * q[i];
        }
        rnorm = r.iter().map(|v| v * v).sum();
        if rnorm <= tol2 {
            return true;
        }
    }
    rnorm <= 1e-6 * bnorm
}

/// Flatten one open chart with LSCM. Returns raw UV per local vertex plus the local index per
/// corner; falls back to planar projection on any failure.
fn flatten_chart(geo: &Geo, tris: &[u32], iterations: u32) -> Chart {
    let (verts, mut uv) = planar_project(geo, tris);
    let planar_uv = uv.clone();
    let n = verts.len();
    let mut index: HashMap<u32, u32> = HashMap::with_capacity(n);
    for (i, v) in verts.iter().enumerate() {
        index.insert(*v, i as u32);
    }
    let mut local: Vec<[u32; 3]> = Vec::with_capacity(tris.len());
    for &t in tris {
        let [a, b, c] = geo.tri(t as usize);
        local.push([
            *index.get(&a).unwrap_or(&0),
            *index.get(&b).unwrap_or(&0),
            *index.get(&c).unwrap_or(&0),
        ]);
    }
    let fallback_result = |uv: Vec<[f32; 2]>, local: Vec<[u32; 3]>| -> Chart {
        Chart {
            tris: tris.to_vec(),
            local,
            uv,
            fallback: true,
        }
    };
    if n < 3 {
        return fallback_result(planar_uv, local);
    }

    // Boundary edges -> boundary vertices.
    let counts = local_edge_counts(geo, tris);
    let mut is_boundary = vec![false; n];
    let mut boundary: Vec<u32> = Vec::new();
    for &t in tris {
        let [a, b, c] = geo.tri(t as usize);
        let (la, lb, lc) = (
            *index.get(&a).unwrap_or(&0),
            *index.get(&b).unwrap_or(&0),
            *index.get(&c).unwrap_or(&0),
        );
        for (x, y, lx, ly) in [(a, b, la, lb), (b, c, lb, lc), (c, a, lc, la)] {
            if counts.get(&edge_key(x, y)).copied().unwrap_or(0) == 1 {
                if !is_boundary[lx as usize] {
                    is_boundary[lx as usize] = true;
                    boundary.push(lx);
                }
                if !is_boundary[ly as usize] {
                    is_boundary[ly as usize] = true;
                    boundary.push(ly);
                }
            }
        }
    }
    boundary.sort_unstable();
    if boundary.len() < 2 {
        return fallback_result(planar_uv, local);
    }

    // Pin the two boundary vertices farthest apart (double sweep, deterministic).
    let dist2 = |a: u32, b: u32| -> f32 {
        let pa = geo.p(verts[a as usize]);
        let pb = geo.p(verts[b as usize]);
        (pa - pb).length_squared()
    };
    let mut pin_a = boundary[0];
    let mut best = -1.0f32;
    for &b in &boundary {
        let d = dist2(pin_a, b);
        if d > best {
            best = d;
            pin_a = b;
        }
    }
    let mut pin_b = pin_a;
    best = -1.0f32;
    for &b in &boundary {
        let d = dist2(pin_a, b);
        if d > best {
            best = d;
            pin_b = b;
        }
    }
    if pin_a == pin_b || best <= 1e-18 {
        return fallback_result(planar_uv, local);
    }
    let pin_len = best.sqrt();

    // Free-variable mapping: 2 unknowns (u, v) per non-pinned vertex.
    let mut free_of: Vec<i32> = vec![-1; n];
    let mut free_count = 0usize;
    for (i, slot) in free_of.iter_mut().enumerate() {
        if i as u32 != pin_a && i as u32 != pin_b {
            *slot = free_count as i32;
            free_count += 2;
        }
    }
    let mut pin_uv = vec![[0.0f32; 2]; n];
    pin_uv[pin_a as usize] = [0.0, 0.0];
    pin_uv[pin_b as usize] = [pin_len, 0.0];

    // Build the two LSCM rows per triangle.
    let mut rows: Vec<Row> = Vec::with_capacity(tris.len() * 2);
    for tri in &local {
        let p0 = geo.p(verts[tri[0] as usize]);
        let p1 = geo.p(verts[tri[1] as usize]);
        let p2 = geo.p(verts[tri[2] as usize]);
        let e1 = p1 - p0;
        let len = e1.length();
        if len < 1e-12 {
            continue;
        }
        let xhat = e1 / len;
        let cr = e1.cross(p2 - p0);
        if cr.length_squared() < 1e-24 {
            continue;
        }
        let nhat = cr.normalize();
        let yhat = nhat.cross(xhat);
        let x2 = (p2 - p0).dot(xhat);
        let y2 = (p2 - p0).dot(yhat);
        let area = 0.5 * len * y2;
        if area <= 1e-18 {
            continue;
        }
        // Local coordinates: p0 = (0,0), p1 = (len,0), p2 = (x2,y2).
        let coords = [(0.0f32, 0.0f32), (len, 0.0), (x2, y2)];
        let w = area.sqrt() / (2.0 * area);
        for eq in 0..2 {
            let mut row = Row {
                cols: [-1; 6],
                vals: [0.0; 6],
                rhs: 0.0,
            };
            for (i, &lv_u32) in tri.iter().enumerate() {
                let j = (i + 1) % 3;
                let k = (i + 2) % 3;
                let (xj, yj) = coords[j];
                let (xk, yk) = coords[k];
                let gx = (yj - yk) * w;
                let gy = (xk - xj) * w;
                let cu = if eq == 0 { gx } else { gy };
                let cv = if eq == 0 { -gy } else { gx };
                let lv = lv_u32 as usize;
                for (vi, coeff) in [(0usize, cu), (1usize, cv)] {
                    if coeff == 0.0 {
                        continue;
                    }
                    let slot = vi * 3 + i;
                    let f = free_of[lv];
                    if f >= 0 {
                        row.cols[slot] = f + vi as i32;
                        row.vals[slot] = coeff;
                    } else {
                        row.rhs -= coeff * pin_uv[lv][vi];
                    }
                }
            }
            rows.push(row);
        }
    }
    if rows.is_empty() || free_count == 0 {
        return fallback_result(planar_uv, local);
    }

    let matvec = |x: &[f32], out: &mut [f32]| {
        for (r, row) in rows.iter().enumerate() {
            let mut s = 0.0f32;
            for k in 0..6 {
                let c = row.cols[k];
                if c >= 0 {
                    s += row.vals[k] * x[c as usize];
                }
            }
            out[r] = s;
        }
    };
    let rmatvec = |y: &[f32], out: &mut [f32]| {
        out.fill(0.0);
        for (r, row) in rows.iter().enumerate() {
            let v = y[r];
            if v == 0.0 {
                continue;
            }
            for k in 0..6 {
                let c = row.cols[k];
                if c >= 0 {
                    out[c as usize] += row.vals[k] * v;
                }
            }
        }
    };

    // Initial guess: planar projection, shifted so pin_a sits at the origin.
    let mut x = vec![0.0f32; free_count];
    {
        let base = uv[pin_a as usize];
        for i in 0..n {
            let f = free_of[i];
            if f >= 0 {
                x[f as usize] = uv[i][0] - base[0];
                x[f as usize + 1] = uv[i][1] - base[1];
            }
        }
    }

    // Solve the least-squares system A x = b (the conformal energy) on the normal equations
    // M = A^T A with incomplete-Cholesky preconditioned conjugate gradients. If the
    // factorisation is not positive definite, fall back to CGLS on A directly.
    let mut converged = false;
    if let Some(sym) = SymCsr::assemble(&rows, free_count) {
        if let Some(ic) = Ic0::factor(&sym) {
            converged = pcg_solve(&rows, &sym, &ic, &mut x, iterations);
        }
    }
    if !converged {
        let m = rows.len();
        let mut r = vec![0.0f32; m];
        let mut ax = vec![0.0f32; m];
        matvec(&x, &mut ax);
        for (i, row) in rows.iter().enumerate() {
            r[i] = row.rhs - ax[i];
        }
        let mut svec = vec![0.0f32; free_count];
        rmatvec(&r, &mut svec);
        let gamma0: f32 = svec.iter().map(|v| v * v).sum();
        converged = gamma0 <= 1e-12;
        if !converged {
            let mut p = svec.clone();
            let mut q = vec![0.0f32; m];
            let mut gamma = gamma0;
            let tol = 1e-10f32 * gamma0.max(1e-20);
            for _ in 0..iterations {
                matvec(&p, &mut q);
                let denom: f32 = q.iter().map(|v| v * v).sum();
                if denom <= 1e-30 || !denom.is_finite() {
                    break;
                }
                let alpha = gamma / denom;
                if !alpha.is_finite() {
                    break;
                }
                for (i, xi) in x.iter_mut().enumerate() {
                    *xi += alpha * p[i];
                }
                for (ri, qi) in r.iter_mut().zip(q.iter()) {
                    *ri -= alpha * qi;
                }
                rmatvec(&r, &mut svec);
                let gamma_new: f32 = svec.iter().map(|v| v * v).sum();
                if !gamma_new.is_finite() {
                    break;
                }
                if gamma_new <= tol {
                    converged = true;
                    break;
                }
                let beta = gamma_new / gamma;
                for i in 0..free_count {
                    p[i] = svec[i] + beta * p[i];
                }
                gamma = gamma_new;
            }
            if !converged {
                let bnorm: f32 = rows.iter().map(|row| row.rhs * row.rhs).sum();
                converged = gamma <= 1e-6 * bnorm.max(1e-12);
            }
        }
    }

    let mut finite = true;
    for i in 0..n {
        let f = free_of[i];
        if f >= 0 {
            let u = x[f as usize];
            let v = x[f as usize + 1];
            if !u.is_finite() || !v.is_finite() {
                finite = false;
                break;
            }
            uv[i] = [u, v];
        } else {
            uv[i] = pin_uv[i];
        }
    }
    if !finite || !converged {
        return fallback_result(planar_uv, local);
    }

    // Reject collapsed or badly distorted solutions: the UV area must be a sane fraction of
    // the world area and the mean angular distortion must stay reasonable.
    let mut uv_area = 0.0f64;
    let mut world_area = 0.0f64;
    let mut dist_w = 0.0f64;
    for (ti, tri) in local.iter().enumerate() {
        let a = uv[tri[0] as usize];
        let b = uv[tri[1] as usize];
        let c = uv[tri[2] as usize];
        let ua = 0.5
            * ((b[0] - a[0]) as f64 * (c[1] - a[1]) as f64
                - (c[0] - a[0]) as f64 * (b[1] - a[1]) as f64)
                .abs();
        uv_area += ua;
        let t = tris[ti] as usize;
        let [va, vb, vc] = geo.tri(t);
        let p = [geo.p(va), geo.p(vb), geo.p(vc)];
        let uvv = [
            Vec2::from_array(a),
            Vec2::from_array(b),
            Vec2::from_array(c),
        ];
        let wa = geo.tri_area[t] as f64;
        world_area += wa;
        if wa > 1e-10 && ua > 1e-12 {
            dist_w += tri_distortion(p, uvv) as f64 * wa;
        }
    }
    let mean_dist = if world_area > 0.0 {
        (dist_w / world_area) as f32
    } else {
        0.0
    };
    if uv_area <= 1e-12 * world_area.max(1e-30)
        || !uv_area.is_finite()
        || !mean_dist.is_finite()
        || mean_dist > 1.5
    {
        return fallback_result(planar_uv, local);
    }
    Chart {
        tris: tris.to_vec(),
        local,
        uv,
        fallback: false,
    }
}

/// Per-triangle angular distortion `s1/s2 - 1` from the singular values of the 3D->UV map.
pub(crate) fn tri_distortion(p: [Vec3; 3], uv: [Vec2; 3]) -> f32 {
    let e1 = p[1] - p[0];
    let e2 = p[2] - p[0];
    let len = e1.length();
    if len < 1e-12 {
        return 0.0;
    }
    let xhat = e1 / len;
    let cr = e1.cross(e2);
    if cr.length_squared() < 1e-24 {
        return 0.0;
    }
    let nhat = cr.normalize();
    let yhat = nhat.cross(xhat);
    let x1 = len;
    let x2 = e2.dot(xhat);
    let y2 = e2.dot(yhat);
    let det = x1 * y2;
    if det.abs() < 1e-20 {
        return 0.0;
    }
    let du1 = uv[1] - uv[0];
    let du2 = uv[2] - uv[0];
    // Solve [x1 0; x2 y2] * [a b; d e] = [du1; du2].
    let a = du1.x / x1;
    let d = du1.y / x1;
    let b = (du2.x - a * x2) / y2;
    let e = (du2.y - d * x2) / y2;
    // Singular values of J = [[a, b], [d, e]].
    let tr = a * a + b * b + d * d + e * e;
    let dj = a * e - b * d;
    let disc = (tr * tr - 4.0 * dj * dj).max(0.0).sqrt();
    let l1 = 0.5 * (tr + disc);
    let l2 = 0.5 * (tr - disc);
    let s1 = l1.max(0.0).sqrt();
    let s2 = l2.max(0.0).sqrt();
    if s1 <= 1e-20 {
        return 0.0;
    }
    let ratio = if s2 > 1e-12 * s1 { s1 / s2 } else { 1.0e6 };
    ratio - 1.0
}

/// Re-solve a set of mesh triangles as one UV chart with the unwrapper's LSCM solver
/// (v1.10.0). The triangles are flattened in world units (the scale is set by an edge
/// length in 3D, so area is roughly preserved); returns the UVs of the triangle corners in
/// `tris` order (`tris.len() * 3` entries). Returns `None` when the chart cannot be
/// flattened (degenerate geometry, closed or non-disk chart).
pub fn reflatten_triangles(mesh: &Mesh, tris: &[usize]) -> Option<Vec<[f32; 2]>> {
    if tris.is_empty() {
        return None;
    }
    let geo = Geo::new(mesh);
    let trs: Vec<u32> = tris.iter().map(|&t| t as u32).collect();
    if trs.iter().any(|&t| t as usize >= geo.tri_count()) {
        return None;
    }
    // The same 64-iteration LSCM budget the unwrapper uses by default.
    let chart = flatten_chart(&geo, &trs, 64);
    if chart.fallback || chart.local.len() != trs.len() {
        return None;
    }
    let mut out = Vec::with_capacity(tris.len() * 3);
    for t in 0..trs.len() {
        let [a, b, c] = chart.local[t];
        for lv in [a, b, c] {
            let uv = *chart.uv.get(lv as usize)?;
            if !uv[0].is_finite() || !uv[1].is_finite() {
                return None;
            }
            out.push(uv);
        }
    }
    Some(out)
}

/// Convex hull (monotone chain) of 2D points, counter-clockwise, without repeated endpoint.
fn convex_hull(points: &[[f32; 2]]) -> Vec<Vec2> {
    let mut pts: Vec<Vec2> = points.iter().map(|p| Vec2::from_array(*p)).collect();
    pts.sort_by(|a, b| {
        a.x.partial_cmp(&b.x)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.y.partial_cmp(&b.y).unwrap_or(std::cmp::Ordering::Equal))
    });
    pts.dedup_by(|a, b| (*a - *b).length_squared() < 1e-16);
    if pts.len() < 3 {
        return pts;
    }
    let cross = |o: Vec2, a: Vec2, b: Vec2| (a.x - o.x) * (b.y - o.y) - (a.y - o.y) * (b.x - o.x);
    let mut lower: Vec<Vec2> = Vec::new();
    for &p in &pts {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], p) <= 0.0 {
            lower.pop();
        }
        lower.push(p);
    }
    let mut upper: Vec<Vec2> = Vec::new();
    for &p in pts.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], p) <= 0.0 {
            upper.pop();
        }
        upper.push(p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

/// Angle (radians) by which the island must be rotated so its bounding box has minimum area.
/// Tests every convex-hull edge direction; deterministic, 0 when the hull is degenerate.
pub(crate) fn best_bbox_rotation(uv: &[[f32; 2]]) -> f32 {
    let hull = convex_hull(uv);
    if hull.len() < 3 {
        return 0.0;
    }
    let mut best_area = f32::INFINITY;
    let mut best = 0.0f32;
    for i in 0..hull.len() {
        let a = hull[i];
        let b = hull[(i + 1) % hull.len()];
        let e = b - a;
        if e.length_squared() < 1e-18 {
            continue;
        }
        let angle = e.y.atan2(e.x);
        let (s, c) = angle.sin_cos();
        let mut lo = Vec2::splat(f32::INFINITY);
        let mut hi = Vec2::splat(f32::NEG_INFINITY);
        for &p in &hull {
            let q = Vec2::new(p.x * c + p.y * s, -p.x * s + p.y * c);
            lo = lo.min(q);
            hi = hi.max(q);
        }
        let area = (hi.x - lo.x).max(0.0) * (hi.y - lo.y).max(0.0);
        if area < best_area - 1e-12 {
            best_area = area;
            best = angle;
        }
    }
    best
}

/// Connected components of a triangle set over shared edges, in ascending triangle order.
fn chart_components(geo: &Geo, tris: &[u32]) -> Vec<Vec<u32>> {
    if tris.len() <= 1 {
        return vec![tris.to_vec()];
    }
    let mut edge_tris: HashMap<(u32, u32), Vec<u32>> = HashMap::new();
    for &t in tris {
        let [a, b, c] = geo.tri(t as usize);
        for (x, y) in [(a, b), (b, c), (c, a)] {
            edge_tris.entry(edge_key(x, y)).or_default().push(t);
        }
    }
    let mut adj: HashMap<u32, Vec<u32>> = HashMap::new();
    for list in edge_tris.values() {
        if list.len() >= 2 {
            for &a in list {
                for &b in list {
                    if a != b {
                        adj.entry(a).or_default().push(b);
                    }
                }
            }
        }
    }
    let mut seen: std::collections::HashSet<u32> =
        std::collections::HashSet::with_capacity(tris.len());
    let mut out: Vec<Vec<u32>> = Vec::new();
    let mut sorted: Vec<u32> = tris.to_vec();
    sorted.sort_unstable();
    for &start in &sorted {
        if !seen.insert(start) {
            continue;
        }
        let mut comp = Vec::new();
        let mut stack = vec![start];
        while let Some(t) = stack.pop() {
            comp.push(t);
            if let Some(nbs) = adj.get(&t) {
                for &nb in nbs {
                    if seen.insert(nb) {
                        stack.push(nb);
                    }
                }
            }
        }
        comp.sort_unstable();
        out.push(comp);
    }
    out
}

/// True when the chart is a topological disk: Euler characteristic `V - E + F == 1` for a
/// connected, orientable chart with one boundary loop. Anything else (closed sphere, torus
/// handle, several holes) cannot be flattened by LSCM without collapsing, so it is cut first.
fn is_disk(geo: &Geo, tris: &[u32]) -> bool {
    let mut verts: std::collections::HashSet<u32> = std::collections::HashSet::new();
    for &t in tris {
        for v in geo.tri(t as usize) {
            verts.insert(v);
        }
    }
    let edges = local_edge_counts(geo, tris).len() as i64;
    let chi = verts.len() as i64 + tris.len() as i64 - edges;
    chi == 1
}

/// Planar projection of one chart, marked as the fallback path.
fn planar_fallback_chart(geo: &Geo, tris: &[u32]) -> Chart {
    let (verts, uv) = planar_project(geo, tris);
    let mut index: HashMap<u32, u32> = HashMap::with_capacity(verts.len());
    for (i, v) in verts.iter().enumerate() {
        index.insert(*v, i as u32);
    }
    let local = tris
        .iter()
        .map(|&t| {
            let [a, b, c] = geo.tri(t as usize);
            [
                *index.get(&a).unwrap_or(&0),
                *index.get(&b).unwrap_or(&0),
                *index.get(&c).unwrap_or(&0),
            ]
        })
        .collect();
    Chart {
        tris: tris.to_vec(),
        local,
        uv,
        fallback: true,
    }
}

/// Flatten a chart into one or more disk islands: non-disk charts (closed surfaces, handles,
/// multi-hole charts) are split with planes and each part is solved recursively up to `depth`.
fn flatten_chart_cut(geo: &Geo, tris: &[u32], iterations: u32, depth: u32) -> Vec<Chart> {
    if tris.is_empty() {
        return Vec::new();
    }
    let comps = chart_components(geo, tris);
    if comps.len() > 1 {
        return comps
            .iter()
            .flat_map(|c| flatten_chart_cut(geo, c, iterations, depth))
            .collect();
    }
    // Large disk charts are split too: the conformal solve converges much faster and more
    // reliably on smaller charts, and the cut seams cost almost nothing.
    const MAX_CHART_TRIS: usize = 8000;
    if is_disk(geo, tris) && tris.len() <= MAX_CHART_TRIS {
        let ch = flatten_chart(geo, tris, iterations);
        if !ch.fallback || tris.len() <= 32 || depth == 0 {
            return vec![ch];
        }
        // The solve did not give a usable conformal map for this chart: cut it in two
        // and solve the halves instead of keeping a distorted planar projection.
        return match split_chart(geo, tris) {
            Some((a, b)) => {
                let mut out = flatten_chart_cut(geo, &a, iterations, depth - 1);
                out.extend(flatten_chart_cut(geo, &b, iterations, depth - 1));
                out
            }
            None => vec![ch],
        };
    }
    if depth == 0 {
        return vec![if is_disk(geo, tris) {
            flatten_chart(geo, tris, iterations)
        } else {
            planar_fallback_chart(geo, tris)
        }];
    }
    match split_chart(geo, tris) {
        Some((a, b)) => {
            let mut out = flatten_chart_cut(geo, &a, iterations, depth - 1);
            out.extend(flatten_chart_cut(geo, &b, iterations, depth - 1));
            out
        }
        None => {
            vec![planar_fallback_chart(geo, tris)]
        }
    }
}

/// Pack the flattened charts into the unit square.
fn pack_islands(charts: &[Chart], padding_uv: f32, rotate_to_fit: bool) -> (Vec<[f32; 2]>, f32) {
    // Per island: normalised raw uv per local vertex (origin at bbox min), width, height.
    struct Island {
        chart: usize,
        w: f32,
        h: f32,
        uv: Vec<[f32; 2]>,
    }
    let mut islands: Vec<Island> = Vec::with_capacity(charts.len());
    for (ci, ch) in charts.iter().enumerate() {
        let mut lo = Vec2::splat(f32::INFINITY);
        let mut hi = Vec2::splat(f32::NEG_INFINITY);
        for uv in &ch.uv {
            let q = Vec2::from_array(*uv);
            lo = lo.min(q);
            hi = hi.max(q);
        }
        let mut uv: Vec<[f32; 2]> = ch.uv.iter().map(|p| [p[0] - lo.x, p[1] - lo.y]).collect();
        // Align the island to its minimum-area bounding rectangle (the best hull-edge angle)
        // so shelf packing does not waste atlas space on arbitrarily rotated charts. When
        // rotate_to_fit is off the solved orientation is kept as is.
        if rotate_to_fit {
            let angle = best_bbox_rotation(&uv);
            if angle.abs() > 1e-6 {
                let (s, c) = angle.sin_cos();
                let mut rlo = Vec2::splat(f32::INFINITY);
                let mut rot: Vec<Vec2> = Vec::with_capacity(uv.len());
                for p in &uv {
                    let q = Vec2::new(p[0] * c + p[1] * s, -p[0] * s + p[1] * c);
                    rlo = rlo.min(q);
                    rot.push(q);
                }
                for (p, q) in uv.iter_mut().zip(rot.iter()) {
                    *p = [q[0] - rlo.x, q[1] - rlo.y];
                }
            }
        }
        let mut lo = Vec2::splat(f32::INFINITY);
        let mut hi = Vec2::splat(f32::NEG_INFINITY);
        for q in &uv {
            let v = Vec2::from_array(*q);
            lo = lo.min(v);
            hi = hi.max(v);
        }
        let w = (hi.x - lo.x).max(0.0);
        let h = (hi.y - lo.y).max(0.0);
        let (w, h) = if h > w && rotate_to_fit {
            // Rotate 90 degrees so islands are wider than tall for tidy shelves.
            for p in uv.iter_mut() {
                let (x, y) = (p[0], p[1]);
                *p = [h - y, x];
            }
            (h, w)
        } else {
            (w, h)
        };
        islands.push(Island {
            chart: ci,
            w,
            h,
            uv,
        });
    }
    // Deterministic shelf order: tallest first, then widest, then chart index.
    let mut order: Vec<usize> = (0..islands.len()).collect();
    order.sort_by(|&a, &b| {
        let ia = &islands[a];
        let ib = &islands[b];
        ib.h.partial_cmp(&ia.h)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(ib.w.partial_cmp(&ia.w).unwrap_or(std::cmp::Ordering::Equal))
            .then(a.cmp(&b))
    });

    let pack = |scale: f32, pad: f32| -> Option<Vec<(f32, f32)>> {
        let mut places = vec![(0.0f32, 0.0f32); islands.len()];
        let mut x = pad;
        let mut y = pad;
        let mut shelf_h = 0.0f32;
        let limit = 1.0f32;
        for &i in &order {
            let isl = &islands[i];
            let w = isl.w * scale;
            let h = isl.h * scale;
            if x + w + pad > limit + 1e-7 {
                x = pad;
                y += shelf_h + pad;
                shelf_h = 0.0;
            }
            if x + w + pad > limit + 1e-7 || y + h + pad > limit + 1e-7 {
                return None;
            }
            places[i] = (x, y);
            x += w + pad;
            shelf_h = shelf_h.max(h);
        }
        Some(places)
    };

    let total_raw: f64 = islands.iter().map(|i| i.w as f64 * i.h as f64).sum::<f64>();
    let max_dim = islands.iter().map(|i| i.w.max(i.h)).fold(0.0f32, f32::max);
    let pad = padding_uv.clamp(0.0, 0.5);
    let usable = (1.0 - 2.0 * pad).max(0.0);
    let mut hi = if total_raw > 1e-30 {
        (usable as f64 * usable as f64 / total_raw).sqrt() as f32
    } else {
        1.0
    };
    if max_dim > 1e-12 {
        hi = hi.min(usable / max_dim).max(0.0);
    }
    let mut best_scale = 0.0f32;
    let mut best_pad = pad;
    if pack(hi, pad).is_some() {
        best_scale = hi;
    } else {
        let mut lo = 0.0f32;
        let mut high = hi;
        for _ in 0..48 {
            let mid = 0.5 * (lo + high);
            if pack(mid, pad).is_some() {
                lo = mid;
                best_scale = mid;
            } else {
                high = mid;
            }
            if high - lo <= 1e-7 {
                break;
            }
        }
    }
    if best_scale <= 0.0 && pad > 0.0 {
        // Very large padding with many islands: drop the padding only as far as needed.
        let mut p = pad;
        for _ in 0..20 {
            p *= 0.5;
            let mut lo = 0.0f32;
            let mut high = hi.max(1e-6);
            let mut ok = 0.0f32;
            if pack(high, p).is_some() {
                ok = high;
            } else {
                for _ in 0..40 {
                    let mid = 0.5 * (lo + high);
                    if pack(mid, p).is_some() {
                        lo = mid;
                        ok = mid;
                    } else {
                        high = mid;
                    }
                }
            }
            if ok > 0.0 {
                best_scale = ok;
                best_pad = p;
                break;
            }
        }
    }
    let places = pack(best_scale, best_pad).unwrap_or_else(|| vec![(0.0, 0.0); islands.len()]);

    // Assemble per-chart packed UVs and compute island areas in the same pass.
    let mut chart_uv: Vec<Vec<[f32; 2]>> = vec![Vec::new(); charts.len()];
    for &i in &order {
        let isl = &islands[i];
        let (px, py) = places[i];
        let uv: Vec<[f32; 2]> = isl
            .uv
            .iter()
            .map(|p| {
                [
                    (px + p[0] * best_scale).clamp(0.0, 1.0),
                    (py + p[1] * best_scale).clamp(0.0, 1.0),
                ]
            })
            .collect();
        chart_uv[isl.chart] = uv;
    }
    (chart_uv.concat(), best_scale)
}

/// Unwrap `mesh` into a UV layout. Deterministic; see the module docs for the algorithm.
pub fn unwrap_mesh(mesh: &Mesh, opts: &UvOptions) -> Result<UvLayout, String> {
    unwrap_mesh_with_seams(mesh, opts, &[])
}

/// Unwrap `mesh` from automatic angle seams plus manually painted seam segments. A painted
/// seam segment must match a mesh edge (both world endpoints within 1e-3 units): that edge
/// always becomes a seam, and every other edge still follows `opts.angle_deg`.
pub fn unwrap_mesh_with_seams(
    mesh: &Mesh,
    opts: &UvOptions,
    seams: &[[[f32; 3]; 2]],
) -> Result<UvLayout, String> {
    opts.validate()?;
    if mesh.positions.is_empty() || mesh.indices.len() < 3 {
        return Err("cannot unwrap an empty mesh".to_owned());
    }
    if !mesh.indices.len().is_multiple_of(3) {
        return Err("mesh indices are not a triangle list".to_owned());
    }
    let start = Instant::now();
    let geo = Geo::new(mesh);
    let ntri = geo.tri_count();
    let edges = build_edges(&geo, (0..ntri as u32).map(|t| (t, true)));
    let painted = painted_seam_set(seams);
    let charts_tris = grow_charts(&geo, &edges, opts.angle_deg, &painted);
    // Flatten charts, in parallel when there is more than one.
    let nthreads = gouge_core::threads::count().min(charts_tris.len()).max(1);
    let flatten_all = |part: &[(usize, &Vec<u32>)]| -> Vec<Chart> {
        part.iter()
            .flat_map(|(_, tris)| flatten_chart_cut(&geo, tris, opts.iterations, 12))
            .collect()
    };
    let charts: Vec<Chart> = if nthreads <= 1 {
        flatten_all(
            &charts_tris
                .iter()
                .enumerate()
                .collect::<Vec<(usize, &Vec<u32>)>>(),
        )
    } else {
        // Balance charts over threads by triangle count.
        let mut buckets: Vec<Vec<(usize, &Vec<u32>)>> = vec![Vec::new(); nthreads];
        let mut load = vec![0usize; nthreads];
        let mut idx_sorted: Vec<usize> = (0..charts_tris.len()).collect();
        idx_sorted.sort_by_key(|&i| std::cmp::Reverse(charts_tris[i].len()));
        for i in idx_sorted {
            let slot = (0..nthreads).min_by_key(|&s| (load[s], s)).unwrap_or(0);
            load[slot] += charts_tris[i].len();
            buckets[slot].push((i, &charts_tris[i]));
        }
        let mut parts: Vec<Option<Vec<Chart>>> = (0..nthreads).map(|_| None).collect();
        std::thread::scope(|scope| {
            let handles: Vec<_> = buckets
                .iter()
                .enumerate()
                .map(|(slot, part)| {
                    let f = &flatten_all;
                    scope.spawn(move || (slot, f(part)))
                })
                .collect();
            for h in handles {
                if let Ok((slot, res)) = h.join() {
                    parts[slot] = Some(res);
                }
            }
        });
        parts.into_iter().flatten().flatten().collect()
    };

    // Pack islands and collect per-corner UVs.
    let padding_uv = opts.padding_px / opts.atlas_size as f32;
    let (packed_uv, _) = pack_islands(&charts, padding_uv, opts.rotate_to_fit);
    let mut uvs: Vec<[f32; 2]> = vec![[0.0, 0.0]; ntri * 3];
    let mut offset = 0usize;
    for ch in charts.iter() {
        let cuv = &packed_uv[offset..offset + ch.uv.len()];
        offset += ch.uv.len();
        for (ti, tri) in ch.local.iter().enumerate() {
            let t = ch.tris[ti] as usize;
            for (c, lv) in tri.iter().enumerate() {
                uvs[t * 3 + c] = cuv[*lv as usize];
            }
        }
    }

    // Island and layout measurements from the packed UVs.
    let mut islands: Vec<UvIsland> = Vec::with_capacity(charts.len());
    let mut total_world = 0.0f64;
    let mut total_uv = 0.0f64;
    let mut sum_dist_w = 0.0f64;
    let mut max_dist = 0.0f32;
    let mut sum_density_w = 0.0f64;
    let mut dens_min = f32::INFINITY;
    let mut dens_max = 0.0f32;
    let mut fallback_islands = 0usize;
    for (ci, ch) in charts.iter().enumerate() {
        let mut w_area = 0.0f64;
        let mut u_area = 0.0f64;
        let mut dist_w = 0.0f64;
        let mut i_max = 0.0f32;
        let mut lo = Vec2::splat(f32::INFINITY);
        let mut hi = Vec2::splat(f32::NEG_INFINITY);
        for &t_u32 in &ch.tris {
            let t = t_u32 as usize;
            let [a, b, c] = geo.tri(t);
            let p = [geo.p(a), geo.p(b), geo.p(c)];
            let uv = [
                Vec2::from_array(uvs[t * 3]),
                Vec2::from_array(uvs[t * 3 + 1]),
                Vec2::from_array(uvs[t * 3 + 2]),
            ];
            let wa = geo.tri_area[t] as f64;
            let ua = 0.5
                * ((uv[1].x - uv[0].x) as f64 * (uv[2].y - uv[0].y) as f64
                    - (uv[2].x - uv[0].x) as f64 * (uv[1].y - uv[0].y) as f64)
                    .abs();
            w_area += wa;
            u_area += ua;
            // Sliver triangles with almost no area have no meaningful angle distortion;
            // leave them out of the distortion numbers so one collapsed corner cannot
            // dominate the maximum.
            if wa > 1e-10 && ua > 1e-12 {
                let d = tri_distortion(p, uv);
                dist_w += d as f64 * wa;
                i_max = i_max.max(d);
            }
            for q in uv {
                lo = lo.min(q);
                hi = hi.max(q);
            }
        }
        let dist = if w_area > 0.0 {
            (dist_w / w_area) as f32
        } else {
            0.0
        };
        let density = if w_area > 0.0 && u_area > 0.0 {
            opts.atlas_size as f32 * (u_area / w_area).sqrt() as f32
        } else {
            0.0
        };
        if ch.fallback {
            fallback_islands += 1;
        }
        islands.push(UvIsland {
            index: ci,
            triangles: ch.tris.len(),
            world_area: w_area as f32,
            uv_area: u_area as f32,
            bbox: [lo.x, lo.y, hi.x, hi.y],
            angle_distortion: dist,
            texel_density: density,
            fallback: ch.fallback,
            tile: 0,
            tiles: Vec::new(),
        });
        total_world += w_area;
        total_uv += u_area;
        sum_dist_w += dist_w;
        max_dist = max_dist.max(i_max);
        sum_density_w += density as f64 * w_area;
        if density > 0.0 {
            dens_min = dens_min.min(density);
            dens_max = dens_max.max(density);
        }
    }
    if dens_min.is_infinite() {
        dens_min = 0.0;
    }
    let mut tri_island: Vec<u32> = vec![0; ntri];
    for (ci, ch) in charts.iter().enumerate() {
        for &t in &ch.tris {
            if (t as usize) < ntri {
                tri_island[t as usize] = ci as u32;
            }
        }
    }
    let ms = start.elapsed().as_secs_f64() * 1000.0;
    Ok(UvLayout {
        uvs,
        islands,
        tri_island,
        active_tile: 0,
        rotate_to_fit: opts.rotate_to_fit,
        atlas_size: opts.atlas_size,
        angle_deg: opts.angle_deg,
        padding_px: opts.padding_px,
        angle_distortion: if total_world > 0.0 {
            (sum_dist_w / total_world) as f32
        } else {
            0.0
        },
        max_angle_distortion: max_dist,
        texel_density: if total_world > 0.0 {
            (sum_density_w / total_world) as f32
        } else {
            0.0
        },
        texel_density_min: dens_min,
        texel_density_max: dens_max,
        coverage: total_uv as f32,
        vertices: mesh.positions.len(),
        triangles: ntri,
        fallback_islands,
        ms,
    })
}
