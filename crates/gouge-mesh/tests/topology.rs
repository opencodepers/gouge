//! v0.4.0 mesh tests: retopology, weighted decimation, split by polygroup and merged extraction.

use glam::Vec3;
use gouge_core::{build_shape, SculptDoc};
use gouge_mesh::{
    decimate_mesh_weighted, extract_doc_mesh, extract_mesh, merge_meshes, retopo_volume,
    split_by_polygroup, RetopoOptions,
};

#[test]
fn retopo_sphere_is_quad_dominant_close_deterministic_and_closed() {
    let vol = build_shape("sphere", 48.0).unwrap();
    let opts = RetopoOptions {
        target_quads: 800,
        guides: Vec::new(),
        curvature: 0.5,
        loops: true,
    };
    let a = retopo_volume(&vol, &opts).unwrap();
    let b = retopo_volume(&vol, &opts).unwrap();
    let st = &a.stats;
    assert_eq!(st.quads, b.stats.quads);
    assert_eq!(st.triangles, b.stats.triangles);
    assert_eq!(st.faces, b.stats.faces);
    assert_eq!(st.vertices, b.stats.vertices);
    assert_eq!(
        a.mesh.positions, b.mesh.positions,
        "retopology is deterministic"
    );
    assert_eq!(a.mesh.indices, b.mesh.indices);
    assert!(st.quads > 0 && st.triangles > 0, "quad-dominant mix");
    assert!(st.quad_percent >= 70.0, "quad percent {}", st.quad_percent);
    assert!(
        st.quads >= (st.target_quads as f64 * 0.65) as usize
            && st.quads <= (st.target_quads as f64 * 1.1) as usize,
        "quads {} vs target {}",
        st.quads,
        st.target_quads
    );
    assert!(
        st.mean_surface_distance < 0.01 && st.max_surface_distance < 0.02,
        "surface distance mean {} max {}",
        st.mean_surface_distance,
        st.max_surface_distance
    );
    assert_eq!(st.boundary_edges, 0, "a closed voxel surface stays closed");
    assert_eq!(st.faces, st.quads + st.triangles);
    assert_eq!(a.mesh.triangle_count(), st.quads * 2 + st.triangles);
    // Euler check: V - E + F = 2 for a closed genus-0 quad/tri mesh.
    let quads = st.quads;
    let tris = st.triangles;
    let edges = quads * 2 + tris * 3 / 2;
    assert_eq!(st.vertices as i64 - edges as i64 + st.faces as i64, 2);
}

#[test]
fn retopo_guides_steer_density_and_options_validate() {
    let vol = build_shape("sphere", 40.0).unwrap();
    let radius = vol
        .raycast(Vec3::new(5.0, 0.0, 0.0), Vec3::new(-1.0, 0.0, 0.0), 50.0)
        .unwrap()
        .1
        .x;
    let plain = retopo_volume(
        &vol,
        &RetopoOptions {
            target_quads: 600,
            guides: Vec::new(),
            curvature: 0.5,
            loops: true,
        },
    )
    .unwrap();
    // A guide along the +Z equator at the surface radius keeps more vertices near it.
    let guide: Vec<[f32; 3]> = (0..9)
        .map(|i| {
            let t = -0.5 + i as f32 * 0.125;
            [t, 0.0, (radius * radius - t * t).max(0.0).sqrt()]
        })
        .collect();
    let guides = vec![guide.clone()];
    let guided = retopo_volume(
        &vol,
        &RetopoOptions {
            target_quads: 600,
            guides,
            curvature: 0.5,
            loops: true,
        },
    )
    .unwrap();
    assert_eq!(guided.stats.guides, 1);
    assert_ne!(
        guided.mesh.positions, plain.mesh.positions,
        "guides change the result"
    );
    assert!(guided.stats.quad_percent >= 70.0);
    assert!(guided.stats.mean_surface_distance < 0.01);
    // Deterministic with guides too.
    let again = retopo_volume(
        &vol,
        &RetopoOptions {
            target_quads: 600,
            guides: vec![guide],
            curvature: 0.5,
            loops: true,
        },
    )
    .unwrap();
    assert_eq!(guided.mesh.positions, again.mesh.positions);
    assert!(retopo_volume(
        &vol,
        &RetopoOptions {
            target_quads: 10,
            ..Default::default()
        }
    )
    .is_err());
}

#[test]
fn weighted_decimation_keeps_more_vertices_in_high_weight_area() {
    let vol = build_shape("sphere", 40.0).unwrap();
    let mesh = extract_mesh(&vol);
    // Weight divides the collapse cost: low weight keeps vertices longer.
    let weights: Vec<f32> = mesh
        .positions
        .iter()
        .map(|p| if p[0] > 0.0 { 1.0 } else { 0.05 })
        .collect();
    let (out, stats) = decimate_mesh_weighted(&mesh, 0.25, &weights);
    assert!(stats.after_triangles < stats.before_triangles);
    let right = out.positions.iter().filter(|p| p[0] > 0.0).count();
    let left = out.positions.iter().filter(|p| p[0] <= 0.0).count();
    assert!(
        left > right,
        "low-weight side (cost divided by weight) keeps more vertices ({left} vs {right})"
    );
}

#[test]
fn split_by_polygroup_creates_a_second_subtool_and_extracts_merged() {
    let mut doc = SculptDoc::new("split", build_shape("sphere", 28.0).unwrap());
    let hit = doc
        .volume
        .raycast(Vec3::new(5.0, 0.0, 0.0), Vec3::new(-1.0, 0.0, 0.0), 50.0)
        .unwrap()
        .1;
    doc.paint_group(
        &[
            hit,
            hit + Vec3::new(0.0, 0.12, 0.0),
            hit + Vec3::new(0.0, -0.12, 0.0),
        ],
        0.22,
        3,
    )
    .unwrap();
    assert!(split_by_polygroup(&mut doc, 0).is_err());
    let res = split_by_polygroup(&mut doc, 3).unwrap();
    assert_eq!(res.group, 3);
    assert!(res.new_triangles > 0 && res.remaining_triangles > 0);
    assert_eq!(doc.subtools_info().count, 2);
    assert!(res.new_subtool.contains("group 3"));
    // Both parts extract real meshes; the merged mesh holds the sum of their triangles.
    let active = extract_mesh(&doc.volume);
    let new_vol = doc.subtool_active_volume(1).unwrap();
    let part = extract_mesh(&new_vol);
    assert!(part.triangle_count() > 20);
    assert!(active.triangle_count() > 20);
    let merged = extract_doc_mesh(&doc, true);
    assert_eq!(
        active.triangle_count() + part.triangle_count(),
        merged.triangle_count()
    );
    // Hidden subtools are left out of the merged extraction.
    doc.set_subtool_visible(1, false).unwrap();
    assert_eq!(
        extract_doc_mesh(&doc, true).triangle_count(),
        active.triangle_count()
    );
    // Undo restores a single subtool with its polygroup.
    doc.undo().unwrap();
    assert_eq!(doc.subtools_info().count, 1);
    assert!(!doc.groups_info().is_empty());
    // Splitting a group that covers nothing is rejected.
    assert!(split_by_polygroup(&mut doc, 9).is_err());
    // Merge helper concatenates meshes.
    let m = merge_meshes(&[extract_mesh(&doc.volume), part.clone()]);
    assert_eq!(
        m.triangle_count(),
        extract_mesh(&doc.volume).triangle_count() + part.triangle_count()
    );
}
