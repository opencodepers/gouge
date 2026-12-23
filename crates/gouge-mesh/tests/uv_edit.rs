//! v1.8.0 mesh tests: hand UV editing — island detection, move / rotate / scale with
//! snapping, pack controls, UDIM tile assignment and per-edge seam picking.

use gouge_core::{build_shape, SculptDoc, UvIsland, UvLayout, UvOptions};
use gouge_mesh::{
    edit_island, ensure_tri_island, extract_mesh, island_triangles, pick_seam_edge,
    pick_seam_edge_in_view, repack_uv, set_island_tile, tri_island_valid, unwrap_mesh, IslandEdit,
    Mesh, UvPackOptions,
};

fn sphere(res: f32) -> (SculptDoc, Mesh) {
    let doc = SculptDoc::new("v18-uv-edit", build_shape("sphere", res).unwrap());
    let mesh = extract_mesh(&doc.volume);
    (doc, mesh)
}

fn island(index: usize, triangles: usize, bbox: [f32; 4], uv_area: f32) -> UvIsland {
    UvIsland {
        index,
        triangles,
        world_area: uv_area * 2.0,
        uv_area,
        bbox,
        angle_distortion: 0.0,
        texel_density: 100.0,
        fallback: false,
        tiles: vec![0],
        tile: 0,
    }
}

/// A unit quad in the XY plane (two triangles) with one island per triangle. Island 0 covers
/// the triangle `(0.2, 0.3) (0.5, 0.3) (0.5, 0.4)` (bbox 0.3 x 0.1), island 1 the rest.
fn quad() -> (Mesh, UvLayout) {
    let mesh = Mesh {
        positions: vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
        ],
        indices: vec![0, 1, 2, 0, 2, 3],
        ..Default::default()
    };
    let uv = UvLayout {
        uvs: vec![
            [0.2, 0.3],
            [0.5, 0.3],
            [0.5, 0.4],
            [0.6, 0.6],
            [0.8, 0.6],
            [0.8, 0.8],
        ],
        islands: vec![
            island(0, 1, [0.2, 0.3, 0.5, 0.4], 0.015),
            island(1, 1, [0.6, 0.6, 0.8, 0.8], 0.02),
        ],
        tri_island: vec![0, 1],
        atlas_size: 1024,
        angle_deg: 66.0,
        padding_px: 2.0,
        vertices: 4,
        triangles: 2,
        coverage: 0.035,
        rotate_to_fit: true,
        ..Default::default()
    };
    (mesh, uv)
}

#[test]
fn unwrap_fills_triangle_island_map_and_tiles() {
    let (_doc, mesh) = sphere(24.0);
    let uv = unwrap_mesh(&mesh, &UvOptions::default()).unwrap();
    assert!(tri_island_valid(&uv), "tri_island is valid after unwrap");
    assert_eq!(uv.tri_island.len(), mesh.triangle_count());
    assert_eq!(uv.tiles_used(), vec![0]);
    assert!(!uv.is_udim());
    assert_eq!(uv.active_tile, 0);
    assert!(uv.rotate_to_fit);
    assert!(uv.islands.iter().all(|i| i.tile == 0));
    // Island triangle counts agree with the map.
    for (i, isl) in uv.islands.iter().enumerate() {
        assert_eq!(island_triangles(&uv, i).len(), isl.triangles, "island {i}");
    }
}

#[test]
fn ensure_tri_island_derives_the_same_partition() {
    let (_doc, mesh) = sphere(24.0);
    let original = unwrap_mesh(&mesh, &UvOptions::default()).unwrap();
    let mut uv = original.clone();
    uv.tri_island.clear();
    assert!(!tri_island_valid(&uv));
    assert!(
        ensure_tri_island(&mesh, &mut uv),
        "derived from connectivity"
    );
    assert!(tri_island_valid(&uv));
    assert_eq!(uv.tri_island.len(), mesh.triangle_count());
    // Same partition: every triangle is in the same island as triangle 0 exactly when it
    // was before (island numbers may differ, the grouping may not). The sphere unwrap has
    // two islands of equal size.
    assert_eq!(uv.islands.len(), 2);
    let same_group =
        |v: &[u32], t: usize| (v[t] == v[0]) == (original.tri_island[t] == original.tri_island[0]);
    for t in 0..mesh.triangle_count() {
        assert!(
            same_group(&uv.tri_island, t),
            "triangle {t} changed island group"
        );
    }
    for (i, isl) in uv.islands.iter().enumerate() {
        assert_eq!(island_triangles(&uv, i).len(), isl.triangles, "island {i}");
    }
}

