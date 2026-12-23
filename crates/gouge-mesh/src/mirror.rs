//! Mirrored UV island detection for bake reuse (v1.10.0).
//!
//! A mirrored island pair is two UV islands whose triangles are mirror copies of each other
//! across an axis-aligned plane (X, Y or Z) and whose UVs are mirrored across a UV axis
//! (U or V). The UV bake can shade one island of the pair (the *source*) and fill the other
//! (the *target*) by sampling the source buffer at mirrored texel positions, instead of
//! running the expensive AO / curvature / normal shading a second time. Tangent-space normal
//! maps flip the X channel for a U mirror and the Y channel for a V mirror; object-space
//! normals flip their mirrored world axis. All other maps are copied.

use crate::uv_edit::{island_triangles, tri_island_valid};
use crate::Mesh;
use glam::{Vec2, Vec3};
use gouge_core::UvLayout;
use std::collections::HashMap;

/// World axis of the mirror plane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MirrorAxis {
    X,
    Y,
    Z,
}

impl MirrorAxis {
    pub fn name(self) -> &'static str {
        match self {
            MirrorAxis::X => "x",
            MirrorAxis::Y => "y",
            MirrorAxis::Z => "z",
        }
    }

    pub fn index(self) -> usize {
        match self {
            MirrorAxis::X => 0,
            MirrorAxis::Y => 1,
            MirrorAxis::Z => 2,
        }
    }
}

/// UV axis across which the two islands are mirrored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UvMirror {
    /// `u_a + u_b` is constant and `v` is equal: the island is flipped left-to-right.
    U,
    /// `v_a + v_b` is constant and `u` is equal: the island is flipped bottom-to-top.
    V,
}

impl UvMirror {
    pub fn name(self) -> &'static str {
        match self {
            UvMirror::U => "u",
            UvMirror::V => "v",
        }
    }
}

/// One detected mirrored island pair. `source_island` keeps its bake; `target_island` is
/// filled from it.
#[derive(Clone, Debug)]
pub struct MirrorPair {
    pub source_island: usize,
    pub target_island: usize,
    pub axis: MirrorAxis,
    pub uv_flip: UvMirror,
    pub triangles: usize,
    /// True when both islands sit in the same single UDIM tile, so the source and target
    /// texels live in the same tile buffer and can be reused.
    pub same_tile: bool,
    /// `(target_triangle, source_triangle, src_corner_for_target_corner)` for every triangle
    /// of the target island, in ascending target triangle order.
    pub tri_map: Vec<(usize, usize, [usize; 3])>,
}

#[derive(Clone)]
struct IslandInfo {
    tris: Vec<usize>,
    verts: Vec<u32>,
    /// UV of each vertex within the island (`None` when the vertex has several UVs there).
    uv: HashMap<u32, Option<[f32; 2]>>,
    bbox: [Vec3; 2],
}

fn island_info(mesh: &Mesh, uv: &UvLayout, island: usize) -> Option<IslandInfo> {
    let tris = island_triangles(uv, island);
    if tris.is_empty() {
        return None;
    }
    let mut verts: Vec<u32> = Vec::new();
    let mut seen: HashMap<u32, ()> = HashMap::new();
    let mut uvs: HashMap<u32, Option<[f32; 2]>> = HashMap::new();
    let mut lo = Vec3::splat(f32::INFINITY);
    let mut hi = Vec3::splat(f32::NEG_INFINITY);
    for &t in &tris {
        for k in 0..3 {
            let v = mesh.indices[t * 3 + k];
            if seen.insert(v, ()).is_none() {
                verts.push(v);
            }
            let p = Vec3::from_array(mesh.positions[v as usize]);
            lo = lo.min(p);
            hi = hi.max(p);
            let c = [uv.uvs[t * 3 + k][0], uv.uvs[t * 3 + k][1]];
            if !c[0].is_finite() || !c[1].is_finite() {
                return None;
            }
            let e = uvs.entry(v).or_insert(Some(c));
            if let Some(prev) = e {
                if (prev[0] - c[0]).abs() > 1e-5 || (prev[1] - c[1]).abs() > 1e-5 {
                    *e = None;
                }
            }
        }
    }
    Some(IslandInfo {
        tris,
        verts,
        uv: uvs,
        bbox: [lo, hi],
    })
}

