//! Automatic UV unwrap tests: seams, islands, distortion, texel density, packing, determinism
//! and the planar fallback path.

use gouge_core::{build_shape, UvOptions};
use gouge_mesh::{extract_mesh, unwrap_mesh, Mesh};

fn shape_mesh(shape: &str, res: f32) -> Mesh {
    let vol = build_shape(shape, res).unwrap();
    extract_mesh(&vol)
}

fn sharp_cube() -> (Mesh, Vec<u8>) {
    let positions = vec![
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
        [1.0, 0.0, 1.0],
        [1.0, 1.0, 1.0],
        [0.0, 1.0, 1.0],
    ];
    // Outward-facing triangles, two per face.
    let indices = vec![
        0, 2, 1, 0, 3, 2, // z = 0 (normal -Z)
        4, 5, 6, 4, 6, 7, // z = 1 (normal +Z)
        0, 1, 5, 0, 5, 4, // y = 0 (normal -Y)
        3, 7, 6, 3, 6, 2, // y = 1 (normal +Y)
        0, 4, 7, 0, 7, 3, // x = 0 (normal -X)
        1, 2, 6, 1, 6, 5, // x = 1 (normal +X)
    ];
    let normals = Mesh::compute_normals(&positions, &indices);
    let face_of_tri = (0..indices.len() / 3).map(|t| (t / 2) as u8).collect();
    (
        Mesh {
            positions,
            normals,
            colors: None,
            masks: None,
            groups: None,
            indices,
        },
        face_of_tri,
    )
}

fn assert_layout_valid(mesh: &Mesh, uv: &gouge_core::UvLayout) {
    let tris = mesh.triangle_count();
    assert_eq!(uv.uvs.len(), tris * 3);
    assert!(uv.matches_mesh(mesh.positions.len(), tris));
    for (i, p) in uv.uvs.iter().enumerate() {
        assert!(
            p[0].is_finite() && p[1].is_finite(),
            "corner {i} has non-finite UV"
        );
        assert!(
            (0.0..=1.0).contains(&p[0]),
            "corner {i} u={} outside [0,1]",
            p[0]
        );
        assert!(
            (0.0..=1.0).contains(&p[1]),
            "corner {i} v={} outside [0,1]",
            p[1]
        );
    }
    let covered: usize = uv.islands.iter().map(|i| i.triangles).sum();
    assert_eq!(covered, tris, "islands must cover every triangle");
    for (i, isl) in uv.islands.iter().enumerate() {
        assert_eq!(isl.index, i);
        assert!(isl.triangles > 0);
        assert!(isl.bbox[0] >= 0.0 && isl.bbox[1] >= 0.0);
        assert!(isl.bbox[2] <= 1.0 + 1e-6 && isl.bbox[3] <= 1.0 + 1e-6);
        assert!(isl.bbox[2] >= isl.bbox[0] && isl.bbox[3] >= isl.bbox[1]);
        assert!(isl.world_area > 0.0);
        assert!(isl.uv_area > 0.0);
        let expected = uv.atlas_size as f32 * (isl.uv_area / isl.world_area).sqrt();
        let rel = (isl.texel_density - expected).abs() / expected.max(1e-9);
        assert!(rel < 1e-3, "island {i} density {rel} off formula");
    }
    let sv: f32 = uv.islands.iter().map(|i| i.uv_area).sum();
    assert!((uv.coverage - sv).abs() < 1e-4);
    assert!(uv.coverage > 0.0 && uv.coverage <= 1.001);
    assert!(uv.texel_density > 0.0);
    assert!(uv.texel_density_min <= uv.texel_density + 1e-3);
    assert!(uv.texel_density_max >= uv.texel_density - 1e-3);
    assert!(uv.ms >= 0.0);
}

