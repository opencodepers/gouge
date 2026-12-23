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

use crate::mirror::detect_mirror_pairs;
use crate::Mesh;
use glam::{Vec2, Vec3};
use gouge_core::bake::{
    AoDenoiseMode, BakeFile, BakeFormat, CageBakeOptions, CageMode, FieldSampler, MapCoverage,
    MirrorReuseStats, NormalSpace, UvBakeOptions, UvBakeResult, MAX_CAGE_MARGIN, MIN_CAGE_MARGIN,
    UV_MAP_NAMES,
};
use gouge_core::imageio::{
    encode_exr_f32_with, encode_exr_rgb, encode_png_gray16, encode_png_gray8, encode_png_rgb16,
    encode_png_rgb8, ExrWriteOptions,
};
use gouge_core::paint::PAINT_BASE;
use gouge_core::threads;
use gouge_core::uv::udim_label;
use gouge_core::volume::Volume;
use gouge_core::UvLayout;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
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
    AoWide,
    CurvatureWide,
}

impl MapKind {
    fn from_index(i: usize) -> Self {
        match i {
            0 => MapKind::Normal,
            1 => MapKind::Ao,
            2 => MapKind::Cavity,
            3 => MapKind::Curvature,
            4 => MapKind::Thickness,
            5 => MapKind::Color,
            6 => MapKind::AoWide,
            _ => MapKind::CurvatureWide,
        }
    }

    fn channels(self) -> usize {
        match self {
            MapKind::Normal | MapKind::Color => 3,
            _ => 1,
        }
    }
}

#[derive(Clone)]
struct Tri {
    p: [Vec3; 3],
    n: [Vec3; 3],
    uv: [Vec2; 3],
    /// Mesh vertex index of each triangle corner (for per-vertex data such as cage margins).
    vi: [u32; 3],
    c: [[f32; 3]; 3],
    /// Per-vertex smoothed tangent axis (from adjacent triangles, seam aware).
    t: [Vec3; 3],
    /// Per-vertex smoothed bitangent axis.
    bt: [Vec3; 3],
    valid: bool,
    /// Mesh triangle index (for mirrored-island reuse, v1.10.0).
    tri: usize,
    /// UV island index of the triangle (for mirrored-island reuse, v1.10.0).
    island: usize,
    /// Mirrored-island reuse source (v1.10.0): local UVs of the source triangle corners
    /// ordered to match this triangle's corners, and `true` when the UVs are mirrored in U
    /// (`false` = mirrored in V).
    mirror: Option<([Vec2; 3], bool)>,
}

impl Tri {
    fn p(&self, b: [f32; 3]) -> Vec3 {
        self.p[0] * b[0] + self.p[1] * b[1] + self.p[2] * b[2]
    }

    fn n(&self, b: [f32; 3]) -> Vec3 {
        self.n[0] * b[0] + self.n[1] * b[1] + self.n[2] * b[2]
    }

    fn tan(&self, b: [f32; 3]) -> Vec3 {
        self.t[0] * b[0] + self.t[1] * b[1] + self.t[2] * b[2]
    }

    fn bitan(&self, b: [f32; 3]) -> Vec3 {
        self.bt[0] * b[0] + self.bt[1] * b[1] + self.bt[2] * b[2]
    }

    fn c(&self, b: [f32; 3]) -> [f32; 3] {
        [
            self.c[0][0] * b[0] + self.c[1][0] * b[1] + self.c[2][0] * b[2],
            self.c[0][1] * b[0] + self.c[1][1] * b[1] + self.c[2][1] * b[2],
            self.c[0][2] * b[0] + self.c[1][2] * b[1] + self.c[2][2] * b[2],
        ]
    }
}

