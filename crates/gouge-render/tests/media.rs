//! v1.8.0 render tests: camera-orbit turntable frames.

use gouge_render::{render_orbit_frames, Camera, RenderSettings, Renderer};
use std::f32::consts::PI;

fn sphere(radius: f32) -> gouge_mesh::Mesh {
    let segments = 24usize;
    let rings = 16usize;
    let mut positions = Vec::new();
    for r in 0..=rings {
        let theta = PI * r as f32 / rings as f32;
        for s in 0..segments {
            let phi = 2.0 * PI * s as f32 / segments as f32;
            // A bulge on the +X side so the two sides of the orbit are not symmetric.
            let dx = theta.sin() * phi.cos();
            let rad = radius * (1.0 + 0.55 * dx.max(0.0).powi(3));
            positions.push([
                1.15 * rad * dx,
                rad * theta.cos(),
                rad * theta.sin() * phi.sin(),
            ]);
        }
    }
    let mut indices = Vec::new();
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
    let normals = gouge_mesh::Mesh::compute_normals(&positions, &indices);
    gouge_mesh::Mesh {
        positions,
        normals,
        indices,
        ..Default::default()
    }
}

fn settings(width: u32) -> RenderSettings {
    RenderSettings {
        width,
        height: width,
        supersample: 1,
        ..Default::default()
    }
}

fn diff(a: &[u8], b: &[u8]) -> usize {
    a.as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0.iter())
        .filter(|(x, y)| x != y)
        .count()
}

#[test]
fn orbit_validation() {
    let mut renderer = match Renderer::new() {
        Ok(r) => r,
        Err(err) => {
            eprintln!("skipped: no graphics adapter ({err})");
            return;
        }
    };
    let mesh = sphere(0.5);
    let s = settings(32);
    assert!(render_orbit_frames(
        &mut renderer,
        &mesh,
        None,
        None,
        &s,
        0,
        0.0,
        360.0,
        10.0,
        3.0
    )
    .is_err());
    assert!(render_orbit_frames(
        &mut renderer,
        &mesh,
        None,
        None,
        &s,
        6,
        f32::NAN,
        360.0,
        10.0,
        3.0
    )
    .is_err());
    assert!(render_orbit_frames(
        &mut renderer,
        &mesh,
        None,
        None,
        &s,
        6,
        0.0,
        360.0,
        120.0,
        3.0
    )
    .is_err());
    assert!(render_orbit_frames(
        &mut renderer,
        &mesh,
        None,
        None,
        &s,
        6,
        0.0,
        360.0,
        10.0,
        0.0
    )
    .is_err());
}

#[test]
fn orbit_frames_move_the_camera_and_match_a_direct_camera() {
    let mut renderer = match Renderer::new() {
        Ok(r) => r,
        Err(err) => {
            eprintln!("skipped: no graphics adapter ({err})");
            return;
        }
    };
    eprintln!("adapter: {}", renderer.adapter_description());
    let mesh = sphere(0.5);
    let s = settings(96);
    let frames = render_orbit_frames(
        &mut renderer,
        &mesh,
        None,
        None,
        &s,
        4,
        20.0,
        200.0,
        15.0,
        3.0,
    )
    .expect("orbit frames");
    assert_eq!(frames.len(), 4);
    for (i, f) in frames.iter().enumerate() {
        assert_eq!(f.len(), 96 * 96 * 4, "frame {i} size");
        assert!(f
            .as_chunks::<4>()
            .0
            .iter()
            .any(|px| px[0] != f[0] || px[1] != f[1] || px[2] != f[2]));
    }
    for i in 0..4 {
        for j in (i + 1)..4 {
            assert!(
                diff(&frames[i], &frames[j]) > 50,
                "frames {i} and {j} differ"
            );
        }
    }
    // Frame 0 is the camera at start_deg, elevation, radius around the mesh centre.
    let mut direct = settings(96);
    direct.camera = Camera {
        yaw: 20.0f32.to_radians(),
        pitch: 15.0f32.to_radians(),
        distance: 3.0,
        ..Camera::default()
    };
    let pivot = mesh
        .bounds()
        .map(|(lo, hi)| glam::Vec3::from_array(lo) * 0.5 + glam::Vec3::from_array(hi) * 0.5)
        .unwrap_or_default();
    direct.camera.target = pivot;
    let scene = gouge_render::SceneMesh {
        key: 1,
        positions: &mesh.positions,
        normals: &mesh.normals,
        colors: None,
        materials: None,
        indices: &mesh.indices,
        lines: None,
    };
    let manual = renderer
        .render_rgba(Some(scene), &direct)
        .expect("direct render");
    assert_eq!(
        frames[0], manual,
        "frame 0 is a direct camera render at the start angle"
    );
    // A single-frame orbit yields one frame at the start angle.
    let one = render_orbit_frames(
        &mut renderer,
        &mesh,
        None,
        None,
        &s,
        1,
        20.0,
        200.0,
        15.0,
        3.0,
    )
    .unwrap();
    assert_eq!(one.len(), 1);
    assert_eq!(one[0], frames[0]);
}