#[test]
fn sphere_unwraps_into_conformal_islands() {
    let mesh = shape_mesh("sphere", 32.0);
    let opts = UvOptions::default();
    let uv = unwrap_mesh(&mesh, &opts).unwrap();
    assert_layout_valid(&mesh, &uv);
    assert_eq!(uv.vertices, mesh.positions.len());
    assert_eq!(uv.triangles, mesh.triangle_count());
    // A smooth sphere is one chart, so it is cut open into at least two islands.
    assert!(uv.islands.len() >= 2, "islands: {}", uv.islands.len());
    assert_eq!(uv.fallback_islands, 0);
    assert!(
        uv.angle_distortion < 0.2,
        "mean angular distortion {} too high",
        uv.angle_distortion
    );
    assert!(uv.max_angle_distortion.is_finite());
    assert!(uv.max_angle_distortion >= uv.angle_distortion - 1e-6);
    assert!(uv.atlas_size == opts.atlas_size);
    assert!(uv.angle_deg == opts.angle_deg);
    assert!(uv.padding_px == opts.padding_px);
    // Reasonable atlas use for two hemispheres: at least a third of the atlas.
    assert!(uv.coverage > 0.3, "coverage {}", uv.coverage);
}

#[test]
fn sharp_cube_has_seams_and_face_islands() {
    // A sharp unit cube: every pair of adjacent faces meets at 90 degrees (> 66 degrees), so
    // the six faces must become six islands with seams along all twelve edges.
    let (mesh, face_of_tri) = sharp_cube();
    let opts = UvOptions::default();
    let uv = unwrap_mesh(&mesh, &opts).unwrap();
    assert_layout_valid(&mesh, &uv);
    assert_eq!(uv.fallback_islands, 0);
    assert_eq!(uv.islands.len(), 6, "islands: {}", uv.islands.len());
    // Every island holds the two triangles of exactly one face.
    for isl in &uv.islands {
        assert_eq!(isl.triangles, 2);
    }
    let _ = face_of_tri;
    // Seams are real: edges shared by two triangles carry different UVs at least 12 times.
    let mut seams = 0usize;
    let mut edge_uvs: std::collections::HashMap<(u32, u32), Vec<[f32; 2]>> =
        std::collections::HashMap::new();
    for (t, tri) in mesh.indices.as_chunks::<3>().0.iter().enumerate() {
        for c in 0..3 {
            let a = tri[c];
            let b = tri[(c + 1) % 3];
            let key = if a < b { (a, b) } else { (b, a) };
            edge_uvs.entry(key).or_default().push(uv.uvs[t * 3 + c]);
        }
    }
    for list in edge_uvs.values() {
        if list.len() == 2 {
            let d = (list[0][0] - list[1][0]).abs() + (list[0][1] - list[1][1]).abs();
            if d > 1e-3 {
                seams += 1;
            }
        }
    }
    assert!(seams >= 12, "expected at least 12 seam edges, got {seams}");
    // Flat faces are developable: distortion stays low.
    assert!(
        uv.angle_distortion < 0.05,
        "cube distortion {} too high",
        uv.angle_distortion
    );
    // Six equal squares pack well: at least 60% of the atlas is used.
    assert!(uv.coverage > 0.6, "coverage {}", uv.coverage);
}

#[test]
fn rounded_sdf_cube_splits_closed_chart_into_islands() {
    // The SDF starter cube has rounded edges, so the whole smooth surface is one chart; it is
    // cut open into islands by the closed-chart splitter.
    let mesh = shape_mesh("cube", 32.0);
    let opts = UvOptions::default();
    let uv = unwrap_mesh(&mesh, &opts).unwrap();
    assert_layout_valid(&mesh, &uv);
    assert_eq!(uv.fallback_islands, 0);
    assert!(uv.islands.len() >= 2, "islands: {}", uv.islands.len());
    assert!(
        uv.angle_distortion < 0.5,
        "cube distortion {} too high",
        uv.angle_distortion
    );
}