fn quant(p: Vec3, inv: f32) -> [i64; 3] {
    [
        (p.x * inv).round() as i64,
        (p.y * inv).round() as i64,
        (p.z * inv).round() as i64,
    ]
}

fn find_pair(
    mesh: &Mesh,
    uv: &UvLayout,
    a_isl: usize,
    a: &IslandInfo,
    b_isl: usize,
    b: &IslandInfo,
) -> Option<MirrorPair> {
    if a.tris.len() != b.tris.len() || a.verts.len() != b.verts.len() {
        return None;
    }
    let diag = (a.bbox[1] - a.bbox[0])
        .max(b.bbox[1] - b.bbox[0])
        .length()
        .max(1e-6);
    let inv = 1.0 / (diag * 1e-4);
    let mut b_pos: HashMap<[i64; 3], u32> = HashMap::with_capacity(b.verts.len());
    for &v in &b.verts {
        b_pos
            .entry(quant(Vec3::from_array(mesh.positions[v as usize]), inv))
            .or_insert(v);
    }
    // b triangles keyed by their sorted vertex triple.
    let mut b_tris: HashMap<[u32; 3], usize> = HashMap::with_capacity(b.tris.len());
    for &t in &b.tris {
        let mut key = [
            mesh.indices[t * 3],
            mesh.indices[t * 3 + 1],
            mesh.indices[t * 3 + 2],
        ];
        key.sort_unstable();
        b_tris.insert(key, t);
    }
    for axis in [MirrorAxis::X, MirrorAxis::Y, MirrorAxis::Z] {
        let ai = axis.index();
        let c = (a.bbox[0][ai] + a.bbox[1][ai] + b.bbox[0][ai] + b.bbox[1][ai]) * 0.25;
        let mut map: HashMap<u32, u32> = HashMap::with_capacity(a.verts.len());
        let mut ok = true;
        for &va in &a.verts {
            let pa = mesh.positions[va as usize];
            let mut q = Vec3::from_array(pa);
            q[ai] = 2.0 * c - q[ai];
            match b_pos.get(&quant(q, inv)) {
                Some(&vb) => {
                    // Refine: the 3D distance between the mirrored point and the match must be tiny.
                    let pb = Vec3::from_array(mesh.positions[vb as usize]);
                    if (pb - q).length() > diag * 5e-4 + 1e-5 {
                        ok = false;
                        break;
                    }
                    map.insert(va, vb);
                }
                None => {
                    ok = false;
                    break;
                }
            }
        }
        if !ok || map.len() != a.verts.len() {
            continue;
        }
        // Triangle correspondence.
        let mut tri_map: Vec<(usize, usize, [usize; 3])> = Vec::with_capacity(b.tris.len());
        let mut used: HashMap<usize, ()> = HashMap::new();
        for &ta in &a.tris {
            let va = [
                mesh.indices[ta * 3],
                mesh.indices[ta * 3 + 1],
                mesh.indices[ta * 3 + 2],
            ];
            let vb_each = |k: usize| map.get(&va[k]).copied();
            let (Some(x), Some(y), Some(z)) = (vb_each(0), vb_each(1), vb_each(2)) else {
                ok = false;
                break;
            };
            let mut key = [x, y, z];
            key.sort_unstable();
            let Some(&tb) = b_tris.get(&key) else {
                ok = false;
                break;
            };
            if used.insert(tb, ()).is_some() {
                ok = false;
                break;
            }
            // Corner of the target triangle for each corner of the source triangle.
            let mut corner_of_b = [usize::MAX; 3];
            for k in 0..3 {
                let want = [x, y, z][k];
                for j in 0..3 {
                    if mesh.indices[tb * 3 + j] == want {
                        corner_of_b[k] = j;
                    }
                }
            }
            if corner_of_b.contains(&usize::MAX) {
                ok = false;
                break;
            }
            // target corner j -> source corner k.
            let mut src_for_tgt = [usize::MAX; 3];
            for k in 0..3 {
                src_for_tgt[corner_of_b[k]] = k;
            }
            if src_for_tgt.contains(&usize::MAX) {
                ok = false;
                break;
            }
            tri_map.push((tb, ta, src_for_tgt));
        }
        if !ok || tri_map.len() != b.tris.len() {
            continue;
        }
        tri_map.sort_by_key(|e| e.0);
        // UV correspondence: every mapped vertex pair must satisfy one axis reflection.
        let mut ua: Vec<(u32, u32, Vec2)> = Vec::with_capacity(map.len());
        let mut uv_ok = true;
        for (&va, &vb) in &map {
            let (Some(Some(pa)), Some(Some(_pb))) = (a.uv.get(&va), b.uv.get(&vb)) else {
                uv_ok = false;
                break;
            };
            ua.push((va, vb, Vec2::from_array(*pa)));
        }
        if !uv_ok {
            continue;
        }
        // UV correspondence: every mapped vertex pair must be a reflection in U (u sums
        // constant, v equal) or in V (v sums constant, u equal).
        let (_, _, p0) = ua[0];
        let p0b = Vec2::from_array(b.uv.get(&ua[0].1).and_then(|o| *o).unwrap_or([0.0; 2]));
        let k_sum_u = p0.x + p0b.x;
        let k_sum_v = p0.y + p0b.y;
        let u_mirror = ua.iter().all(|(_, vb, pa)| {
            let pb = Vec2::from_array(b.uv.get(vb).and_then(|o| *o).unwrap_or([0.0; 2]));
            (pa.y - pb.y).abs() <= 1e-3 && (pa.x + pb.x - k_sum_u).abs() <= 1e-3
        });
        let v_mirror = ua.iter().all(|(_, vb, pa)| {
            let pb = Vec2::from_array(b.uv.get(vb).and_then(|o| *o).unwrap_or([0.0; 2]));
            (pa.x - pb.x).abs() <= 1e-3 && (pa.y + pb.y - k_sum_v).abs() <= 1e-3
        });
        let uv_flip = if u_mirror {
            UvMirror::U
        } else if v_mirror {
            UvMirror::V
        } else {
            continue;
        };
        let ta = uv.islands[a_isl].island_tiles();
        let tb = uv.islands[b_isl].island_tiles();
        let same_tile = ta.len() == 1 && tb.len() == 1 && ta[0] == tb[0];
        return Some(MirrorPair {
            source_island: a_isl,
            target_island: b_isl,
            axis,
            uv_flip,
            triangles: b.tris.len(),
            same_tile,
            tri_map,
        });
    }
    None
}

