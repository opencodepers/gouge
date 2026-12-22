//! Shell extraction from a masked or painted region, and a thickness and cavity check that
//! reports thin regions of a level.
//!
//! Shell extraction builds a new volume from the active level: inside the selected region
//! (mask > 0, painted cells, or either) the field becomes the original surface offset inward
//! by `thickness`:
//!
//! `shell(p) = max(f(p), -(f(p) + T))` for `-T <= f <= 0`, air elsewhere.
//!
//! That keeps the original outer surface exactly and adds a back surface `thickness` below it.
//! `smooth` Laplacian passes round the cut walls at the region border. The wall itself follows
//! the grid cells of the region, so it is a voxel staircase at the level resolution.
//!
//! The thickness check samples surface cells of a level, marches inward along the surface
//! normal up to `min_thickness`, and reports the cells that exit sooner (thin), the concave
//! cells (cavity curvature above the threshold), and connected thin regions.

use crate::doc::SculptDoc;
use crate::threads;
use crate::volume::{li, BCoord, Volume, BAND, BLOCK, BLOCK_POINTS};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};

/// Where the shell takes its region from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ShellSource {
    Mask,
    Paint,
    Any,
}

impl ShellSource {
    pub const ALL: [ShellSource; 3] = [ShellSource::Mask, ShellSource::Paint, ShellSource::Any];

    pub fn name(self) -> &'static str {
        match self {
            ShellSource::Mask => "mask",
            ShellSource::Paint => "paint",
            ShellSource::Any => "any",
        }
    }

    pub fn parse(s: &str) -> Option<ShellSource> {
        ShellSource::ALL
            .iter()
            .copied()
            .find(|k| k.name().eq_ignore_ascii_case(s.trim()))
    }
}

impl std::fmt::Display for ShellSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// Options for shell extraction.
#[derive(Clone, Debug)]
pub struct ShellOptions {
    /// Shell thickness in world units (0.005 to 0.5, default 0.05 = 5 mm).
    pub thickness: f32,
    /// Laplacian smoothing passes on the new shell (0 to 4, default 1).
    pub smooth: u32,
    /// Region source: mask, paint or any.
    pub source: ShellSource,
}

impl Default for ShellOptions {
    fn default() -> Self {
        Self {
            thickness: 0.05,
            smooth: 1,
            source: ShellSource::Mask,
        }
    }
}

impl ShellOptions {
    pub fn validate(&self) -> Result<(), String> {
        if !(self.thickness.is_finite() && (0.005..=0.5).contains(&self.thickness)) {
            return Err("shell thickness must be between 0.005 and 0.5 world units".to_owned());
        }
        if self.smooth > 4 {
            return Err("shell smooth passes must be 0 to 4".to_owned());
        }
        Ok(())
    }
}

/// Result of building a shell volume.
#[derive(Clone, Debug, Serialize)]
pub struct ShellStats {
    pub source: ShellSource,
    pub thickness: f32,
    pub thickness_mm: f32,
    pub smooth: u32,
    /// Grid cells inside the selected region near the original surface.
    pub region_cells: usize,
    pub active_blocks: usize,
    pub memory_bytes: usize,
    /// Bounding box of the shell in world units, `[[min x, min y, min z], [max ...]]`.
    pub bounds: Option<[[f32; 3]; 2]>,
}

impl ShellStats {
    pub fn volume_bounds(vol: &Volume) -> Option<[[f32; 3]; 2]> {
        vol.bounds().map(|(lo, hi)| [lo.to_array(), hi.to_array()])
    }
}

/// Options for the thickness and cavity check.
#[derive(Clone, Debug)]
pub struct ThicknessOptions {
    /// Minimum thickness in world units (0.005 to 0.5, default 0.04 = 4 mm).
    pub min_thickness: f32,
    /// Concave curvature threshold in inverse world units (0 to 100, default 1.0).
    pub cavity_threshold: f32,
    /// Largest number of thin regions listed in the report (default 16).
    pub max_regions: usize,
}

impl Default for ThicknessOptions {
    fn default() -> Self {
        Self {
            min_thickness: 0.04,
            cavity_threshold: 1.0,
            max_regions: 16,
        }
    }
}

