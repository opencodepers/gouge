//! Gouge render: shared wgpu viewport renderer.
//!
//! Renders a triangle mesh with a studio clay material, a Meridian dark backdrop and a soft
//! floor grid into an offscreen RGBA texture, so it works both in the editor viewport and
//! headlessly on software Vulkan (lavapipe / llvmpipe).

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};
use std::borrow::Cow;
use std::path::Path;
use std::sync::mpsc;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Orbit camera around a target point. Y is up.
#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub target: Vec3,
    pub fov_y: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            yaw: 0.62,
            pitch: 0.20,
            distance: 3.1,
            target: Vec3::ZERO,
            fov_y: 0.58,
        }
    }
}

impl Camera {
    pub fn eye(&self) -> Vec3 {
        let cp = self.pitch.cos();
        self.target
            + Vec3::new(cp * self.yaw.sin(), self.pitch.sin(), cp * self.yaw.cos()) * self.distance
    }

    pub fn forward(&self) -> Vec3 {
        (self.target - self.eye()).normalize_or_zero()
    }

    pub fn right(&self) -> Vec3 {
        self.forward().cross(Vec3::Y).normalize_or_zero()
    }

    pub fn up(&self) -> Vec3 {
        self.right().cross(self.forward()).normalize_or_zero()
    }

    pub fn view(&self) -> Mat4 {
        Mat4::look_at_rh(self.eye(), self.target, Vec3::Y)
    }

    pub fn proj(&self, aspect: f32) -> Mat4 {
        let near = (self.distance * 0.02).max(0.004);
        let far = self.distance * 30.0 + 60.0;
        Mat4::perspective_rh(self.fov_y.clamp(0.1, 2.0), aspect.max(0.01), near, far)
    }

    pub fn view_proj(&self, aspect: f32) -> Mat4 {
        self.proj(aspect) * self.view()
    }

    /// Orbit by a yaw/pitch delta in radians.
    pub fn orbit(&mut self, dyaw: f32, dpitch: f32) {
        self.yaw -= dyaw;
        self.pitch = (self.pitch + dpitch).clamp(-1.45, 1.45);
    }

    /// Pan the target in the camera plane. Deltas are in pixels.
    pub fn pan(&mut self, dx_pixels: f32, dy_pixels: f32, viewport_h: f32) {
        let world_per_px = 2.0 * self.distance * (self.fov_y * 0.5).tan() / viewport_h.max(1.0);
        self.target += (-self.right() * dx_pixels + self.up() * dy_pixels) * world_per_px;
    }

    /// Zoom by a multiplicative factor (< 1 moves closer).
    pub fn zoom(&mut self, factor: f32) {
        self.distance = (self.distance * factor).clamp(0.05, 200.0);
    }

    /// Frame a bounding box.
    pub fn fit_bounds(&mut self, lo: [f32; 3], hi: [f32; 3], aspect: f32) {
        let lo = Vec3::from(lo);
        let hi = Vec3::from(hi);
        let center = (lo + hi) * 0.5;
        let radius = ((hi - lo).length() * 0.5).max(1e-3);
        self.target = center;
        let half_fov = (self.fov_y * 0.5).clamp(0.05, 1.5);
        let fit = radius / half_fov.tan();
        let aspect_fix = if aspect < 1.0 {
            1.0 / aspect.max(0.2)
        } else {
            1.0
        };
        self.distance = (fit * 1.02 * aspect_fix).clamp(0.05, 200.0);
    }

    /// Build a ray for normalised viewport coordinates `(u, v)` with `v` down from the top.
    pub fn ray(&self, u: f32, v: f32, aspect: f32) -> (Vec3, Vec3) {
        let ndc_x = u * 2.0 - 1.0;
        let ndc_y = 1.0 - v * 2.0;
        let inv = self.view_proj(aspect).inverse();
        let near = inv * glam::Vec4::new(ndc_x, ndc_y, 0.0, 1.0);
        let far = inv * glam::Vec4::new(ndc_x, ndc_y, 1.0, 1.0);
        let near = near.truncate() / near.w;
        let far = far.truncate() / far.w;
        let origin = self.eye();
        (origin, (far - near).normalize_or_zero())
    }
}

/// Studio clay materials.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Material {
    Clay,
    Stone,
    Terracotta,
    Graphite,
}

impl Material {
    pub const ALL: [Material; 4] = [
        Material::Clay,
        Material::Stone,
        Material::Terracotta,
        Material::Graphite,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Material::Clay => "clay",
            Material::Stone => "stone",
            Material::Terracotta => "terracotta",
            Material::Graphite => "graphite",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Material::Clay => "Warm clay",
            Material::Stone => "Cool stone",
            Material::Terracotta => "Terracotta",
            Material::Graphite => "Graphite",
        }
    }

    pub fn parse(s: &str) -> Option<Material> {
        Material::ALL.iter().copied().find(|m| m.name() == s)
    }

    /// Linear base colour and a deep shadow tint.
    pub fn colors(self) -> ([f32; 3], [f32; 3]) {
        match self {
            // #CFC6B8 warm studio clay
            Material::Clay => ([0.560, 0.505, 0.425], [0.42, 0.22, 0.12]),
            // #9EA6AF cool stone
            Material::Stone => ([0.345, 0.382, 0.425], [0.10, 0.13, 0.18]),
            // #C4735A terracotta
            Material::Terracotta => ([0.560, 0.185, 0.110], [0.36, 0.10, 0.05]),
            // #5F636C graphite
            Material::Graphite => ([0.125, 0.137, 0.165], [0.06, 0.07, 0.10]),
        }
    }

    /// Display (sRGB) colour for UI swatches.
    pub fn swatch(self) -> [u8; 3] {
        let (c, _) = self.colors();
        [
            ((c[0].clamp(0.0, 1.0).powf(1.0 / 2.2)) * 255.0).round() as u8,
            ((c[1].clamp(0.0, 1.0).powf(1.0 / 2.2)) * 255.0).round() as u8,
            ((c[2].clamp(0.0, 1.0).powf(1.0 / 2.2)) * 255.0).round() as u8,
        ]
    }
}

