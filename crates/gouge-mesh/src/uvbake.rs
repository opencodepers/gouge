//! UV-space map baking: normal, ambient occlusion, cavity, curvature, thickness and vertex
//! colour, rasterised into a UV layout.
//!
//! Every output map is produced by rasterising the mesh triangles in UV space at that map's
//! resolution (a uniform grid over UV space gives the candidate triangles per pixel), then
//! shading the interpolated surface point against the sparse distance field with the public
//! `FieldSampler`. Rows are independent and run in parallel, and each pixel is a pure function
//! of the mesh, the layout, the field and the options, so the maps are bit-identical for one
//! thread and for many.
//!
//! Maps:
//! - `normal`: surface normal. Object space encodes the world normal; tangent space encodes it
//!   in the per-triangle UV tangent frame (per-triangle tangent and bitangent from the UV
//!   derivatives).
//! - `ao`: hemisphere ambient occlusion (same sampling as the world-space bake).
//! - `cavity`: signed field Laplacian (same formula as the world-space bake).
//! - `curvature`: signed mean curvature approximation `lap / (2 |grad|)`, scaled by twice the
//!   sample radius and encoded around 0.5 (brighter = convex).
//! - `thickness`: inward march along `-normal` until the field exits the solid, in steps with
//!   a bisection refinement of the exit, encoded as `t / max_thickness`.
//! - `color`: barycentric interpolation of the per-vertex polypaint colour (raw, unlit).
//!
//! Uncovered pixels are filled by `padding` passes of 4-neighbour dilation (average of covered
//! neighbours) so mip maps do not bleed background colour.

use crate::Mesh;
use glam::{Vec2, Vec3};
use gouge_core::bake::{
    BakeFile, BakeFormat, FieldSampler, NormalSpace, UvBakeOptions, UvBakeResult, UV_MAP_NAMES,
};
use gouge_core::imageio::{
    encode_exr_rgb, encode_png_gray16, encode_png_gray8, encode_png_rgb16, encode_png_rgb8,
};
use gouge_core::paint::PAINT_BASE;
use gouge_core::threads;
use gouge_core::volume::Volume;
use gouge_core::UvLayout;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

