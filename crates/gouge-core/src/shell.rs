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

use crate::doc::{delta_sample, Layer, SculptDoc};
use crate::threads;
use crate::volume::{li, BCoord, Volume, BAND, BLOCK, BLOCK_POINTS, COLOR_BLOCK_BYTES};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, VecDeque};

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
    /// Copy the protection mask, polypaint colour, polygroups and the active level's sculpt
    /// layers of the source onto the shell (default true).
    pub copy: bool,
}

impl Default for ShellOptions {
    fn default() -> Self {
        Self {
            thickness: 0.05,
            smooth: 1,
            source: ShellSource::Mask,
            copy: true,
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
    /// True when mask, colour, polygroups and layers were copied from the source.
    pub copy: bool,
    /// Shell cells that received a non-zero protection mask value.
    pub masks_copied: usize,
    /// Shell cells that received a polypaint colour.
    pub color_cells: usize,
    /// Shell cells that received a non-zero polygroup id.
    pub groups_copied: usize,
    /// Source active-level sculpt layers copied onto the shell.
    pub layers_copied: usize,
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
    /// Rays cast per surface cell: 1 along the inward normal plus `rays - 1` rays spread on a
    /// cone around it (1 to 9, default 5). The measured thickness is the minimum over the rays.
    pub rays: u8,
    /// Half-angle of the ray cone in degrees (0 to 60, default 30). 0 makes every ray follow
    /// the inward normal.
    pub cone_deg: f32,
}

impl Default for ThicknessOptions {
    fn default() -> Self {
        Self {
            min_thickness: 0.04,
            cavity_threshold: 1.0,
            max_regions: 16,
            rays: 5,
            cone_deg: 30.0,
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
        if !(1..=9).contains(&self.rays) {
            return Err("thickness rays must be 1 to 9".to_owned());
        }
        if !(self.cone_deg.is_finite() && (0.0..=60.0).contains(&self.cone_deg)) {
            return Err("thickness cone angle must be between 0 and 60 degrees".to_owned());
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
    /// Surface cells where a ray found solid again behind an air gap (an interior void).
    pub void_cells: usize,
    /// Rays cast per surface cell.
    pub rays: u8,
    /// Half-angle of the ray cone in degrees.
    pub cone_deg: f32,
    /// Mask cells painted by `mark` (0 when the mask was not changed).
    pub masked_cells: usize,
    pub ms: f64,
}

/// Build a shell volume from the selected region of `vol`.
pub fn build_shell(vol: &Volume, opts: &ShellOptions) -> Result<(Volume, ShellStats), String> {
    let (out, stats, _) = build_shell_full(vol, opts, &[], 0)?;
    Ok((out, stats))
}

/// Build a shell volume from the selected region of `vol`, copy the protection mask,
/// polypaint colour and polygroups at the shell's grid cells, and copy the layers of
/// `source_level` (deltas clipped to the shell band). Returns the shell volume, the stats and
/// the copied layers (all on level 0 of the new subtool).
pub fn build_shell_full(
    vol: &Volume,
    opts: &ShellOptions,
    source_layers: &[Layer],
    source_level: usize,
) -> Result<(Volume, ShellStats, Vec<Layer>), String> {
    opts.validate()?;
    let t_vox = opts.thickness * vol.res;
    let coords = vol.active_coords();
    let res = vol.res;
    let source = opts.source;
    let copy = opts.copy;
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
    struct BlockOut {
        b: BCoord,
        arr: [f32; BLOCK_POINTS],
        mask: Option<Box<[u8; BLOCK_POINTS]>>,
        group: Option<Box<[u8; BLOCK_POINTS]>>,
        color: Option<Box<[u8; COLOR_BLOCK_BYTES]>>,
        region_cells: usize,
        masks_copied: usize,
        color_cells: usize,
        groups_copied: usize,
    }
    let results: Vec<BlockOut> = threads::map_chunks(&coords, |chunk| {
        let mut out = Vec::with_capacity(chunk.len());
        for &b in chunk {
            let base = [b[0] * BLOCK, b[1] * BLOCK, b[2] * BLOCK];
            let mut arr = [BAND; BLOCK_POINTS];
            let mut mask_arr = [0u8; BLOCK_POINTS];
            let mut group_arr = [0u8; BLOCK_POINTS];
            let mut color_arr = [0u8; COLOR_BLOCK_BYTES];
            let mut any = false;
            let mut any_mask = false;
            let mut any_group = false;
            let mut any_color = false;
            let mut region_cells = 0usize;
            let mut masks_copied = 0usize;
            let mut color_cells = 0usize;
            let mut groups_copied = 0usize;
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
                        let i = li(lx, ly, lz);
                        let shell = f.max(-(f + t_vox)).clamp(-BAND, BAND);
                        arr[i] = shell;
                        if shell.abs() < BAND {
                            any = true;
                        }
                        if copy {
                            let m = vol.mask_at(p);
                            if m != 0 {
                                mask_arr[i] = m;
                                masks_copied += 1;
                                any_mask = true;
                            }
                            let g = vol.group_at(p);
                            if g != 0 {
                                group_arr[i] = g;
                                groups_copied += 1;
                                any_group = true;
                            }
                            let c = vol.color_at(p);
                            if c != [0, 0, 0] {
                                let ci = i * 3;
                                color_arr[ci] = c[0];
                                color_arr[ci + 1] = c[1];
                                color_arr[ci + 2] = c[2];
                                color_cells += 1;
                                any_color = true;
                            }
                        }
                    }
                }
            }
            if any || region_cells > 0 {
                out.push(BlockOut {
                    b,
                    arr,
                    mask: if any_mask {
                        Some(Box::new(mask_arr))
                    } else {
                        None
                    },
                    group: if any_group {
                        Some(Box::new(group_arr))
                    } else {
                        None
                    },
                    color: if any_color {
                        Some(Box::new(color_arr))
                    } else {
                        None
                    },
                    region_cells,
                    masks_copied,
                    color_cells,
                    groups_copied,
                });
            }
        }
        out
    });
    let mut out = Volume::new(res, vol.origin);
    let mut region_cells = 0usize;
    let mut masks_copied = 0usize;
    let mut color_cells = 0usize;
    let mut groups_copied = 0usize;
    for r in results {
        region_cells += r.region_cells;
        masks_copied += r.masks_copied;
        color_cells += r.color_cells;
        groups_copied += r.groups_copied;
        // Keep blocks that hold real shell samples (air-only blocks would add nothing).
        if r.arr.iter().any(|v| *v < BAND) {
            out.put_block(r.b, r.arr);
            if let Some(m) = r.mask {
                out.set_mask_block(r.b, Some(m));
            }
            if let Some(g) = r.group {
                out.set_group_block(r.b, Some(g));
            }
            if let Some(c) = r.color {
                out.set_color_block(r.b, Some(c));
            }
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
    // Copy the active-level sculpt layers with their deltas limited to the shell band.
    let mut new_layers: Vec<Layer> = Vec::new();
    if copy {
        for l in source_layers.iter().filter(|l| l.level == source_level) {
            let mut nl = l.clone();
            nl.level = 0;
            let mut deltas: BTreeMap<BCoord, [f32; BLOCK_POINTS]> = BTreeMap::new();
            for b in out.active_coords() {
                let basep = [b[0] * BLOCK, b[1] * BLOCK, b[2] * BLOCK];
                let mut arr = [0.0f32; BLOCK_POINTS];
                let mut any = false;
                for lx in 0..9 {
                    for ly in 0..9 {
                        for lz in 0..9 {
                            let p = [basep[0] + lx, basep[1] + ly, basep[2] + lz];
                            if out.sample_grid_f(p).abs() >= BAND - 1e-6 {
                                continue;
                            }
                            let d = delta_sample(
                                &l.deltas,
                                Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32),
                            );
                            if d != 0.0 {
                                arr[li(lx, ly, lz)] = d;
                                any = true;
                            }
                        }
                    }
                }
                if any {
                    deltas.insert(b, arr);
                }
            }
            nl.deltas = deltas;
            new_layers.push(nl);
        }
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
        copy,
        masks_copied,
        color_cells,
        groups_copied,
        layers_copied: new_layers.len(),
    };
    Ok((out, stats, new_layers))
}

/// Thickness (in world units) of the solid at world point `p` along inward direction `dir`,
/// marching at most `limit`. Returns `(thickness, void)`: `limit` when the solid is at least
/// `limit` thick; `void` is true when the ray finds solid again behind an air gap after its
/// first exit.
fn inward_ray(vol: &Volume, p: Vec3, dir: Vec3, limit: f32, dt: f32) -> (f32, bool) {
    // Surface cells near the zero level can sit slightly outside the solid, so first step in
    // until the ray enters the solid, then measure to where it exits on the far side.
    let mut t = 0.0f32;
    let mut inside_at: Option<f32> = None;
    let mut exited = false;
    let mut thickness = limit;
    let mut void = false;
    while t < limit {
        let d = vol.sample_world(p - dir * t);
        if !exited {
            if d < 0.0 {
                inside_at = Some(t);
            } else if let Some(lo) = inside_at {
                let mut lo = lo;
                let mut hi = t;
                for _ in 0..12 {
                    let mid = 0.5 * (lo + hi);
                    if vol.sample_world(p - dir * mid) >= 0.0 {
                        hi = mid;
                    } else {
                        lo = mid;
                    }
                }
                thickness = hi.min(limit);
                exited = true;
                // Keep marching past the first exit to detect a solid re-entry behind air.
                t = hi;
            }
        } else if d < 0.0 {
            void = true;
            break;
        }
        t += dt;
    }
    (thickness, void)
}

/// Orthonormal tangent basis around a unit normal.
fn tangent_basis(n: Vec3) -> (Vec3, Vec3) {
    let helper = if n.x.abs() < 0.9 { Vec3::X } else { Vec3::Y };
    let t1 = n.cross(helper).normalize();
    let t2 = n.cross(t1).normalize();
    (t1, t2)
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
        void: bool,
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
                        // One ray along the normal plus rays on a cone around it; the
                        // measured thickness is the least of them and a void is reported
                        // when any ray finds solid again behind an air gap.
                        let (t1, t2) = tangent_basis(n);
                        let cone = opts.cone_deg.to_radians();
                        let rays = opts.rays.max(1) as usize;
                        let mut thickness = limit;
                        let mut void = false;
                        for r in 0..rays {
                            let dir = if r == 0 || cone <= 0.0 {
                                n
                            } else {
                                let az = std::f32::consts::TAU * (r - 1) as f32 / (rays - 1) as f32;
                                (n * cone.cos() + (t1 * az.cos() + t2 * az.sin()) * cone.sin())
                                    .normalize()
                            };
                            let (th, v) = inward_ray(vol, world, dir, limit, dt);
                            thickness = thickness.min(th);
                            void |= v;
                        }
                        out.push(Sample {
                            p,
                            thickness,
                            cavity: cavity > cavity_threshold,
                            void,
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
        rays: opts.rays,
        cone_deg: opts.cone_deg,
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
        report.void_cells += usize::from(s.void);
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
    /// Extract a new shell subtool from the masked or painted region of the active level,
    /// carrying over the protection mask, colour, polygroups and active-level layers when
    /// `opts.copy` is true. The new subtool becomes active; undo removes it in one step.
    pub fn extract_shell(&mut self, opts: &ShellOptions) -> Result<ShellStats, String> {
        let base = self.volume.clone();
        let level = self.active_level();
        let layers: Vec<Layer> = self.active_layers().0.to_vec();
        let info = self.subtools_info();
        let material = info.subtools[info.active].material.clone();
        let count = info.count;
        let name = format!("shell {count}");
        let (shell, stats, new_layers) = build_shell_full(&base, opts, &layers, level)?;
        self.add_subtool_with_layers(&name, shell, &material, new_layers)?;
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