/// Settings for one viewport render.
#[derive(Clone, Debug)]
pub struct RenderSettings {
    pub width: u32,
    pub height: u32,
    pub camera: Camera,
    pub material: Material,
    pub show_floor: bool,
    /// Supersampling factor: the image is rendered at `ss`x resolution and box-filtered down.
    pub supersample: u32,
    /// Overlay the triangle edges as bright wire lines (for topology screenshots).
    pub wireframe: bool,
    /// Use the light backdrop (Primer light theme) instead of the dark studio gradient.
    pub light_background: bool,
    /// Material preview mode: a studio matcap-style look that reacts to sculpt detail through
    /// mesh-derived cavity and curvature. When false the classic studio shader is used and the
    /// result is unchanged.
    pub preview: bool,
    /// Cavity darkening strength in material preview, clamped to 0..1 when used. 0 disables
    /// the cavity modulation.
    pub cavity: f32,
    /// Curvature ridge and wear strength in material preview, clamped to 0..1 when used. 0
    /// disables the curvature modulation.
    pub curvature: f32,
}

impl Default for RenderSettings {
    fn default() -> Self {
        Self {
            width: 1024,
            height: 1024,
            camera: Camera::default(),
            material: Material::Clay,
            show_floor: true,
            supersample: 2,
            wireframe: false,
            light_background: false,
            preview: false,
            cavity: 0.7,
            curvature: 0.6,
        }
    }
}

/// One coloured line segment of an overlay (seams, cage wire, selection border).
pub struct LineSeg {
    pub a: [f32; 3],
    pub b: [f32; 3],
    pub color: [f32; 3],
}

/// Mesh data handed to the renderer for one frame.
pub struct SceneMesh<'a> {
    /// Cache key: buffers are re-uploaded only when this changes (or counts differ).
    pub key: u64,
    pub positions: &'a [[f32; 3]],
    pub normals: &'a [[f32; 3]],
    /// Optional per-vertex albedo (0..1 RGB) used for polypaint, mask and polygroup views.
    /// When present the shader shades with these colours instead of the single material colour.
    pub colors: Option<&'a [[f32; 3]]>,
    /// Optional per-vertex material slot (0 clay, 1 stone, 2 terracotta, 3 graphite). When
    /// present the shader shades each vertex with that material's base and deep colour, so a
    /// merged mesh of subtools shows each subtool's own material.
    pub materials: Option<&'a [u8]>,
    pub indices: &'a [u32],
    /// Optional coloured line overlay drawn over the shaded mesh (seams, cage wire).
    pub lines: Option<&'a [LineSeg]>,
}