/// Baked triangle with per-vertex smoothed tangents. Tangents come from the UV derivatives
/// of every adjacent triangle, accumulated per (mesh vertex, UV position) so a UV seam keeps
/// separate tangents on each side, then orthonormalised against the vertex normal. This
/// replaces the old per-triangle tangent frame, which faceted curved surfaces in normal maps.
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
    struct Raw {
        p: [Vec3; 3],
        n: [Vec3; 3],
        uv: [Vec2; 3],
        vi: [u32; 3],
        c: [[f32; 3]; 3],
        tx: Vec3,
        bx: Vec3,
        weight: f32,
        valid: bool,
    }
    type CornerKey = (usize, i64, i64);
    let mut raws: Vec<Raw> = Vec::with_capacity(ntri);
    let mut keys: Vec<[CornerKey; 3]> = Vec::with_capacity(ntri);
    let mut acc: HashMap<CornerKey, (Vec3, Vec3)> = HashMap::new();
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
        let (mut tx, mut bx) = if uv_det.abs() > 1e-20 {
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
            tx -= face_n * face_n.dot(tx);
            if tx.length_squared() > 1e-20 {
                tx = tx.normalize();
                let cross = face_n.cross(tx);
                let sign = if cross.dot(bx) < 0.0 { -1.0 } else { 1.0 };
                bx = cross * sign;
            } else {
                let helper = if face_n.x.abs() < 0.9 {
                    Vec3::X
                } else {
                    Vec3::Y
                };
                tx = face_n.cross(helper).normalize_or_zero();
                bx = face_n.cross(tx);
            }
        }
        let weight = face.length().max(1e-12);
        let k = [
            (
                idx[0],
                (uvc[0].x * 4096.0).round() as i64,
                (uvc[0].y * 4096.0).round() as i64,
            ),
            (
                idx[1],
                (uvc[1].x * 4096.0).round() as i64,
                (uvc[1].y * 4096.0).round() as i64,
            ),
            (
                idx[2],
                (uvc[2].x * 4096.0).round() as i64,
                (uvc[2].y * 4096.0).round() as i64,
            ),
        ];
        for key in k {
            let slot = acc.entry(key).or_insert((Vec3::ZERO, Vec3::ZERO));
            slot.0 += tx * weight;
            slot.1 += bx * weight;
        }
        keys.push(k);
        raws.push(Raw {
            p,
            n,
            uv: uvc,
            vi: [idx[0] as u32, idx[1] as u32, idx[2] as u32],
            c,
            tx,
            bx,
            weight,
            valid: uv_area > 1e-14 && face.length_squared() > 1e-20,
        });
    }
    let mut out = Vec::with_capacity(ntri);
    for (t, raw) in raws.into_iter().enumerate() {
        let mut tans = [Vec3::ZERO; 3];
        let mut bitans = [Vec3::ZERO; 3];
        for c in 0..3 {
            let (a_t, a_b) = acc
                .get(&keys[t][c])
                .copied()
                .unwrap_or((raw.tx * raw.weight, raw.bx * raw.weight));
            let n = if raw.n[c].length_squared() > 1e-20 {
                raw.n[c].normalize()
            } else {
                Vec3::Y
            };
            let mut tg = a_t - n * n.dot(a_t);
            if tg.length_squared() < 1e-20 {
                tg = raw.tx - n * n.dot(raw.tx);
            }
            if tg.length_squared() < 1e-20 {
                let helper = if n.x.abs() < 0.9 { Vec3::X } else { Vec3::Y };
                tg = n.cross(helper);
            }
            let tg = tg.normalize_or_zero();
            let cross = n.cross(tg);
            let sign = if cross.dot(a_b) < 0.0 { -1.0 } else { 1.0 };
            tans[c] = tg;
            bitans[c] = cross * sign;
        }
        out.push(Tri {
            p: raw.p,
            n: raw.n,
            uv: raw.uv,
            vi: raw.vi,
            c: raw.c,
            t: tans,
            bt: bitans,
            valid: raw.valid,
            tri: t,
            island: uv.triangle_island(t).unwrap_or(0),
            mirror: None,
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
    // Selective bake weight: 1 outside selective mode, otherwise the soft lasso selection.
    // Unselected texels keep the neutral value (AO 1.0, cavity and curvature 0.5).
    let sel = if opts.select_only {
        sampler.selection_world(p)
    } else {
        1.0
    };
    match kind {
        MapKind::Normal => {
            let (x, y, z) = if opts.normal_space == NormalSpace::Object {
                (n.x, n.y, n.z)
            } else {
                // Smoothed per-vertex tangent frame, interpolated across the triangle and
                // orthonormalised against the low-mesh normal (seam aware).
                let nm = if n_mesh.length_squared() > 1e-12 {
                    n_mesh.normalize()
                } else {
                    Vec3::Y
                };
                let t_acc = tri.tan(b);
                let bt_acc = tri.bitan(b);
                let mut tn = t_acc - nm * nm.dot(t_acc);
                if tn.length_squared() < 1e-20 {
                    let t0 = tri.tan([1.0, 0.0, 0.0]);
                    tn = t0 - nm * nm.dot(t0);
                }
                let tn = tn.normalize_or_zero();
                let cross = nm.cross(tn);
                let sign = if cross.dot(bt_acc) < 0.0 { -1.0 } else { 1.0 };
                let bn = cross * sign;
                (n.dot(tn), n.dot(bn), n.dot(nm))
            };
            out[0] = x * 0.5 + 0.5;
            out[1] = y * 0.5 + 0.5;
            out[2] = z * 0.5 + 0.5;
            3
        }
        MapKind::Ao | MapKind::AoWide => {
            let wide = matches!(kind, MapKind::AoWide);
            let ao_radius_voxels = if wide {
                opts.ao_wide_radius_voxels
            } else {
                opts.ao_radius_voxels
            };
            let ao = if opts.ao_cone {
                ao_cone_at(
                    sampler,
                    p,
                    n,
                    voxel,
                    opts.ao_samples,
                    opts.ao_cone_deg,
                    ao_radius_voxels,
                )
            } else {
                let n_dirs = opts.ao_directions as usize;
                let n_steps = opts.ao_steps as usize;
                let ao_r = ao_radius_voxels * voxel;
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
                if wsum > 0.0 {
                    1.0 - acc / wsum
                } else {
                    1.0
                }
            };
            out[0] = 1.0 - sel * (1.0 - ao);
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
            let cav = 0.5 + 0.5 * lap * 6.0;
            out[0] = 0.5 + sel * (cav - 0.5);
            1
        }
        MapKind::Curvature | MapKind::CurvatureWide => {
            let wide = matches!(kind, MapKind::CurvatureWide);
            let cav_r = if wide {
                opts.curvature_wide_radius_voxels
            } else {
                opts.cavity_radius_voxels
            } * voxel;
            let f0 = sampler.sample_world(p);
            let mut sum = 0.0f32;
            for ax in AXES {
                sum += sampler.sample_world(p + ax * cav_r) + sampler.sample_world(p - ax * cav_r);
            }
            // True Laplacian of the field (world units^-2): mean curvature of a distance
            // field is lap / (2 |grad|).
            let lap = (sum - 6.0 * f0) / (cav_r * cav_r);
            let kappa = lap / (2.0 * gl.max(1e-6));
            let k = 0.5 + 0.5 * (kappa * cav_r * 2.0).clamp(-1.0, 1.0);
            out[0] = 0.5 + sel * (k - 0.5);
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

fn encode_map(
    kind: MapKind,
    res: u32,
    buf: &[f32],
    format: BakeFormat,
    exr: ExrWriteOptions,
) -> Result<Vec<u8>, String> {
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
        BakeFormat::Exr32 => {
            // 32-bit float EXR: RGB for the colour maps, one Y channel for scalars, unclamped.
            // Compression and optional tiles come from the bake options (v1.9.0).
            if rgb {
                let d: Vec<f32> = buf.iter().take(n * 3).map(|&v| clean(v)).collect();
                encode_exr_f32_with(res, res, 3, &d, &exr)
            } else {
                let d: Vec<f32> = buf.iter().take(n).map(|&v| clean(v)).collect();
                encode_exr_f32_with(res, res, 1, &d, &exr)
            }
        }
    }
}

/// Cone-traced ambient occlusion (v1.8.0): `samples` rays spread over a spherical cap of
/// half-angle `cone_deg` around `n` (90 degrees is the full hemisphere), each marched through
/// the field up to `radius_voxels` voxels. Returns 1.0 (unoccluded) when no sample has weight.
pub fn ao_cone_at(
    sampler: &mut FieldSampler,
    p: Vec3,
    n: Vec3,
    voxel: f32,
    samples: u32,
    cone_deg: f32,
    radius_voxels: f32,
) -> f32 {
    let n = n.normalize_or_zero();
    let n = if n.length_squared() > 0.5 { n } else { Vec3::Y };
    let samples = samples.clamp(1, 256);
    let ao_r = radius_voxels * voxel;
    let helper = if n.x.abs() < 0.9 { Vec3::X } else { Vec3::Y };
    let t1 = n.cross(helper).normalize_or_zero();
    let t2 = n.cross(t1);
    let start = p + n * (voxel * 0.5);
    let edge = gouge_core::BAND * voxel * 0.9;
    let cos_cone = cone_deg.clamp(0.0, 90.0).to_radians().cos();
    let mut acc = 0.0f32;
    let mut wsum = 0.0f32;
    for k in 0..samples {
        let ld = if samples == 1 {
            n
        } else {
            let z = 1.0 - (1.0 - cos_cone) * (k as f32 + 0.5) / samples as f32;
            let r = (1.0 - z * z).max(0.0).sqrt();
            let phi = k as f32 * 2.399_963_2;
            let (sp, cp) = phi.sin_cos();
            (t1 * (cp * r) + t2 * (sp * r) + n * z).normalize_or_zero()
        };
        let dn = ld.dot(n).max(0.05);
        let mut h = voxel * 1.6;
        for _ in 0..24 {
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
                let along = d / dn;
                ((h - along) / h).clamp(0.0, 1.0)
            };
            acc += blocked * w;
            wsum += w;
            h *= 1.65;
        }
    }
    if wsum > 0.0 {
        (1.0 - acc / wsum).clamp(0.0, 1.0)
    } else {
        1.0
    }
}

/// Denoise one AO buffer in place: `passes` passes of a 3 x 3 weighted average (centre 4,
/// edges 2, corners 1) over covered (non-NaN) neighbours only. Uncovered pixels stay NaN and
/// covered pixels are never added or removed.
fn denoise_ao(buf: &mut [f32], res: u32, passes: u32) {
    let r = res as usize;
    for _ in 0..passes.min(4) {
        let prev = buf.to_vec();
        for y in 0..r {
            for x in 0..r {
                let i = y * r + x;
                if prev[i].is_nan() {
                    continue;
                }
                let mut sum = 0.0f32;
                let mut wsum = 0.0f32;
                for dy in -1i32..=1 {
                    for dx in -1i32..=1 {
                        let nx = x as i32 + dx;
                        let ny = y as i32 + dy;
                        if nx < 0 || ny < 0 || nx >= r as i32 || ny >= r as i32 {
                            continue;
                        }
                        let ni = ny as usize * r + nx as usize;
                        if prev[ni].is_nan() {
                            continue;
                        }
                        let weight = if dx == 0 && dy == 0 {
                            4.0
                        } else if dx == 0 || dy == 0 {
                            2.0
                        } else {
                            1.0
                        };
                        sum += prev[ni] * weight;
                        wsum += weight;
                    }
                }
                if wsum > 0.0 {
                    buf[i] = sum / wsum;
                }
            }
        }
    }
}

/// Bilateral AO denoise (v1.9.0): `passes` passes of a 5 x 5 range-weighted filter over
/// covered (non-NaN) neighbours. Spatial sigma is 1.5 pixels, range sigma 0.08 in AO units, so
/// flat noise is smoothed while contact edges keep their contrast. Uncovered pixels stay NaN
/// and covered pixels are never added or removed.
fn denoise_ao_bilateral(buf: &mut [f32], res: u32, passes: u32) {
    let r = res as usize;
    let inv_2s2 = 1.0 / (2.0 * 1.5 * 1.5);
    let inv_2r2 = 1.0 / (2.0 * 0.08 * 0.08);
    for _ in 0..passes.min(4) {
        let prev = buf.to_vec();
        for y in 0..r {
            for x in 0..r {
                let i = y * r + x;
                let centre = prev[i];
                if centre.is_nan() {
                    continue;
                }
                let mut sum = 0.0f32;
                let mut wsum = 0.0f32;
                for dy in -2i32..=2 {
                    for dx in -2i32..=2 {
                        let nx = x as i32 + dx;
                        let ny = y as i32 + dy;
                        if nx < 0 || ny < 0 || nx >= r as i32 || ny >= r as i32 {
                            continue;
                        }
                        let v = prev[ny as usize * r + nx as usize];
                        if v.is_nan() {
                            continue;
                        }
                        let d = v - centre;
                        let ws = (-(dx * dx + dy * dy) as f32 * inv_2s2).exp();
                        let wr = (-d * d * inv_2r2).exp();
                        let w = ws * wr;
                        sum += v * w;
                        wsum += w;
                    }
                }
                if wsum > 0.0 {
                    buf[i] = sum / wsum;
                }
            }
        }
    }
}

/// Denoise one AO buffer with the selected filter.
fn denoise_ao_with(buf: &mut [f32], res: u32, passes: u32, mode: AoDenoiseMode) {
    match mode {
        AoDenoiseMode::Blur => denoise_ao(buf, res, passes),
        AoDenoiseMode::Bilateral => denoise_ao_bilateral(buf, res, passes),
    }
}

/// Rasterise one map of size `res` x `res` with `ch` channels over `tris` (UVs are local to
/// one tile). Rows run in parallel; `shade_px` writes a pixel for one triangle hit and
/// returns the number of channels written (0 leaves the texel uncovered). A fresh
/// `FieldSampler` is created per worker when a volume is given.
#[allow(clippy::too_many_arguments)]
fn rasterize_rows<F>(
    tris: &[Tri],
    res: u32,
    ch: usize,
    vol: Option<&Volume>,
    done: &AtomicUsize,
    total_rows: usize,
    progress: &(dyn Fn(f32) + Sync),
    shade_px: F,
) -> Vec<f32>
where
    F: Fn(&Tri, [f32; 3], &mut Option<FieldSampler>, &mut [f32; 3]) -> usize + Sync,
{
    let (g, cells) = build_grid(tris, res);
    let rows: Vec<u32> = (0..res).collect();
    let row_results: Vec<Vec<f32>> = threads::map_chunks(&rows, |chunk| {
        let mut out = Vec::with_capacity(chunk.len());
        let mut sampler = vol.map(FieldSampler::new);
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
                    let mut px = [0.0f32; 3];
                    let got = shade_px(tri, b, &mut sampler, &mut px);
                    if got == 0 {
                        continue;
                    }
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
    buf
}

/// Triangles of one UDIM tile (`None` = the whole mesh / single-tile layout). Since format
/// v12 the triangle UVs are global: for a tile the triangle is kept when its global UV
/// bounding box overlaps the tile cell, and its UVs are shifted to tile-local coordinates
/// (`[0, 1]^2`). A triangle that spans a tile border is drawn into every tile it touches.
fn tile_subset(tris: &[Tri], tile: Option<u32>) -> Vec<Tri> {
    match tile {
        None => tris.to_vec(),
        Some(t) => {
            let cu = (t % 10) as f32;
            let cv = (t / 10) as f32;
            let eps = 1e-6f32;
            let mut out = Vec::new();
            for tr in tris {
                let mut lo = Vec2::splat(f32::INFINITY);
                let mut hi = Vec2::splat(f32::NEG_INFINITY);
                for uv in tr.uv {
                    lo = lo.min(uv);
                    hi = hi.max(uv);
                }
                if hi.x <= cu + eps || lo.x >= cu + 1.0 - eps {
                    continue;
                }
                if hi.y <= cv + eps || lo.y >= cv + 1.0 - eps {
                    continue;
                }
                let mut c = tr.clone();
                for uv in c.uv.iter_mut() {
                    uv.x -= cu;
                    uv.y -= cv;
                }
                out.push(c);
            }
            out
        }
    }
}

/// Sorted UDIM tiles touched by the global UVs of the triangles (clamped to the 10 x 10
/// UDIM grid).
fn uv_tiles(tris: &[Tri]) -> Vec<u32> {
    let mut seen = BTreeSet::new();
    for tr in tris {
        let mut lo = Vec2::splat(f32::INFINITY);
        let mut hi = Vec2::splat(f32::NEG_INFINITY);
        for uv in tr.uv {
            lo = lo.min(uv);
            hi = hi.max(uv);
        }
        if !lo.x.is_finite() || !hi.x.is_finite() {
            continue;
        }
        let cu0 = (lo.x.floor().max(0.0) as i32).min(9);
        let cu1 = (hi.x.floor().max(0.0) as i32).min(9);
        let cv0 = (lo.y.floor().max(0.0) as i32).min(9);
        let cv1 = (hi.y.floor().max(0.0) as i32).min(9);
        for cv in cv0..=cv1 {
            for cu in cu0..=cu1 {
                seen.insert((cv * 10 + cu) as u32);
            }
        }
    }
    if seen.is_empty() {
        seen.insert(0);
    }
    seen.into_iter().collect()
}

/// File name of one map file: `{name}` with the UDIM suffix when the layout uses tiles,
/// and `{name}_{material}_{udim}` when per-material naming is on (v1.10.0; a single-tile
/// layout uses `_1001` so the name keeps the material and tile fields).
fn map_file_name(
    name: &str,
    format: BakeFormat,
    tile: Option<u32>,
    material: Option<&str>,
) -> String {
    let base = match material {
        Some(m) => format!("{name}_{}", gouge_core::bake::material_slug(m)),
        None => name.to_owned(),
    };
    let suffix = match (tile, material.is_some()) {
        (Some(t), _) => format!("_{}", udim_label(t)),
        (None, true) => "_1001".to_owned(),
        (None, false) => String::new(),
    };
    match format {
        BakeFormat::Png8 => format!("{base}{suffix}.png"),
        BakeFormat::Png16 => format!("{base}{suffix}_16.png"),
        BakeFormat::Exr | BakeFormat::Exr32 => format!("{base}{suffix}.exr"),
    }
}

/// Bilinear sample of a baked scalar/vector buffer at a tile-local UV point (v1.10.0, used by
/// mirrored-island reuse). Only covered (non-NaN) neighbours contribute; returns `None` when
/// no neighbour is covered.
fn sample_buffer(buf: &[f32], res: u32, ch: usize, uv: Vec2, out: &mut [f32; 3]) -> bool {
    let r = res as usize;
    let r_f = res as f32;
    let fx = uv.x * r_f - 0.5;
    let fy = (1.0 - uv.y) * r_f - 0.5;
    let x0 = fx.floor() as i32;
    let y0 = fy.floor() as i32;
    let tx = fx - x0 as f32;
    let ty = fy - y0 as f32;
    let mut acc = [0.0f32; 3];
    let mut wsum = 0.0f32;
    for (dy, wy) in [(0i32, 1.0 - ty), (1, ty)] {
        for (dx, wx) in [(0i32, 1.0 - tx), (1, tx)] {
            let x = x0 + dx;
            let y = y0 + dy;
            if x < 0 || y < 0 || x >= r as i32 || y >= r as i32 {
                continue;
            }
            let w = wx * wy;
            if w <= 0.0 {
                continue;
            }
            let idx = (y as usize * r + x as usize) * ch;
            if buf[idx].is_nan() {
                continue;
            }
            for c in 0..ch {
                acc[c] += buf[idx + c] * w;
            }
            wsum += w;
        }
    }
    if wsum <= 1e-8 {
        return false;
    }
    for c in 0..ch {
        out[c] = acc[c] / wsum;
    }
    true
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
    // UDIM: when the global UVs touch any tile other than tile 0 the layout is baked once
    // per used tile (a triangle that spans a tile border is drawn into every tile). A single
    // tile layout keeps the v1.7.0 single-buffer path and file names.
    let used_tiles = uv_tiles(&tris);
    let tiles: Vec<Option<u32>> = if used_tiles == [0] {
        vec![None]
    } else {
        used_tiles.into_iter().map(Some).collect()
    };
    let total_rows: usize = enabled
        .iter()
        .map(|&i| {
            tiles
                .iter()
                .map(|t| opts.res_for_tile(UV_MAP_NAMES[i], t.unwrap_or(0)) as usize)
                .sum::<usize>()
        })
        .sum();
    let done = AtomicUsize::new(0);
    progress(0.0);
    let start = Instant::now();
    let mut files: Vec<BakeFile> = Vec::with_capacity(enabled.len() * tiles.len());
    let mut map_coverage: Vec<MapCoverage> = Vec::with_capacity(enabled.len() * tiles.len());
    // Covered texels and total texels per enabled map (summed over its tiles).
    let mut map_totals: Vec<(u64, u64)> = vec![(0, 0); enabled.len()];
    // Mirrored-island reuse (v1.10.0): pairs whose islands share one tile use the same tile
    // buffer. Source islands are shaded normally; target islands copy the mirrored texels.
    let detected = if opts.mirror_reuse {
        detect_mirror_pairs(mesh, uv)
    } else {
        Vec::new()
    };
    let pairs: Vec<&crate::mirror::MirrorPair> = detected.iter().filter(|p| p.same_tile).collect();
    let mut mirror = MirrorReuseStats {
        enabled: opts.mirror_reuse,
        ..Default::default()
    };
    mirror.pairs = pairs.len();
    mirror.reused_islands = pairs.iter().map(|p| p.target_island).collect();
    mirror.reused_triangles = pairs.iter().map(|p| p.triangles).sum();
    mirror.pair_info = pairs
        .iter()
        .map(|p| {
            format!(
                "{}->{} mirror {} uv {}",
                p.source_island,
                p.target_island,
                p.axis.name(),
                p.uv_flip.name()
            )
        })
        .collect();
    let target_islands: std::collections::HashSet<usize> =
        pairs.iter().map(|p| p.target_island).collect();
    // target triangle -> (source triangle, source corner for each target corner, flip_u)
    let mut target_map: std::collections::HashMap<usize, (usize, [usize; 3], bool)> =
        std::collections::HashMap::new();
    let mut obj_axis_of: std::collections::HashMap<usize, usize> = std::collections::HashMap::new();
    for p in &pairs {
        let flip_u = p.uv_flip == crate::mirror::UvMirror::U;
        for &(tt, st, src_for_tgt) in &p.tri_map {
            target_map.insert(tt, (st, src_for_tgt, flip_u));
            obj_axis_of.insert(tt, p.axis.index());
        }
    }

    for (ei, &mi) in enabled.iter().enumerate() {
        let name = UV_MAP_NAMES[mi];
        let kind = MapKind::from_index(mi);
        let ch = kind.channels();
        for &tile in &tiles {
            let res = opts.res_for_tile(name, tile.unwrap_or(0));
            let subset = tile_subset(&tris, tile);
            let (source_subset, mut target_subset): (Vec<Tri>, Vec<Tri>) =
                if target_islands.is_empty() {
                    (subset, Vec::new())
                } else {
                    subset
                        .into_iter()
                        .partition(|tr| !target_islands.contains(&tr.island))
                };
            let mut buf = rasterize_rows(
                &source_subset,
                res,
                ch,
                Some(vol),
                &done,
                total_rows,
                progress,
                |tri, b, sampler, px| {
                    let p = tri.p(b);
                    let n_mesh = tri.n(b);
                    let s = sampler.as_mut().expect("UV bake needs a field");
                    shade(kind, opts, s, tri, b, p, n_mesh, px)
                },
            );
            if !target_subset.is_empty() {
                let cu = (tile.unwrap_or(0) % 10) as f32;
                let cv = (tile.unwrap_or(0) / 10) as f32;
                for tr in target_subset.iter_mut() {
                    if let Some(&(st, src_for_tgt, flip_u)) = target_map.get(&tr.tri) {
                        let mut suv = [Vec2::ZERO; 3];
                        for k in 0..3 {
                            let g = uv.uvs[st * 3 + src_for_tgt[k]];
                            suv[k] = Vec2::new(g[0] - cu, g[1] - cv);
                        }
                        tr.mirror = Some((suv, flip_u));
                    }
                }
                let src = &buf;
                let reused = AtomicU64::new(0);
                let tgt = rasterize_rows(
                    &target_subset,
                    res,
                    ch,
                    None,
                    &done,
                    total_rows,
                    progress,
                    |tri, b, _sampler, px| {
                        let Some((suv, flip_u)) = tri.mirror else {
                            return 0;
                        };
                        let p = suv[0] * b[0] + suv[1] * b[1] + suv[2] * b[2];
                        if !sample_buffer(src, res, ch, p, px) {
                            return 0;
                        }
                        // Tangent-space normals flip X for a U mirror and Y for a V mirror;
                        // object-space normals flip the mirrored world axis.
                        if kind == MapKind::Normal {
                            if opts.normal_space == NormalSpace::Object {
                                if let Some(&axis) = obj_axis_of.get(&tri.tri) {
                                    px[axis] = 1.0 - px[axis];
                                }
                            } else if flip_u {
                                px[0] = 1.0 - px[0];
                            } else {
                                px[1] = 1.0 - px[1];
                            }
                        }
                        reused.fetch_add(1, Ordering::Relaxed);
                        ch
                    },
                );
                for i in 0..(res as usize * res as usize) {
                    let idx = i * ch;
                    if !tgt[idx].is_nan() {
                        buf[idx..idx + ch].copy_from_slice(&tgt[idx..idx + ch]);
                    }
                }
                mirror.reused_texels += reused.load(Ordering::Relaxed);
            }
            let covered = buf.iter().step_by(ch).filter(|v| !v.is_nan()).count();
            let pixels = res as usize * res as usize;
            map_totals[ei].0 += covered as u64;
            map_totals[ei].1 += pixels as u64;
            map_coverage.push(MapCoverage {
                map: name.to_owned(),
                tile: tile.unwrap_or(0),
                covered: covered as u32,
                pixels: pixels as u32,
                coverage: covered as f32 / pixels as f32,
            });
            if opts.ao_cone && opts.ao_denoise > 0 && matches!(kind, MapKind::Ao | MapKind::AoWide)
            {
                denoise_ao_with(&mut buf, res, opts.ao_denoise, opts.ao_denoise_mode);
            }
            pad_buffer(&mut buf, res, ch, opts.padding);
            let data = encode_map(kind, res, &buf, opts.format, opts.exr_options())?;
            let file_name = map_file_name(name, opts.format, tile, opts.material.as_deref());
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
    }
    // Overall coverage: the enabled map with the most texels, summed over its tiles.
    let mut coverage = 0.0f32;
    let mut coverage_pix = 0u64;
    for &(cov, pix) in &map_totals {
        if pix > coverage_pix {
            coverage_pix = pix;
            coverage = cov as f32 / pix as f32;
        }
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
        map_coverage,
        islands: uv.islands.len(),
        mirror,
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

// ---------------------------------------------------------------------------------------
// High-to-low cage baking (v1.7.0)
// ---------------------------------------------------------------------------------------

/// High source for a cage bake: the high multires field, or a separate triangle mesh.
pub enum CageHigh<'a> {
    /// High field (a higher multires level). Supports normal, AO and curvature.
    Volume(&'a Volume),
    /// Separate high mesh (OBJ). Supports the normal map only.
    Mesh(&'a Mesh),
}

struct BvhTri {
    p: [Vec3; 3],
    n: [Vec3; 3],
}

struct BvhNode {
    lo: Vec3,
    hi: Vec3,
    left: i32,
    right: i32,
    start: u32,
    count: u32,
}

/// Small binary BVH over a high triangle mesh for cage ray casts.
struct Bvh {
    tris: Vec<BvhTri>,
    order: Vec<u32>,
    nodes: Vec<BvhNode>,
    diag: f32,
}

impl Bvh {
    fn build(mesh: &Mesh) -> Self {
        let normals: Vec<[f32; 3]> = if mesh.normals.len() == mesh.positions.len() {
            mesh.normals.clone()
        } else {
            Mesh::compute_normals(&mesh.positions, &mesh.indices)
        };
        let mut tris = Vec::with_capacity(mesh.triangle_count());
        for t in mesh.indices.as_chunks::<3>().0 {
            let (a, b, c) = (t[0] as usize, t[1] as usize, t[2] as usize);
            if a >= mesh.positions.len() || b >= mesh.positions.len() || c >= mesh.positions.len() {
                continue;
            }
            let p = [
                Vec3::from_array(mesh.positions[a]),
                Vec3::from_array(mesh.positions[b]),
                Vec3::from_array(mesh.positions[c]),
            ];
            let face = (p[1] - p[0]).cross(p[2] - p[0]);
            let f_n = if face.length_squared() > 1e-24 {
                face.normalize()
            } else {
                Vec3::Y
            };
            let mut n = [
                Vec3::from_array(normals[a]),
                Vec3::from_array(normals[b]),
                Vec3::from_array(normals[c]),
            ];
            for v in n.iter_mut() {
                if v.length_squared() < 1e-20 {
                    *v = f_n;
                }
            }
            tris.push(BvhTri { p, n });
        }
        let mut order: Vec<u32> = (0..tris.len() as u32).collect();
        let mut nodes = Vec::new();
        if !tris.is_empty() {
            build_bvh_node(&tris, &mut order, 0, tris.len() as u32, &mut nodes);
        }
        let (lo, hi) = mesh.bounds().unwrap_or(([0.0; 3], [0.0; 3]));
        let diag = (Vec3::from_array(hi) - Vec3::from_array(lo))
            .length()
            .max(1e-3);
        Self {
            tris,
            order,
            nodes,
            diag,
        }
    }

    /// Nearest hit along `dir` within `t_max`: returns `(hit point, interpolated normal)`.
    fn intersect(&self, origin: Vec3, dir: Vec3, t_max: f32) -> Option<(Vec3, Vec3)> {
        if self.nodes.is_empty() {
            return None;
        }
        let mut best = t_max;
        let mut hit: Option<(Vec3, Vec3)> = None;
        let mut stack = vec![0i32];
        while let Some(ni) = stack.pop() {
            let node = &self.nodes[ni as usize];
            let Some(t0) = ray_aabb(origin, dir, node.lo, node.hi) else {
                continue;
            };
            if t0 > best {
                continue;
            }
            if node.left < 0 {
                for k in 0..node.count {
                    let ti = self.order[(node.start + k) as usize] as usize;
                    let tri = &self.tris[ti];
                    if let Some((t, u, v)) = ray_triangle(origin, dir, tri.p) {
                        if t < best {
                            best = t;
                            let w = 1.0 - u - v;
                            let n =
                                (tri.n[0] * w + tri.n[1] * u + tri.n[2] * v).normalize_or_zero();
                            hit = Some((origin + dir * t, n));
                        }
                    }
                }
            } else {
                stack.push(node.left);
                stack.push(node.right);
            }
        }
        hit
    }

    /// All hits along `dir` within `(0, t_max]`, with interpolated mesh normals (used by the
    /// offset-shell cage projection, which picks the hit nearest to the low surface point).
    fn hits_in_range(&self, origin: Vec3, dir: Vec3, t_max: f32, out: &mut Vec<(Vec3, Vec3)>) {
        out.clear();
        if self.nodes.is_empty() {
            return;
        }
        let mut stack = vec![0i32];
        while let Some(ni) = stack.pop() {
            let node = &self.nodes[ni as usize];
            let Some(t0) = ray_aabb(origin, dir, node.lo, node.hi) else {
                continue;
            };
            if t0 > t_max {
                continue;
            }
            if node.left < 0 {
                for k in 0..node.count {
                    let ti = self.order[(node.start + k) as usize] as usize;
                    let tri = &self.tris[ti];
                    if let Some((t, u, v)) = ray_triangle(origin, dir, tri.p) {
                        if t <= t_max {
                            let w = 1.0 - u - v;
                            let n =
                                (tri.n[0] * w + tri.n[1] * u + tri.n[2] * v).normalize_or_zero();
                            out.push((origin + dir * t, n));
                        }
                    }
                }
            } else {
                stack.push(node.left);
                stack.push(node.right);
            }
        }
    }
}

fn build_bvh_node(
    tris: &[BvhTri],
    order: &mut [u32],
    start: u32,
    end: u32,
    nodes: &mut Vec<BvhNode>,
) -> i32 {
    let mut lo = Vec3::splat(f32::INFINITY);
    let mut hi = Vec3::splat(f32::NEG_INFINITY);
    let mut clo = Vec3::splat(f32::INFINITY);
    let mut chi = Vec3::splat(f32::NEG_INFINITY);
    for &ti in &order[start as usize..end as usize] {
        let t = &tris[ti as usize];
        for p in t.p {
            lo = lo.min(p);
            hi = hi.max(p);
        }
        let c = (t.p[0] + t.p[1] + t.p[2]) / 3.0;
        clo = clo.min(c);
        chi = chi.max(c);
    }
    let idx = nodes.len() as i32;
    let count = end - start;
    if count <= 4 {
        nodes.push(BvhNode {
            lo,
            hi,
            left: -1,
            right: -1,
            start,
            count,
        });
        return idx;
    }
    // Split on the longest centroid axis at the median.
    let ext = chi - clo;
    let axis = if ext.x >= ext.y && ext.x >= ext.z {
        0
    } else if ext.y >= ext.z {
        1
    } else {
        2
    };
    let slice = &mut order[start as usize..end as usize];
    let mid_off = slice.len() / 2;
    slice.select_nth_unstable_by(mid_off, |&a, &b| {
        let ca = (tris[a as usize].p[0] + tris[a as usize].p[1] + tris[a as usize].p[2]) / 3.0;
        let cb = (tris[b as usize].p[0] + tris[b as usize].p[1] + tris[b as usize].p[2]) / 3.0;
        ca[axis]
            .partial_cmp(&cb[axis])
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mid = start + mid_off as u32;
    nodes.push(BvhNode {
        lo,
        hi,
        left: 0,
        right: 0,
        start,
        count: 0,
    });
    let left = build_bvh_node(tris, order, start, mid, nodes);
    let right = build_bvh_node(tris, order, mid, end, nodes);
    nodes[idx as usize].left = left;
    nodes[idx as usize].right = right;
    idx
}

/// Ray-box entry distance (0 when the origin is inside), or `None` on a miss.
fn ray_aabb(origin: Vec3, dir: Vec3, lo: Vec3, hi: Vec3) -> Option<f32> {
    let mut tmin = 0.0f32;
    let mut tmax = f32::INFINITY;
    for a in 0..3 {
        let o = origin[a];
        let d = dir[a];
        if d.abs() < 1e-12 {
            if o < lo[a] || o > hi[a] {
                return None;
            }
        } else {
            let mut t0 = (lo[a] - o) / d;
            let mut t1 = (hi[a] - o) / d;
            if t0 > t1 {
                std::mem::swap(&mut t0, &mut t1);
            }
            tmin = tmin.max(t0);
            tmax = tmax.min(t1);
            if tmin > tmax {
                return None;
            }
        }
    }
    Some(tmin)
}

/// Möller–Trumbore ray-triangle intersection: returns `(t, u, v)`.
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

/// March through the sparse field from `origin` along unit `dir`, up to `max_t` world units,
/// and return the first surface crossing as `(hit point, gradient normal)`. This is the march
/// shared by the cage ray and offset-shell paths.
fn march_field_hit(
    sampler: &mut FieldSampler,
    origin: Vec3,
    dir: Vec3,
    max_t: f32,
    fallback_n: Vec3,
) -> Option<(Vec3, Vec3)> {
    let voxel = sampler.voxel();
    let eps = voxel * 0.35;
    let mut t = 0.0f32;
    for _ in 0..1024 {
        let ph = origin + dir * t;
        let f = sampler.sample_world(ph);
        if !f.is_finite() {
            break;
        }
        if f < eps {
            let gr = sampler.gradient_world(ph);
            let gl = gr.length();
            if gl > 1e-6 {
                let nh = gr / gl;
                let step = (f / gl).clamp(-voxel * 2.0, voxel * 2.0);
                return Some((ph - nh * step, nh));
            }
            return Some((ph, fallback_n));
        }
        let far = f >= gouge_core::BAND * voxel * 0.9;
        let step = if far {
            (f * 1.8).max(voxel * 2.0)
        } else {
            (f * 0.85).max(voxel * 0.25)
        };
        t += step;
        if t > max_t {
            break;
        }
    }
    None
}

/// AO value at a high hit point, sampled from the high field.
#[allow(clippy::too_many_arguments)]
fn ao_at(
    sampler: &mut FieldSampler,
    p: Vec3,
    n: Vec3,
    voxel: f32,
    directions: usize,
    steps: usize,
    radius_voxels: f32,
) -> f32 {
    let ao_r = radius_voxels * voxel;
    let helper = if n.x.abs() < 0.9 { Vec3::X } else { Vec3::Y };
    let t1 = n.cross(helper).normalize_or_zero();
    let t2 = n.cross(t1);
    let start = p + n * (voxel * 0.5);
    let mut acc = 0.0f32;
    let mut wsum = 0.0f32;
    let edge = gouge_core::BAND * voxel * 0.9;
    for k in 0..directions {
        let z = 0.12 + 0.86 * (k as f32 + 0.5) / directions as f32;
        let r = (1.0 - z * z).max(0.0).sqrt();
        let phi = k as f32 * 2.399_963_2;
        let (sp, cp) = phi.sin_cos();
        let ld = t1 * (cp * r) + t2 * (sp * r) + n * z;
        let mut h = voxel * 1.6;
        for _ in 0..steps {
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
    if wsum > 0.0 {
        1.0 - acc / wsum
    } else {
        1.0
    }
}

/// Curvature value at a high hit point, sampled from the high field (0.5 = flat).
fn curvature_at(sampler: &mut FieldSampler, p: Vec3, voxel: f32, radius_voxels: f32) -> f32 {
    let r = radius_voxels * voxel;
    let f0 = sampler.sample_world(p);
    let g = sampler.gradient_world(p);
    let gl = g.length();
    let mut sum = 0.0f32;
    for ax in AXES {
        sum += sampler.sample_world(p + ax * r) + sampler.sample_world(p - ax * r);
    }
    let lap = (sum - 6.0 * f0) / (r * r);
    let kappa = lap / (2.0 * gl.max(1e-6));
    0.5 + 0.5 * (kappa * r * 2.0).clamp(-1.0, 1.0)
}

/// Bake normal, AO and curvature maps from a high source down onto `low_mesh` and its UV
/// layout through a cage. For every UV texel the low surface point `p` and low normal `n`
/// start a ray at `p + n * envelope` along `-n`; the first high surface hit gives the high
/// normal, which becomes the tangent-space normal map in the low mesh's smoothed per-vertex
/// tangent frame. AO and curvature are measured on the high field at the hit point; a
/// separate high mesh supports the normal map only. Deterministic; rows run in parallel.
/// Painted per-vertex bake margin at one texel: barycentric interpolation of the vertex
/// margins (`NaN` = unpainted -> fallback `opts.margin`), clamped to the supported range.
fn cage_margin_at(tri: &Tri, opts: &CageBakeOptions, b: [f32; 3]) -> f32 {
    let Some(margins) = &opts.vertex_margin else {
        return opts.margin;
    };
    if margins.is_empty() {
        return opts.margin;
    }
    let mut m = 0.0f32;
    for c in 0..3 {
        let v = margins.get(tri.vi[c] as usize).copied().unwrap_or(f32::NAN);
        let v = if v.is_nan() { opts.margin } else { v };
        m += v * b[c];
    }
    m.clamp(MIN_CAGE_MARGIN, MAX_CAGE_MARGIN)
}

pub fn bake_cage_maps(
    low_mesh: &Mesh,
    uv: &UvLayout,
    high: CageHigh<'_>,
    opts: &CageBakeOptions,
    progress: &(dyn Fn(f32) + Sync),
) -> Result<UvBakeResult, String> {
    use gouge_core::bake::CAGE_MAP_NAMES;
    opts.validate()?;
    if !uv.matches_mesh(low_mesh.positions.len(), low_mesh.triangle_count()) {
        return Err(format!(
            "UV layout does not match the mesh (layout: {} vertices / {} triangles, mesh: {} vertices / {} triangles): unwrap again",
            uv.vertices,
            uv.triangles,
            low_mesh.positions.len(),
            low_mesh.triangle_count()
        ));
    }
    if low_mesh.positions.is_empty() || low_mesh.indices.len() < 3 {
        return Err("cannot bake an empty mesh".to_owned());
    }
    if matches!(high, CageHigh::Mesh(_)) && (opts.ao || opts.curvature) {
        return Err(
            "cage AO and curvature maps need the high field (a multires level); a separate high mesh supports the normal map only (enable only normal)"
                .to_owned(),
        );
    }
    let nverts = low_mesh.positions.len();
    if let Some(margins) = &opts.vertex_margin {
        if !margins.is_empty() && margins.len() != nverts {
            return Err(format!(
                "painted bake margins have {} values for a mesh with {nverts} vertices: repaint the margins",
                margins.len()
            ));
        }
    }
    if let Some(cage) = &opts.cage_mesh {
        if cage.len() != nverts {
            return Err(format!(
                "cage mesh has {} vertices for a mesh with {nverts} vertices: reset the cage mesh to auto",
                cage.len()
            ));
        }
    }
    let tris = build_tris(low_mesh, uv);
    let enabled: Vec<usize> = (0..CAGE_MAP_NAMES.len())
        .filter(|&i| opts.enabled(CAGE_MAP_NAMES[i]))
        .collect();
    if enabled.is_empty() {
        return Err("no maps selected".to_owned());
    }
    let bvh = match &high {
        CageHigh::Mesh(m) => Some(Bvh::build(m)),
        _ => None,
    };
    let volume = match &high {
        CageHigh::Volume(v) => Some(*v),
        _ => None,
    };
    let high_diag = match &high {
        CageHigh::Mesh(_) => bvh.as_ref().map(|b| b.diag).unwrap_or(1.0),
        CageHigh::Volume(v) => v.bounds().map(|(lo, hi)| (hi - lo).length()).unwrap_or(1.0),
    };
    let max_t = opts.envelope * 2.0 + high_diag;
    let used_tiles = uv_tiles(&tris);
    let tiles: Vec<Option<u32>> = if used_tiles == [0] {
        vec![None]
    } else {
        used_tiles.into_iter().map(Some).collect()
    };
    let total_rows: usize = enabled
        .iter()
        .map(|&i| {
            tiles
                .iter()
                .map(|t| opts.res_for_tile(CAGE_MAP_NAMES[i], t.unwrap_or(0)) as usize)
                .sum::<usize>()
        })
        .sum();
    let done = AtomicUsize::new(0);
    progress(0.0);
    let start = Instant::now();
    let mut files: Vec<BakeFile> = Vec::with_capacity(enabled.len() * tiles.len());
    let mut map_coverage: Vec<MapCoverage> = Vec::with_capacity(enabled.len() * tiles.len());
    let mut map_totals: Vec<(u64, u64)> = vec![(0, 0); enabled.len()];
    for (ei, &mi) in enabled.iter().enumerate() {
        let name = CAGE_MAP_NAMES[mi];
        let kind = match mi {
            0 => MapKind::Normal,
            1 => MapKind::Ao,
            _ => MapKind::Curvature,
        };
        let ch = kind.channels();
        for &tile in &tiles {
            let res = opts.res_for_tile(name, tile.unwrap_or(0));
            let subset = tile_subset(&tris, tile);
            let mut buf = rasterize_rows(
                &subset,
                res,
                ch,
                volume,
                &done,
                total_rows,
                progress,
                |tri, b, sampler, px| {
                    let p = tri.p(b);
                    let n_low = tri.n(b).normalize_or_zero();
                    if n_low.length_squared() < 0.5 {
                        return 0;
                    }
                    let hit = if opts.mode == CageMode::Ray {
                        let origin = p + n_low * opts.envelope;
                        let dir = -n_low;
                        if let Some(s) = sampler.as_mut() {
                            march_field_hit(s, origin, dir, max_t, n_low)
                        } else if let Some(bvh) = &bvh {
                            bvh.intersect(origin, dir, max_t)
                        } else {
                            None
                        }
                    } else {
                        // Offset-shell (v1.8.0) and cage-mesh (v1.9.0) projection.
                        // Offset shell: the outer vertex sits at `p + n * (envelope + margin)`
                        // and the inner bound at `p + n * (margin - envelope)`, where `margin`
                        // is the painted per-vertex margin interpolated at this texel (the
                        // fallback `opts.margin` applies to vertices with no paint).
                        // Cage mesh: the ray starts at the interpolated position of the edited
                        // cage mesh vertex; both modes cast the same cone of rays inward and
                        // keep the high hit nearest to the low point.
                        let (origin, len) = if opts.mode == CageMode::Mesh {
                            let cage = opts.cage_mesh.as_ref().expect("mesh mode validated");
                            let cp = Vec3::from_array(cage[tri.vi[0] as usize]) * b[0]
                                + Vec3::from_array(cage[tri.vi[1] as usize]) * b[1]
                                + Vec3::from_array(cage[tri.vi[2] as usize]) * b[2];
                            (cp, (cp - p).length() + max_t)
                        } else {
                            let margin = cage_margin_at(tri, opts, b);
                            let outer_off = (opts.envelope + margin).max(0.0);
                            let inner_off = margin - opts.envelope;
                            (p + n_low * outer_off, (outer_off - inner_off).max(1e-5))
                        };
                        let mut dirs: Vec<Vec3> = Vec::with_capacity(opts.rays as usize);
                        dirs.push(-n_low);
                        if opts.rays > 1 && opts.cone_deg > 0.0 {
                            let helper = if n_low.x.abs() < 0.9 {
                                Vec3::X
                            } else {
                                Vec3::Y
                            };
                            let t1 = n_low.cross(helper).normalize_or_zero();
                            let t2 = n_low.cross(t1);
                            let (st, ct) = opts.cone_deg.to_radians().sin_cos();
                            for k in 0..(opts.rays - 1) {
                                let phi = (k as f32 + 1.0) * 2.399_963_2;
                                let (sp, cp) = phi.sin_cos();
                                let tangent = t1 * cp + t2 * sp;
                                dirs.push((-n_low * ct + tangent * st).normalize_or_zero());
                            }
                        }
                        let mut best: Option<(Vec3, Vec3)> = None;
                        let mut best_d2 = f32::INFINITY;
                        let mut mesh_hits: Vec<(Vec3, Vec3)> = Vec::new();
                        for dir in dirs {
                            if dir.length_squared() < 0.5 {
                                continue;
                            }
                            let take = |cand: (Vec3, Vec3),
                                        best: &mut Option<(Vec3, Vec3)>,
                                        best_d2: &mut f32| {
                                let d2 = (cand.0 - p).length_squared();
                                if d2 < *best_d2 - 1e-12 {
                                    *best_d2 = d2;
                                    *best = Some(cand);
                                }
                            };
                            if let Some(s) = sampler.as_mut() {
                                // Outside the stored band the field is clamped to the band
                                // edge and carries no distance: a positive bake margin can
                                // put the outer shell farther out than the band, so step the
                                // march start inward by half a band at a time until the
                                // field is inside the band, then march the remaining length.
                                let band = gouge_core::BAND * s.voxel();
                                let mut o = origin;
                                let mut max = len;
                                let mut inside = false;
                                for _ in 0..256 {
                                    let f = s.sample_world(o);
                                    if f >= band * 0.9 {
                                        let adv = (band * 0.5).min(max);
                                        if adv <= 1e-6 {
                                            break;
                                        }
                                        o += dir * adv;
                                        max -= adv;
                                    } else {
                                        inside = true;
                                        break;
                                    }
                                }
                                if inside {
                                    if let Some(c) = march_field_hit(s, o, dir, max, n_low) {
                                        take(c, &mut best, &mut best_d2);
                                    }
                                }
                            } else if let Some(bvh) = &bvh {
                                bvh.hits_in_range(origin, dir, len, &mut mesh_hits);
                                for c in mesh_hits.drain(..) {
                                    take(c, &mut best, &mut best_d2);
                                }
                            }
                        }
                        best
                    };
                    let Some((ph, nh)) = hit else {
                        return 0;
                    };
                    match kind {
                        MapKind::Normal => {
                            // High normal in the low mesh's smoothed vertex tangent frame.
                            let nm = n_low;
                            let t_acc = tri.tan(b);
                            let bt_acc = tri.bitan(b);
                            let mut tn = t_acc - nm * nm.dot(t_acc);
                            if tn.length_squared() < 1e-20 {
                                let t0 = tri.tan([1.0, 0.0, 0.0]);
                                tn = t0 - nm * nm.dot(t0);
                            }
                            let tn = tn.normalize_or_zero();
                            let cross = nm.cross(tn);
                            let sign = if cross.dot(bt_acc) < 0.0 { -1.0 } else { 1.0 };
                            let bn = cross * sign;
                            px[0] = nh.dot(tn) * 0.5 + 0.5;
                            px[1] = nh.dot(bn) * 0.5 + 0.5;
                            px[2] = nh.dot(nm) * 0.5 + 0.5;
                            3
                        }
                        MapKind::Ao => {
                            let s = sampler.as_mut().expect("high field for AO");
                            let voxel = s.voxel();
                            let ao = if opts.ao_cone {
                                ao_cone_at(
                                    s,
                                    ph,
                                    nh,
                                    voxel,
                                    opts.ao_samples,
                                    opts.ao_cone_deg,
                                    opts.ao_radius_voxels,
                                )
                            } else {
                                ao_at(
                                    s,
                                    ph,
                                    nh,
                                    voxel,
                                    opts.ao_directions as usize,
                                    opts.ao_steps as usize,
                                    opts.ao_radius_voxels,
                                )
                            };
                            let sel = if opts.select_only {
                                s.selection_world(ph)
                            } else {
                                1.0
                            };
                            px[0] = 1.0 - sel * (1.0 - ao);
                            1
                        }
                        _ => {
                            let s = sampler.as_mut().expect("high field for curvature");
                            let voxel = s.voxel();
                            let k = curvature_at(s, ph, voxel, opts.curvature_radius_voxels);
                            let sel = if opts.select_only {
                                s.selection_world(ph)
                            } else {
                                1.0
                            };
                            px[0] = 0.5 + sel * (k - 0.5);
                            1
                        }
                    }
                },
            );
            let covered = buf.iter().step_by(ch).filter(|v| !v.is_nan()).count();
            let pixels = res as usize * res as usize;
            map_totals[ei].0 += covered as u64;
            map_totals[ei].1 += pixels as u64;
            map_coverage.push(MapCoverage {
                map: name.to_owned(),
                tile: tile.unwrap_or(0),
                covered: covered as u32,
                pixels: pixels as u32,
                coverage: covered as f32 / pixels as f32,
            });
            if kind == MapKind::Ao && opts.ao_cone && opts.ao_denoise > 0 {
                denoise_ao_with(&mut buf, res, opts.ao_denoise, opts.ao_denoise_mode);
            }
            pad_buffer(&mut buf, res, ch, opts.padding);
            let data = encode_map(kind, res, &buf, opts.format, opts.exr_options())?;
            let file_name = map_file_name(name, opts.format, tile, opts.material.as_deref());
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
    }
    let mut coverage = 0.0f32;
    let mut coverage_pix = 0u64;
    for &(cov, pix) in &map_totals {
        if pix > coverage_pix {
            coverage_pix = pix;
            coverage = cov as f32 / pix as f32;
        }
    }
    progress(1.0);
    let ms = start.elapsed().as_secs_f64() * 1000.0;
    Ok(UvBakeResult {
        space: "cage".to_owned(),
        resolution: opts.resolution,
        normal_space: "tangent".to_owned(),
        format: opts.format.name().to_owned(),
        files,
        coverage,
        map_coverage,
        islands: uv.islands.len(),
        mirror: MirrorReuseStats::default(),
        ms,
    })
}