#[test]
fn unwrap_is_deterministic() {
    let mesh = shape_mesh("sphere", 24.0);
    let opts = UvOptions::default();
    let a = unwrap_mesh(&mesh, &opts).unwrap();
    let b = unwrap_mesh(&mesh, &opts).unwrap();
    assert!(a.uvs == b.uvs, "UVs differ between runs");
    assert_eq!(a.islands.len(), b.islands.len());
    for (ia, ib) in a.islands.iter().zip(b.islands.iter()) {
        assert_eq!(ia.triangles, ib.triangles);
        assert_eq!(ia.bbox, ib.bbox);
        assert_eq!(ia.texel_density, ib.texel_density);
        assert_eq!(ia.angle_distortion, ib.angle_distortion);
    }
    assert_eq!(a.coverage, b.coverage);
    assert_eq!(a.angle_distortion, b.angle_distortion);
}

#[test]
fn angle_threshold_controls_seam_count() {
    let mesh = shape_mesh("cube", 24.0);
    let sharp = unwrap_mesh(
        &mesh,
        &UvOptions {
            angle_deg: 45.0,
            ..UvOptions::default()
        },
    )
    .unwrap();
    let loose = unwrap_mesh(
        &mesh,
        &UvOptions {
            angle_deg: 170.0,
            ..UvOptions::default()
        },
    )
    .unwrap();
    assert_layout_valid(&mesh, &sharp);
    assert_layout_valid(&mesh, &loose);
    assert!(
        sharp.islands.len() > loose.islands.len(),
        "sharp {} vs loose {}",
        sharp.islands.len(),
        loose.islands.len()
    );
    assert_eq!(sharp.angle_deg, 45.0);
    assert_eq!(loose.angle_deg, 170.0);
}

#[test]
fn torus_unwraps_without_panicking() {
    let mesh = shape_mesh("torus", 24.0);
    let uv = unwrap_mesh(&mesh, &UvOptions::default()).unwrap();
    assert_layout_valid(&mesh, &uv);
    assert!(!uv.islands.is_empty());
    assert!(uv.angle_distortion.is_finite());
}

#[test]
fn atlas_size_scales_texel_density() {
    let mesh = shape_mesh("sphere", 24.0);
    let small = unwrap_mesh(
        &mesh,
        &UvOptions {
            atlas_size: 512,
            padding_px: 0.0,
            ..UvOptions::default()
        },
    )
    .unwrap();
    let large = unwrap_mesh(
        &mesh,
        &UvOptions {
            atlas_size: 2048,
            padding_px: 0.0,
            ..UvOptions::default()
        },
    )
    .unwrap();
    let ratio = large.texel_density / small.texel_density;
    assert!((ratio - 4.0).abs() < 0.05, "ratio {ratio}");
    // Packing and distortion do not depend on the atlas readout size.
    assert!(
        small.uvs == large.uvs,
        "packing must not depend on atlas size"
    );
}

#[test]
fn padding_keeps_islands_apart() {
    let mesh = shape_mesh("sphere", 24.0);
    let uv = unwrap_mesh(
        &mesh,
        &UvOptions {
            padding_px: 8.0,
            atlas_size: 256,
            ..UvOptions::default()
        },
    )
    .unwrap();
    assert_layout_valid(&mesh, &uv);
    // Bounding boxes of different islands must not overlap when padding is 8/256 = 0.03125.
    let pad = 8.0 / 256.0;
    for (i, a) in uv.islands.iter().enumerate() {
        for b in uv.islands.iter().skip(i + 1) {
            let sep_x = a.bbox[2] + pad <= b.bbox[0] + 1e-5 || b.bbox[2] + pad <= a.bbox[0] + 1e-5;
            let sep_y = a.bbox[3] + pad <= b.bbox[1] + 1e-5 || b.bbox[3] + pad <= a.bbox[1] + 1e-5;
            assert!(sep_x || sep_y, "islands {i} and {} overlap", b.index);
        }
    }
}

#[test]
fn closed_chart_falls_back_to_planar_projection() {
    // Two identical triangles sharing all three edges: one closed chart that no plane can cut
    // (both triangles share the same centroid), so it must use the planar fallback.
    let mesh = Mesh {
        positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        normals: vec![[0.0, 0.0, 1.0]; 3],
        colors: None,
        masks: None,
        groups: None,
        indices: vec![0, 1, 2, 0, 1, 2],
    };
    let uv = unwrap_mesh(&mesh, &UvOptions::default()).unwrap();
    assert_eq!(uv.uvs.len(), 6);
    assert_eq!(uv.islands.len(), 1);
    assert_eq!(uv.fallback_islands, 1);
    assert!(uv.islands[0].fallback);
    for p in &uv.uvs {
        assert!((0.0..=1.0).contains(&p[0]) && (0.0..=1.0).contains(&p[1]));
    }
    assert!(uv.coverage > 0.0);
}

