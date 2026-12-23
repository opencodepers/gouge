//! Hand UV editing for v1.8.0: island detection, island move / rotate / scale with snapping,
//! repacking with a margin and rotate-to-fit control, UDIM tile assignment and per-edge seam
//! picking.
//!
//! Everything here operates on a `UvLayout` (the stored layout of one UV set) and is
//! deterministic. UVs are local to the UDIM tile of their island (`[0, 1]^2`); the tile
//! index lives on each island and the triangle-to-island map lives in `UvLayout::tri_island`.

use crate::uv::best_bbox_rotation;
use crate::Mesh;
use glam::{Vec2, Vec3};
use gouge_core::uv::{MAX_PADDING, MAX_UDIM_TILES};
use gouge_core::UvLayout;
use std::collections::HashMap;

/// A single island transform applied around the island's bounding-box centre.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum IslandEdit {
    /// Translate by `(du, dv)` in tile units.
    Move { du: f32, dv: f32 },
    /// Rotate counter-clockwise by `deg` degrees around the island centre.
    Rotate { deg: f32 },
    /// Scale by `factor` around the island centre.
    Scale { factor: f32 },
}

/// Result of one island edit.
#[derive(Clone, Debug)]
pub struct IslandEditResult {
    pub island: usize,
    /// Island bounds `[u0, v0, u1, v1]` before the edit.
    pub bbox_before: [f32; 4],
    /// Island bounds after the edit.
    pub bbox_after: [f32; 4],
    /// True when a snap grid was applied.
    pub snapped: bool,
}

/// Packing settings for [`repack_uv`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UvPackOptions {
    /// Island padding (packing margin) in atlas pixels (0 to 32).
    pub margin_px: f32,
    /// Rotate each island to its minimum-area rectangle and turn tall islands sideways.
    pub rotate_to_fit: bool,
}

impl Default for UvPackOptions {
    fn default() -> Self {
        Self {
            margin_px: 2.0,
            rotate_to_fit: true,
        }
    }
}

impl UvPackOptions {
    pub fn validate(&self, atlas_size: u32) -> Result<(), String> {
        if atlas_size == 0 {
            return Err("atlas size must be positive".to_owned());
        }
        if !(self.margin_px.is_finite() && (0.0..=MAX_PADDING).contains(&self.margin_px)) {
            return Err(format!(
                "pack margin {:.1} is outside 0..={MAX_PADDING} pixels",
                self.margin_px
            ));
        }
        Ok(())
    }
}

/// Summary of a repack. `fill_ratio` is the mean covered fraction over the used tiles
/// (1.0 means a tile is fully covered).
#[derive(Clone, Debug)]
pub struct UvPackStats {
    pub tiles: Vec<u32>,
    pub islands: usize,
    pub fill_ratio: f32,
    pub atlas_size: u32,
    pub rotate_to_fit: bool,
}

/// A picked mesh edge for a seam.
#[derive(Clone, Debug)]
pub struct SeamPick {
    pub triangle: usize,
    /// Vertex indices of the picked edge.
    pub edge: [u32; 2],
    /// Edge slot in the triangle: 0 = v0-v1, 1 = v1-v2, 2 = v2-v0.
    pub edge_slot: usize,
    /// World-space endpoints of the edge.
    pub points: [[f32; 3]; 2],
    pub midpoint: [f32; 3],
    pub length: f32,
}

/// True when `uv.tri_island` is present, has one entry per triangle and every entry points
/// at an existing island.
pub fn tri_island_valid(uv: &UvLayout) -> bool {
    let ntri = uv.triangles;
    uv.tri_island.len() == ntri
        && uv
            .tri_island
            .iter()
            .all(|&i| (i as usize) < uv.islands.len())
}