/// Compute per-vertex cavity and curvature from a triangle mesh.
///
/// Returns `(cavity, curvature)` with one value per vertex, clamped to `-1..1` (0 for
/// vertices that cannot be measured). The estimate is deterministic and uses only the mesh.
///
/// - `curvature` is a signed dimensionless mean-curvature estimate from an umbrella (uniform)
///   Laplacian: positive on convex ridges (along the vertex normal) and negative in concave
///   dents, mapped through `tanh(8 * c)` where `c` is the normal-projected mean neighbour
///   offset divided by the mean edge length.
/// - `cavity` is a wider concave measure that darkens creases: it blends the concave part of
///   the first-ring curvature with a second-ring (neighbours of neighbours) Laplacian, so
///   cavities read larger and wider than the curvature alone. It is 0 on flat and convex
///   areas and approaches 1 in deep dents.
///
/// Boundary vertices (fewer than three neighbours), isolated vertices, vertices with a zero
/// normal and degenerate triangles give 0; no output is ever NaN or infinite.
pub fn mesh_cavity_curvature(
    positions: &[[f32; 3]],
    normals: &[[f32; 3]],
    indices: &[u32],
) -> (Vec<f32>, Vec<f32>) {
    let n = positions.len().min(normals.len());
    let mut cavity = vec![0.0f32; n];
    let mut curvature = vec![0.0f32; n];
    if n < 4 || indices.len() < 3 {
        return (cavity, curvature);
    }
    // One-ring adjacency: neighbours are sorted and deduplicated for a deterministic sum.
    let mut adj: Vec<Vec<u32>> = vec![Vec::new(); n];
    for tri in indices.as_chunks::<3>().0 {
        let (a, b, c) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        if a >= n || b >= n || c >= n || a == b || b == c || a == c {
            continue;
        }
        adj[a].push(b as u32);
        adj[a].push(c as u32);
        adj[b].push(a as u32);
        adj[b].push(c as u32);
        adj[c].push(a as u32);
        adj[c].push(b as u32);
    }
    for list in &mut adj {
        list.sort_unstable();
        list.dedup();
    }
    let mut ring2: Vec<u32> = Vec::new();
    for i in 0..n {
        let nb = &adj[i];
        if nb.len() < 3 {
            continue;
        }
        let p = Vec3::from(positions[i]);
        let nv = Vec3::from(normals[i]);
        let nl = nv.length();
        if !p.is_finite() || !nv.is_finite() || nl < 1e-8 {
            continue;
        }
        let normal = nv / nl;
        // First ring: normal-projected umbrella displacement per mean edge length.
        let mut sum = Vec3::ZERO;
        let mut edge = 0.0f32;
        let mut used = 0usize;
        for &j in nb {
            let q = Vec3::from(positions[j as usize]);
            if !q.is_finite() {
                continue;
            }
            let d = q - p;
            let len = d.length();
            if len < 1e-9 {
                continue;
            }
            sum += d;
            edge += len;
            used += 1;
        }
        if used < 3 || edge < 1e-9 {
            continue;
        }
        let m = used as f32;
        let mean = sum / m;
        let edge = edge / m;
        let c1 = -(mean.dot(normal)) / edge;
        let curv = (c1 * 8.0).tanh();
        // Second ring: neighbours of neighbours, excluding the vertex itself.
        ring2.clear();
        for &j in nb {
            for &k in &adj[j as usize] {
                if k as usize != i {
                    ring2.push(k);
                }
            }
        }
        ring2.sort_unstable();
        ring2.dedup();
        let mut sum2 = Vec3::ZERO;
        let mut edge2 = 0.0f32;
        let mut used2 = 0usize;
        for &k in &ring2 {
            let q = Vec3::from(positions[k as usize]);
            if !q.is_finite() {
                continue;
            }
            let d = q - p;
            let len = d.length();
            if len < 1e-9 {
                continue;
            }
            sum2 += d;
            edge2 += len;
            used2 += 1;
        }
        let wide = if used2 >= 4 && edge2 >= 1e-9 {
            let mean2 = sum2 / used2 as f32;
            let edge2 = edge2 / used2 as f32;
            let c2 = -(mean2.dot(normal)) / edge2;
            (c2 * 6.0).tanh()
        } else {
            0.0
        };
        let curv = if curv.is_finite() {
            curv.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        let wide = if wide.is_finite() {
            wide.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        let cav = 0.65 * (-curv).max(0.0) + 0.85 * (-wide).max(0.0);
        curvature[i] = curv;
        cavity[i] = if cav.is_finite() {
            cav.clamp(-1.0, 1.0)
        } else {
            0.0
        };
    }
    // Two smoothing passes over the one-ring hide the per-vertex sampling noise of the
    // dual-contouring mesh, so the preview shows real creases and ridges instead of speckle.
    for _ in 0..2 {
        let mut nc = cavity.clone();
        let mut nk = curvature.clone();
        for i in 0..n {
            let nb = &adj[i];
            if nb.is_empty() {
                continue;
            }
            let (mut sc, mut sk, mut cnt) = (0.0f32, 0.0f32, 0.0f32);
            for &j in nb {
                sc += cavity[j as usize];
                sk += curvature[j as usize];
                cnt += 1.0;
            }
            nc[i] = 0.5 * cavity[i] + 0.5 * sc / cnt;
            nk[i] = 0.5 * curvature[i] + 0.5 * sk / cnt;
        }
        cavity = nc;
        curvature = nk;
    }
    (cavity, curvature)
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Globals {
    view_proj: [[f32; 4]; 4],
    inv_view_proj: [[f32; 4]; 4],
    view: [[f32; 4]; 4],
    eye: [f32; 4],
    target: [f32; 4],
    clay: [f32; 4],
    clay_deep: [f32; 4],
    params: [f32; 4],
    screen: [f32; 4],
    /// Per-slot material base colours in slot order: clay, stone, terracotta, graphite.
    mats: [[f32; 4]; 4],
    /// Per-slot deep shadow tints in the same order.
    mat_deep: [[f32; 4]; 4],
    /// `.x` is 1 when the mesh carries per-vertex material slots, `.y` is 1 for the light
    /// backdrop; `.z` and `.w` are unused.
    mat_flags: [f32; 4],
    /// `.x` is 1 in material preview mode, `.y` cavity strength (0..1), `.z` curvature
    /// strength (0..1); `.w` is unused.
    preview: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuVertex {
    pos: [f32; 3],
    normal: [f32; 3],
    color: [f32; 3],
    mat: f32,
    /// Mesh-derived cavity (0..1 concave, -1..1 range) for material preview.
    cavity: f32,
    /// Mesh-derived signed curvature (convex positive) for material preview.
    curvature: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct FloorVertex {
    pos: [f32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuLine {
    pos: [f32; 3],
    color: [f32; 3],
}

struct MeshBuffers {
    vbuf: wgpu::Buffer,
    ibuf: wgpu::Buffer,
    index_count: u32,
    wire_ibuf: wgpu::Buffer,
    wire_index_count: u32,
    vertex_count: usize,
    key: u64,
}

const SHADER: &str = r#"
struct Globals {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    view: mat4x4<f32>,
    eye: vec4<f32>,
    focus: vec4<f32>,
    clay: vec4<f32>,
    clay_deep: vec4<f32>,
    params: vec4<f32>,
    screen: vec4<f32>,
    mats: array<vec4<f32>, 4>,
    mat_deep: array<vec4<f32>, 4>,
    mat_flags: vec4<f32>,
    preview: vec4<f32>,
};
@group(0) @binding(0) var<uniform> g: Globals;

// ---------- background ----------
struct BgOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_background(@builtin(vertex_index) i: u32) -> BgOut {
    let xy = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u)) * 2.0 - 1.0;
    var out: BgOut;
    out.clip = vec4<f32>(xy, 0.0, 1.0);
    out.uv = xy * 0.5 + 0.5;
    return out;
}

@fragment
fn fs_background(in: BgOut) -> @location(0) vec4<f32> {
    // uv.y = 0 at the top of the image in wgpu.
    let uv = in.uv;
    let p = vec2<f32>((uv.x - 0.5) * 2.0, (0.5 - uv.y) * 2.0);
    let aspect = g.screen.x / max(g.screen.y, 1.0);
    let r = length(p * vec2<f32>(0.62 * aspect, 1.0));
    let glow = exp(-r * r * 1.35);
    let low = exp(-r * r * 0.22);
    let light = g.mat_flags.y > 0.5;
    let base = select(vec3<f32>(0.034, 0.034, 0.039), vec3<f32>(0.930, 0.941, 0.957), light);
    let mid = select(vec3<f32>(0.110, 0.114, 0.130), vec3<f32>(0.992, 0.995, 1.0), light);
    let cool = select(vec3<f32>(0.022, 0.027, 0.040), vec3<f32>(0.86, 0.90, 0.95), light);
    var col = mix(base, mid, glow * 0.90);
    col = col + cool * low * select(0.70, 0.30, light);
    // fine vertical vignette
    let vig = smoothstep(1.55, 0.35, length(p));
    col = col * mix(select(0.82, 0.93, light), 1.0, vig);
    return vec4<f32>(col, 1.0);
}

// ---------- floor grid ----------
struct FloorOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
};

@vertex
fn vs_floor(@location(0) pos: vec3<f32>) -> FloorOut {
    var out: FloorOut;
    out.clip = g.view_proj * vec4<f32>(pos, 1.0);
    out.world = pos;
    return out;
}

fn grid_factor(coord: vec2<f32>, spacing: f32) -> f32 {
    let c = coord / spacing;
    let w = fwidth(c);
    let d = abs(fract(c - 0.5) - 0.5) / max(w, vec2<f32>(1e-5, 1e-5));
    return clamp(1.0 - min(d.x, d.y), 0.0, 1.0);
}

@fragment
fn fs_floor(in: FloorOut) -> @location(0) vec4<f32> {
    let xz = in.world.xz;
    let rel = xz - g.focus.xz;
    let r = length(rel);
    let fade = exp(-r * r / 16.0) * smoothstep(13.0, 5.0, r);
    let minor = grid_factor(xz, 0.25);
    let major = grid_factor(xz, 1.0);
    let light = g.mat_flags.y > 0.5;
    var line_col = select(
        mix(vec3<f32>(0.20, 0.21, 0.25), vec3<f32>(0.50, 0.53, 0.60), major),
        mix(vec3<f32>(0.52, 0.55, 0.60), vec3<f32>(0.24, 0.28, 0.33), major),
        light
    );
    var a = (minor * 0.26 * (1.0 - major) + major * 0.52) * fade * g.params.y;
    // contact shadow under the sculpt
    let sh = smoothstep(1.25, 0.10, r / max(g.params.z, 0.2));
    let sh_a = sh * sh * select(0.72, 0.34, light) * fade;
    let shadow_col = select(vec3<f32>(0.012, 0.012, 0.016), vec3<f32>(0.42, 0.46, 0.52), light);
    let col = mix(line_col, shadow_col, clamp(sh_a * 1.4, 0.0, 1.0));
    a = max(a * (1.0 - sh_a), sh_a);
    return vec4<f32>(col, clamp(a, 0.0, 1.0));
}

// ---------- mesh ----------
struct MeshOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) view_n: vec3<f32>,
    @location(1) world: vec3<f32>,
    @location(2) color: vec3<f32>,
    @location(3) @interpolate(flat) mat: f32,
    @location(4) cavity: f32,
    @location(5) curvature: f32,
};

@vertex
fn vs_mesh(@location(0) pos: vec3<f32>, @location(1) normal: vec3<f32>, @location(2) color: vec3<f32>, @location(3) mat: f32, @location(4) cavity: f32, @location(5) curvature: f32) -> MeshOut {
    var out: MeshOut;
    out.clip = g.view_proj * vec4<f32>(pos, 1.0);
    out.view_n = (g.view * vec4<f32>(normal, 0.0)).xyz;
    out.world = pos;
    out.color = color;
    out.mat = mat;
    out.cavity = cavity;
    out.curvature = curvature;
    return out;
}

@vertex
fn vs_wire(@location(0) pos: vec3<f32>, @location(1) normal: vec3<f32>, @location(2) color: vec3<f32>, @location(3) mat: f32, @location(4) cavity: f32, @location(5) curvature: f32) -> MeshOut {
    var out: MeshOut;
    out.clip = g.view_proj * vec4<f32>(pos, 1.0);
    // Pull the line a hair toward the camera so it wins the depth test against the surface.
    out.clip.z = out.clip.z - 0.0006 * out.clip.w;
    out.view_n = (g.view * vec4<f32>(normal, 0.0)).xyz;
    out.world = pos;
    out.color = color;
    out.mat = mat;
    out.cavity = 0.0;
    out.curvature = 0.0;
    return out;
}

@fragment
fn fs_wire() -> @location(0) vec4<f32> {
    return vec4<f32>(0.93, 0.89, 0.80, 1.0);
}

// ---------- overlay lines ----------
struct LineOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec3<f32>,
};

@vertex
fn vs_line(@location(0) pos: vec3<f32>, @location(1) color: vec3<f32>) -> LineOut {
    var out: LineOut;
    out.clip = g.view_proj * vec4<f32>(pos, 1.0);
    out.clip.z = out.clip.z - 0.0008 * out.clip.w;
    out.color = color;
    return out;
}

@fragment
fn fs_line(in: LineOut) -> @location(0) vec4<f32> {
    return vec4<f32>(in.color, 1.0);
}

// Material preview: a studio matcap-style response driven by the view-space normal, then
// cavity darkens crevices toward the deep tint and convex curvature catches a worn highlight.
fn preview_shade(alb: vec3<f32>, deep: vec3<f32>, n: vec3<f32>, cav: f32, curv: f32) -> vec3<f32> {
    let key_dir = normalize(vec3<f32>(-0.42, 0.58, 0.70));
    let fill_dir = normalize(vec3<f32>(0.70, -0.10, 0.55));
    let kd = dot(n, key_dir);
    // Two soft tone bands so the form reads like a matcap instead of a plain wrap light.
    let band = smoothstep(-0.35, 0.15, kd) * 0.55 + smoothstep(0.05, 0.85, kd) * 0.45;
    let fill = clamp(dot(n, fill_dir), 0.0, 1.0);
    let sky = clamp(n.y * 0.5 + 0.5, 0.0, 1.0);
    let rim = pow(1.0 - clamp(n.z, 0.0, 1.0), 2.6);
    var tone = alb * (0.15 + 0.11 * sky);
    tone = tone + alb * vec3<f32>(1.04, 1.00, 0.94) * band * 0.94;
    tone = tone + alb * vec3<f32>(0.62, 0.74, 1.00) * fill * 0.22;
    tone = tone + alb * deep * (0.22 + 0.38 * band) * 0.55;
    tone = tone + vec3<f32>(0.72, 0.80, 1.00) * rim * 0.16;
    let cs = clamp(g.preview.y, 0.0, 1.0);
    let ks = clamp(g.preview.z, 0.0, 1.0);
    // Soft thresholds keep the small per-vertex values of a noisy mesh from speckling.
    let cavp = smoothstep(0.04, 0.40, cav);
    let curvo = smoothstep(0.06, 0.45, curv);
    let curvi = smoothstep(0.06, 0.45, -curv);
    // Cavity: darken creases toward the material's deep shadow tint.
    tone = mix(tone, deep * (0.20 + 0.25 * band), cavp * cs * 0.72);
    tone = tone * (1.0 - 0.30 * cavp * cs * 0.45);
    // Curvature: ridges get a worn highlight; concave spots darken a little.
    tone = tone * (1.0 - 0.26 * curvi * ks);
    tone = tone + vec3<f32>(1.00, 0.96, 0.88) * curvo * ks * (0.22 + 0.30 * band);
    var col = tone / (1.0 + tone * 0.34);
    col = pow(clamp(col, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(1.0 / 2.2));
    return col;
}

@fragment
fn fs_mesh(in: MeshOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    var n = normalize(in.view_n);
    if (!front) {
        n = -n;
    }
    let key_dir = normalize(vec3<f32>(-0.44, 0.60, 0.67));
    let fill_dir = normalize(vec3<f32>(0.72, 0.05, 0.52));
    let up_dir = normalize(vec3<f32>(0.0, 1.0, 0.15));
    let view = vec3<f32>(0.0, 0.0, 1.0);
    let wrap = clamp((dot(n, key_dir) + 0.22) / 1.22, 0.0, 1.0);
    let key_soft = wrap * wrap * (3.0 - 2.0 * wrap);
    let fill = max(dot(n, fill_dir), 0.0);
    let top = clamp(dot(n, up_dir) * 0.5 + 0.5, 0.0, 1.0);
    let amb = mix(vec3<f32>(0.075, 0.080, 0.105), vec3<f32>(0.33, 0.35, 0.42), top);
    let h = normalize(key_dir + view);
    let spec = pow(max(dot(n, h), 0.0), 64.0);
    let fill_h = normalize(fill_dir + view);
    let spec2 = pow(max(dot(n, fill_h), 0.0), 18.0);
    let fres = pow(1.0 - clamp(n.z, 0.0, 1.0), 3.5);
    let bounce = max(dot(n, normalize(vec3<f32>(0.1, -1.0, 0.25))), 0.0);
    var alb = g.clay.rgb;
    var deep = g.clay_deep.rgb;
    if (g.mat_flags.x > 0.5) {
        let mi = u32(clamp(round(in.mat), 0.0, 3.0));
        alb = g.mats[mi].rgb;
        deep = g.mat_deep[mi].rgb;
    }
    if (g.params.w > 0.5) {
        alb = in.color;
    }
    if (g.preview.x > 0.5) {
        return vec4<f32>(preview_shade(alb, deep, n, in.cavity, in.curvature), 1.0);
    }
    var col = alb * (amb * 0.86
        + vec3<f32>(1.06, 1.01, 0.94) * key_soft * 0.92
        + vec3<f32>(0.70, 0.78, 1.00) * fill * 0.16);
    col = col + alb * deep * bounce * 0.85;
    col = col + vec3<f32>(1.0, 0.97, 0.92) * spec * 0.26;
    col = col + vec3<f32>(1.0, 0.96, 0.90) * spec2 * 0.05;
    col = col + vec3<f32>(0.55, 0.66, 0.92) * fres * 0.20;
    // gentle filmic shoulder and gamma
    col = col / (1.0 + col * 0.34);
    col = pow(clamp(col, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(1.0 / 2.2));
    return vec4<f32>(col, 1.0);
}
"#;

/// A wgpu device and pipelines for the Gouge viewport.
pub struct Renderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    adapter_info: wgpu::AdapterInfo,
    background_pipeline: wgpu::RenderPipeline,
    floor_pipeline: wgpu::RenderPipeline,
    mesh_pipeline: wgpu::RenderPipeline,
    wire_pipeline: wgpu::RenderPipeline,
    line_pipeline: wgpu::RenderPipeline,
    uniform_buf: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    floor_buf: wgpu::Buffer,
    line_buf: wgpu::Buffer,
    line_capacity: u64,
    line_vertices: u32,
    mesh: Option<MeshBuffers>,
}

/// Create a headless wgpu device suitable for offscreen rendering.
/// Uses Vulkan, Metal, or DX12 (not OpenGL); lavapipe works on display-less Linux.
pub fn create_headless_gpu() -> Result<(wgpu::Device, wgpu::Queue, wgpu::AdapterInfo), String> {
    pollster::block_on(create_headless_gpu_async())
}

async fn create_headless_gpu_async(
) -> Result<(wgpu::Device, wgpu::Queue, wgpu::AdapterInfo), String> {
    let backends = wgpu::Backends::from_env().unwrap_or(wgpu::Backends::PRIMARY);
    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
        backends,
        ..Default::default()
    });
    let mut adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
        })
        .await;
    if adapter.is_none() {
        adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::LowPower,
                compatible_surface: None,
                force_fallback_adapter: true,
            })
            .await;
    }
    let adapter = adapter.ok_or_else(|| "no graphics adapter available".to_owned())?;
    let adapter_info = adapter.get_info();
    let (device, queue) = adapter
        .request_device(
            &wgpu::DeviceDescriptor {
                label: Some("gouge-viewport-device"),
                required_features: wgpu::Features::empty(),
                required_limits: adapter.limits(),
                memory_hints: wgpu::MemoryHints::default(),
            },
            None,
        )
        .await
        .map_err(|err| format!("could not create graphics device: {err}"))?;
    Ok((device, queue, adapter_info))
}

