//! Tests for the material preview: mesh-derived cavity and curvature, and preview rendering.

use gouge_render::{mesh_cavity_curvature, Camera, Material, RenderSettings, Renderer, SceneMesh};
use std::f32::consts::PI;

struct MeshData {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    indices: Vec<u32>,
}

fn normalize(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l < 1e-12 {
        [0.0, 0.0, 1.0]
    } else {
        [v[0] / l, v[1] / l, v[2] / l]
    }
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// Area-weighted vertex normals from the triangles.
fn vertex_normals(positions: &[[f32; 3]], indices: &[u32]) -> Vec<[f32; 3]> {
    let mut normals = vec![[0.0f32; 3]; positions.len()];
    for tri in indices.as_chunks::<3>().0 {
        let (a, b, c) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        let pa = positions[a];
        let pb = positions[b];
        let pc = positions[c];
        let ab = [pb[0] - pa[0], pb[1] - pa[1], pb[2] - pa[2]];
        let ac = [pc[0] - pa[0], pc[1] - pa[1], pc[2] - pa[2]];
        let n = cross(ab, ac);
        for &i in &[a, b, c] {
            normals[i][0] += n[0];
            normals[i][1] += n[1];
            normals[i][2] += n[2];
        }
    }
    normals.iter().map(|&n| normalize(n)).collect()
}

/// UV sphere of radius 0.5. When `dent` is `Some((direction, depth, sigma))`, vertices near
/// `direction` are pushed inward with a Gaussian falloff, which forms a concave dent.
fn sphere_with_dent(dent: Option<([f32; 3], f32, f32)>) -> MeshData {
    let segments = 48usize;
    let rings = 32usize;
    let radius = 0.5f32;
    let mut positions = Vec::with_capacity((rings + 1) * segments);
    for r in 0..=rings {
        let theta = PI * r as f32 / rings as f32;
        let st = theta.sin();
        let ct = theta.cos();
        for s in 0..segments {
            let phi = 2.0 * PI * s as f32 / segments as f32;
            let dir = [st * phi.cos(), ct, st * phi.sin()];
            let mut rad = radius;
            if let Some((d, depth, sigma)) = dent {
                let cosang = dot(dir, d).clamp(-1.0, 1.0);
                let angle = cosang.acos();
                let fall = (-(angle / sigma) * (angle / sigma)).exp();
                rad *= 1.0 - depth * fall;
            }
            positions.push([dir[0] * rad, dir[1] * rad, dir[2] * rad]);
        }
    }
    let mut indices = Vec::with_capacity(rings * segments * 6);
    for r in 0..rings {
        for s in 0..segments {
            let s1 = (s + 1) % segments;
            let a = (r * segments + s) as u32;
            let b = (r * segments + s1) as u32;
            let c = ((r + 1) * segments + s) as u32;
            let d = ((r + 1) * segments + s1) as u32;
            if r > 0 {
                indices.extend_from_slice(&[a, b, c]);
            }
            if r + 1 < rings {
                indices.extend_from_slice(&[b, d, c]);
            }
        }
    }
    let normals = vertex_normals(&positions, &indices);
    MeshData {
        positions,
        normals,
        indices,
    }
}

fn camera_direction() -> [f32; 3] {
    let eye = Camera::default().eye();
    normalize([eye.x, eye.y, eye.z])
}

fn angle_to(p: [f32; 3], dir: [f32; 3]) -> f32 {
    let l = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
    let d = [p[0] / l, p[1] / l, p[2] / l];
    dot(d, dir).clamp(-1.0, 1.0).acos()
}

#[test]
fn convex_sphere_has_positive_curvature_and_no_cavity() {
    let mesh = sphere_with_dent(None);
    let (cavity, curvature) = mesh_cavity_curvature(&mesh.positions, &mesh.normals, &mesh.indices);
    assert_eq!(cavity.len(), mesh.positions.len());
    assert_eq!(curvature.len(), mesh.positions.len());
    let mut equator = 0usize;
    let mut convex = 0usize;
    let mut max_cavity = 0.0f32;
    for (i, p) in mesh.positions.iter().enumerate() {
        assert!(
            cavity[i].is_finite() && curvature[i].is_finite(),
            "vertex {i}"
        );
        assert!((-1.0..=1.0).contains(&cavity[i]));
        assert!((-1.0..=1.0).contains(&curvature[i]));
        // Skip the polar caps where the UV sphere has degenerate rings.
        if p[1].abs() > 0.42 {
            continue;
        }
        equator += 1;
        if curvature[i] > 0.2 {
            convex += 1;
        }
        max_cavity = max_cavity.max(cavity[i]);
    }
    assert!(equator > 500, "equator vertices: {equator}");
    assert!(
        convex * 10 >= equator * 9,
        "convex {convex} of {equator} equator vertices"
    );
    assert!(
        max_cavity < 0.02,
        "max cavity on a convex sphere: {max_cavity}"
    );
}

#[test]
fn dent_has_negative_curvature_and_higher_cavity() {
    let dir = camera_direction();
    let plain = sphere_with_dent(None);
    let dented = sphere_with_dent(Some((dir, 0.32, 0.42)));
    let (plain_cav, plain_curv) =
        mesh_cavity_curvature(&plain.positions, &plain.normals, &plain.indices);
    let (dent_cav, dent_curv) =
        mesh_cavity_curvature(&dented.positions, &dented.normals, &dented.indices);
    let mut checked = 0usize;
    let mut negative = 0usize;
    let mut higher = 0usize;
    let mut max_dent_cavity = 0.0f32;
    let mut max_plain_cavity = 0.0f32;
    for (i, p) in dented.positions.iter().enumerate() {
        if angle_to(*p, dir) > 0.22 {
            continue;
        }
        checked += 1;
        if dent_curv[i] < 0.0 {
            negative += 1;
        }
        if dent_cav[i] > plain_cav[i] + 0.15 {
            higher += 1;
        }
        max_dent_cavity = max_dent_cavity.max(dent_cav[i]);
        max_plain_cavity = max_plain_cavity.max(plain_cav[i]);
        assert!(dent_curv[i].is_finite() && dent_cav[i].is_finite());
        // The dent centre itself must be clearly concave.
        if angle_to(*p, dir) < 0.06 {
            assert!(
                dent_curv[i] < -0.2,
                "dent centre curvature {}",
                dent_curv[i]
            );
            assert!(dent_cav[i] > 0.4, "dent centre cavity {}", dent_cav[i]);
        }
    }
    assert!(checked >= 6, "dent centre vertices: {checked}");
    assert_eq!(negative, checked, "dent centre must be concave everywhere");
    assert_eq!(higher, checked, "dent cavity must exceed the plain sphere");
    assert!(
        max_dent_cavity > max_plain_cavity + 0.35,
        "dent cavity {max_dent_cavity} against plain {max_plain_cavity}"
    );
    // Far away from the dent (the vertex opposite the dent direction) the two spheres agree
    // closely.
    let mut far = 0usize;
    for (i, p) in dented.positions.iter().enumerate() {
        if dot(normalize(*p), dir) < dot(normalize(dented.positions[far]), dir) {
            far = i;
        }
    }
    assert!((dent_cav[far] - plain_cav[far]).abs() < 0.02);
    assert!((dent_curv[far] - plain_curv[far]).abs() < 0.02);
}

#[test]
fn cavity_curvature_are_deterministic() {
    let mesh = sphere_with_dent(Some((camera_direction(), 0.32, 0.42)));
    let a = mesh_cavity_curvature(&mesh.positions, &mesh.normals, &mesh.indices);
    let b = mesh_cavity_curvature(&mesh.positions, &mesh.normals, &mesh.indices);
    assert_eq!(a.0, b.0);
    assert_eq!(a.1, b.1);
}

#[test]
fn flat_and_degenerate_meshes_are_safe() {
    // A flat 8 x 8 grid on the XZ plane: no curvature, no cavity.
    let dim = 9usize;
    let mut positions = Vec::new();
    for z in 0..dim {
        for x in 0..dim {
            positions.push([x as f32 * 0.05, 0.0, z as f32 * 0.05]);
        }
    }
    let normals = vec![[0.0, 1.0, 0.0]; positions.len()];
    let mut indices = Vec::new();
    for z in 0..dim - 1 {
        for x in 0..dim - 1 {
            let a = (z * dim + x) as u32;
            let b = a + 1;
            let c = a + dim as u32;
            let d = c + 1;
            indices.extend_from_slice(&[a, c, b, b, c, d]);
        }
    }
    let (cav, curv) = mesh_cavity_curvature(&positions, &normals, &indices);
    for i in 0..positions.len() {
        assert!(cav[i].is_finite() && curv[i].is_finite());
        assert!(curv[i].abs() < 0.02, "flat curvature at {i}: {}", curv[i]);
        assert!(cav[i] < 0.01, "flat cavity at {i}: {}", cav[i]);
    }
    // Boundary vertices of the grid have fewer than three neighbours: they report 0.
    assert_eq!(curv[0], 0.0);
    assert_eq!(cav[0], 0.0);

    // Empty mesh.
    let (c, k) = mesh_cavity_curvature(&[], &[], &[]);
    assert!(c.is_empty() && k.is_empty());

    // Degenerate triangles, out-of-range indices, zero normals, non-finite positions.
    let positions = vec![
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [1.0, 1.0, 0.0],
        [f32::NAN, 0.0, 0.0],
    ];
    let normals = vec![
        [0.0, 0.0, 1.0],
        [0.0, 0.0, 0.0],
        [0.0, 0.0, 1.0],
        [0.0, 0.0, 1.0],
        [0.0, 0.0, 1.0],
    ];
    // a == b, an out-of-range index, a trailing partial triangle, and a valid triangle.
    let indices = vec![0, 0, 1, 1, 2, 99, 3, 4, 0, 0, 1, 2];
    let (c, k) = mesh_cavity_curvature(&positions, &normals, &indices);
    assert_eq!(c.len(), positions.len());
    assert_eq!(k.len(), positions.len());
    for i in 0..positions.len() {
        assert!(c[i].is_finite() && k[i].is_finite(), "vertex {i}");
        assert!((-1.0..=1.0).contains(&c[i]));
        assert!((-1.0..=1.0).contains(&k[i]));
    }
    // The zero-normal vertex and the NaN vertex must report zero.
    assert_eq!(c[1], 0.0);
    assert_eq!(k[1], 0.0);
    assert_eq!(c[4], 0.0);
    assert_eq!(k[4], 0.0);
}

fn preview_settings(preview: bool, cavity: f32, curvature: f32) -> RenderSettings {
    RenderSettings {
        width: 160,
        height: 160,
        supersample: 1,
        show_floor: false,
        material: Material::Clay,
        preview,
        cavity,
        curvature,
        ..RenderSettings::default()
    }
}

fn diff_pixels(a: &[u8], b: &[u8]) -> usize {
    assert_eq!(a.len(), b.len());
    a.as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0.iter())
        .filter(|(x, y)| x != y)
        .count()
}