/// Returns true when the layout already has a valid triangle-to-island map; otherwise derives
/// it from UV connectivity (two triangles sharing a mesh edge belong to the same island when
/// the UVs at both shared corners agree within 1e-6) and stores it. When the derived
/// components cannot be matched to the stored islands, every triangle is assigned to island 0
/// and false is returned.
pub fn ensure_tri_island(mesh: &Mesh, uv: &mut UvLayout) -> bool {
    if tri_island_valid(uv) && uv.triangles == mesh.triangle_count() {
        return true;
    }
    let ntri = mesh.triangle_count().min(uv.triangles);
    if ntri == 0 || uv.islands.is_empty() || uv.uvs.len() < ntri * 3 {
        uv.tri_island = vec![0; mesh.triangle_count()];
        return false;
    }
    // Union-find over triangles.
    let mut parent: Vec<u32> = (0..ntri as u32).collect();
    fn find(parent: &mut [u32], mut x: u32) -> u32 {
        while parent[x as usize] != x {
            parent[x as usize] = parent[parent[x as usize] as usize];
            x = parent[x as usize];
        }
        x
    }
    fn union(parent: &mut [u32], a: u32, b: u32) {
        let (ra, rb) = (find(parent, a), find(parent, b));
        if ra != rb {
            let (lo, hi) = if ra < rb { (ra, rb) } else { (rb, ra) };
            parent[hi as usize] = lo;
        }
    }
    let q = |v: f32| -> i64 { (v as f64 * 1e6).round() as i64 };
    // Key: canonical edge (lo vertex, hi vertex) plus the quantised UVs at those two
    // vertices, ordered by the canonical vertex order.
    type EdgeUvKey = ((u32, u32), [i64; 2], [i64; 2]);
    let mut edges: HashMap<EdgeUvKey, Vec<u32>> = HashMap::new();
    for t in 0..ntri {
        let idx = &mesh.indices[t * 3..t * 3 + 3];
        let corners = [
            (*idx.first().unwrap_or(&0), uv.uvs[t * 3]),
            (idx[1], uv.uvs[t * 3 + 1]),
            (idx[2], uv.uvs[t * 3 + 2]),
        ];
        for (x, y) in [(0usize, 1usize), (1, 2), (2, 0)] {
            let (va, uva) = corners[x];
            let (vb, uvb) = corners[y];
            let key = if va <= vb {
                ((va, vb), [q(uva[0]), q(uva[1])], [q(uvb[0]), q(uvb[1])])
            } else {
                ((vb, va), [q(uvb[0]), q(uvb[1])], [q(uva[0]), q(uva[1])])
            };
            edges.entry(key).or_default().push(t as u32);
        }
    }
    for list in edges.values() {
        for w in list.windows(2) {
            union(&mut parent, w[0], w[1]);
        }
    }
    // Components, ordered by their smallest triangle; triangles inside sorted ascending.
    let mut comp_map: HashMap<u32, Vec<u32>> = HashMap::new();
    for t in 0..ntri as u32 {
        let r = find(&mut parent, t);
        comp_map.entry(r).or_default().push(t);
    }
    let mut comps: Vec<Vec<u32>> = comp_map.into_values().collect();
    for c in comps.iter_mut() {
        c.sort_unstable();
    }
    comps.sort_by_key(|c| c[0]);
    // Match components to stored islands by index order and triangle count.
    let mut island_order: Vec<usize> = (0..uv.islands.len()).collect();
    island_order.sort_by_key(|&i| uv.islands[i].index);
    let mut counts_comp: Vec<usize> = comps.iter().map(|c| c.len()).collect();
    let mut counts_isl: Vec<usize> = island_order
        .iter()
        .map(|&i| uv.islands[i].triangles)
        .collect();
    counts_comp.sort_unstable();
    counts_isl.sort_unstable();
    if comps.len() == uv.islands.len() && counts_comp == counts_isl {
        let mut map = vec![0u32; ntri];
        for (comp, &isl) in comps.iter().zip(island_order.iter()) {
            for &t in comp {
                map[t as usize] = isl as u32;
            }
        }
        if ntri < mesh.triangle_count() {
            map.resize(mesh.triangle_count(), 0);
        }
        uv.tri_island = map;
        true
    } else {
        uv.tri_island = vec![0; mesh.triangle_count()];
        false
    }
}

