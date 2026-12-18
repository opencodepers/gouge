//! Mesh extraction, export and voxelize tests.

use gouge_core::{build_shape, voxelize_mesh, Volume};
use gouge_mesh::{extract_mesh, load_obj, parse_obj, write_obj, write_ply, write_stl, Mesh};
use std::path::PathBuf;

fn sphere_volume(res: f32) -> Volume {
    build_shape("sphere", res).unwrap()
}

fn near(a: f32, b: f32, tol: f32) -> bool {
    (a - b).abs() <= tol
}

fn tmp_path(name: &str) -> PathBuf {
    let mut p = std::env::temp_dir();
    p.push(format!("gouge-mesh-test-{}-{name}", std::process::id()));
    p
}

#[test]
fn sphere_extraction_matches_the_analytic_sphere() {
    let vol = sphere_volume(48.0);
    let mesh = extract_mesh(&vol);
    assert!(mesh.positions.len() > 1000);
    assert!(mesh.triangle_count() > 2000);
    assert_eq!(mesh.normals.len(), mesh.positions.len());
    assert_eq!(mesh.indices.len() % 3, 0);
    let (lo, hi) = mesh.bounds().unwrap();
    for a in 0..3 {
        assert!(near(lo[a], -0.5, 0.02), "min bound {:?}", lo);
        assert!(near(hi[a], 0.5, 0.02), "max bound {:?}", hi);
    }
    // Every vertex sits on the sphere.
    for p in &mesh.positions {
        let r = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
        assert!(near(r, 0.5, 0.02), "vertex radius {r}");
    }
    // Normals are unit length and roughly radial.
    for (p, n) in mesh.positions.iter().zip(mesh.normals.iter()) {
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        assert!(near(len, 1.0, 1e-3), "normal length {len}");
        let r = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
        let dot = (p[0] * n[0] + p[1] * n[1] + p[2] * n[2]) / r;
        assert!(dot > 0.9, "normal not radial: dot={dot}");
    }
    // Outward winding gives the analytic sphere volume.
    let expected = 4.0 / 3.0 * std::f64::consts::PI * 0.125;
    let got = mesh.signed_volume();
    assert!(
        (got - expected).abs() / expected < 0.03,
        "volume {got} vs expected {expected}"
    );
    // Indices in range.
    assert!(mesh
        .indices
        .iter()
        .all(|&i| (i as usize) < mesh.positions.len()));
}

#[test]
fn extraction_is_deterministic_and_scales_with_resolution() {
    let a = extract_mesh(&sphere_volume(24.0));
    let b = extract_mesh(&sphere_volume(24.0));
    assert_eq!(a.positions, b.positions);
    assert_eq!(a.indices, b.indices);
    let c = extract_mesh(&sphere_volume(48.0));
    let ratio = c.triangle_count() as f64 / a.triangle_count() as f64;
    assert!(
        (ratio - 4.0).abs() < 0.6,
        "triangle count should grow ~4x: {ratio}"
    );
}

#[test]
fn cube_extraction_has_flat_faces() {
    let vol = build_shape("cube", 32.0).unwrap();
    let mesh = extract_mesh(&vol);
    let (lo, hi) = mesh.bounds().unwrap();
    for a in 0..3 {
        assert!(near(lo[a], -0.44, 0.03), "lo {lo:?}");
        assert!(near(hi[a], 0.44, 0.03), "hi {hi:?}");
    }
    assert!(mesh.signed_volume() > 0.0);
}

#[test]
fn obj_export_and_import_round_trip() {
    let mesh = extract_mesh(&sphere_volume(24.0));
    let path = tmp_path("sphere.obj");
    write_obj(&path, &mesh, true).unwrap();
    let loaded = load_obj(&path).unwrap();
    assert_eq!(loaded.positions.len(), mesh.positions.len());
    assert_eq!(loaded.indices.len(), mesh.indices.len());
    assert_eq!(loaded.triangle_count(), mesh.triangle_count());
    for (a, b) in loaded.positions.iter().zip(mesh.positions.iter()) {
        assert!(near(a[0], b[0], 1e-4) && near(a[1], b[1], 1e-4) && near(a[2], b[2], 1e-4));
    }
    // Export without normals still imports.
    write_obj(&path, &mesh, false).unwrap();
    let plain = load_obj(&path).unwrap();
    assert_eq!(plain.triangle_count(), mesh.triangle_count());
    assert_eq!(plain.normals.len(), plain.positions.len());
    let _ = std::fs::remove_file(&path);
}

#[test]
fn obj_parser_handles_quads_and_negative_indices() {
    let text = "\
# quad
v 0 0 0
v 1 0 0
v 1 1 0
v 0 1 0
vt 0 0
f -4 -3 -2 -1
";
    let mesh = parse_obj(text).unwrap();
    assert_eq!(mesh.positions.len(), 4);
    assert_eq!(mesh.triangle_count(), 2);
    assert!(parse_obj("v 0 0 0\nf 1 2 3\n").is_err());
    assert!(parse_obj("nothing here").is_err());
}

#[test]
fn ply_and_stl_files_have_expected_layout() {
    let mut mesh = extract_mesh(&sphere_volume(20.0));
    mesh.colors = Some(vec![[0.5, 0.25, 0.75]; mesh.positions.len()]);
    let ply = tmp_path("sphere.ply");
    write_ply(&ply, &mesh).unwrap();
    let data = std::fs::read(&ply).unwrap();
    let text_head = String::from_utf8_lossy(&data[..400]).to_string();
    assert!(text_head.starts_with("ply\nformat binary_little_endian 1.0\n"));
    assert!(text_head.contains(&format!("element vertex {}", mesh.positions.len())));
    assert!(text_head.contains(&format!("element face {}", mesh.triangle_count())));
    assert!(text_head.contains("property uchar red"));
    let header_end = data.windows(11).position(|w| w == b"end_header\n").unwrap() + 11;
    let vertex_bytes = mesh.positions.len() * (6 * 4 + 3);
    let face_bytes = mesh.triangle_count() * 13;
    assert_eq!(data.len() - header_end, vertex_bytes + face_bytes);
    let _ = std::fs::remove_file(&ply);

    let stl = tmp_path("sphere.stl");
    write_stl(&stl, &mesh).unwrap();
    let stl_data = std::fs::read(&stl).unwrap();
    assert_eq!(stl_data.len(), 84 + mesh.triangle_count() * 50);
    let count = u32::from_le_bytes([stl_data[80], stl_data[81], stl_data[82], stl_data[83]]);
    assert_eq!(count as usize, mesh.triangle_count());
    let _ = std::fs::remove_file(&stl);
}

#[test]
fn voxelize_imported_mesh_and_extract_again() {
    let mesh: Mesh = extract_mesh(&sphere_volume(24.0));
    let vol = voxelize_mesh(&mesh.positions, &mesh.indices, 32.0).unwrap();
    assert!(vol.block_count() > 50);
    assert!(
        vol.sample_world(glam::Vec3::ZERO) < -0.05,
        "centre must be inside"
    );
    assert!(
        vol.sample_world(glam::Vec3::new(0.6, 0.0, 0.0)) > 0.05,
        "outside must be outside"
    );
    let mesh2 = extract_mesh(&vol);
    let expected = 4.0 / 3.0 * std::f64::consts::PI * 0.125;
    let got = mesh2.signed_volume();
    assert!(
        (got - expected).abs() / expected < 0.08,
        "volume {got} vs {expected}"
    );
}