impl Renderer {
    /// Create a renderer on the default headless adapter.
    pub fn new() -> Result<Self, String> {
        let (device, queue, adapter_info) = create_headless_gpu()?;
        Ok(Self::with_device(device, queue, adapter_info))
    }

    /// Build the renderer on an existing device and queue.
    pub fn with_device(
        device: wgpu::Device,
        queue: wgpu::Queue,
        adapter_info: wgpu::AdapterInfo,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("gouge-viewport-shader"),
            source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(SHADER)),
        });
        let uniform_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("gouge-viewport-uniforms"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("gouge-viewport-layout"),
            bind_group_layouts: &[&uniform_layout],
            push_constant_ranges: &[],
        });

        let target_format = wgpu::TextureFormat::Rgba8Unorm;
        let depth_state = |write: bool, compare: wgpu::CompareFunction| {
            Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: write,
                depth_compare: compare,
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            })
        };
        let color_target = |blend: Option<wgpu::BlendState>| {
            Some(wgpu::ColorTargetState {
                format: target_format,
                blend,
                write_mask: wgpu::ColorWrites::ALL,
            })
        };

        let background_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("gouge-background-pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_background"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_background"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[color_target(None)],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: depth_state(false, wgpu::CompareFunction::Always),
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let floor_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("gouge-floor-pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_floor"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<FloorVertex>() as wgpu::BufferAddress,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3],
                }],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_floor"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[color_target(Some(wgpu::BlendState::ALPHA_BLENDING))],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: depth_state(false, wgpu::CompareFunction::LessEqual),
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let mesh_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("gouge-mesh-pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_mesh"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<GpuVertex>() as wgpu::BufferAddress,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x3, 3 => Float32, 4 => Float32, 5 => Float32],
                }],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_mesh"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[color_target(None)],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                unclipped_depth: false,
                polygon_mode: wgpu::PolygonMode::Fill,
                conservative: false,
            },
            depth_stencil: depth_state(true, wgpu::CompareFunction::Less),
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let wire_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("gouge-wire-pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_wire"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<GpuVertex>() as wgpu::BufferAddress,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x3, 3 => Float32, 4 => Float32, 5 => Float32],
                }],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_wire"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[color_target(None)],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::LineList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                unclipped_depth: false,
                polygon_mode: wgpu::PolygonMode::Fill,
                conservative: false,
            },
            depth_stencil: depth_state(false, wgpu::CompareFunction::LessEqual),
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let line_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("gouge-line-pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_line"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<GpuLine>() as wgpu::BufferAddress,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3],
                }],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_line"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[color_target(None)],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::LineList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                unclipped_depth: false,
                polygon_mode: wgpu::PolygonMode::Fill,
                conservative: false,
            },
            depth_stencil: depth_state(false, wgpu::CompareFunction::LessEqual),
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("gouge-viewport-globals"),
            size: std::mem::size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("gouge-viewport-bind-group"),
            layout: &uniform_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buf.as_entire_binding(),
            }],
        });
        let floor_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("gouge-viewport-floor"),
            size: (6 * std::mem::size_of::<FloorVertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let line_capacity = 2 * std::mem::size_of::<GpuLine>() as u64;
        let line_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("gouge-line-vertices"),
            size: line_capacity,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        Self {
            device,
            queue,
            adapter_info,
            background_pipeline,
            floor_pipeline,
            mesh_pipeline,
            wire_pipeline,
            line_pipeline,
            uniform_buf,
            bind_group,
            floor_buf,
            line_buf,
            line_capacity,
            line_vertices: 0,
            mesh: None,
        }
    }

    pub fn adapter_info(&self) -> &wgpu::AdapterInfo {
        &self.adapter_info
    }

    pub fn adapter_description(&self) -> String {
        format!(
            "{} ({:?}, {:?})",
            self.adapter_info.name, self.adapter_info.backend, self.adapter_info.device_type
        )
    }

    fn upload_mesh(&mut self, mesh: &SceneMesh<'_>) {
        let n = mesh.positions.len().min(mesh.normals.len());
        let stale = match &self.mesh {
            Some(m) => {
                m.key != mesh.key
                    || m.vertex_count != n
                    || m.index_count as usize != mesh.indices.len()
            }
            None => true,
        };
        if !stale {
            return;
        }
        let colors = mesh.colors.filter(|c| c.len() == n);
        let materials = mesh.materials.filter(|m| m.len() == n);
        // Mesh-derived detail attributes for the material preview, refreshed on every upload
        // so they follow sculpt changes.
        let (cavity, curvature) =
            mesh_cavity_curvature(&mesh.positions[..n], &mesh.normals[..n], mesh.indices);
        let vertices: Vec<GpuVertex> = (0..n)
            .map(|i| GpuVertex {
                pos: mesh.positions[i],
                normal: mesh.normals[i],
                color: colors.map(|c| c[i]).unwrap_or([1.0, 1.0, 1.0]),
                mat: materials.map(|m| m[i].min(3) as f32).unwrap_or(0.0),
                cavity: cavity[i],
                curvature: curvature[i],
            })
            .collect();
        let vbuf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("gouge-mesh-vertices"),
            size: (vertices.len().max(1) * std::mem::size_of::<GpuVertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.queue
            .write_buffer(&vbuf, 0, bytemuck::cast_slice(&vertices));
        let ibuf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("gouge-mesh-indices"),
            size: (mesh.indices.len().max(1) * 4) as u64,
            usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.queue
            .write_buffer(&ibuf, 0, bytemuck::cast_slice(mesh.indices));
        let mut wire: Vec<u32> = Vec::with_capacity(mesh.indices.len() * 2);
        for tri in mesh.indices.as_chunks::<3>().0 {
            wire.extend_from_slice(&[tri[0], tri[1], tri[1], tri[2], tri[2], tri[0]]);
        }
        let wire_ibuf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("gouge-mesh-wire-indices"),
            size: (wire.len().max(1) * 4) as u64,
            usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        if !wire.is_empty() {
            self.queue
                .write_buffer(&wire_ibuf, 0, bytemuck::cast_slice(&wire));
        }
        self.mesh = Some(MeshBuffers {
            vbuf,
            ibuf,
            index_count: mesh.indices.len() as u32,
            wire_ibuf,
            wire_index_count: wire.len() as u32,
            vertex_count: n,
            key: mesh.key,
        });
    }

    /// Render one frame into an RGBA8 image (row 0 at the top).
    pub fn render_rgba(
        &mut self,
        mesh: Option<SceneMesh<'_>>,
        settings: &RenderSettings,
    ) -> Result<Vec<u8>, String> {
        if let Some(m) = mesh.as_ref() {
            self.upload_mesh(m);
        }
        self.line_vertices = 0;
        if let Some(lines) = mesh.as_ref().and_then(|m| m.lines) {
            if !lines.is_empty() {
                let mut verts: Vec<GpuLine> = Vec::with_capacity(lines.len() * 2);
                for l in lines {
                    verts.push(GpuLine {
                        pos: l.a,
                        color: l.color,
                    });
                    verts.push(GpuLine {
                        pos: l.b,
                        color: l.color,
                    });
                }
                let bytes: &[u8] = bytemuck::cast_slice(&verts);
                if bytes.len() as u64 > self.line_capacity {
                    self.line_capacity = (bytes.len() as u64).next_power_of_two();
                    self.line_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("gouge-line-vertices"),
                        size: self.line_capacity,
                        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    });
                }
                self.queue.write_buffer(&self.line_buf, 0, bytes);
                self.line_vertices = verts.len() as u32;
            }
        }
        let width = settings.width.clamp(1, 8192);
        let height = settings.height.clamp(1, 8192);
        let ss = settings.supersample.clamp(1, 3);
        let rw = width * ss;
        let rh = height * ss;
        let aspect = width as f32 / height as f32;

        let camera = settings.camera;
        let view_proj = camera.view_proj(aspect);
        let eye = camera.eye();
        let (clay, clay_deep) = settings.material.colors();
        let (floor_y, shadow_radius) = match mesh.as_ref() {
            Some(m) if !m.positions.is_empty() => {
                let mut lo = f32::INFINITY;
                let mut hi = f32::NEG_INFINITY;
                for p in m.positions {
                    lo = lo.min(p[1]);
                    hi = hi.max(p[1]);
                }
                let size = (hi - lo).max(0.05);
                (lo - size * 0.02, size * 0.62)
            }
            _ => (camera.target.y - 0.55, 0.55),
        };
        let _ = settings.show_floor;
        let show_floor = if settings.show_floor { 1.0 } else { 0.0 };
        let use_materials = mesh
            .as_ref()
            .is_some_and(|m| m.materials.is_some_and(|v| v.len() == m.positions.len()));
        let mut mats = [[0.0f32; 4]; 4];
        let mut mat_deep = [[0.0f32; 4]; 4];
        for (i, m) in Material::ALL.iter().enumerate() {
            let (c, d) = m.colors();
            mats[i] = [c[0], c[1], c[2], 1.0];
            mat_deep[i] = [d[0], d[1], d[2], 1.0];
        }
        let globals = Globals {
            view_proj: view_proj.to_cols_array_2d(),
            inv_view_proj: view_proj.inverse().to_cols_array_2d(),
            view: camera.view().to_cols_array_2d(),
            eye: [eye.x, eye.y, eye.z, 1.0],
            target: [camera.target.x, camera.target.y, camera.target.z, 1.0],
            clay: [clay[0], clay[1], clay[2], 1.0],
            clay_deep: [clay_deep[0], clay_deep[1], clay_deep[2], 1.0],
            params: [
                floor_y,
                1.0,
                shadow_radius,
                if mesh.as_ref().is_some_and(|m| m.colors.is_some()) {
                    1.0
                } else {
                    0.0
                },
            ],
            screen: [rw as f32, rh as f32, 1.0 / rw as f32, 1.0 / rh as f32],
            mats,
            mat_deep,
            mat_flags: [
                if use_materials { 1.0 } else { 0.0 },
                if settings.light_background { 1.0 } else { 0.0 },
                0.0,
                0.0,
            ],
            preview: [
                if settings.preview { 1.0 } else { 0.0 },
                settings.cavity.clamp(0.0, 1.0),
                settings.curvature.clamp(0.0, 1.0),
                0.0,
            ],
        };
        self.queue
            .write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(&globals));

        // Floor quad around the camera target.
        let extent = 14.0f32;
        let cx = camera.target.x;
        let cz = camera.target.z;
        let corners = [
            [cx - extent, floor_y, cz - extent],
            [cx + extent, floor_y, cz - extent],
            [cx + extent, floor_y, cz + extent],
            [cx - extent, floor_y, cz - extent],
            [cx + extent, floor_y, cz + extent],
            [cx - extent, floor_y, cz + extent],
        ];
        let floor_vertices: Vec<FloorVertex> =
            corners.iter().map(|p| FloorVertex { pos: *p }).collect();
        self.queue
            .write_buffer(&self.floor_buf, 0, bytemuck::cast_slice(&floor_vertices));

        let extent3d = wgpu::Extent3d {
            width: rw,
            height: rh,
            depth_or_array_layers: 1,
        };
        let color_tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("gouge-color-target"),
            size: extent3d,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let color_view = color_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let depth_tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("gouge-depth-target"),
            size: extent3d,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let depth_view = depth_tex.create_view(&wgpu::TextureViewDescriptor::default());

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("gouge-render-encoder"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("gouge-render-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.03,
                            g: 0.03,
                            b: 0.034,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_bind_group(0, &self.bind_group, &[]);
            pass.set_pipeline(&self.background_pipeline);
            pass.draw(0..3, 0..1);
            if show_floor > 0.0 {
                pass.set_pipeline(&self.floor_pipeline);
                pass.set_vertex_buffer(0, self.floor_buf.slice(..));
                pass.draw(0..6, 0..1);
            }
            if let Some(m) = &self.mesh {
                if m.index_count >= 3 {
                    pass.set_pipeline(&self.mesh_pipeline);
                    pass.set_vertex_buffer(0, m.vbuf.slice(..));
                    pass.set_index_buffer(m.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..m.index_count, 0, 0..1);
                    if settings.wireframe && m.wire_index_count >= 2 {
                        pass.set_pipeline(&self.wire_pipeline);
                        pass.set_vertex_buffer(0, m.vbuf.slice(..));
                        pass.set_index_buffer(m.wire_ibuf.slice(..), wgpu::IndexFormat::Uint32);
                        pass.draw_indexed(0..m.wire_index_count, 0, 0..1);
                    }
                }
            }
            if self.line_vertices >= 2 {
                pass.set_pipeline(&self.line_pipeline);
                pass.set_vertex_buffer(0, self.line_buf.slice(..));
                pass.draw(0..self.line_vertices, 0..1);
            }
        }

        let unpadded = rw * 4;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded = unpadded.div_ceil(align) * align;
        let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("gouge-readback"),
            size: padded as u64 * rh as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &color_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(rh),
                },
            },
            extent3d,
        );
        self.queue.submit(std::iter::once(encoder.finish()));
        let slice = readback.slice(..);
        let (tx, rx) = mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
        let _ = self.device.poll(wgpu::Maintain::Wait);
        rx.recv()
            .map_err(|err| format!("render readback channel: {err}"))?
            .map_err(|err| format!("render readback: {err}"))?;
        let mapped = slice.get_mapped_range();
        let mut rgba = Vec::with_capacity((width * height * 4) as usize);
        if ss <= 1 {
            for row in 0..height as usize {
                let start = row * padded as usize;
                rgba.extend_from_slice(&mapped[start..start + unpadded as usize]);
            }
        } else {
            let ss = ss as usize;
            let w = width as usize;
            let h = height as usize;
            let rw = rw as usize;
            for y in 0..h {
                for x in 0..w {
                    let mut acc = [0u32; 4];
                    for sy in 0..ss {
                        let row = y * ss + sy;
                        let base = row * padded as usize;
                        for sx in 0..ss {
                            let o = base + (x * ss + sx) * 4;
                            for c in 0..4 {
                                acc[c] += mapped[o + c] as u32;
                            }
                        }
                    }
                    let n = (ss * ss) as u32;
                    for c in acc {
                        rgba.push((c / n) as u8);
                    }
                }
            }
            let _ = rw;
        }
        drop(mapped);
        readback.unmap();
        Ok(rgba)
    }
}