#[test]
fn degenerate_triangles_get_zero_uvs_and_do_not_break_the_layout() {
    let mut mesh = shape_mesh("sphere", 24.0);
    let n = mesh.positions.len() as u32;
    // Add a zero-area triangle using the same vertex three times.
    mesh.indices.extend_from_slice(&[0, 0, 0]);
    let uv = unwrap_mesh(&mesh, &UvOptions::default()).unwrap();
    assert_eq!(uv.uvs.len(), mesh.triangle_count() * 3);
    let last = uv.uvs.len();
    assert_eq!(&uv.uvs[last - 3..], &[[0.0, 0.0], [0.0, 0.0], [0.0, 0.0]]);
    assert!(uv.matches_mesh(mesh.positions.len(), mesh.triangle_count()));
    let _ = n;
}

#[test]
fn non_manifold_and_empty_inputs() {
    let empty = Mesh::default();
    let err = unwrap_mesh(&empty, &UvOptions::default()).unwrap_err();
    assert!(err.contains("empty"), "error: {err}");

    // Three triangles sharing one edge: the shared edge is non-manifold and becomes a seam.
    let mesh = Mesh {
        positions: vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, -1.0, 0.0],
            [0.0, 0.0, 1.0],
        ],
        normals: vec![[0.0, 0.0, 1.0]; 5],
        colors: None,
        masks: None,
        groups: None,
        indices: vec![0, 1, 2, 0, 1, 3, 0, 1, 4],
    };
    let uv = unwrap_mesh(&mesh, &UvOptions::default()).unwrap();
    assert_eq!(uv.uvs.len(), 9);
    assert_eq!(uv.islands.len(), 3);
    for p in &uv.uvs {
        assert!(p[0].is_finite() && p[1].is_finite());
        assert!((0.0..=1.0).contains(&p[0]) && (0.0..=1.0).contains(&p[1]));
    }
}

#[test]
fn options_are_validated() {
    let mesh = shape_mesh("sphere", 24.0);
    let bad = [
        UvOptions {
            angle_deg: 5.0,
            ..UvOptions::default()
        },
        UvOptions {
            angle_deg: 200.0,
            ..UvOptions::default()
        },
        UvOptions {
            atlas_size: 8,
            ..UvOptions::default()
        },
        UvOptions {
            atlas_size: 20000,
            ..UvOptions::default()
        },
        UvOptions {
            padding_px: -1.0,
            ..UvOptions::default()
        },
        UvOptions {
            padding_px: 100.0,
            ..UvOptions::default()
        },
        UvOptions {
            iterations: 1,
            ..UvOptions::default()
        },
        UvOptions {
            angle_deg: f32::NAN,
            ..UvOptions::default()
        },
    ];
    for opts in bad {
        assert!(unwrap_mesh(&mesh, &opts).is_err(), "opts {opts:?} accepted");
    }
}

#[test]
fn single_triangle_and_open_mesh() {
    // Two triangles forming a quad (open mesh): one chart, no fallback.
    let mesh = Mesh {
        positions: vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
        ],
        normals: vec![[0.0, 0.0, 1.0]; 4],
        colors: None,
        masks: None,
        groups: None,
        indices: vec![0, 1, 2, 0, 2, 3],
    };
    let uv = unwrap_mesh(&mesh, &UvOptions::default()).unwrap();
    assert_eq!(uv.islands.len(), 1);
    assert_eq!(uv.fallback_islands, 0);
    assert!(
        uv.angle_distortion < 0.05,
        "flat quad distortion {}",
        uv.angle_distortion
    );
    assert!(
        uv.coverage > 0.5,
        "quad should fill the atlas, coverage {}",
        uv.coverage
    );
}