/// Triangles of one island (empty when the triangle-to-island map is missing).
pub fn island_triangles(uv: &UvLayout, island: usize) -> Vec<usize> {
    if island >= uv.islands.len() || uv.tri_island.len() != uv.triangles {
        return Vec::new();
    }
    uv.tri_island
        .iter()
        .enumerate()
        .filter(|(_, &i)| i as usize == island)
        .map(|(t, _)| t)
        .collect()
}

fn recompute_coverage(uv: &mut UvLayout) {
    let tiles = uv.tiles_used();
    if tiles.is_empty() {
        uv.coverage = 0.0;
        return;
    }
    let mut sum = 0.0f64;
    for tile in &tiles {
        let area: f64 = uv
            .islands
            .iter()
            .filter(|i| i.tile == *tile)
            .map(|i| i.uv_area as f64)
            .sum();
        sum += area;
    }
    uv.coverage = (sum / tiles.len() as f64) as f32;
}

/// Recompute the measurements of one island (bbox, UV area, texel density) from the UVs of
/// its triangles.
fn refresh_island(uv: &mut UvLayout, island: usize) {
    if island >= uv.islands.len() || uv.tri_island.len() != uv.triangles {
        return;
    }
    let mut lo = Vec2::splat(f32::INFINITY);
    let mut hi = Vec2::splat(f32::NEG_INFINITY);
    let mut area = 0.0f64;
    for (t, &i) in uv.tri_island.iter().enumerate() {
        if i as usize != island {
            continue;
        }
        let a = Vec2::from_array(uv.uvs[t * 3]);
        let b = Vec2::from_array(uv.uvs[t * 3 + 1]);
        let c = Vec2::from_array(uv.uvs[t * 3 + 2]);
        lo = lo.min(a).min(b).min(c);
        hi = hi.max(a).max(b).max(c);
        area += 0.5
            * ((b.x - a.x) as f64 * (c.y - a.y) as f64 - (c.x - a.x) as f64 * (b.y - a.y) as f64)
                .abs();
    }
    if !lo.x.is_finite() || !hi.x.is_finite() {
        return;
    }
    let isl = &mut uv.islands[island];
    isl.bbox = [lo.x, lo.y, hi.x, hi.y];
    isl.uv_area = area as f32;
    isl.texel_density = if isl.world_area > 0.0 && area > 0.0 {
        uv.atlas_size as f32 * (area as f32 / isl.world_area).sqrt()
    } else {
        0.0
    };
}

