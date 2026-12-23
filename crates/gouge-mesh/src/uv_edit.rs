//! Hand UV editing: island detection, island move / rotate / scale with snapping, repacking
//! with a margin, rotate-to-fit and optional cross-tile packing, UDIM tile assignment,
//! chart merging / edge stitching (v1.9.0) and per-edge seam picking.
//!
//! Everything here operates on a `UvLayout` (the stored layout of one UV set) and is
//! deterministic. Since format version 12 the corner UVs of `UvLayout::uvs` are global UDIM
//! coordinates (`[0, UDIM_GRID]`): an island may span two or more tiles. Each island records
//! its primary `tile` (lowest tile index) and every tile it touches in `tiles`; the
//! triangle-to-island map lives in `UvLayout::tri_island`.

use crate::uv::{best_bbox_rotation, reflatten_triangles, tri_distortion};
use crate::Mesh;
use glam::{Vec2, Vec3};
use gouge_core::uv::{udim_cell, MAX_PADDING, MAX_UDIM_TILES, UDIM_GRID};
use gouge_core::UvLayout;
use std::collections::{BTreeSet, HashMap};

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
    /// Pack all islands across the whole used tile grid as one rectangle (v1.9.0). Islands may
    /// then span tile borders, and the pack never places an island over the outer border of
    /// the used tile grid nor over another island. When false every single-tile island is
    /// packed inside its own tile and islands that already span tiles are left unchanged.
    pub cross_tile: bool,
}