/// Rotation axes for a turntable export, in CLI, MCP and editor order.
pub const TURNTABLE_AXES: [&str; 3] = ["x", "y", "z"];

/// True when `axis` is a valid turntable axis name (`x`, `y` or `z`).
pub fn turntable_axis_valid(axis: &str) -> bool {
    TURNTABLE_AXES.contains(&axis)
}

/// Render `frames` turntable images by rotating the mesh around `axis` through its bounds
/// centre, starting at `start_deg` and stepping 360 / frames degrees per frame. The camera
/// stays fixed. Returns one RGBA8 image per frame (row 0 at the top).
#[allow(clippy::too_many_arguments)]
pub fn render_turntable_frames(
    renderer: &mut Renderer,
    mesh: &gouge_mesh::Mesh,
    colors: Option<&[[f32; 3]]>,
    materials: Option<&[u8]>,
    settings: &RenderSettings,
    frames: u32,
    axis: &str,
    start_deg: f32,
) -> Result<Vec<Vec<u8>>, String> {
    if !(1..=720).contains(&frames) {
        return Err(format!("turntable frames {frames} are outside 1..=720"));
    }
    if !turntable_axis_valid(axis) {
        return Err(format!(
            "unknown turntable axis '{axis}' (expected x, y or z)"
        ));
    }
    if !start_deg.is_finite() {
        return Err("turntable start angle must be a number".to_owned());
    }
    let normals: Vec<[f32; 3]> = if mesh.normals.len() == mesh.positions.len() {
        mesh.normals.clone()
    } else {
        gouge_mesh::Mesh::compute_normals(&mesh.positions, &mesh.indices)
    };
    let pivot = match mesh.bounds() {
        Some((lo, hi)) => (Vec3::from_array(lo) + Vec3::from_array(hi)) * 0.5,
        None => settings.camera.target,
    };
    let mut out = Vec::with_capacity(frames as usize);
    for i in 0..frames {
        let ang = (start_deg + 360.0 * i as f32 / frames as f32).to_radians();
        let q = match axis {
            "x" => glam::Quat::from_rotation_x(ang),
            "y" => glam::Quat::from_rotation_y(ang),
            _ => glam::Quat::from_rotation_z(ang),
        };
        let positions: Vec<[f32; 3]> = mesh
            .positions
            .iter()
            .map(|p| (pivot + q * (Vec3::from_array(*p) - pivot)).to_array())
            .collect();
        let rot_normals: Vec<[f32; 3]> = normals
            .iter()
            .map(|n| (q * Vec3::from_array(*n)).to_array())
            .collect();
        let scene = SceneMesh {
            key: i as u64 + 1,
            positions: &positions,
            normals: &rot_normals,
            colors,
            materials,
            indices: &mesh.indices,
            lines: None,
        };
        out.push(renderer.render_rgba(Some(scene), settings)?);
    }
    Ok(out)
}