/// Move, rotate or scale one UV island around its bounding-box centre. `snap` is a UV grid
/// step (0 disables snapping): after the edit the island is translated so its bbox minimum
/// lands on the nearest multiple of `snap`. UVs stay local to the island's tile, clamped to
/// `[0, 1]`. Updates the island bbox, UV area, texel density and the layout coverage.
pub fn edit_island(
    uv: &mut UvLayout,
    island: usize,
    edit: IslandEdit,
    snap: f32,
) -> Result<IslandEditResult, String> {
    if island >= uv.islands.len() {
        return Err(format!(
            "UV island {island} is out of range (the layout has {} island(s))",
            uv.islands.len()
        ));
    }
    if !tri_island_valid(uv) {
        return Err(
            "the UV layout has no triangle-to-island map: unwrap or repack first".to_owned(),
        );
    }
    if !(snap.is_finite() && snap >= 0.0) {
        return Err("UV snap step must be a finite number >= 0".to_owned());
    }
    match edit {
        IslandEdit::Move { du, dv } if !(du.is_finite() && dv.is_finite()) => {
            return Err("UV move offsets must be finite numbers".to_owned());
        }
        IslandEdit::Rotate { deg } if !deg.is_finite() => {
            return Err("UV rotation angle must be a finite number".to_owned());
        }
        IslandEdit::Scale { factor }
            if !(factor.is_finite() && (0.01..=1000.0).contains(&factor)) =>
        {
            return Err(format!("UV scale factor {factor} is outside 0.01..=1000"));
        }
        _ => {}
    }
    let tris = island_triangles(uv, island);
    if tris.is_empty() {
        return Err(format!("UV island {island} has no triangles"));
    }
    let corners: Vec<usize> = tris
        .iter()
        .flat_map(|&t| [t * 3, t * 3 + 1, t * 3 + 2])
        .collect();
    let before = uv.islands[island].bbox;
    let centre = Vec2::new((before[0] + before[2]) * 0.5, (before[1] + before[3]) * 0.5);
    for &c in &corners {
        let mut p = Vec2::from_array(uv.uvs[c]);
        match edit {
            IslandEdit::Move { du, dv } => p += Vec2::new(du, dv),
            IslandEdit::Rotate { deg } => {
                let (s, co) = deg.to_radians().sin_cos();
                let d = p - centre;
                p = centre + Vec2::new(d.x * co - d.y * s, d.x * s + d.y * co);
            }
            IslandEdit::Scale { factor } => p = centre + (p - centre) * factor,
        }
        uv.uvs[c] = p.to_array();
    }
    let snapped = snap > 0.0;
    if snapped {
        let mut lo = Vec2::splat(f32::INFINITY);
        for &c in &corners {
            lo = lo.min(Vec2::from_array(uv.uvs[c]));
        }
        let target = Vec2::new((lo.x / snap).round() * snap, (lo.y / snap).round() * snap);
        let delta = target - lo;
        for &c in &corners {
            let p = Vec2::from_array(uv.uvs[c]) + delta;
            uv.uvs[c] = [p.x.clamp(0.0, 1.0), p.y.clamp(0.0, 1.0)];
        }
    } else {
        for &c in &corners {
            uv.uvs[c] = [uv.uvs[c][0].clamp(0.0, 1.0), uv.uvs[c][1].clamp(0.0, 1.0)];
        }
    }
    refresh_island(uv, island);
    recompute_coverage(uv);
    Ok(IslandEditResult {
        island,
        bbox_before: before,
        bbox_after: uv.islands[island].bbox,
        snapped,
    })
}

/// Move one UV island to a UDIM tile (`0` = 1001 up to `99` = 1100). The island's UVs stay
/// local to its tile. Recomputes the layout coverage.
pub fn set_island_tile(uv: &mut UvLayout, island: usize, tile: u32) -> Result<(), String> {
    if island >= uv.islands.len() {
        return Err(format!(
            "UV island {island} is out of range (the layout has {} island(s))",
            uv.islands.len()
        ));
    }
    if tile >= MAX_UDIM_TILES {
        return Err(format!(
            "UDIM tile {tile} is outside 0..{}",
            MAX_UDIM_TILES - 1
        ));
    }
    uv.islands[island].tile = tile;
    recompute_coverage(uv);
    Ok(())
}

/// Repack the islands of every used tile into `[0, 1]^2` with one uniform scale per tile, a
/// packing margin in atlas pixels and optional rotate-to-fit. Covariant with the unwrapper's
/// shelf packer: tallest first, then widest, then island index.
pub fn repack_uv(
    mesh: &Mesh,
    uv: &mut UvLayout,
    opts: &UvPackOptions,
) -> Result<UvPackStats, String> {
    opts.validate(uv.atlas_size)?;
    if !uv.matches_mesh(mesh.positions.len(), mesh.triangle_count()) {
        return Err(format!(
            "UV layout does not match the mesh (layout: {} vertices / {} triangles, mesh: {} vertices / {} triangles): unwrap again",
            uv.vertices,
            uv.triangles,
            mesh.positions.len(),
            mesh.triangle_count()
        ));
    }
    if uv.islands.is_empty() {
        return Err("the UV layout has no islands to pack".to_owned());
    }
    ensure_tri_island(mesh, uv);
    let tiles = uv.tiles_used();
    for &tile in &tiles {
        repack_tile(uv, tile, opts)?;
    }
    uv.rotate_to_fit = opts.rotate_to_fit;
    uv.padding_px = opts.margin_px;
    recompute_coverage(uv);
    Ok(UvPackStats {
        tiles,
        islands: uv.islands.len(),
        fill_ratio: uv.coverage,
        atlas_size: uv.atlas_size,
        rotate_to_fit: opts.rotate_to_fit,
    })
}