impl ThicknessOptions {
    pub fn validate(&self) -> Result<(), String> {
        if !(self.min_thickness.is_finite() && (0.005..=0.5).contains(&self.min_thickness)) {
            return Err("min thickness must be between 0.005 and 0.5 world units".to_owned());
        }
        if !(self.cavity_threshold.is_finite() && (0.0..=100.0).contains(&self.cavity_threshold)) {
            return Err("cavity threshold must be between 0 and 100 inverse units".to_owned());
        }
        Ok(())
    }
}

/// One connected thin region.
#[derive(Clone, Debug, Serialize)]
pub struct ThinRegion {
    pub cells: usize,
    /// World-space center of the region.
    pub center: [f32; 3],
    pub min_thickness: f32,
    pub cavity_cells: usize,
}

/// Report of the thickness and cavity check.
#[derive(Clone, Debug, Default, Serialize)]
pub struct ThicknessReport {
    pub res: f32,
    pub min_thickness: f32,
    pub cavity_threshold: f32,
    /// Surface grid cells sampled.
    pub cells_checked: usize,
    /// Cells whose thickness is below `min_thickness`.
    pub thin_cells: usize,
    pub thin_percent: f32,
    /// Concave surface cells (cavity curvature above the threshold).
    pub cavity_cells: usize,
    /// Cells that are both thin and concave.
    pub thin_cavity_cells: usize,
    /// Smallest measured thickness (equal to `min_thickness` when nothing is thin).
    pub min_measured: f32,
    /// Mean measured thickness, capped at `min_thickness`.
    pub mean_thickness: f32,
    pub region_count: usize,
    /// Largest thin regions (up to `max_regions`).
    pub thin_regions: Vec<ThinRegion>,
    /// Mask cells painted by `mark` (0 when the mask was not changed).
    pub masked_cells: usize,
    pub ms: f64,
}

/// Build a shell volume from the selected region of `vol`.
pub fn build_shell(vol: &Volume, opts: &ShellOptions) -> Result<(Volume, ShellStats), String> {
    opts.validate()?;
    let t_vox = opts.thickness * vol.res;
    let coords = vol.active_coords();
    let res = vol.res;
    let source = opts.source;
    let in_region = |p: [i32; 3]| -> bool {
        let mask = vol.mask_at(p) > 0;
        let paint = {
            let c = vol.color_at(p);
            (c[0] | c[1] | c[2]) != 0
        };
        match source {
            ShellSource::Mask => mask,
            ShellSource::Paint => paint,
            ShellSource::Any => mask || paint,
        }
    };
    let results: Vec<(BCoord, [f32; BLOCK_POINTS], usize)> =
        threads::map_chunks(&coords, |chunk| {
            let mut out = Vec::with_capacity(chunk.len());
            for &b in chunk {
                let base = [b[0] * BLOCK, b[1] * BLOCK, b[2] * BLOCK];
                let mut arr = [BAND; BLOCK_POINTS];
                let mut any = false;
                let mut region_cells = 0usize;
                for lx in 0..9 {
                    for ly in 0..9 {
                        for lz in 0..9 {
                            let p = [base[0] + lx, base[1] + ly, base[2] + lz];
                            if !in_region(p) {
                                continue;
                            }
                            let f = vol.sample_grid_f(p);
                            if f > 0.5 || f < -t_vox {
                                continue;
                            }
                            region_cells += 1;
                            let shell = f.max(-(f + t_vox)).clamp(-BAND, BAND);
                            arr[li(lx, ly, lz)] = shell;
                            if shell.abs() < BAND {
                                any = true;
                            }
                        }
                    }
                }
                if any || region_cells > 0 {
                    out.push((b, arr, region_cells));
                }
            }
            out
        });
    let mut out = Volume::new(res, vol.origin);
    let mut region_cells = 0usize;
    for (b, arr, rc) in results {
        region_cells += rc;
        // Keep blocks that hold real shell samples (air-only blocks would add nothing).
        if arr.iter().any(|v| *v < BAND) {
            out.put_block(b, arr);
        }
    }
    if out.block_count() == 0 {
        return Err(format!(
            "no {source} region on the active level: select cells with the mask or paint first"
        ));
    }
    for _ in 0..opts.smooth {
        out = crate::doc::smooth_volume(&out);
    }
    let stats = ShellStats {
        source,
        thickness: opts.thickness,
        thickness_mm: opts.thickness * crate::doc::MM_PER_UNIT,
        smooth: opts.smooth,
        region_cells,
        active_blocks: out.block_count(),
        memory_bytes: out.stats().memory_bytes,
        bounds: ShellStats::volume_bounds(&out),
    };
    Ok((out, stats))
}