#[test]
fn island_move_rotate_scale_and_snap() {
    let (_mesh, mut uv) = quad();
    let r = edit_island(&mut uv, 0, IslandEdit::Move { du: 0.1, dv: 0.2 }, 0.0).unwrap();
    assert_eq!(r.bbox_before, [0.2, 0.3, 0.5, 0.4]);
    for (a, b) in r.bbox_after.iter().zip([0.3, 0.5, 0.6, 0.6]) {
        assert!((a - b).abs() < 1e-6, "{:?}", r.bbox_after);
    }
    assert!(!r.snapped);

    // Rotate 90 degrees around the centre swaps width and height and keeps the area.
    let (_, mut uv) = quad();
    let area = uv.islands[0].uv_area;
    let r = edit_island(&mut uv, 0, IslandEdit::Rotate { deg: 90.0 }, 0.0).unwrap();
    let w = r.bbox_after[2] - r.bbox_after[0];
    let h = r.bbox_after[3] - r.bbox_after[1];
    assert!(
        (w - 0.1).abs() < 1e-5 && (h - 0.3).abs() < 1e-5,
        "{w} x {h}"
    );
    assert!((uv.islands[0].uv_area - area).abs() < 1e-5);

    // Scale 0.5 around the centre divides the area by four.
    let (_, mut uv) = quad();
    let r = edit_island(&mut uv, 0, IslandEdit::Scale { factor: 0.5 }, 0.0).unwrap();
    let w = r.bbox_after[2] - r.bbox_after[0];
    let h = r.bbox_after[3] - r.bbox_after[1];
    assert!(
        (w - 0.15).abs() < 1e-5 && (h - 0.05).abs() < 1e-5,
        "{w} x {h}"
    );
    assert!((uv.islands[0].uv_area - area / 4.0).abs() < 1e-6);

    // Snapping lands the bbox minimum on a 0.05 grid.
    let (_, mut uv) = quad();
    let r = edit_island(
        &mut uv,
        0,
        IslandEdit::Move {
            du: 0.012,
            dv: -0.004,
        },
        0.05,
    )
    .unwrap();
    assert!(r.snapped);
    for x in [r.bbox_after[0], r.bbox_after[1]] {
        let k = x / 0.05;
        assert!(
            (k - k.round()).abs() < 1e-4,
            "bbox min {x} is on the 0.05 grid"
        );
    }
    // Only island 0 moved; island 1 is untouched.
    assert_eq!(uv.islands[1].bbox, [0.6, 0.6, 0.8, 0.8]);
    assert_eq!(uv.uvs[3], [0.6, 0.6]);

    // Errors.
    assert!(edit_island(&mut uv, 9, IslandEdit::Move { du: 0.0, dv: 0.0 }, 0.0).is_err());
    assert!(edit_island(&mut uv, 0, IslandEdit::Scale { factor: 0.0 }, 0.0).is_err());
    assert!(edit_island(&mut uv, 0, IslandEdit::Move { du: 0.0, dv: 0.0 }, -1.0).is_err());
    assert!(edit_island(&mut uv, 0, IslandEdit::Rotate { deg: f32::NAN }, 0.0).is_err());
}

#[test]
fn udim_tiles_and_coverage() {
    let (_mesh, mut uv) = quad();
    assert!(!uv.is_udim());
    set_island_tile(&mut uv, 1, 3).unwrap();
    assert!(uv.is_udim());
    assert_eq!(uv.tiles_used(), vec![0, 3]);
    // Coverage is the mean covered fraction over the used tiles.
    let want = (uv.islands[0].uv_area + uv.islands[1].uv_area) / 2.0;
    assert!((uv.coverage - want).abs() < 1e-6);
    assert!(uv.islands[1].tile == 3);
    // Since format v12 UVs are global: the move translates island 1 by the tile cell (+3, 0).
    assert_eq!(uv.uvs[3], [3.6, 0.6]);
    assert!(set_island_tile(&mut uv, 0, 100).is_err());
    assert!(set_island_tile(&mut uv, 5, 0).is_err());
}