/// Render `frames` camera-orbit turntable images: the camera moves around the mesh bounds
/// centre from `start_deg` to `end_deg` azimuth (inclusive over the frames) at a fixed
/// `elevation_deg` and `radius`, while the mesh stays still. Returns one RGBA8 image per frame
/// (row 0 at the top).
#[allow(clippy::too_many_arguments)]
pub fn render_orbit_frames(
    renderer: &mut Renderer,
    mesh: &gouge_mesh::Mesh,
    colors: Option<&[[f32; 3]]>,
    materials: Option<&[u8]>,
    settings: &RenderSettings,
    frames: u32,
    start_deg: f32,
    end_deg: f32,
    elevation_deg: f32,
    radius: f32,
) -> Result<Vec<Vec<u8>>, String> {
    if !(1..=720).contains(&frames) {
        return Err(format!("turntable frames {frames} are outside 1..=720"));
    }
    if !(start_deg.is_finite() && end_deg.is_finite()) {
        return Err("orbit start and end angles must be numbers".to_owned());
    }
    if !(elevation_deg.is_finite() && (-89.0..=89.0).contains(&elevation_deg)) {
        return Err("orbit elevation must be between -89 and 89 degrees".to_owned());
    }
    if !(radius.is_finite() && radius > 0.0) {
        return Err("orbit radius must be a positive number".to_owned());
    }
    let normals: Vec<[f32; 3]> = if mesh.normals.len() == mesh.positions.len() {
        mesh.normals.clone()
    } else {
        gouge_mesh::Mesh::compute_normals(&mesh.positions, &mesh.indices)
    };
    let pivot = match mesh.bounds() {
        Some((lo, hi)) => (Vec3::from_array(lo) + Vec3::from_array(hi)) * 0.5,
        None => settings.camera.target,
    };
    let mut out = Vec::with_capacity(frames as usize);
    for i in 0..frames {
        let t = if frames > 1 {
            i as f32 / (frames - 1) as f32
        } else {
            0.0
        };
        let azimuth = (start_deg + (end_deg - start_deg) * t).to_radians();
        let mut frame_settings = settings.clone();
        frame_settings.camera.yaw = azimuth;
        frame_settings.camera.pitch = elevation_deg.to_radians().clamp(-1.45, 1.45);
        frame_settings.camera.distance = radius;
        frame_settings.camera.target = pivot;
        let scene = SceneMesh {
            key: i as u64 + 1,
            positions: &mesh.positions,
            normals: &normals,
            colors,
            materials,
            indices: &mesh.indices,
            lines: None,
        };
        out.push(renderer.render_rgba(Some(scene), &frame_settings)?);
    }
    Ok(out)
}