fn repack_tile(uv: &mut UvLayout, tile: u32, opts: &UvPackOptions) -> Result<(), String> {
    struct Item {
        island: usize,
        w: f32,
        h: f32,
        corners: Vec<usize>,
        local: Vec<[f32; 2]>,
    }
    let mut items: Vec<Item> = Vec::new();
    for (ii, isl) in uv.islands.iter().enumerate() {
        if isl.tile != tile {
            continue;
        }
        let tris = island_triangles(uv, ii);
        if tris.is_empty() {
            continue;
        }
        let corners: Vec<usize> = tris
            .iter()
            .flat_map(|&t| [t * 3, t * 3 + 1, t * 3 + 2])
            .collect();
        let mut lo = Vec2::splat(f32::INFINITY);
        let mut hi = Vec2::splat(f32::NEG_INFINITY);
        for &c in &corners {
            let p = Vec2::from_array(uv.uvs[c]);
            lo = lo.min(p);
            hi = hi.max(p);
        }
        let mut local: Vec<[f32; 2]> = corners
            .iter()
            .map(|&c| [uv.uvs[c][0] - lo.x, uv.uvs[c][1] - lo.y])
            .collect();
        if opts.rotate_to_fit {
            let angle = best_bbox_rotation(&local);
            if angle.abs() > 1e-6 {
                let (s, co) = angle.sin_cos();
                let mut rlo = Vec2::splat(f32::INFINITY);
                let rot: Vec<Vec2> = local
                    .iter()
                    .map(|p| Vec2::new(p[0] * co + p[1] * s, -p[0] * s + p[1] * co))
                    .collect();
                for q in &rot {
                    rlo = rlo.min(*q);
                }
                local = rot.iter().map(|q| [q.x - rlo.x, q.y - rlo.y]).collect();
            }
        }
        let mut lo2 = Vec2::splat(f32::INFINITY);
        let mut hi2 = Vec2::splat(f32::NEG_INFINITY);
        for q in &local {
            let v = Vec2::from_array(*q);
            lo2 = lo2.min(v);
            hi2 = hi2.max(v);
        }
        let w = (hi2.x - lo2.x).max(0.0);
        let h = (hi2.y - lo2.y).max(0.0);
        let (w, h) = if h > w && opts.rotate_to_fit {
            for p in local.iter_mut() {
                let (x, y) = (p[0], p[1]);
                *p = [h - y, x];
            }
            (h, w)
        } else {
            (w, h)
        };
        items.push(Item {
            island: ii,
            w,
            h,
            corners,
            local,
        });
    }
    if items.is_empty() {
        return Ok(());
    }
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by(|&a, &b| {
        items[b]
            .h
            .partial_cmp(&items[a].h)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(
                items[b]
                    .w
                    .partial_cmp(&items[a].w)
                    .unwrap_or(std::cmp::Ordering::Equal),
            )
            .then(a.cmp(&b))
    });
    let pack = |scale: f32, pad: f32| -> Option<Vec<(f32, f32)>> {
        let mut places = vec![(0.0f32, 0.0f32); items.len()];
        let mut x = pad;
        let mut y = pad;
        let mut shelf_h = 0.0f32;
        for &i in &order {
            let it = &items[i];
            let w = it.w * scale;
            let h = it.h * scale;
            if x + w + pad > 1.0 + 1e-7 {
                x = pad;
                y += shelf_h + pad;
                shelf_h = 0.0;
            }
            if x + w + pad > 1.0 + 1e-7 || y + h + pad > 1.0 + 1e-7 {
                return None;
            }
            places[i] = (x, y);
            x += w + pad;
            shelf_h = shelf_h.max(h);
        }
        Some(places)
    };
    let total_raw: f64 = items.iter().map(|i| i.w as f64 * i.h as f64).sum::<f64>();
    let max_dim = items.iter().map(|i| i.w.max(i.h)).fold(0.0f32, f32::max);
    let pad = (opts.margin_px / uv.atlas_size.max(1) as f32).clamp(0.0, 0.5);
    let usable = (1.0 - 2.0 * pad).max(0.0);
    let mut hi = if total_raw > 1e-30 {
        (usable as f64 * usable as f64 / total_raw).sqrt() as f32
    } else {
        1.0
    };
    if max_dim > 1e-12 {
        hi = hi.min(usable / max_dim).max(0.0);
    }
    let search = |p: f32, hi: f32| -> (f32, bool) {
        if pack(hi, p).is_some() {
            return (hi, true);
        }
        let mut lo = 0.0f32;
        let mut high = hi;
        let mut ok = 0.0f32;
        let mut found = false;
        for _ in 0..48 {
            let mid = 0.5 * (lo + high);
            if pack(mid, p).is_some() {
                lo = mid;
                ok = mid;
                found = true;
            } else {
                high = mid;
            }
            if high - lo <= 1e-7 {
                break;
            }
        }
        (ok, found)
    };
    let (mut best_scale, mut best_pad, mut found) = {
        let (s, ok) = search(pad, hi);
        (s, pad, ok)
    };
    if !found && pad > 0.0 {
        let mut p = pad;
        for _ in 0..20 {
            p *= 0.5;
            let (s, ok) = search(p, hi.max(1e-6));
            if ok {
                best_scale = s;
                best_pad = p;
                found = true;
                break;
            }
        }
    }
    let places = if found {
        pack(best_scale, best_pad).unwrap_or_else(|| vec![(0.0, 0.0); items.len()])
    } else {
        vec![(0.0, 0.0); items.len()]
    };
    for (i, it) in items.iter().enumerate() {
        let (px, py) = places[i];
        for (k, &c) in it.corners.iter().enumerate() {
            let p = it.local[k];
            uv.uvs[c] = [
                (px + p[0] * best_scale).clamp(0.0, 1.0),
                (py + p[1] * best_scale).clamp(0.0, 1.0),
            ];
        }
    }
    for it in &items {
        refresh_island(uv, it.island);
    }
    Ok(())
}

