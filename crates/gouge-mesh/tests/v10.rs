//! v1.0.0 mesh tests: fast polygroup split with full data kept, loop-guided retopology stats.

use glam::Vec3;
use gouge_core::{build_shape, SculptDoc};
use gouge_mesh::{
    extract_doc_mesh, extract_mesh, retopo_volume, split_by_polygroup, RetopoOptions,
};

fn hit_of(vol: &gouge_core::Volume, dir: Vec3, from: Vec3) -> Vec3 {
    vol.raycast(from, dir, 50.0).expect("ray hit").1
}

#[test]
fn split_keeps_full_level_stack_masks_colours_and_groups() {
    let mut doc = SculptDoc::new("split", build_shape("sphere", 20.0).unwrap());
    let hit = hit_of(
        &doc.volume,
        Vec3::new(-1.0, 0.0, 0.0),
        Vec3::new(5.0, 0.0, 0.0),
    );
    doc.paint_group(
        &[
            hit,
            hit + Vec3::new(0.0, 0.2, 0.0),
            hit + Vec3::new(0.0, -0.2, 0.0),
            hit + Vec3::new(0.0, 0.0, 0.2),
        ],
        0.28,
        3,
    )
    .unwrap();
    doc.paint_color(&[hit], 0.25, [0.9, 0.1, 0.1], 1.0).unwrap();
    doc.mask_by_group(3, false).unwrap();
    let groups_before = doc.groups_info();
    // Two levels: the group lives on level 0 only; level 1 is kept by the region lookup.
    doc.subdivide().unwrap();
    doc.set_level(0).unwrap();
    let depth = doc.undo_depth();
    let orig_triangles = extract_mesh(&doc.volume).triangle_count();

    let res = split_by_polygroup(&mut doc, 3).unwrap();
    assert_eq!(res.levels, 2);
    assert!(res.masks_kept > 0 && res.groups_kept > 0 && res.colors_kept > 0);
    assert!(res.new_triangles > 20 && res.remaining_triangles > 20);
    // Both parts are extracted from consistent fields: the two cut faces add some area, but the
    // counts must not blow up (block-boundary ghosts that disagree inflated them about 8x once).
    let total = res.new_triangles + res.remaining_triangles;
    assert!(
        total >= orig_triangles && total < orig_triangles * 2 + 2000,
        "split triangle total {total} vs source {orig_triangles}"
    );
    assert!(
        res.new_triangles < orig_triangles / 2,
        "split part is a small piece, not most of the model"
    );
    assert_eq!(doc.undo_depth(), depth + 1, "split is one undo step");

    // Source keeps both levels, its polygroups, mask and colour on level 0.
    assert_eq!(doc.subtools_info().count, 2);
    assert_eq!(doc.levels_info().count, 2);
    assert_eq!(doc.groups_info(), groups_before);
    assert!(doc.volume.stats().mask_blocks > 0);
    assert!(doc.volume.stats().color_blocks > 0);
    doc.set_level(1).unwrap();
    assert!(doc.volume.block_count() > 0);
    assert!(extract_mesh(&doc.volume).triangle_count() > 20);
    doc.set_level(0).unwrap();
    let source_mesh = extract_mesh(&doc.volume);

    // The new subtool also has both levels, its own copy of the attributes and sits on +X.
    doc.switch_subtool(1).unwrap();
    assert_eq!(doc.levels_info().count, 2);
    assert!(!doc.groups_info().is_empty(), "split part keeps polygroups");
    assert!(doc.volume.stats().mask_blocks > 0, "split part keeps mask");
    assert!(
        doc.volume.stats().color_blocks > 0,
        "split part keeps colour"
    );
    let part_mesh = extract_mesh(&doc.volume);
    assert!(part_mesh.triangle_count() > 20);
    let cx =
        part_mesh.positions.iter().map(|p| p[0]).sum::<f32>() / part_mesh.positions.len() as f32;
    assert!(
        cx > 0.2,
        "split part stays on the +X side (centroid x {cx})"
    );
    let sx = source_mesh.positions.iter().map(|p| p[0]).sum::<f32>()
        / source_mesh.positions.len() as f32;
    assert!(sx < cx, "source keeps the rest (centroid x {sx})");
    doc.set_level(1).unwrap();
    assert!(extract_mesh(&doc.volume).triangle_count() > 20);
    doc.set_level(0).unwrap();

    // Merged extraction holds the sum of both parts.
    let merged = extract_doc_mesh(&doc, true);
    assert_eq!(
        merged.triangle_count(),
        source_mesh.triangle_count() + part_mesh.triangle_count()
    );

    // Undo restores one subtool with its full stack and groups.
    doc.undo().unwrap();
    assert_eq!(doc.subtools_info().count, 1);
    assert_eq!(doc.levels_info().count, 2);
    assert_eq!(doc.groups_info(), groups_before);
}