/// Thickness (in world units) of the solid at world point `p` along inward normal `n`, marching
/// at most `limit`. Returns `limit` when the solid is at least `limit` thick.
fn inward_thickness(vol: &Volume, p: Vec3, n: Vec3, limit: f32, dt: f32) -> f32 {
    // Surface cells near the zero level can sit slightly outside the solid, so first step in
    // until the ray enters the solid, then measure to where it exits on the far side.
    let mut t = 0.0f32;
    let mut inside_at: Option<f32> = None;
    while t < limit {
        let d = vol.sample_world(p - n * t);
        if d < 0.0 {
            inside_at = Some(t);
        } else if let Some(lo) = inside_at {
            let mut lo = lo;
            let mut hi = t;
            for _ in 0..12 {
                let mid = 0.5 * (lo + hi);
                if vol.sample_world(p - n * mid) >= 0.0 {
                    hi = mid;
                } else {
                    lo = mid;
                }
            }
            return hi.min(limit);
        }
        t += dt;
    }
    limit
}

type ThicknessResult = Result<(ThicknessReport, Vec<([i32; 3], u8)>), String>;

/// Check thickness and cavity on the active level and report thin regions. With `mark`, the thin
/// surface cells are written into the protection mask as one undo step.
pub fn check_thickness(vol: &Volume, opts: &ThicknessOptions, mark: bool) -> ThicknessResult {
    opts.validate()?;
    let t0 = std::time::Instant::now();
    let voxel = vol.voxel_size();
    let dt = (voxel * 0.5).max(opts.min_thickness / 32.0);
    let coords = vol.active_coords();
    let limit = opts.min_thickness;
    let cavity_threshold = opts.cavity_threshold;
    let res = vol.res;

    struct Sample {
        p: [i32; 3],
        thickness: f32,
        cavity: bool,
    }

    let samples: Vec<Sample> = threads::map_chunks(&coords, |chunk| {
        let mut out = Vec::new();
        for &b in chunk {
            let Some(data) = vol.active_block(b) else {
                continue;
            };
            let base = [b[0] * BLOCK, b[1] * BLOCK, b[2] * BLOCK];
            for lx in 0..8i32 {
                for ly in 0..8i32 {
                    for lz in 0..8i32 {
                        let idx = li(lx, ly, lz);
                        let f = data[idx];
                        if f.abs() > 0.75 {
                            continue;
                        }
                        let p = [base[0] + lx, base[1] + ly, base[2] + lz];
                        let world =
                            vol.grid_to_world(Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32));
                        let g = vol.gradient_world(world);
                        if g.length_squared() < 1e-10 {
                            continue;
                        }
                        let n = g.normalize();
                        let sum = vol.sample_grid_f([p[0] + 1, p[1], p[2]])
                            + vol.sample_grid_f([p[0] - 1, p[1], p[2]])
                            + vol.sample_grid_f([p[0], p[1] + 1, p[2]])
                            + vol.sample_grid_f([p[0], p[1] - 1, p[2]])
                            + vol.sample_grid_f([p[0], p[1], p[2] + 1])
                            + vol.sample_grid_f([p[0], p[1], p[2] - 1]);
                        let cavity = -(sum - 6.0 * f) * res * 0.5;
                        let thickness = inward_thickness(vol, world, n, limit, dt);
                        out.push(Sample {
                            p,
                            thickness,
                            cavity: cavity > cavity_threshold,
                        });
                    }
                }
            }
        }
        out
    });
    let mut report = ThicknessReport {
        res,
        min_thickness: opts.min_thickness,
        cavity_threshold: opts.cavity_threshold,
        cells_checked: samples.len(),
        ..Default::default()
    };
    if samples.is_empty() {
        report.ms = t0.elapsed().as_secs_f64() * 1000.0;
        return Ok((report, Vec::new()));
    }
    let eps = (voxel * 0.05).max(1e-5);
    let mut thin_map: HashMap<[i32; 3], (f32, bool)> = HashMap::new();
    let mut thin_total = 0usize;
    let mut sum = 0.0f64;
    let mut min_measured = limit;
    for s in &samples {
        report.cavity_cells += usize::from(s.cavity);
        sum += s.thickness as f64;
        let thin = s.thickness < limit - eps;
        if thin {
            thin_total += 1;
            if s.cavity {
                report.thin_cavity_cells += 1;
            }
            thin_map.insert(s.p, (s.thickness, s.cavity));
            min_measured = min_measured.min(s.thickness);
        }
    }
    report.thin_cells = thin_total;
    report.thin_percent = thin_total as f32 / samples.len() as f32 * 100.0;
    report.mean_thickness = (sum / samples.len() as f64) as f32;
    report.min_measured = min_measured;

    // Connected thin regions (6-neighbour flood fill over thin surface cells).
    let mut visited: HashMap<[i32; 3], bool> = HashMap::new();
    let mut regions: Vec<ThinRegion> = Vec::new();
    let mut keys: Vec<[i32; 3]> = thin_map.keys().copied().collect();
    keys.sort_unstable();
    for start in keys {
        if visited.contains_key(&start) {
            continue;
        }
        let mut queue = VecDeque::new();
        queue.push_back(start);
        visited.insert(start, true);
        let mut cells = 0usize;
        let mut cavity_cells = 0usize;
        let mut min_t = f32::INFINITY;
        let mut sum_w = Vec3::ZERO;
        while let Some(p) = queue.pop_front() {
            let (th, cav) = thin_map[&p];
            cells += 1;
            cavity_cells += usize::from(cav);
            min_t = min_t.min(th);
            sum_w += vol.grid_to_world(Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32));
            for a in 0..3 {
                for d in [-1i32, 1] {
                    let mut q = p;
                    q[a] += d;
                    if thin_map.contains_key(&q) && !visited.contains_key(&q) {
                        visited.insert(q, true);
                        queue.push_back(q);
                    }
                }
            }
        }
        let center = sum_w / cells as f32;
        regions.push(ThinRegion {
            cells,
            center: center.to_array(),
            min_thickness: min_t,
            cavity_cells,
        });
    }
    regions.sort_by(|a, b| {
        b.cells
            .cmp(&a.cells)
            .then_with(|| a.min_thickness.total_cmp(&b.min_thickness))
    });
    report.region_count = regions.len();
    let max_regions = opts.max_regions.max(1);
    regions.truncate(max_regions);
    report.thin_regions = regions;

    let cells: Vec<([i32; 3], u8)> = if mark {
        let mut k: Vec<[i32; 3]> = thin_map.keys().copied().collect();
        k.sort_unstable();
        k.into_iter().map(|p| (p, 255u8)).collect()
    } else {
        Vec::new()
    };
    report.ms = t0.elapsed().as_secs_f64() * 1000.0;
    Ok((report, cells))
}

impl SculptDoc {
    /// Extract a new shell subtool from the masked or painted region of the active level. The
    /// new subtool becomes active; undo removes it. `triangles` is filled by the caller when a
    /// mesh count is needed (the core does not depend on `gouge-mesh`).
    pub fn extract_shell(&mut self, opts: &ShellOptions) -> Result<ShellStats, String> {
        let base = self.volume.clone();
        let (shell, stats) = build_shell(&base, opts)?;
        let info = self.subtools_info();
        let material = info.subtools[info.active].material.clone();
        let count = info.count;
        let name = format!("shell {count}");
        self.add_subtool(&name, shell, &material)?;
        Ok(stats)
    }

    /// Check thickness and cavity on the active level; with `mark`, mask the thin cells as one
    /// undo step.
    pub fn thickness_check(
        &mut self,
        opts: &ThicknessOptions,
        mark: bool,
    ) -> Result<ThicknessReport, String> {
        let vol = self.volume.clone();
        let (mut report, cells) = check_thickness(&vol, opts, mark)?;
        if mark && !cells.is_empty() {
            self.paint_mask_cells(&cells)?;
            report.masked_cells = cells.len();
        }
        Ok(report)
    }
}