const AXES: [Vec3; 6] = [
    Vec3::X,
    Vec3::NEG_X,
    Vec3::Y,
    Vec3::NEG_Y,
    Vec3::Z,
    Vec3::NEG_Z,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MapKind {
    Normal,
    Ao,
    Cavity,
    Curvature,
    Thickness,
    Color,
}

impl MapKind {
    fn from_index(i: usize) -> Self {
        match i {
            0 => MapKind::Normal,
            1 => MapKind::Ao,
            2 => MapKind::Cavity,
            3 => MapKind::Curvature,
            4 => MapKind::Thickness,
            _ => MapKind::Color,
        }
    }

    fn channels(self) -> usize {
        match self {
            MapKind::Normal | MapKind::Color => 3,
            _ => 1,
        }
    }
}

struct Tri {
    p: [Vec3; 3],
    n: [Vec3; 3],
    uv: [Vec2; 3],
    c: [[f32; 3]; 3],
    /// UV-space tangent axis (perpendicular to the triangle normal).
    tangent: Vec3,
    /// UV-space bitangent axis (perpendicular to the triangle normal).
    bitangent: Vec3,
    valid: bool,
}

impl Tri {
    fn p(&self, b: [f32; 3]) -> Vec3 {
        self.p[0] * b[0] + self.p[1] * b[1] + self.p[2] * b[2]
    }

    fn n(&self, b: [f32; 3]) -> Vec3 {
        self.n[0] * b[0] + self.n[1] * b[1] + self.n[2] * b[2]
    }

    fn c(&self, b: [f32; 3]) -> [f32; 3] {
        [
            self.c[0][0] * b[0] + self.c[1][0] * b[1] + self.c[2][0] * b[2],
            self.c[0][1] * b[0] + self.c[1][1] * b[1] + self.c[2][1] * b[2],
            self.c[0][2] * b[0] + self.c[1][2] * b[1] + self.c[2][2] * b[2],
        ]
    }
}

fn build_tris(mesh: &Mesh, uv: &UvLayout) -> Vec<Tri> {
    let ntri = mesh.triangle_count();
    let normals: Vec<[f32; 3]> = if mesh.normals.len() == mesh.positions.len() {
        mesh.normals.clone()
    } else {
        Mesh::compute_normals(&mesh.positions, &mesh.indices)
    };
    let colors: &[[f32; 3]] = match &mesh.colors {
        Some(c) if c.len() == mesh.positions.len() => c,
        _ => &[],
    };
    let mut out = Vec::with_capacity(ntri);
    for t in 0..ntri {
        let idx = [
            mesh.indices[t * 3] as usize,
            mesh.indices[t * 3 + 1] as usize,
            mesh.indices[t * 3 + 2] as usize,
        ];
        let p = [
            Vec3::from_array(mesh.positions[idx[0]]),
            Vec3::from_array(mesh.positions[idx[1]]),
            Vec3::from_array(mesh.positions[idx[2]]),
        ];
        let mut n = [
            Vec3::from_array(normals[idx[0]]),
            Vec3::from_array(normals[idx[1]]),
            Vec3::from_array(normals[idx[2]]),
        ];
        let face = (p[1] - p[0]).cross(p[2] - p[0]);
        let face_n = if face.length_squared() > 1e-24 {
            face.normalize()
        } else {
            Vec3::ZERO
        };
        for v in n.iter_mut() {
            if v.length_squared() < 1e-20 {
                *v = face_n;
            }
        }
        let uvc = [
            Vec2::from_array(uv.uvs[t * 3]),
            Vec2::from_array(uv.uvs[t * 3 + 1]),
            Vec2::from_array(uv.uvs[t * 3 + 2]),
        ];
        let c = if colors.is_empty() {
            [PAINT_BASE; 3]
        } else {
            [colors[idx[0]], colors[idx[1]], colors[idx[2]]]
        };
        let e1 = p[1] - p[0];
        let e2 = p[2] - p[0];
        let du1 = uvc[1] - uvc[0];
        let du2 = uvc[2] - uvc[0];
        let uv_det = du1.x * du2.y - du2.x * du1.y;
        let uv_area = 0.5 * uv_det.abs();
        let (mut tangent, mut bitangent) = if uv_det.abs() > 1e-20 {
            let tx = (e1 * du2.y - e2 * du1.y) / uv_det;
            let bx = (e2 * du1.x - e1 * du2.x) / uv_det;
            (tx, bx)
        } else {
            let helper = if face_n.x.abs() < 0.9 {
                Vec3::X
            } else {
                Vec3::Y
            };
            let tx = face_n.cross(helper).normalize_or_zero();
            (tx, face_n.cross(tx))
        };
        if face_n != Vec3::ZERO {
            tangent -= face_n * face_n.dot(tangent);
            if tangent.length_squared() > 1e-20 {
                tangent = tangent.normalize();
                let cross = face_n.cross(tangent);
                let sign = if cross.dot(bitangent) < 0.0 {
                    -1.0
                } else {
                    1.0
                };
                bitangent = cross * sign;
            } else {
                let helper = if face_n.x.abs() < 0.9 {
                    Vec3::X
                } else {
                    Vec3::Y
                };
                tangent = face_n.cross(helper).normalize_or_zero();
                bitangent = face_n.cross(tangent);
            }
        }
        let valid = uv_area > 1e-14 && face.length_squared() > 1e-20;
        out.push(Tri {
            p,
            n,
            uv: uvc,
            c,
            tangent,
            bitangent,
            valid,
        });
    }
    out
}

/// Barycentric coordinates of `q` in the UV triangle, or `None` when outside.
#[inline]
fn barycentric(uv: [Vec2; 3], q: Vec2) -> Option<[f32; 3]> {
    let v0 = uv[1] - uv[0];
    let v1 = uv[2] - uv[0];
    let v2 = q - uv[0];
    let den = v0.x * v1.y - v1.x * v0.y;
    if den.abs() < 1e-22 {
        return None;
    }
    let inv = 1.0 / den;
    let b1 = (v2.x * v1.y - v1.x * v2.y) * inv;
    let b2 = (v0.x * v2.y - v2.x * v0.y) * inv;
    let b0 = 1.0 - b1 - b2;
    const EPS: f32 = 1e-5;
    if b0 >= -EPS && b1 >= -EPS && b2 >= -EPS {
        let (x0, x1, x2) = (b0.max(0.0), b1.max(0.0), b2.max(0.0));
        let s = x0 + x1 + x2;
        if s > 1e-20 {
            return Some([x0 / s, x1 / s, x2 / s]);
        }
    }
    None
}

/// Uniform grid over UV space listing the triangles that touch each cell.
fn build_grid(tris: &[Tri], res: u32) -> (usize, Vec<Vec<u32>>) {
    let g = 32usize;
    let mut cells: Vec<Vec<u32>> = vec![Vec::new(); g * g];
    let r = res as f32;
    for (ti, tri) in tris.iter().enumerate() {
        if !tri.valid {
            continue;
        }
        let mut lo = Vec2::splat(f32::INFINITY);
        let mut hi = Vec2::splat(f32::NEG_INFINITY);
        for q in tri.uv {
            lo = lo.min(q);
            hi = hi.max(q);
        }
        // Pixel space: x = u * res, y = (1 - v) * res, clamped to [0, res - 1].
        let x0 = ((lo.x * r).floor().max(0.0) as i64).min(res as i64 - 1) as usize;
        let x1 = (((hi.x * r).ceil() as i64) - 1).clamp(0, res as i64 - 1) as usize;
        let y0 = (((1.0 - hi.y) * r).floor().max(0.0) as i64).min(res as i64 - 1) as usize;
        let y1 = ((((1.0 - lo.y) * r).ceil() as i64) - 1).clamp(0, res as i64 - 1) as usize;
        let cx0 = x0 * g / res as usize;
        let cx1 = x1 * g / res as usize;
        let cy0 = y0 * g / res as usize;
        let cy1 = y1 * g / res as usize;
        for cy in cy0..=cy1 {
            for cx in cx0..=cx1 {
                cells[cy * g + cx].push(ti as u32);
            }
        }
    }
    (g, cells)
}

/// Shade one hit. `b` are the barycentric coordinates, `n_mesh` the interpolated vertex
/// normal, `tri` the triangle. Returns 1 or 3 channels.
#[allow(clippy::too_many_arguments)]
fn shade(
    kind: MapKind,
    opts: &UvBakeOptions,
    sampler: &mut FieldSampler,
    tri: &Tri,
    b: [f32; 3],
    p: Vec3,
    n_mesh: Vec3,
    out: &mut [f32; 3],
) -> usize {
    let voxel = sampler.voxel();
    let f = sampler.sample_world(p);
    let g = sampler.gradient_world(p);
    let gl = g.length();
    let n = if gl > 1e-6 && g.is_finite() {
        g / gl
    } else if n_mesh.length_squared() > 1e-12 {
        n_mesh.normalize()
    } else {
        Vec3::Y
    };
    let n = if n.is_finite() { n } else { Vec3::Y };
    let step = if gl > 1e-6 {
        (f / gl).clamp(-voxel * 2.0, voxel * 2.0)
    } else {
        0.0
    };
    let p = p - n * step;
    let gl = if gl > 1e-6 { gl } else { 1.0 };
    match kind {
        MapKind::Normal => {
            let (x, y, z) = if opts.normal_space == NormalSpace::Object {
                (n.x, n.y, n.z)
            } else {
                let t = tri.tangent;
                let tn = (t - n * n.dot(t)).normalize_or_zero();
                let bn = if tn.length_squared() > 1e-12 {
                    n.cross(tn)
                } else {
                    tri.bitangent
                };
                (n.dot(tn), n.dot(bn), n.dot(n))
            };
            out[0] = x * 0.5 + 0.5;
            out[1] = y * 0.5 + 0.5;
            out[2] = z * 0.5 + 0.5;
            3
        }
        MapKind::Ao => {
            let n_dirs = opts.ao_directions as usize;
            let n_steps = opts.ao_steps as usize;
            let ao_r = opts.ao_radius_voxels * voxel;
            let helper = if n.x.abs() < 0.9 { Vec3::X } else { Vec3::Y };
            let t1 = n.cross(helper).normalize_or_zero();
            let t2 = n.cross(t1);
            let start = p + n * (voxel * 0.5);
            let mut acc = 0.0f32;
            let mut wsum = 0.0f32;
            let edge = gouge_core::BAND * voxel * 0.9;
            for k in 0..n_dirs {
                let z = 0.12 + 0.86 * (k as f32 + 0.5) / n_dirs as f32;
                let r = (1.0 - z * z).max(0.0).sqrt();
                let phi = k as f32 * 2.399_963_2;
                let (sp, cp) = phi.sin_cos();
                let ld = t1 * (cp * r) + t2 * (sp * r) + n * z;
                let mut h = voxel * 1.6;
                for _ in 0..n_steps {
                    if h > ao_r {
                        break;
                    }
                    let w = 1.0 - 0.5 * (h / ao_r);
                    let d = sampler.sample_world(start + ld * h);
                    let blocked = if d >= edge {
                        0.0
                    } else if d <= -edge {
                        1.0
                    } else {
                        let along = d / z.max(0.05);
                        ((h - along) / h).clamp(0.0, 1.0)
                    };
                    acc += blocked * w;
                    wsum += w;
                    h *= 1.65;
                }
            }
            out[0] = if wsum > 0.0 { 1.0 - acc / wsum } else { 1.0 };
            1
        }
        MapKind::Cavity => {
            let cav_r = opts.cavity_radius_voxels * voxel;
            let f0 = sampler.sample_world(p);
            let mut sum = 0.0f32;
            for ax in AXES {
                sum += sampler.sample_world(p + ax * cav_r) + sampler.sample_world(p - ax * cav_r);
            }
            let lap = (sum - 6.0 * f0) / (6.0 * cav_r);
            out[0] = 0.5 + 0.5 * lap * 6.0;
            1
        }
        MapKind::Curvature => {
            let cav_r = opts.cavity_radius_voxels * voxel;
            let f0 = sampler.sample_world(p);
            let mut sum = 0.0f32;
            for ax in AXES {
                sum += sampler.sample_world(p + ax * cav_r) + sampler.sample_world(p - ax * cav_r);
            }
            // True Laplacian of the field (world units^-2): mean curvature of a distance
            // field is lap / (2 |grad|).
            let lap = (sum - 6.0 * f0) / (cav_r * cav_r);
            let kappa = lap / (2.0 * gl.max(1e-6));
            out[0] = 0.5 + 0.5 * (kappa * cav_r * 2.0).clamp(-1.0, 1.0);
            1
        }
        MapKind::Thickness => {
            // March inward along -n until the field turns positive (exit from the solid).
            // Where the field is clamped at -BAND the point is far from every surface, so a
            // jump of 0.9 * |f| is safe for a distance field and skips the deep interior.
            let max_t = opts.thickness_max_voxels * voxel;
            let steps = opts.thickness_steps.max(1);
            let dt = max_t / steps as f32;
            let edge = gouge_core::BAND * voxel;
            let mut t = 0.0f32;
            let mut t_prev = 0.0f32;
            let mut t_exit = max_t;
            while t < max_t {
                let d = sampler.sample_world(p - n * t);
                if d >= 0.0 {
                    let mut lo = t_prev;
                    let mut hi = t;
                    let mut inside_lo = sampler.sample_world(p - n * lo) < 0.0;
                    if !inside_lo {
                        // The very first sample is outside: start from the surface.
                        lo = 0.0;
                        inside_lo = true;
                    }
                    if inside_lo {
                        for _ in 0..12 {
                            let mid = 0.5 * (lo + hi);
                            if sampler.sample_world(p - n * mid) >= 0.0 {
                                hi = mid;
                            } else {
                                lo = mid;
                            }
                        }
                        t_exit = hi;
                    } else {
                        t_exit = 0.5 * (lo + hi);
                    }
                    break;
                }
                t_prev = t;
                let step = if d <= -edge {
                    (d.abs() * 0.9).max(dt)
                } else {
                    dt
                };
                t = (t + step).min(max_t);
            }
            out[0] = (t_exit / max_t).clamp(0.0, 1.0);
            1
        }
        MapKind::Color => {
            let c = tri.c(b);
            out[0] = c[0];
            out[1] = c[1];
            out[2] = c[2];
            3
        }
    }
}

/// Fill uncovered (NaN) pixels within `passes` pixels of an island by averaging covered
/// 4-neighbours.
fn pad_buffer(buf: &mut [f32], res: u32, channels: usize, passes: u32) {
    let r = res as usize;
    for _ in 0..passes {
        let prev = buf.to_vec();
        let mut changed = false;
        for y in 0..r {
            for x in 0..r {
                let idx = (y * r + x) * channels;
                if !prev[idx].is_nan() {
                    continue;
                }
                let mut acc = [0.0f32; 3];
                let mut count = 0u32;
                let mut take = |nx: usize, ny: usize| {
                    let ni = (ny * r + nx) * channels;
                    if !prev[ni].is_nan() {
                        for c in 0..channels {
                            acc[c] += prev[ni + c];
                        }
                        count += 1;
                    }
                };
                if x > 0 {
                    take(x - 1, y);
                }
                if x + 1 < r {
                    take(x + 1, y);
                }
                if y > 0 {
                    take(x, y - 1);
                }
                if y + 1 < r {
                    take(x, y + 1);
                }
                if count > 0 {
                    for c in 0..channels {
                        buf[idx + c] = acc[c] / count as f32;
                    }
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
}

fn quant8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

fn quant16(v: f32) -> u16 {
    (v.clamp(0.0, 1.0) * 65535.0 + 0.5) as u16
}

fn encode_map(kind: MapKind, res: u32, buf: &[f32], format: BakeFormat) -> Result<Vec<u8>, String> {
    let ch = kind.channels();
    let rgb = ch == 3;
    let n = res as usize * res as usize;
    let clean = |v: f32| if v.is_nan() { 0.0 } else { v };
    match format {
        BakeFormat::Png8 => {
            if rgb {
                let d: Vec<u8> = buf.iter().take(n * 3).map(|&v| quant8(clean(v))).collect();
                encode_png_rgb8(res, res, &d)
            } else {
                let d: Vec<u8> = buf.iter().take(n).map(|&v| quant8(clean(v))).collect();
                encode_png_gray8(res, res, &d)
            }
        }
        BakeFormat::Png16 => {
            if rgb {
                let d: Vec<u16> = buf.iter().take(n * 3).map(|&v| quant16(clean(v))).collect();
                encode_png_rgb16(res, res, &d)
            } else {
                let d: Vec<u16> = buf.iter().take(n).map(|&v| quant16(clean(v))).collect();
                encode_png_gray16(res, res, &d)
            }
        }
        BakeFormat::Exr => {
            let mut d = Vec::with_capacity(n * 3);
            if rgb {
                d.extend(buf.iter().take(n * 3).map(|&v| clean(v).clamp(0.0, 1.0)));
            } else {
                for &raw in buf.iter().take(n) {
                    let v = clean(raw).clamp(0.0, 1.0);
                    d.extend_from_slice(&[v, v, v]);
                }
            }
            encode_exr_rgb(res, res, &d)
        }
    }
}

/// Bake the selected maps from `vol` into the UV layout `uv` of `mesh`.
///
/// `progress` is called with a value in `0..=1` as rows finish and may be called from worker
/// threads.
pub fn bake_uv_maps(
    vol: &Volume,
    mesh: &Mesh,
    uv: &UvLayout,
    opts: &UvBakeOptions,
    progress: &(dyn Fn(f32) + Sync),
) -> Result<UvBakeResult, String> {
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
    if mesh.positions.is_empty() || mesh.indices.len() < 3 {
        return Err("cannot bake an empty mesh".to_owned());
    }
    let tris = build_tris(mesh, uv);
    let enabled: Vec<usize> = (0..UV_MAP_NAMES.len())
        .filter(|&i| opts.enabled(UV_MAP_NAMES[i]))
        .collect();
    if enabled.is_empty() {
        return Err("no maps selected".to_owned());
    }
    let total_rows: usize = enabled
        .iter()
        .map(|&i| opts.res_for(UV_MAP_NAMES[i]) as usize)
        .sum();
    let done = AtomicUsize::new(0);
    progress(0.0);
    let start = Instant::now();
    let mut files: Vec<BakeFile> = Vec::with_capacity(enabled.len());
    let mut coverage = 0.0f32;
    let mut coverage_res = 0u32;

    for &mi in &enabled {
        let name = UV_MAP_NAMES[mi];
        let kind = MapKind::from_index(mi);
        let res = opts.res_for(name);
        let ch = kind.channels();
        let (g, cells) = build_grid(&tris, res);
        let rows: Vec<u32> = (0..res).collect();
        let row_results: Vec<Vec<f32>> = threads::map_chunks(&rows, |chunk| {
            let mut out = Vec::with_capacity(chunk.len());
            let mut sampler = FieldSampler::new(vol);
            for &iy in chunk {
                let mut row = vec![f32::NAN; res as usize * ch];
                let cy = (iy as usize * g) / res as usize;
                for ix in 0..res as usize {
                    let cx = (ix * g) / res as usize;
                    let cell = &cells[cy * g + cx];
                    if cell.is_empty() {
                        continue;
                    }
                    let q = Vec2::new(
                        (ix as f32 + 0.5) / res as f32,
                        1.0 - (iy as f32 + 0.5) / res as f32,
                    );
                    for &ti in cell {
                        let tri = &tris[ti as usize];
                        let Some(b) = barycentric(tri.uv, q) else {
                            continue;
                        };
                        let p = tri.p(b);
                        let n_mesh = tri.n(b);
                        let mut px = [0.0f32; 3];
                        let got = shade(kind, opts, &mut sampler, tri, b, p, n_mesh, &mut px);
                        let dst = ix * ch;
                        let copy = got.min(ch);
                        row[dst..dst + copy].copy_from_slice(&px[..copy]);
                        break;
                    }
                }
                let d = done.fetch_add(1, Ordering::Relaxed) + 1;
                progress((d as f32 / total_rows as f32).clamp(0.0, 1.0));
                out.push(row);
            }
            out
        });
        let mut buf: Vec<f32> = Vec::with_capacity(res as usize * res as usize * ch);
        for row in row_results {
            buf.extend_from_slice(&row);
        }
        // Coverage from the largest enabled map.
        let covered = buf.iter().step_by(ch).filter(|v| !v.is_nan()).count();
        if res >= coverage_res {
            coverage_res = res;
            coverage = covered as f32 / (res as f32 * res as f32);
        }
        pad_buffer(&mut buf, res, ch, opts.padding);
        let data = encode_map(kind, res, &buf, opts.format)?;
        let file_name = match opts.format {
            BakeFormat::Png8 => format!("{name}.png"),
            BakeFormat::Png16 => format!("{name}_16.png"),
            BakeFormat::Exr => format!("{name}.exr"),
        };
        files.push(BakeFile {
            map: name.to_owned(),
            file_name,
            width: res,
            height: res,
            bytes: data.len() as u64,
            format: opts.format.name().to_owned(),
            data,
        });
    }
    progress(1.0);
    let ms = start.elapsed().as_secs_f64() * 1000.0;
    Ok(UvBakeResult {
        space: "uv".to_owned(),
        resolution: opts.resolution,
        normal_space: opts.normal_space.name().to_owned(),
        format: opts.format.name().to_owned(),
        files,
        coverage,
        islands: uv.islands.len(),
        ms,
    })
}

/// Mask value (`0..=1`) at the grid cell nearest to a world point. The painted mask lives on
/// grid cells, so nearest-cell sampling keeps sharp mask edges crisp through export and makes
/// import the exact inverse mapping.
fn mask_at_world(vol: &Volume, w: Vec3) -> f32 {
    let g = vol.world_to_grid(w);
    let q = [g.x.round() as i32, g.y.round() as i32, g.z.round() as i32];
    vol.mask_at(q) as f32 / 255.0
}

fn check_mask_layout(mesh: &Mesh, uv: &UvLayout) -> Result<(), String> {
    if !uv.matches_mesh(mesh.positions.len(), mesh.triangle_count()) {
        return Err(format!(
            "UV layout does not match the mesh (layout: {} vertices / {} triangles, mesh: {} vertices / {} triangles): unwrap again",
            uv.vertices,
            uv.triangles,
            mesh.positions.len(),
            mesh.triangle_count()
        ));
    }
    if mesh.positions.is_empty() || mesh.indices.len() < 3 {
        return Err("cannot map a mask for an empty mesh".to_owned());
    }
    Ok(())
}

/// Export the painted protection mask of `vol` through the UV layout `uv` of `mesh` as an
/// 8-bit greyscale PNG (`res` x `res` pixels): 255 = fully masked, 0 = free. Pixels covered by
/// the mesh take the mask value of the nearest grid cell; uncovered pixels are filled
/// from their neighbours for 8 pixels and the rest stay 0 (free). Returns the PNG bytes.
pub fn export_mask_map(
    vol: &Volume,
    mesh: &Mesh,
    uv: &UvLayout,
    res: u32,
) -> Result<Vec<u8>, String> {
    check_mask_layout(mesh, uv)?;
    if !(16..=4096).contains(&res) {
        return Err(format!(
            "mask map resolution must be between 16 and 4096 (got {res})"
        ));
    }
    let tris = build_tris(mesh, uv);
    let (g, cells) = build_grid(&tris, res);
    let rows: Vec<u32> = (0..res).collect();
    let row_results: Vec<Vec<f32>> = threads::map_chunks(&rows, |chunk| {
        let mut out = Vec::with_capacity(chunk.len());
        for &iy in chunk {
            let mut row = vec![f32::NAN; res as usize];
            let cy = (iy as usize * g) / res as usize;
            for (ix, slot) in row.iter_mut().enumerate() {
                let cx = (ix * g) / res as usize;
                let cell = &cells[cy * g + cx];
                if cell.is_empty() {
                    continue;
                }
                let q = Vec2::new(
                    (ix as f32 + 0.5) / res as f32,
                    1.0 - (iy as f32 + 0.5) / res as f32,
                );
                for &ti in cell {
                    let tri = &tris[ti as usize];
                    let Some(b) = barycentric(tri.uv, q) else {
                        continue;
                    };
                    let p = tri.p(b);
                    let m = mask_at_world(vol, p);
                    *slot = if m.is_finite() {
                        m.clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    break;
                }
            }
            out.push(row);
        }
        out
    });
    let mut buf: Vec<f32> = Vec::with_capacity(res as usize * res as usize);
    for row in row_results {
        buf.extend_from_slice(&row);
    }
    pad_buffer(&mut buf, res, 1, 8);
    let data: Vec<u8> = buf
        .iter()
        .map(|&v| if v.is_nan() { 0 } else { quant8(v) })
        .collect();
    encode_png_gray8(res, res, &data)
}

/// Import a painted mask PNG through the UV layout `uv` of `mesh` onto grid cells of `vol`.
/// The PNG must be 8-bit greyscale or RGB (RGB takes the red channel). Every texel covered by
/// a triangle sets the grid cell nearest to its surface point; when several texels map to one
/// cell the strongest mask value wins. Masked cells then grow through the grid band around
/// the surface (cells no texel claimed) up to one cell away from an unmasked cell, so an
/// imported mask has the same shell thickness as a mask painted on the document directly.
/// Returns `(grid cell, value 0..=255)` pairs sorted by cell, ready for
/// `SculptDoc::paint_mask_cells`. 255 = fully masked, 0 = free.
pub fn import_mask_map(
    vol: &Volume,
    mesh: &Mesh,
    uv: &UvLayout,
    png: &[u8],
) -> Result<Vec<([i32; 3], u8)>, String> {
    check_mask_layout(mesh, uv)?;
    let (w, h, _gray, data) = gouge_core::bake::decode_png_map(png)?;
    let pixels = w as usize * h as usize;
    if pixels == 0 || data.len() % pixels != 0 {
        return Err("mask PNG has an unsupported pixel layout".to_owned());
    }
    let ch = data.len() / pixels;
    if !matches!(ch, 1 | 3 | 4) {
        return Err(format!(
            "mask PNG must be 8-bit greyscale or RGB (got {ch} channels per pixel)"
        ));
    }
    let texel = |ix: usize, iy: usize| -> u8 {
        let iy = iy.min(h as usize - 1);
        let ix = ix.min(w as usize - 1);
        data[(iy * w as usize + ix) * ch]
    };
    let res = w;
    let tris = build_tris(mesh, uv);
    // Rasterise at the PNG's own resolution so UV coordinates line up with texel centres
    // whatever square size the image has.
    let (g, cells) = build_grid(&tris, res);
    let rows: Vec<u32> = (0..h).collect();
    let row_results: Vec<Vec<([i32; 3], u8)>> = threads::map_chunks(&rows, |chunk| {
        let mut out: Vec<Vec<([i32; 3], u8)>> = Vec::with_capacity(chunk.len());
        for &iy in chunk {
            let mut cells_row: BTreeMap<[i32; 3], u8> = BTreeMap::new();
            let cy = (iy as usize * g) / h as usize;
            for ix in 0..w as usize {
                let cx = (ix * g) / w as usize;
                let cell = &cells[cy * g + cx];
                if cell.is_empty() {
                    continue;
                }
                let q = Vec2::new(
                    (ix as f32 + 0.5) / w as f32,
                    1.0 - (iy as f32 + 0.5) / h as f32,
                );
                for &ti in cell {
                    let tri = &tris[ti as usize];
                    let Some(b) = barycentric(tri.uv, q) else {
                        continue;
                    };
                    let gp = vol.world_to_grid(tri.p(b));
                    let key = [
                        gp.x.round() as i32,
                        gp.y.round() as i32,
                        gp.z.round() as i32,
                    ];
                    let v = texel(ix, iy as usize);
                    let slot = cells_row.entry(key).or_insert(0);
                    if v > *slot {
                        *slot = v;
                    }
                    break;
                }
            }
            out.push(cells_row.into_iter().collect());
        }
        out
    });
    let mut merged: BTreeMap<[i32; 3], u8> = BTreeMap::new();
    for row in row_results {
        for (k, v) in row {
            let slot = merged.entry(k).or_insert(0);
            if v > *slot {
                *slot = v;
            }
        }
    }
    // A mask painted on the document covers the whole grid band around the surface
    // (`|f| <= BAND`), but a texel only names the nearest cell. Texels also mark the cells
    // they round to as unmasked (value 0), so the import grows each covered cell through the
    // in-band cells that no texel claimed (the inside of the shell). That restores the shell
    // thickness without leaking across the surface into unmasked areas.
    const STEPS: [(i32, i32, i32); 6] = [
        (1, 0, 0),
        (-1, 0, 0),
        (0, 1, 0),
        (0, -1, 0),
        (0, 0, 1),
        (0, 0, -1),
    ];
    // Cells next to an unmasked claim stay unmasked too, so rounding gaps on the surface do
    // not let the growth leak into convex (unmasked) areas.
    let mut blocked: BTreeSet<[i32; 3]> = merged
        .iter()
        .filter(|(_, v)| **v == 0)
        .map(|(k, _)| *k)
        .collect();
    for &k in &blocked.clone() {
        for (dx, dy, dz) in STEPS {
            let p = [k[0] + dx, k[1] + dy, k[2] + dz];
            if vol.sample_grid_f(p).abs() <= gouge_core::BAND {
                blocked.insert(p);
            }
        }
    }
    let mut grown: BTreeMap<[i32; 3], u8> = BTreeMap::new();
    for (&k, &v) in &merged {
        if v > 0 {
            grown.insert(k, v);
        }
    }
    for _ in 0..8 {
        let mut next = grown.clone();
        for (&k, &v) in &grown {
            for (dx, dy, dz) in STEPS {
                let p = [k[0] + dx, k[1] + dy, k[2] + dz];
                if blocked.contains(&p) || grown.contains_key(&p) {
                    continue;
                }
                if vol.sample_grid_f(p).abs() > gouge_core::BAND {
                    continue;
                }
                let slot = next.entry(p).or_insert(0);
                if v > *slot {
                    *slot = v;
                }
            }
        }
        if next.len() == grown.len() {
            break;
        }
        grown = next;
    }
    // Unmasked cells claimed by a zero texel are returned with value 0, so importing a blank
    // mask clears the cells under the surface.
    for (&k, &v) in &merged {
        if v == 0 {
            grown.entry(k).or_insert(0);
        }
    }
    Ok(grown.into_iter().collect())
}