/// Möller–Trumbore ray-triangle intersection: returns `(t, u, v)` where the hit point is
/// `p0 + (p1 - p0) * u + (p2 - p0) * v`.
fn ray_triangle(origin: Vec3, dir: Vec3, p: [Vec3; 3]) -> Option<(f32, f32, f32)> {
    let e1 = p[1] - p[0];
    let e2 = p[2] - p[0];
    let pvec = dir.cross(e2);
    let det = e1.dot(pvec);
    if det.abs() < 1e-12 {
        return None;
    }
    let inv = 1.0 / det;
    let tvec = origin - p[0];
    let u = tvec.dot(pvec) * inv;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let qvec = tvec.cross(e1);
    let v = dir.dot(qvec) * inv;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = e2.dot(qvec) * inv;
    if t < 1e-6 {
        return None;
    }
    Some((t, u, v))
}

/// Pick the mesh edge nearest to the first ray hit: the edge opposite the corner with the
/// largest barycentric weight. The returned edge is ready for `SculptDoc::add_seams`.
pub fn pick_seam_edge(mesh: &Mesh, origin: [f32; 3], dir: [f32; 3]) -> Option<SeamPick> {
    let origin = Vec3::from_array(origin);
    let d = Vec3::from_array(dir);
    if d.length_squared() < 1e-20 {
        return None;
    }
    let dir = d.normalize();
    let n = mesh.positions.len();
    let mut best: Option<(f32, usize, f32, f32, f32)> = None;
    for (ti, tri) in mesh.indices.as_chunks::<3>().0.iter().enumerate() {
        let (a, b, c) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        if a >= n || b >= n || c >= n {
            continue;
        }
        let p = [
            Vec3::from_array(mesh.positions[a]),
            Vec3::from_array(mesh.positions[b]),
            Vec3::from_array(mesh.positions[c]),
        ];
        if let Some((t, u, v)) = ray_triangle(origin, dir, p) {
            if best.as_ref().is_none_or(|(bt, ..)| t < *bt) {
                best = Some((t, ti, u, v, 1.0 - u - v));
            }
        }
    }
    let (_, ti, u, v, w) = best?;
    let tri = [
        mesh.indices[ti * 3],
        mesh.indices[ti * 3 + 1],
        mesh.indices[ti * 3 + 2],
    ];
    // Corner 0 has weight w, corner 1 has u, corner 2 has v. The nearest edge is opposite
    // the largest weight.
    let (edge, slot) = if w >= u && w >= v {
        ([tri[1], tri[2]], 1)
    } else if u >= v {
        ([tri[2], tri[0]], 2)
    } else {
        ([tri[0], tri[1]], 0)
    };
    let pa = Vec3::from_array(mesh.positions[edge[0] as usize]);
    let pb = Vec3::from_array(mesh.positions[edge[1] as usize]);
    let mid = (pa + pb) * 0.5;
    let length = (pb - pa).length();
    if length < 1e-7 {
        return None;
    }
    Some(SeamPick {
        triangle: ti,
        edge,
        edge_slot: slot,
        points: [pa.to_array(), pb.to_array()],
        midpoint: mid.to_array(),
        length,
    })
}

