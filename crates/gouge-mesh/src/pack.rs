//! Strong cost-based multi-tile UV packer (v1.10.0).
//!
//! The v1.9.0 shelf packer (`repack_uv`) is kept unchanged. This module adds
//! [`strong_pack_uv`]: a MaxRects packer over a target rectangle of 2, 4 or 8 UDIM tiles (or
//! the used tile grid) with several deterministic placement strategies. Every strategy is
//! scored with a cost function on:
//!
//! * **fill** - `1 - fill_ratio` (uncovered fraction of the used tiles),
//! * **distortion** - `0.5 * (total angle distortion + total area distortion)` measured on
//!   the resulting layout with [`crate::measure_uv_distortion`],
//! * **seam length** - the fraction of island boundary UV length that lies on the outer
//!   rectangle border or crosses an internal tile border (`seam_ratio`).
//!
//! The layout with the lowest cost wins. Every island is placed with one uniform scale and
//! similarity-preserving rotation, so packing itself adds no distortion.

use crate::uv::best_bbox_rotation;
use crate::uv_edit::{
    island_triangles, measure_uv_distortion, recompute_coverage, refresh_island, tri_island_valid,
};
use crate::Mesh;
use glam::Vec2;
use gouge_core::uv::{udim_cell, MAX_PADDING};
use gouge_core::UvLayout;
use std::collections::HashMap;

/// Weights of the strong packer's cost function (v1.10.0).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PackCostWeights {
    pub fill: f32,
    pub distortion: f32,
    pub seam: f32,
}

impl Default for PackCostWeights {
    fn default() -> Self {
        Self {
            fill: 1.0,
            distortion: 0.5,
            seam: 0.25,
        }
    }
}

/// Options of [`strong_pack_uv`] (v1.10.0).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StrongPackOptions {
    /// Island padding in atlas pixels (0 to `MAX_PADDING`).
    pub margin_px: f32,
    /// Allow 90 degree turns of each island (and its minimal-bbox rotation).
    pub rotate_to_fit: bool,
    /// Target tiles: `2` (2 x 1), `4` (2 x 2) or `8` (4 x 2) UDIM tiles starting at tile 0,
    /// or `0` to use the bounding rectangle of the tiles the layout already uses.
    pub tile_count: u32,
    pub weights: PackCostWeights,
}

impl Default for StrongPackOptions {
    fn default() -> Self {
        Self {
            margin_px: 2.0,
            rotate_to_fit: true,
            tile_count: 0,
            weights: PackCostWeights::default(),
        }
    }
}

impl StrongPackOptions {
    pub fn validate(&self) -> Result<(), String> {
        if !(self.margin_px.is_finite() && (0.0..=MAX_PADDING).contains(&self.margin_px)) {
            return Err(format!(
                "pack margin {:.1} is outside 0..={MAX_PADDING} pixels",
                self.margin_px
            ));
        }
        if !matches!(self.tile_count, 0 | 2 | 4 | 8) {
            return Err(format!(
                "tile count {} is not supported: use 0 (used tiles), 2, 4 or 8",
                self.tile_count
            ));
        }
        let w = &self.weights;
        if !(w.fill.is_finite() && w.distortion.is_finite() && w.seam.is_finite())
            || w.fill < 0.0
            || w.distortion < 0.0
            || w.seam < 0.0
        {
            return Err("pack cost weights must be finite numbers >= 0".to_owned());
        }
        Ok(())
    }
}

/// Cost of one packing candidate (v1.10.0).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PackCost {
    /// Mean covered fraction over the used tiles (same statistic as `UvPackStats::fill_ratio`).
    pub fill_ratio: f32,
    /// Mean of the layout's total angle and area distortion.
    pub distortion: f32,
    /// Island boundary UV length on the outer border or crossing an internal tile border.
    pub seam_length: f32,
    /// `seam_length` divided by the total island boundary UV length.
    pub seam_ratio: f32,
    /// `fill * (1 - fill_ratio) + distortion * distortion + seam * seam_ratio`.
    pub total: f32,
    pub weight_fill: f32,
    pub weight_distortion: f32,
    pub weight_seam: f32,
}