#[test]
fn preview_render_reacts_to_cavity_and_curvature() {
    let mut renderer = match Renderer::new() {
        Ok(r) => r,
        Err(err) => {
            eprintln!("skipped: no graphics adapter ({err})");
            return;
        }
    };
    eprintln!("adapter: {}", renderer.adapter_description());
    let mesh = sphere_with_dent(Some((camera_direction(), 0.32, 0.42)));
    let scene = || SceneMesh {
        key: 1,
        positions: &mesh.positions,
        normals: &mesh.normals,
        colors: None,
        materials: None,
        indices: &mesh.indices,
        lines: None,
    };
    let plain = renderer
        .render_rgba(Some(scene()), &preview_settings(false, 0.8, 0.8))
        .expect("plain render");
    let plain_again = renderer
        .render_rgba(Some(scene()), &preview_settings(false, 0.8, 0.8))
        .expect("plain render again");
    assert_eq!(plain, plain_again, "default render must be deterministic");

    let studio = renderer
        .render_rgba(Some(scene()), &preview_settings(true, 0.0, 0.0))
        .expect("preview render");
    assert!(
        diff_pixels(&plain, &studio) > 200,
        "preview shading must differ from the plain shader"
    );

    let with_cavity = renderer
        .render_rgba(Some(scene()), &preview_settings(true, 0.85, 0.0))
        .expect("preview cavity render");
    let with_curvature = renderer
        .render_rgba(Some(scene()), &preview_settings(true, 0.0, 0.85))
        .expect("preview curvature render");
    let with_both = renderer
        .render_rgba(Some(scene()), &preview_settings(true, 0.85, 0.85))
        .expect("preview full render");
    let cav_px = diff_pixels(&studio, &with_cavity);
    let curv_px = diff_pixels(&studio, &with_curvature);
    let both_px = diff_pixels(&studio, &with_both);
    eprintln!("preview pixels changed: cavity {cav_px}, curvature {curv_px}, both {both_px}");
    assert!(cav_px > 50, "cavity changed only {cav_px} pixels");
    assert!(curv_px > 20, "curvature changed only {curv_px} pixels");
    assert!(both_px > cav_px.max(curv_px));
    assert!(diff_pixels(&with_cavity, &with_both) >= curv_px);
    // The two sliders are independent controls.
    assert!(diff_pixels(&with_cavity, &with_curvature) > 50);

    // Material base colours still apply in preview mode.
    let mut stone = preview_settings(true, 0.85, 0.85);
    stone.material = Material::Stone;
    let stone_rgba = renderer
        .render_rgba(Some(scene()), &stone)
        .expect("preview stone render");
    assert!(diff_pixels(&with_both, &stone_rgba) > 1000);
    // The default path with a different material is unchanged too.
    let mut terra = preview_settings(false, 0.8, 0.8);
    terra.material = Material::Terracotta;
    let terra_rgba = renderer
        .render_rgba(Some(scene()), &terra)
        .expect("plain terracotta render");
    assert!(diff_pixels(&plain, &terra_rgba) > 1000);
}