/// Write an RGBA8 image as a PNG file. Returns the number of bytes written.
pub fn write_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<u64, String> {
    if rgba.len() != (width * height * 4) as usize {
        return Err("pixel buffer size does not match dimensions".to_owned());
    }
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
        }
    }
    let file =
        std::fs::File::create(path).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    let w = std::io::BufWriter::new(file);
    let mut encoder = png::Encoder::new(w, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder
        .write_header()
        .map_err(|e| format!("png header: {e}"))?;
    writer
        .write_image_data(rgba)
        .map_err(|e| format!("png data: {e}"))?;
    drop(writer);
    Ok(std::fs::metadata(path).map(|m| m.len()).unwrap_or(0))
}

/// Render a mesh and write the PNG, returning the adapter description.
pub fn render_mesh_png(
    path: &Path,
    mesh: &gouge_mesh::Mesh,
    settings: &RenderSettings,
) -> Result<String, String> {
    let mut renderer = Renderer::new()?;
    let scene = SceneMesh {
        key: 1,
        positions: &mesh.positions,
        normals: &mesh.normals,
        colors: None,
        materials: None,
        indices: &mesh.indices,
        lines: None,
    };
    let rgba = renderer.render_rgba(Some(scene), settings)?;
    write_png(path, settings.width, settings.height, &rgba)?;
    Ok(renderer.adapter_description())
}