#[test]
fn repack_packs_every_tile_into_the_unit_square() {
    let (_doc, mesh) = sphere(24.0);
    let mut uv = unwrap_mesh(&mesh, &UvOptions::default()).unwrap();
    assert!(uv.islands.len() >= 2, "islands: {}", uv.islands.len());
    // Break the layout a little, then repack with a different margin and rotate setting.
    edit_island(&mut uv, 0, IslandEdit::Move { du: 0.33, dv: 0.21 }, 0.0).unwrap();
    let moved = uv.islands.len() - 1;
    set_island_tile(&mut uv, moved, 1).unwrap();
    let opts = UvPackOptions {
        margin_px: 4.0,
        rotate_to_fit: true,
        cross_tile: false,
    };
    let stats = repack_uv(&mesh, &mut uv, &opts).unwrap();
    assert_eq!(stats.tiles, vec![0, 1]);
    assert_eq!(stats.islands, uv.islands.len());
    assert!(stats.rotate_to_fit);
    assert!(uv.rotate_to_fit);
    assert!((uv.padding_px - 4.0).abs() < 1e-6);
    assert!(
        stats.fill_ratio > 0.05 && stats.fill_ratio <= 1.0 + 1e-5,
        "fill ratio {}",
        stats.fill_ratio
    );
    // Global UVs over the used tile grid (tiles 0 and 1 sit in 0..=2 on u).
    for c in &uv.uvs {
        assert!(
            (0.0..=2.0).contains(&c[0]) && (0.0..=1.0).contains(&c[1]),
            "{c:?}"
        );
    }
    for isl in &uv.islands {
        let b = isl.bbox;
        let (cu, cv) = gouge_core::uv::udim_cell(isl.tile);
        let (cu, cv) = (cu as f32, cv as f32);
        assert!(
            b[0] >= cu - 1e-6
                && b[1] >= cv - 1e-6
                && b[2] <= cu + 1.0 + 1e-6
                && b[3] <= cv + 1.0 + 1e-6,
            "island {} tile {} bbox {b:?}",
            isl.index,
            isl.tile
        );
    }
    // Tile 1 holds only the moved island.
    assert_eq!(
        uv.tri_island
            .iter()
            .filter(|&&i| i as usize == moved)
            .count(),
        uv.islands[moved].triangles
    );
    // Repack without rotation also fits and keeps the flag.
    let opts2 = UvPackOptions {
        margin_px: 0.0,
        rotate_to_fit: false,
        cross_tile: false,
    };
    let stats2 = repack_uv(&mesh, &mut uv, &opts2).unwrap();
    assert!(!stats2.rotate_to_fit);
    assert!(!uv.rotate_to_fit);
    assert!(stats2.fill_ratio > 0.05 && stats2.fill_ratio <= 1.0 + 1e-5);
    for c in &uv.uvs {
        assert!((0.0..=2.0).contains(&c[0]) && (0.0..=1.0).contains(&c[1]));
    }
    // Margin validation and mismatched mesh.
    let bad = UvPackOptions {
        margin_px: 99.0,
        rotate_to_fit: true,
        cross_tile: false,
    };
    assert!(repack_uv(&mesh, &mut uv, &bad).is_err());
    let empty = Mesh::default();
    assert!(repack_uv(&empty, &mut uv, &opts).is_err());
}

#[test]
fn unwrap_without_rotate_to_fit_stays_in_the_atlas() {
    let (_doc, mesh) = sphere(24.0);
    let opts = UvOptions {
        rotate_to_fit: false,
        ..Default::default()
    };
    let uv = unwrap_mesh(&mesh, &opts).unwrap();
    assert!(!uv.rotate_to_fit);
    assert!(uv.matches_mesh(mesh.positions.len(), mesh.triangle_count()));
    for c in &uv.uvs {
        assert!(
            (0.0..=1.0).contains(&c[0]) && (0.0..=1.0).contains(&c[1]),
            "{c:?}"
        );
    }
    assert!(!uv.islands.is_empty());
}

#[test]
fn pick_seam_edge_returns_the_nearest_edge() {
    let (mesh, _uv) = quad();
    // Hit triangle 0 at (0.25, 0.25): barycentrics w = 0.75, u = 0.0, v = 0.25, so the
    // nearest edge is opposite corner 0: edge (1, 2), slot 1.
    let pick = pick_seam_edge(&mesh, [0.25, 0.25, -1.0], [0.0, 0.0, 1.0]).unwrap();
    assert_eq!(pick.triangle, 0);
    assert_eq!(pick.edge, [1, 2]);
    assert_eq!(pick.edge_slot, 1);
    assert_eq!(pick.points, [[1.0, 0.0, 0.0], [1.0, 1.0, 0.0]]);
    assert!((pick.length - 1.0).abs() < 1e-6);
    assert!((pick.midpoint[0] - 1.0).abs() < 1e-6 && (pick.midpoint[1] - 0.5).abs() < 1e-6);

    // Hit triangle 0 at (0.8, 0.6): v = 0.6 is the largest weight, so the edge opposite
    // corner 2: edge (0, 1), slot 0.
    let pick = pick_seam_edge(&mesh, [0.8, 0.6, -1.0], [0.0, 0.0, 1.0]).unwrap();
    assert_eq!(pick.triangle, 0);
    assert_eq!(pick.edge, [0, 1]);
    assert_eq!(pick.edge_slot, 0);
    assert!((pick.length - 1.0).abs() < 1e-6);

    // A miss returns None; a zero direction returns None.
    assert!(pick_seam_edge(&mesh, [2.0, 2.0, -1.0], [0.0, 0.0, 1.0]).is_none());
    assert!(pick_seam_edge(&mesh, [0.2, 0.2, -1.0], [0.0, 0.0, 0.0]).is_none());

    // Each of the six standard views hits an edge at the centre of a sphere.
    let (_doc, sphere_mesh) = sphere(24.0);
    for view in ["front", "back", "left", "right", "top", "bottom"] {
        let pick = pick_seam_edge_in_view(&sphere_mesh, view, 0.5, 0.5)
            .unwrap_or_else(|| panic!("view {view} hits the sphere"));
        assert!(pick.length > 0.0);
        assert!(pick.points[0] != pick.points[1]);
    }
    assert!(pick_seam_edge_in_view(&sphere_mesh, "front", 1.5, 0.5).is_none());
    assert!(pick_seam_edge_in_view(&sphere_mesh, "diagonal", 0.5, 0.5).is_none());
}