impl Default for UvPackOptions {
    fn default() -> Self {
        Self {
            margin_px: 2.0,
            rotate_to_fit: true,
            cross_tile: false,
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
    /// True when the pack ran across the whole used tile grid (v1.9.0).
    pub cross_tile: bool,
    /// Cost of the packing when the strong cost-based packer ran (v1.10.0); `None` for the
    /// v1.9.0 shelf packer.
    pub cost: Option<crate::pack::PackCost>,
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

pub(crate) fn recompute_coverage(uv: &mut UvLayout) {
    let tiles = uv.tiles_used();
    if tiles.is_empty() {
        uv.coverage = 0.0;
        return;
    }
    let mut sum = 0.0f64;
    for tile in &tiles {
        // An island that spans several tiles contributes its area evenly across them.
        let mut area = 0.0f64;
        for isl in &uv.islands {
            let ts = isl.island_tiles();
            if ts.contains(tile) {
                area += isl.uv_area as f64 / ts.len().max(1) as f64;
            }
        }
        sum += area;
    }
    uv.coverage = (sum / tiles.len() as f64) as f32;
}

/// UDIM tiles touched by the global UV bounding box `[u0, v0, u1, v1]` (clamped to the
/// 10 x 10 UDIM grid).
fn bbox_tiles(lo: Vec2, hi: Vec2) -> Vec<u32> {
    let mut set = BTreeSet::new();
    let maxc = (UDIM_GRID - 1) as i32;
    let cu0 = (lo.x.floor().max(0.0) as i32).min(maxc);
    let cu1 = (hi.x.floor().max(0.0) as i32).min(maxc);
    let cv0 = (lo.y.floor().max(0.0) as i32).min(maxc);
    let cv1 = (hi.y.floor().max(0.0) as i32).min(maxc);
    for cv in cv0..=cv1 {
        for cu in cu0..=cu1 {
            set.insert((cv * UDIM_GRID as i32 + cu) as u32);
        }
    }
    set.into_iter().collect()
}

/// Recompute the measurements of one island (bbox, UV area, texel density, tiles) from the
/// global UVs of its triangles.
pub(crate) fn refresh_island(uv: &mut UvLayout, island: usize) {
    if island >= uv.islands.len() || uv.tri_island.len() != uv.triangles {
        return;
    }
    let mut lo = Vec2::splat(f32::INFINITY);
    let mut hi = Vec2::splat(f32::NEG_INFINITY);
    let mut area = 0.0f64;
    let mut tiles: BTreeSet<u32> = BTreeSet::new();
    for (t, &i) in uv.tri_island.iter().enumerate() {
        if i as usize != island {
            continue;
        }
        let a = Vec2::from_array(uv.uvs[t * 3]);
        let b = Vec2::from_array(uv.uvs[t * 3 + 1]);
        let c = Vec2::from_array(uv.uvs[t * 3 + 2]);
        let tlo = a.min(b).min(c);
        let thi = a.max(b).max(c);
        lo = lo.min(tlo);
        hi = hi.max(thi);
        for tile in bbox_tiles(tlo, thi) {
            tiles.insert(tile);
        }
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
    let tiles: Vec<u32> = tiles.into_iter().collect();
    isl.tile = tiles.first().copied().unwrap_or(0);
    isl.tiles = tiles;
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
    let max_uv = UDIM_GRID as f32;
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
            uv.uvs[c] = [p.x.clamp(0.0, max_uv), p.y.clamp(0.0, max_uv)];
        }
    } else {
        for &c in &corners {
            uv.uvs[c] = [
                uv.uvs[c][0].clamp(0.0, max_uv),
                uv.uvs[c][1].clamp(0.0, max_uv),
            ];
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

/// Move one UV island to a UDIM tile (`0` = 1001 up to `99` = 1100) by translating its
/// global UVs by the tile-cell offset. Fails when the moved island would leave the UDIM grid.
/// Recomputes the island bounds, tiles and layout coverage.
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
    if !tri_island_valid(uv) {
        return Err(
            "the UV layout has no triangle-to-island map: unwrap or repack first".to_owned(),
        );
    }
    let (ocu, ocv) = udim_cell(uv.islands[island].tile);
    let (ncu, ncv) = udim_cell(tile);
    let dx = ncu as f32 - ocu as f32;
    let dy = ncv as f32 - ocv as f32;
    if dx == 0.0 && dy == 0.0 {
        return Ok(());
    }
    let tris = island_triangles(uv, island);
    let corners: Vec<usize> = tris
        .iter()
        .flat_map(|&t| [t * 3, t * 3 + 1, t * 3 + 2])
        .collect();
    let max_uv = UDIM_GRID as f32;
    for &c in &corners {
        let p = Vec2::new(uv.uvs[c][0] + dx, uv.uvs[c][1] + dy);
        if p.x < -1e-6 || p.y < -1e-6 || p.x > max_uv + 1e-6 || p.y > max_uv + 1e-6 {
            return Err(format!(
                "island {island} is too large to move to UDIM {}: it leaves the {UDIM_GRID} x {UDIM_GRID} tile grid",
                gouge_core::uv::udim_label(tile)
            ));
        }
    }
    for &c in &corners {
        uv.uvs[c] = [
            (uv.uvs[c][0] + dx).clamp(0.0, max_uv),
            (uv.uvs[c][1] + dy).clamp(0.0, max_uv),
        ];
    }
    refresh_island(uv, island);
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
    if opts.cross_tile {
        // Pack every island across the bounding rectangle of the used tile grid, so islands
        // may span tile borders. The pack keeps every island inside the outer grid border and
        // keeps all islands apart.
        let tiles = uv.tiles_used();
        let (mut c0, mut r0, mut c1, mut r1) = (u32::MAX, u32::MAX, 0u32, 0u32);
        for &t in &tiles {
            let (cu, cv) = udim_cell(t);
            c0 = c0.min(cu);
            r0 = r0.min(cv);
            c1 = c1.max(cu);
            r1 = r1.max(cv);
        }
        let rect = [c0 as f32, r0 as f32, (c1 + 1) as f32, (r1 + 1) as f32];
        let ids: Vec<usize> = (0..uv.islands.len()).collect();
        pack_into(uv, &ids, rect, opts)?;
    } else {
        // Per-tile pack: single-tile islands are packed inside their own tile; islands that
        // already span tiles are left as they are.
        let tiles = uv.tiles_used();
        for &tile in &tiles {
            let ids: Vec<usize> = uv
                .islands
                .iter()
                .enumerate()
                .filter(|(_, i)| i.island_tiles().len() <= 1 && i.tile == tile)
                .map(|(i, _)| i)
                .collect();
            let (cu, cv) = udim_cell(tile);
            pack_into(
                uv,
                &ids,
                [cu as f32, cv as f32, cu as f32 + 1.0, cv as f32 + 1.0],
                opts,
            )?;
        }
    }
    let tiles = uv.tiles_used();
    uv.rotate_to_fit = opts.rotate_to_fit;
    uv.padding_px = opts.margin_px;
    recompute_coverage(uv);
    Ok(UvPackStats {
        tiles,
        islands: uv.islands.len(),
        fill_ratio: uv.coverage,
        atlas_size: uv.atlas_size,
        rotate_to_fit: opts.rotate_to_fit,
        cross_tile: opts.cross_tile,
        cost: None,
    })
}

/// Shelf-pack the islands `ids` into the global UV rectangle `rect = [u0, v0, u1, v1]` with
/// one uniform scale, a packing margin in atlas pixels and optional rotate-to-fit. Covariant
/// with the unwrapper's shelf packer: tallest first, then widest, then island index.
fn pack_into(
    uv: &mut UvLayout,
    ids: &[usize],
    rect: [f32; 4],
    opts: &UvPackOptions,
) -> Result<(), String> {
    struct Item {
        island: usize,
        w: f32,
        h: f32,
        corners: Vec<usize>,
        local: Vec<[f32; 2]>,
    }
    let mut items: Vec<Item> = Vec::new();
    for &ii in ids {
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
    let x0 = rect[0];
    let y0 = rect[1];
    let rw = (rect[2] - rect[0]).max(1e-6);
    let rh = (rect[3] - rect[1]).max(1e-6);
    let pack = |scale: f32, pad: f32| -> Option<Vec<(f32, f32)>> {
        let mut places = vec![(0.0f32, 0.0f32); items.len()];
        let mut x = pad;
        let mut y = pad;
        let mut shelf_h = 0.0f32;
        for &i in &order {
            let it = &items[i];
            let w = it.w * scale;
            let h = it.h * scale;
            if x + w + pad > rw + 1e-7 {
                x = pad;
                y += shelf_h + pad;
                shelf_h = 0.0;
            }
            if x + w + pad > rw + 1e-7 || y + h + pad > rh + 1e-7 {
                return None;
            }
            places[i] = (x0 + x, y0 + y);
            x += w + pad;
            shelf_h = shelf_h.max(h);
        }
        Some(places)
    };
    let total_raw: f64 = items.iter().map(|i| i.w as f64 * i.h as f64).sum::<f64>();
    let max_dim = items.iter().map(|i| i.w.max(i.h)).fold(0.0f32, f32::max);
    let pad = (opts.margin_px / uv.atlas_size.max(1) as f32).clamp(0.0, 0.5);
    let usable_w = (rw - 2.0 * pad).max(0.0);
    let usable_h = (rh - 2.0 * pad).max(0.0);
    let mut hi = if total_raw > 1e-30 {
        (usable_w as f64 * usable_h as f64 / total_raw).sqrt() as f32
    } else {
        1.0
    };
    if max_dim > 1e-12 {
        hi = hi.min(usable_w / max_dim).min(usable_h / max_dim).max(0.0);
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
        pack(best_scale, best_pad).unwrap_or_else(|| vec![(x0, y0); items.len()])
    } else {
        vec![(x0, y0); items.len()]
    };
    for (i, it) in items.iter().enumerate() {
        let (px, py) = places[i];
        for (k, &c) in it.corners.iter().enumerate() {
            let p = it.local[k];
            uv.uvs[c] = [
                (px + p[0] * best_scale).clamp(x0, x0 + rw),
                (py + p[1] * best_scale).clamp(y0, y0 + rh),
            ];
        }
    }
    for it in &items {
        refresh_island(uv, it.island);
    }
    Ok(())
}

/// Result of a chart merge or an edge stitch (v1.9.0).
#[derive(Clone, Debug)]
pub struct IslandMergeResult {
    /// Action name: `merge` or `stitch`.
    pub action: String,
    /// Island index that holds the merged chart after the operation.
    pub island: usize,
    /// Island count before the operation.
    pub islands_before: usize,
    /// Island count after the operation (one fewer).
    pub islands_after: usize,
    /// Triangles of the two charts that are now one chart.
    pub triangles_merged: usize,
    /// True when the stitch pair is the same 3D mesh edge (the cases `merge_islands` uses).
    pub mesh_edge: bool,
    /// Uniform UV scale applied to the second island to line the edges up.
    pub uv_scale: f32,
    /// UV rotation applied to the second island, in degrees.
    pub uv_rotation_deg: f32,
}

fn edge_slot_corners(slot: usize) -> Result<(usize, usize), String> {
    match slot {
        0 => Ok((0, 1)),
        1 => Ok((1, 2)),
        2 => Ok((2, 0)),
        _ => Err(format!(
            "triangle edge slot {slot} is outside 0..=2 (0 = v0-v1, 1 = v1-v2, 2 = v2-v0)"
        )),
    }
}

fn edge_slot_verts(mesh: &Mesh, tri: usize, slot: usize) -> Result<(u32, u32), String> {
    let (i0, i1) = edge_slot_corners(slot)?;
    let base = tri * 3;
    if base + 3 > mesh.indices.len() {
        return Err(format!("triangle {tri} is out of range"));
    }
    Ok((mesh.indices[base + i0], mesh.indices[base + i1]))
}

/// Stitch two selected edges across two UV islands (v1.9.0): the chart of the second edge is
/// moved by a similarity transform (rotation, uniform scale, translation) so its selected
/// edge lands on the first selected edge, and both charts become one island. When the edges
/// are the same 3D mesh edge the shared vertices are matched; otherwise the edge endpoints
/// are matched in the given order. The UVs of the second chart are re-fitted, the island
/// list is compacted and the layout coverage is recomputed. Returns the island counts before
/// and after.
pub fn stitch_edges(
    mesh: &Mesh,
    uv: &mut UvLayout,
    edge_a: (usize, usize),
    edge_b: (usize, usize),
) -> Result<IslandMergeResult, String> {
    let (tri_a, slot_a) = edge_a;
    let (tri_b, slot_b) = edge_b;
    if !tri_island_valid(uv) || uv.triangles != mesh.triangle_count() {
        return Err(
            "the UV layout has no valid triangle-to-island map: unwrap or repack first".to_owned(),
        );
    }
    for (tri, slot, which) in [(tri_a, slot_a, "first"), (tri_b, slot_b, "second")] {
        if tri >= uv.triangles {
            return Err(format!(
                "{which} stitch edge triangle {tri} is out of range (the mesh has {} triangles)",
                uv.triangles
            ));
        }
        edge_slot_corners(slot)?;
    }
    let ia = uv.tri_island[tri_a] as usize;
    let ib = uv.tri_island[tri_b] as usize;
    if ia == ib {
        return Err(format!(
            "both stitch edges are in UV island {ia}: pick edges from two different islands"
        ));
    }
    let (ca0, ca1) = edge_slot_corners(slot_a)?;
    let (cb0, cb1) = edge_slot_corners(slot_b)?;
    let (va0, va1) = edge_slot_verts(mesh, tri_a, slot_a)?;
    let (vb0, vb1) = edge_slot_verts(mesh, tri_b, slot_b)?;
    let ua0 = Vec2::from_array(uv.uvs[tri_a * 3 + ca0]);
    let ua1 = Vec2::from_array(uv.uvs[tri_a * 3 + ca1]);
    let ub0 = Vec2::from_array(uv.uvs[tri_b * 3 + cb0]);
    let ub1 = Vec2::from_array(uv.uvs[tri_b * 3 + cb1]);
    let za = ua1 - ua0;
    let zb = ub1 - ub0;
    if zb.length_squared() < 1e-18 {
        return Err("the second stitch edge has zero UV length".to_owned());
    }
    if za.length_squared() < 1e-18 {
        return Err("the first stitch edge has zero UV length".to_owned());
    }
    let same_edge = (va0 == vb0 && va1 == vb1) || (va0 == vb1 && va1 == vb0);
    // Target UV for B's first and second endpoint.
    let (ta0, ta1) = if va0 == vb1 && va1 == vb0 {
        (ua1, ua0)
    } else {
        (ua0, ua1)
    };
    let target = ta1 - ta0;
    // Orientation-preserving similarity: alpha = target / zb (complex division).
    let alpha = Vec2::new(
        target.x * zb.x + target.y * zb.y,
        target.y * zb.x - target.x * zb.y,
    ) / zb.length_squared();
    if !alpha.x.is_finite() || !alpha.y.is_finite() || alpha.length_squared() < 1e-18 {
        return Err("cannot align the stitch edges (degenerate similarity transform)".to_owned());
    }
    let transform = |p: Vec2| -> Vec2 {
        let d = p - ub0;
        ta0 + Vec2::new(alpha.x * d.x - alpha.y * d.y, alpha.x * d.y + alpha.y * d.x)
    };
    let tris_b = island_triangles(uv, ib);
    if tris_b.is_empty() {
        return Err(format!("the second UV island {ib} has no triangles"));
    }
    let islands_before = uv.islands.len();
    let world_area = uv.islands[ia].world_area + uv.islands[ib].world_area;
    let ntri_b = tris_b.len();
    // Move every corner of island B.
    for &t in &tris_b {
        for k in 0..3 {
            let c = t * 3 + k;
            let p = Vec2::from_array(uv.uvs[c]);
            if !p.x.is_finite() || !p.y.is_finite() {
                return Err("the second UV island has a non-finite UV".to_owned());
            }
            let q = transform(p);
            let max_uv = UDIM_GRID as f32;
            if q.x < -1e-4 || q.y < -1e-4 || q.x > max_uv + 1e-4 || q.y > max_uv + 1e-4 {
                return Err(format!(
                    "stitching would move island {ib} outside the {UDIM_GRID} x {UDIM_GRID} tile grid"
                ));
            }
            uv.uvs[c] = [q.x.clamp(0.0, max_uv), q.y.clamp(0.0, max_uv)];
        }
    }
    // Merge island B into island A and compact the island list.
    let ib_u = ib as u32;
    // Island B's triangles join the merged island, whose index shifts down when B was below A.
    let merged = if ib < ia { ia - 1 } else { ia };
    let merged_u = merged as u32;
    for t in uv.tri_island.iter_mut() {
        if *t == ib_u {
            *t = merged_u;
        } else if *t > ib_u {
            *t -= 1;
        }
    }
    uv.islands.remove(ib);
    for (i, isl) in uv.islands.iter_mut().enumerate() {
        isl.index = i;
    }
    uv.islands[merged].world_area = world_area;
    uv.islands[merged].triangles += ntri_b;
    // Recompute the merged island bounds, area, tiles and texel density.
    refresh_island(uv, merged);
    recompute_coverage(uv);
    let triangles_merged = island_triangles(uv, merged).len();
    let action = "stitch".to_owned();
    Ok(IslandMergeResult {
        action,
        island: merged,
        islands_before,
        islands_after: uv.islands.len(),
        triangles_merged,
        mesh_edge: same_edge,
        uv_scale: alpha.length(),
        uv_rotation_deg: alpha.y.atan2(alpha.x).to_degrees(),
    })
}

/// Merge two UV islands into one chart (v1.9.0). The islands must share a 3D mesh edge (a
/// seam cut): that shared edge is lined up with a similarity transform (rotation, uniform
/// scale, translation), the second chart's UVs are re-fitted and both become one island.
/// Returns the island counts before and after. Use [`stitch_edges`] to align two islands on
/// edges that are not a shared mesh edge.
pub fn merge_islands(
    mesh: &Mesh,
    uv: &mut UvLayout,
    a: usize,
    b: usize,
) -> Result<IslandMergeResult, String> {
    if a >= uv.islands.len() || b >= uv.islands.len() {
        return Err(format!(
            "UV island index out of range (the layout has {} island(s))",
            uv.islands.len()
        ));
    }
    if a == b {
        return Err(format!("UV island {a} cannot be merged with itself"));
    }
    if !tri_island_valid(uv) || uv.triangles != mesh.triangle_count() {
        return Err(
            "the UV layout has no valid triangle-to-island map: unwrap or repack first".to_owned(),
        );
    }
    let key = |x: u32, y: u32| if x <= y { (x, y) } else { (y, x) };
    let mut edges_a: HashMap<(u32, u32), (usize, usize)> = HashMap::new();
    for t in island_triangles(uv, a) {
        for slot in 0..3 {
            if let Ok((v0, v1)) = edge_slot_verts(mesh, t, slot) {
                edges_a.entry(key(v0, v1)).or_insert((t, slot));
            }
        }
    }
    let mut found: Option<((usize, usize), (usize, usize))> = None;
    for t in island_triangles(uv, b) {
        for slot in 0..3 {
            if let Ok((v0, v1)) = edge_slot_verts(mesh, t, slot) {
                if let Some(&ea) = edges_a.get(&key(v0, v1)) {
                    found = Some((ea, (t, slot)));
                    break;
                }
            }
        }
        if found.is_some() {
            break;
        }
    }
    let Some((edge_a, edge_b)) = found else {
        return Err(format!(
            "UV islands {a} and {b} share no 3D mesh edge: cut them along a seam first (unwrap with seams or paint seams), or stitch two picked edges"
        ));
    };
    // stitch_edges expects the passed islands in the given order; make sure island a holds
    // the first edge so the result reports island a's slot.
    let mut res = stitch_edges(mesh, uv, edge_a, edge_b)?;
    res.action = "merge".to_owned();
    Ok(res)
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

// ---------------------------------------------------------------------------------------
// v1.10.0: distortion measurement and chart re-solve
// ---------------------------------------------------------------------------------------

/// Angle and area distortion of one UV island (v1.10.0).
///
/// * `angle_mean` / `angle_max`: per-triangle quasi-conformal distortion `s1 / s2 - 1` from
///   the singular values of the 3D to UV map, averaged weighted by world area, and its
///   maximum over the island's triangles.
/// * `area_mean` / `area_max`: per-triangle area distortion `|r / r_island - 1|` where `r` is
///   the texel-density ratio `UV area / world area` of the triangle and `r_island` the
///   island's own ratio, averaged by world area and its maximum. 0 means every triangle of
///   the island has the same texel density.
#[derive(Clone, Debug, PartialEq)]
pub struct IslandDistortion {
    pub island: usize,
    pub triangles: usize,
    pub angle_mean: f32,
    pub angle_max: f32,
    pub area_mean: f32,
    pub area_max: f32,
}

/// Distortion of a whole UV layout (v1.10.0): one entry per island plus totals. Totals are
/// world-area weighted means and maximums over all triangles; the total area distortion is
/// measured against the layout-wide texel-density ratio, so islands with different density
/// add to it.
#[derive(Clone, Debug, PartialEq)]
pub struct UvDistortionReport {
    pub islands: Vec<IslandDistortion>,
    pub total_angle_mean: f32,
    pub total_angle_max: f32,
    pub total_area_mean: f32,
    pub total_area_max: f32,
    /// Sum of the island world areas.
    pub world_area: f32,
    /// Sum of the island UV areas (tile units squared).
    pub uv_area: f32,
}

fn triangle_world_uv_area(mesh: &Mesh, uv: &UvLayout, t: usize) -> (f32, f32) {
    let i0 = mesh.indices[t * 3] as usize;
    let i1 = mesh.indices[t * 3 + 1] as usize;
    let i2 = mesh.indices[t * 3 + 2] as usize;
    let p = [
        Vec3::from_array(mesh.positions[i0]),
        Vec3::from_array(mesh.positions[i1]),
        Vec3::from_array(mesh.positions[i2]),
    ];
    let wa = 0.5 * (p[1] - p[0]).cross(p[2] - p[0]).length();
    let a = Vec2::from_array(uv.uvs[t * 3]);
    let b = Vec2::from_array(uv.uvs[t * 3 + 1]);
    let c = Vec2::from_array(uv.uvs[t * 3 + 2]);
    let ua = 0.5 * ((b.x - a.x) * (c.y - a.y) - (c.x - a.x) * (b.y - a.y)).abs();
    (wa, ua)
}

/// Measure angle and area distortion of every island and of the whole layout (v1.10.0).
/// `uv` must match `mesh` (same vertex and triangle counts) and have a valid triangle-to-
/// island map; otherwise the report is empty.
pub fn measure_uv_distortion(mesh: &Mesh, uv: &UvLayout) -> UvDistortionReport {
    let empty = UvDistortionReport {
        islands: Vec::new(),
        total_angle_mean: 0.0,
        total_angle_max: 0.0,
        total_area_mean: 0.0,
        total_area_max: 0.0,
        world_area: 0.0,
        uv_area: 0.0,
    };
    if !uv.matches_mesh(mesh.positions.len(), mesh.triangle_count()) || !tri_island_valid(uv) {
        return empty;
    }
    let ntri = mesh.triangle_count();
    let mut wa = vec![0.0f32; ntri];
    let mut ua = vec![0.0f32; ntri];
    let mut ang = vec![0.0f32; ntri];
    for t in 0..ntri {
        let (w, u) = triangle_world_uv_area(mesh, uv, t);
        wa[t] = w;
        ua[t] = u;
        let p = [
            Vec3::from_array(mesh.positions[mesh.indices[t * 3] as usize]),
            Vec3::from_array(mesh.positions[mesh.indices[t * 3 + 1] as usize]),
            Vec3::from_array(mesh.positions[mesh.indices[t * 3 + 2] as usize]),
        ];
        let uvv = [
            Vec2::from_array(uv.uvs[t * 3]),
            Vec2::from_array(uv.uvs[t * 3 + 1]),
            Vec2::from_array(uv.uvs[t * 3 + 2]),
        ];
        ang[t] = tri_distortion(p, uvv).clamp(0.0, 1.0e6);
    }
    let total_wa: f64 = wa.iter().map(|&v| v as f64).sum();
    let total_ua: f64 = ua.iter().map(|&v| v as f64).sum();
    let global_ratio = if total_wa > 1e-30 {
        total_ua / total_wa
    } else {
        0.0
    };
    let mut islands = Vec::with_capacity(uv.islands.len());
    for isl in 0..uv.islands.len() {
        let tris = island_triangles(uv, isl);
        let mut iw = 0.0f64;
        let mut iu = 0.0f64;
        for &t in &tris {
            iw += wa[t] as f64;
            iu += ua[t] as f64;
        }
        let iratio = if iw > 1e-30 { iu / iw } else { 0.0 };
        let mut am = 0.0f64;
        let mut amax = 0.0f32;
        let mut dm = 0.0f64;
        let mut dmax = 0.0f32;
        for &t in &tris {
            let w = wa[t] as f64;
            am += ang[t] as f64 * w;
            amax = amax.max(ang[t]);
            let da = if iratio > 1e-30 && wa[t] > 1e-12 {
                ((ua[t] as f64 / wa[t] as f64) / iratio - 1.0).abs() as f32
            } else {
                0.0
            };
            dm += da as f64 * w;
            dmax = dmax.max(da);
        }
        islands.push(IslandDistortion {
            island: isl,
            triangles: tris.len(),
            angle_mean: if iw > 1e-30 { (am / iw) as f32 } else { 0.0 },
            angle_max: amax,
            area_mean: if iw > 1e-30 { (dm / iw) as f32 } else { 0.0 },
            area_max: dmax,
        });
    }
    let mut tam = 0.0f64;
    let mut tamax = 0.0f32;
    let mut tdm = 0.0f64;
    let mut tdmax = 0.0f32;
    for t in 0..ntri {
        let w = wa[t] as f64;
        tam += ang[t] as f64 * w;
        tamax = tamax.max(ang[t]);
        let da = if global_ratio > 1e-30 && wa[t] > 1e-12 {
            ((ua[t] as f64 / wa[t] as f64) / global_ratio - 1.0).abs() as f32
        } else {
            0.0
        };
        tdm += da as f64 * w;
        tdmax = tdmax.max(da);
    }
    UvDistortionReport {
        islands,
        total_angle_mean: if total_wa > 1e-30 {
            (tam / total_wa) as f32
        } else {
            0.0
        },
        total_angle_max: tamax,
        total_area_mean: if total_wa > 1e-30 {
            (tdm / total_wa) as f32
        } else {
            0.0
        },
        total_area_max: tdmax,
        world_area: total_wa as f32,
        uv_area: total_ua as f32,
    }
}

/// Result of re-solving one UV island with LSCM (v1.10.0). Before/after numbers are the
/// island's own angle and area distortion plus the layout totals; the transform is the
/// similarity (rotation and uniform scale) fitted to the old island so texel density and
/// placement stay close to the old chart.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolveStats {
    pub island: usize,
    pub triangles: usize,
    pub angle_before: f32,
    pub angle_after: f32,
    pub area_before: f32,
    pub area_after: f32,
    pub total_angle_before: f32,
    pub total_angle_after: f32,
    pub total_area_before: f32,
    pub total_area_after: f32,
    pub uv_scale: f32,
    pub uv_rotation_deg: f32,
    /// True when the solver result was kept (it can fail and leave the layout unchanged).
    pub solved: bool,
}

/// Re-solve one UV island (v1.10.0) with the unwrapper's LSCM solver: the island's
/// triangles are flattened again in world units, a similarity transform (rotation, uniform
/// scale, translation; no reflection) is fitted to the old island UVs and the new UVs are
/// written back when they stay inside the 10 x 10 tile grid. Bounds, tiles, texel density
/// and coverage are refreshed. Returns before/after distortion numbers; on solver failure
/// returns `Err` and leaves the layout unchanged. Undo is the caller's job (one entry via
/// `replace_active_uv_layout` in the editor).
pub fn resolve_uv_island(
    mesh: &Mesh,
    uv: &mut UvLayout,
    island: usize,
) -> Result<ResolveStats, String> {
    if island >= uv.islands.len() {
        return Err(format!(
            "UV island index out of range (the layout has {} island(s))",
            uv.islands.len()
        ));
    }
    if !uv.matches_mesh(mesh.positions.len(), mesh.triangle_count()) || !tri_island_valid(uv) {
        return Err(
            "the UV layout has no valid triangle-to-island map: unwrap or repack first".to_owned(),
        );
    }
    let before = measure_uv_distortion(mesh, uv);
    let bi = &before.islands[island];
    let tris = island_triangles(uv, island);
    let n = tris.len();
    if n == 0 {
        return Err(format!("UV island {island} has no triangles"));
    }
    let mut old = Vec::with_capacity(n * 3);
    let mut oc = Vec2::ZERO;
    for &t in &tris {
        for k in 0..3 {
            let p = Vec2::from_array(uv.uvs[t * 3 + k]);
            old.push(p);
            oc += p;
        }
    }
    let count = (n * 3) as f32;
    oc /= count;
    let Some(flat) = reflatten_triangles(mesh, &tris) else {
        return Err(format!(
            "cannot re-solve UV island {island}: the LSCM solver cannot flatten this chart (closed or degenerate chart)"
        ));
    };
    if flat.len() != count as usize {
        return Err(format!(
            "cannot re-solve UV island {island}: solver returned no UVs"
        ));
    }
    // Similarity (Procrustes, orientation preserving) from the solver chart to the old UVs.
    let mut fc = Vec2::ZERO;
    for p in &flat {
        fc += Vec2::from_array(*p);
    }
    fc /= count;
    let (mut a, mut b, mut norm) = (0.0f64, 0.0f64, 0.0f64);
    for i in 0..flat.len() {
        let f = Vec2::from_array(flat[i]) - fc;
        let o = old[i] - oc;
        a += f.x as f64 * o.x as f64 + f.y as f64 * o.y as f64;
        b += f.x as f64 * o.y as f64 - f.y as f64 * o.x as f64;
        norm += f.x as f64 * f.x as f64 + f.y as f64 * f.y as f64;
    }
    let (scale, rot) = if norm > 1e-24 {
        let det = (a * a + b * b).sqrt();
        if det <= 1e-30 {
            return Err(format!(
                "cannot re-solve UV island {island}: degenerate chart transform"
            ));
        }
        ((det / norm) as f32, b.atan2(a) as f32)
    } else {
        return Err(format!(
            "cannot re-solve UV island {island}: solver chart has zero area"
        ));
    };
    let (s, c) = rot.sin_cos();
    let max_uv = UDIM_GRID as f32;
    let mut placed: Vec<Vec2> = Vec::with_capacity(flat.len());
    for &p in &flat {
        let f = Vec2::from_array(p) - fc;
        placed.push(oc + Vec2::new((f.x * c - f.y * s) * scale, (f.x * s + f.y * c) * scale));
    }
    // Keep the solved chart inside the tile grid: translate it by the smallest offset that
    // fits; only fail when the chart itself is larger than the grid.
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for q in &placed {
        min_x = min_x.min(q.x);
        min_y = min_y.min(q.y);
        max_x = max_x.max(q.x);
        max_y = max_y.max(q.y);
    }
    if max_x - min_x > max_uv || max_y - min_y > max_uv {
        return Err(format!(
            "re-solving UV island {island} would leave the {UDIM_GRID} x {UDIM_GRID} tile grid"
        ));
    }
    let shift_x = if min_x < 0.0 {
        -min_x
    } else if max_x > max_uv {
        max_uv - max_x
    } else {
        0.0
    };
    let shift_y = if min_y < 0.0 {
        -min_y
    } else if max_y > max_uv {
        max_uv - max_y
    } else {
        0.0
    };
    let next: Vec<[f32; 2]> = placed
        .iter()
        .map(|q| {
            [
                (q.x + shift_x).clamp(0.0, max_uv),
                (q.y + shift_y).clamp(0.0, max_uv),
            ]
        })
        .collect();
    for (i, &t) in tris.iter().enumerate() {
        for k in 0..3 {
            uv.uvs[t * 3 + k] = next[i * 3 + k];
        }
    }
    refresh_island(uv, island);
    recompute_coverage(uv);
    let after = measure_uv_distortion(mesh, uv);
    let ai = &after.islands[island];
    Ok(ResolveStats {
        island,
        triangles: n,
        angle_before: bi.angle_mean,
        angle_after: ai.angle_mean,
        area_before: bi.area_mean,
        area_after: ai.area_mean,
        total_angle_before: before.total_angle_mean,
        total_angle_after: after.total_angle_mean,
        total_area_before: before.total_area_mean,
        total_area_after: after.total_area_mean,
        uv_scale: scale,
        uv_rotation_deg: rot.to_degrees(),
        solved: true,
    })
}

/// Stitch two picked edges and then (when `auto_resolve` is true) re-solve the merged chart
/// with LSCM (v1.10.0). Returns the stitch result and the resolve numbers (`None` when the
/// solve failed; the stitch itself is kept either way, and the reason is in the error
/// string of the `Err` variant only when the stitch failed).
pub fn stitch_edges_resolved(
    mesh: &Mesh,
    uv: &mut UvLayout,
    edge_a: (usize, usize),
    edge_b: (usize, usize),
    auto_resolve: bool,
) -> Result<(IslandMergeResult, Option<ResolveStats>), String> {
    let res = stitch_edges(mesh, uv, edge_a, edge_b)?;
    let resolve = if auto_resolve {
        auto_resolve_island(mesh, uv, res.island)
    } else {
        None
    };
    Ok((res, resolve))
}

/// Merge two islands that share a 3D mesh edge and then (when `auto_resolve` is true)
/// re-solve the merged chart with LSCM (v1.10.0). See [`stitch_edges_resolved`].
pub fn merge_islands_resolved(
    mesh: &Mesh,
    uv: &mut UvLayout,
    a: usize,
    b: usize,
    auto_resolve: bool,
) -> Result<(IslandMergeResult, Option<ResolveStats>), String> {
    let res = merge_islands(mesh, uv, a, b)?;
    let resolve = if auto_resolve {
        auto_resolve_island(mesh, uv, res.island)
    } else {
        None
    };
    Ok((res, resolve))
}

/// Try to re-solve one island, but keep the merged/stitched layout when the solver cannot
/// help: a solve that fails or makes the island's combined angle + area distortion worse is
/// rolled back and `None` is returned.
fn auto_resolve_island(mesh: &Mesh, uv: &mut UvLayout, island: usize) -> Option<ResolveStats> {
    let tris = island_triangles(uv, island);
    if tris.is_empty() {
        return None;
    }
    let snapshot: Vec<[f32; 2]> = tris
        .iter()
        .flat_map(|&t| [uv.uvs[t * 3], uv.uvs[t * 3 + 1], uv.uvs[t * 3 + 2]])
        .collect();
    match resolve_uv_island(mesh, uv, island) {
        Ok(stats)
            if (stats.angle_after + stats.area_after)
                <= (stats.angle_before + stats.area_before) + 1e-4 =>
        {
            Some(stats)
        }
        _ => {
            for (i, &t) in tris.iter().enumerate() {
                uv.uvs[t * 3] = snapshot[i * 3];
                uv.uvs[t * 3 + 1] = snapshot[i * 3 + 1];
                uv.uvs[t * 3 + 2] = snapshot[i * 3 + 2];
            }
            refresh_island(uv, island);
            recompute_coverage(uv);
            None
        }
    }
}