/// Detect mirrored UV island pairs (v1.10.0). Islands are paired at most once: a pair is
/// reported with the lower island index as `source_island`. Pairs are found by matching the
/// islands' 3D vertex sets under an X, Y or Z mirror plane and checking that their per-vertex
/// UVs are mirrored across U or V. `uv` must match `mesh` and have a valid triangle-to-island
/// map; otherwise the result is empty.
pub fn detect_mirror_pairs(mesh: &Mesh, uv: &UvLayout) -> Vec<MirrorPair> {
    if !uv.matches_mesh(mesh.positions.len(), mesh.triangle_count()) || !tri_island_valid(uv) {
        return Vec::new();
    }
    let n = uv.islands.len();
    let infos: Vec<Option<IslandInfo>> = (0..n).map(|i| island_info(mesh, uv, i)).collect();
    let mut used = vec![false; n];
    let mut pairs = Vec::new();
    for a in 0..n {
        if used[a] {
            continue;
        }
        let Some(ia) = &infos[a] else { continue };
        for b in (a + 1)..n {
            if used[b] {
                continue;
            }
            let Some(ib) = &infos[b] else { continue };
            if let Some(p) = find_pair(mesh, uv, a, ia, b, ib) {
                used[a] = true;
                used[b] = true;
                pairs.push(p);
                break;
            }
        }
    }
    pairs
}