struct Item {
    corners: Vec<usize>,
    /// Local UVs of each corner after the minimal-bbox rotation, starting at (0, 0).
    base: Vec<[f32; 2]>,
    w: f32,
    h: f32,
}

impl Item {
    fn variant(&self, turned: bool) -> (Vec<[f32; 2]>, f32, f32) {
        if !turned {
            (self.base.clone(), self.w, self.h)
        } else {
            (
                self.base.iter().map(|p| [self.h - p[1], p[0]]).collect(),
                self.h,
                self.w,
            )
        }
    }
}

#[derive(Clone, Copy)]
struct FRect {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

fn maxrects_pack(
    items: &[Item],
    order: &[usize],
    rect_w: f32,
    rect_h: f32,
    pad: f32,
    scale: f32,
    allow_turn: bool,
) -> Option<Vec<(f32, f32, bool)>> {
    let mut free = vec![FRect {
        x: 0.0,
        y: 0.0,
        w: rect_w,
        h: rect_h,
    }];
    let mut places = vec![(0.0f32, 0.0f32, false); items.len()];
    for &i in order {
        let it = &items[i];
        let mut best: Option<(usize, bool, f32, f32, f32)> = None;
        for turned in [false, true] {
            if turned && !allow_turn {
                continue;
            }
            let (_, w0, h0) = it.variant(turned);
            let w = w0 * scale + pad;
            let h = h0 * scale + pad;
            for (fi, f) in free.iter().enumerate() {
                if w > f.w + 1e-7 || h > f.h + 1e-7 {
                    continue;
                }
                let left_x = f.w - w;
                let left_y = f.h - h;
                let short = left_x.min(left_y);
                let long = left_x.max(left_y);
                let better = match best {
                    None => true,
                    Some((_, _, bs, bl, _)) => {
                        short < bs - 1e-7 || ((short - bs).abs() <= 1e-7 && long < bl - 1e-7)
                    }
                };
                if better {
                    best = Some((fi, turned, short, long, h));
                }
            }
        }
        let (fi, turned, _, _, _) = best?;
        let (_, w0, h0) = it.variant(turned);
        let w = w0 * scale + pad;
        let h = h0 * scale + pad;
        let placed = FRect {
            x: free[fi].x,
            y: free[fi].y,
            w,
            h,
        };
        places[i] = (placed.x, placed.y, turned);
        // Split every free rectangle that overlaps the placed rectangle.
        let mut next: Vec<FRect> = Vec::with_capacity(free.len() + 4);
        for f in &free {
            if !(placed.x < f.x + f.w - 1e-7
                && placed.x + placed.w > f.x + 1e-7
                && placed.y < f.y + f.h - 1e-7
                && placed.y + placed.h > f.y + 1e-7)
            {
                next.push(*f);
                continue;
            }
            if placed.x > f.x + 1e-7 {
                next.push(FRect {
                    x: f.x,
                    y: f.y,
                    w: placed.x - f.x,
                    h: f.h,
                });
            }
            if placed.x + placed.w < f.x + f.w - 1e-7 {
                next.push(FRect {
                    x: placed.x + placed.w,
                    y: f.y,
                    w: f.x + f.w - (placed.x + placed.w),
                    h: f.h,
                });
            }
            if placed.y > f.y + 1e-7 {
                next.push(FRect {
                    x: f.x,
                    y: f.y,
                    w: f.w,
                    h: placed.y - f.y,
                });
            }
            if placed.y + placed.h < f.y + f.h - 1e-7 {
                next.push(FRect {
                    x: f.x,
                    y: placed.y + placed.h,
                    w: f.w,
                    h: f.y + f.h - (placed.y + placed.h),
                });
            }
        }
        // Remove free rectangles contained in another one.
        let mut pruned: Vec<FRect> = Vec::with_capacity(next.len());
        for (a, ra) in next.iter().enumerate() {
            let mut contained = false;
            for (b, rb) in next.iter().enumerate() {
                if a == b {
                    continue;
                }
                if ra.x >= rb.x - 1e-7
                    && ra.y >= rb.y - 1e-7
                    && ra.x + ra.w <= rb.x + rb.w + 1e-7
                    && ra.y + ra.h <= rb.y + rb.h + 1e-7
                    && (ra.w * ra.h < rb.w * rb.h - 1e-9 || a > b)
                {
                    contained = true;
                    break;
                }
            }
            if !contained {
                pruned.push(*ra);
            }
        }
        free = pruned;
    }
    Some(places)
}

/// Rectangle (in tiles) for a tile count: 2 -> 2 x 1, 4 -> 2 x 2, 8 -> 4 x 2.
fn tile_layout(tile_count: u32) -> (u32, u32) {
    match tile_count {
        2 => (2, 1),
        4 => (2, 2),
        8 => (4, 2),
        _ => (1, 1),
    }
}

fn border_seam(uv: &UvLayout, mesh: &Mesh, rect: [f32; 4], tol: f32) -> (f32, f32) {
    let (rx0, ry0, rx1, ry1) = (rect[0], rect[1], rect[2], rect[3]);
    let mut seam = 0.0f64;
    let mut total = 0.0f64;
    for isl in 0..uv.islands.len() {
        let tris = island_triangles(uv, isl);
        let mut counts: HashMap<(u32, u32), u32> = HashMap::new();
        for &t in &tris {
            let v = [
                mesh.indices[t * 3],
                mesh.indices[t * 3 + 1],
                mesh.indices[t * 3 + 2],
            ];
            for (a, b) in [(0usize, 1usize), (1, 2), (2, 0)] {
                let key = if v[a] <= v[b] {
                    (v[a], v[b])
                } else {
                    (v[b], v[a])
                };
                *counts.entry(key).or_insert(0) += 1;
            }
        }
        for &t in &tris {
            let v = [
                mesh.indices[t * 3],
                mesh.indices[t * 3 + 1],
                mesh.indices[t * 3 + 2],
            ];
            for (a, b) in [(0usize, 1usize), (1, 2), (2, 0)] {
                let key = if v[a] <= v[b] {
                    (v[a], v[b])
                } else {
                    (v[b], v[a])
                };
                if counts.get(&key).copied().unwrap_or(0) != 1 {
                    continue;
                }
                let p = Vec2::from_array(uv.uvs[t * 3 + a]);
                let q = Vec2::from_array(uv.uvs[t * 3 + b]);
                let len = (q - p).length() as f64;
                if len <= 0.0 {
                    continue;
                }
                total += len;
                let on_outer = (p.x - rx0).abs() <= tol && (q.x - rx0).abs() <= tol
                    || (p.x - rx1).abs() <= tol && (q.x - rx1).abs() <= tol
                    || (p.y - ry0).abs() <= tol && (q.y - ry0).abs() <= tol
                    || (p.y - ry1).abs() <= tol && (q.y - ry1).abs() <= tol;
                let mut crosses = false;
                let lo_x = p.x.min(q.x);
                let hi_x = p.x.max(q.x);
                let lo_y = p.y.min(q.y);
                let hi_y = p.y.max(q.y);
                let first_x = (lo_x - 1e-6).floor() as i32 + 1;
                let last_x = (hi_x + 1e-6).ceil() as i32 - 1;
                for c in first_x..=last_x {
                    let cf = c as f32;
                    if cf > rx0 + 1e-4 && cf < rx1 - 1e-4 {
                        crosses = true;
                    }
                }
                let first_y = (lo_y - 1e-6).floor() as i32 + 1;
                let last_y = (hi_y + 1e-6).ceil() as i32 - 1;
                for c in first_y..=last_y {
                    let cf = c as f32;
                    if cf > ry0 + 1e-4 && cf < ry1 - 1e-4 {
                        crosses = true;
                    }
                }
                if on_outer || crosses {
                    seam += len;
                }
            }
        }
    }
    (seam as f32, total as f32)
}

/// Pack all UV islands with the strong cost-based multi-tile packer (v1.10.0).
///
/// See the module documentation for the cost function. Every island is kept at one uniform
/// scale (no overlap, never beyond the outer rectangle border, islands may cross internal
/// tile borders), the best of several deterministic placement strategies is kept, and the
/// layout is refreshed. Returns the same statistics as [`crate::repack_uv`] plus the winning
/// [`PackCost`] in `cost`.
pub fn strong_pack_uv(
    mesh: &Mesh,
    uv: &mut UvLayout,
    opts: &StrongPackOptions,
) -> Result<crate::UvPackStats, String> {
    opts.validate()?;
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
    if uv.atlas_size == 0 {
        return Err("atlas size must be positive".to_owned());
    }
    crate::ensure_tri_island(mesh, uv);
    if !tri_island_valid(uv) {
        return Err(
            "the UV layout has no valid triangle-to-island map: unwrap or repack first".to_owned(),
        );
    }
    let rect = if opts.tile_count != 0 {
        let (cols, rows) = tile_layout(opts.tile_count);
        [0.0f32, 0.0, cols as f32, rows as f32]
    } else {
        let tiles = uv.tiles_used();
        if tiles.is_empty() {
            [0.0, 0.0, 1.0, 1.0]
        } else {
            let (mut c0, mut r0, mut c1, mut r1) = (u32::MAX, u32::MAX, 0u32, 0u32);
            for &t in &tiles {
                let (cu, cv) = udim_cell(t);
                c0 = c0.min(cu);
                r0 = r0.min(cv);
                c1 = c1.max(cu);
                r1 = r1.max(cv);
            }
            [c0 as f32, r0 as f32, (c1 + 1) as f32, (r1 + 1) as f32]
        }
    };
    let (rw, rh) = (rect[2] - rect[0], rect[3] - rect[1]);
    // Build items: local island UVs with the minimal-bbox rotation, starting at (0, 0).
    let mut items: Vec<Item> = Vec::with_capacity(uv.islands.len());
    for isl in 0..uv.islands.len() {
        let tris = island_triangles(uv, isl);
        if tris.is_empty() {
            continue;
        }
        let corners: Vec<usize> = tris
            .iter()
            .flat_map(|&t| [t * 3, t * 3 + 1, t * 3 + 2])
            .collect();
        let mut lo = Vec2::splat(f32::INFINITY);
        for &c in &corners {
            lo = lo.min(Vec2::from_array(uv.uvs[c]));
        }
        let mut local: Vec<[f32; 2]> = corners
            .iter()
            .map(|&c| [uv.uvs[c][0] - lo.x, uv.uvs[c][1] - lo.y])
            .collect();
        if opts.rotate_to_fit {
            let angle = best_bbox_rotation(&local);
            if angle.abs() > 1e-6 {
                let (s, co) = angle.sin_cos();
                let rot: Vec<Vec2> = local
                    .iter()
                    .map(|p| Vec2::new(p[0] * co + p[1] * s, -p[0] * s + p[1] * co))
                    .collect();
                let mut rlo = Vec2::splat(f32::INFINITY);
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
        let (w, h) = ((hi2.x - lo2.x).max(0.0), (hi2.y - lo2.y).max(0.0));
        items.push(Item {
            corners,
            base: local,
            w,
            h,
        });
    }
    if items.is_empty() {
        return Err("the UV layout has no islands to pack".to_owned());
    }
    let pad = (opts.margin_px / uv.atlas_size.max(1) as f32).clamp(0.0, 0.5);
    let total_raw: f64 = items.iter().map(|i| i.w as f64 * i.h as f64).sum();
    let max_dim = items.iter().map(|i| i.w.max(i.h)).fold(0.0f32, f32::max);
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
    // Candidate orderings (deterministic seeds).
    let mut strategies: Vec<(&str, Vec<usize>)> = Vec::new();
    let mut by = |key: &dyn Fn(&Item) -> f32, name: &'static str| {
        let mut order: Vec<usize> = (0..items.len()).collect();
        order.sort_by(|&a, &b| {
            key(&items[b])
                .partial_cmp(&key(&items[a]))
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.cmp(&b))
        });
        strategies.push((name, order));
    };
    by(&|it| it.w * it.h, "area");
    by(&|it| it.h, "height");
    by(&|it| it.w.max(it.h), "max-side");
    by(&|it| 2.0 * (it.w + it.h), "perimeter");
    by(&|it| it.w, "width");
    let allow_turn = opts.rotate_to_fit;
    let w = &opts.weights;
    let mut best: Option<(f32, Vec<[f32; 2]>, PackCost, f32)> = None;
    let saved_uvs = uv.uvs.clone();
    for (_name, order) in &strategies {
        let feasible = |scale: f32| maxrects_pack(&items, order, rw, rh, pad, scale, allow_turn);
        // Largest feasible uniform scale by binary search (48 iterations).
        let (scale, places) = if let Some(p) = feasible(hi) {
            (hi, p)
        } else {
            let mut lo = 0.0f32;
            let mut high = hi.max(1e-6);
            let mut ok = None;
            for _ in 0..48 {
                let mid = 0.5 * (lo + high);
                match feasible(mid) {
                    Some(p) => {
                        lo = mid;
                        ok = Some((mid, p));
                    }
                    None => high = mid,
                }
                if high - lo <= 1e-7 {
                    break;
                }
            }
            match ok {
                Some(v) => v,
                None => continue,
            }
        };
        // Write the candidate into the layout and measure it.
        let mut next_uvs = saved_uvs.clone();
        for (i, it) in items.iter().enumerate() {
            let (px, py, turned) = places[i];
            let (local, _, _) = it.variant(turned);
            for (k, &c) in it.corners.iter().enumerate() {
                let p = local[k];
                next_uvs[c] = [
                    (rect[0] + px + p[0] * scale).clamp(rect[0], rect[2]),
                    (rect[1] + py + p[1] * scale).clamp(rect[1], rect[3]),
                ];
            }
        }
        uv.uvs = next_uvs;
        for i in 0..uv.islands.len() {
            refresh_island(uv, i);
        }
        recompute_coverage(uv);
        let report = measure_uv_distortion(mesh, uv);
        let distortion = 0.5 * (report.total_angle_mean + report.total_area_mean);
        let (seam_length, total_boundary) = border_seam(uv, mesh, rect, pad + 1e-3);
        let seam_ratio = if total_boundary > 1e-9 {
            (seam_length / total_boundary).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let fill_ratio = uv.coverage.clamp(0.0, 1.0);
        let total = w.fill * (1.0 - fill_ratio) + w.distortion * distortion + w.seam * seam_ratio;
        let cost = PackCost {
            fill_ratio,
            distortion,
            seam_length,
            seam_ratio,
            total,
            weight_fill: w.fill,
            weight_distortion: w.distortion,
            weight_seam: w.seam,
        };
        let better = match &best {
            None => true,
            Some((bt, _, _, _)) => total < *bt - 1e-9,
        };
        if better {
            best = Some((total, uv.uvs.clone(), cost, scale));
        }
    }
    let Some((_total, best_uvs, cost, scale)) = best else {
        uv.uvs = saved_uvs;
        return Err("strong packer could not fit the islands into the target tiles".to_owned());
    };
    let _ = scale;
    uv.uvs = best_uvs;
    for i in 0..uv.islands.len() {
        refresh_island(uv, i);
    }
    uv.rotate_to_fit = opts.rotate_to_fit;
    uv.padding_px = opts.margin_px;
    recompute_coverage(uv);
    let cost = PackCost {
        fill_ratio: uv.coverage.clamp(0.0, 1.0),
        ..cost
    };
    Ok(crate::UvPackStats {
        tiles: uv.tiles_used(),
        islands: uv.islands.len(),
        fill_ratio: uv.coverage,
        atlas_size: uv.atlas_size,
        rotate_to_fit: opts.rotate_to_fit,
        cross_tile: true,
        cost: Some(cost),
    })
}