#[test]
fn retopo_reports_edge_loops_baseline_quads_and_before_after_distance() {
    let vol = build_shape("sphere", 40.0).unwrap();
    let looped = retopo_volume(
        &vol,
        &RetopoOptions {
            target_quads: 600,
            guides: Vec::new(),
            curvature: 0.5,
            loops: true,
        },
    )
    .unwrap();
    let plain = retopo_volume(
        &vol,
        &RetopoOptions {
            target_quads: 600,
            guides: Vec::new(),
            curvature: 0.5,
            loops: false,
        },
    )
    .unwrap();
    let st = &looped.stats;
    assert!(st.edge_loops);
    assert!(st.loops > 0, "no loops traced: {st:?}");
    assert!(
        st.mean_loop_length >= 2.0,
        "mean loop length {}",
        st.mean_loop_length
    );
    assert!(
        st.loop_quad_percent > 10.0,
        "loop quad percent {}",
        st.loop_quad_percent
    );
    assert!(st.quad_percent >= 70.0, "quad percent {}", st.quad_percent);
    // The baseline percentage is the plain greedy pairing on the same mesh.
    assert!(
        (st.quad_percent_baseline - plain.stats.quad_percent).abs() < 1e-4,
        "baseline {} vs plain {}",
        st.quad_percent_baseline,
        plain.stats.quad_percent
    );
    assert_eq!(plain.stats.loops, 0);
    assert!(!plain.stats.edge_loops);
    // Before/after distances are reported; the result stays close to the source surface.
    assert!(st.mean_surface_distance_before >= 0.0);
    assert!(st.max_surface_distance_before >= st.mean_surface_distance_before);
    assert!(st.mean_surface_distance < 0.01 && st.max_surface_distance < 0.02);
    // Deterministic with loops on.
    let again = retopo_volume(
        &vol,
        &RetopoOptions {
            target_quads: 600,
            guides: Vec::new(),
            curvature: 0.5,
            loops: true,
        },
    )
    .unwrap();
    assert_eq!(looped.mesh.positions, again.mesh.positions);
    assert_eq!(looped.mesh.indices, again.mesh.indices);

    // A guide along the equator steers the direction field and still reports loops.
    let r = hit_of(&vol, Vec3::new(-1.0, 0.0, 0.0), Vec3::new(5.0, 0.0, 0.0)).x;
    let guide: Vec<[f32; 3]> = (0..13)
        .map(|i| {
            let t = i as f32 * std::f32::consts::TAU / 12.0;
            [r * t.cos(), r * t.sin(), 0.0]
        })
        .collect();
    let guided = retopo_volume(
        &vol,
        &RetopoOptions {
            target_quads: 600,
            guides: vec![guide],
            curvature: 0.5,
            loops: true,
        },
    )
    .unwrap();
    assert_eq!(guided.stats.guides, 1);
    assert!(guided.stats.loops > 0, "guided loops: {:?}", guided.stats);
    assert!(guided.stats.quad_percent >= 70.0);
    assert!(guided.stats.mean_surface_distance < 0.01);
}