/// Orthographic view frame: `(right, up, to_camera)` for one of the six standard views.
fn view_frame(view: &str) -> Option<(Vec3, Vec3, Vec3)> {
    match view.to_ascii_lowercase().as_str() {
        "front" => Some((Vec3::X, Vec3::Y, Vec3::Z)),
        "back" => Some((-Vec3::X, Vec3::Y, -Vec3::Z)),
        "right" => Some((-Vec3::Z, Vec3::Y, Vec3::X)),
        "left" => Some((Vec3::Z, Vec3::Y, -Vec3::X)),
        "top" => Some((Vec3::X, -Vec3::Z, Vec3::Y)),
        "bottom" => Some((Vec3::X, Vec3::Z, -Vec3::Y)),
        _ => None,
    }
}

/// Pick a seam edge by clicking at normalised view coordinates `(u, v)` (0..1, origin top
/// left) in one of the six orthographic views `front`, `back`, `left`, `right`, `top` or
/// `bottom`. Uses the mesh bounds as the view span, so the centre of the view always aims at
/// the bounds centre.
pub fn pick_seam_edge_in_view(mesh: &Mesh, view: &str, u: f32, v: f32) -> Option<SeamPick> {
    if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
        return None;
    }
    let (right, up, to_cam) = view_frame(view)?;
    let (lo, hi) = mesh.bounds()?;
    let centre = (Vec3::from_array(lo) + Vec3::from_array(hi)) * 0.5;
    let span = ((Vec3::from_array(hi) - Vec3::from_array(lo)).length() * 2.0).max(1e-3);
    let origin = centre + right * ((u - 0.5) * span) + up * ((0.5 - v) * span) + to_cam * span;
    pick_seam_edge(mesh, origin.to_array(), (-to_cam).to_array())
}
