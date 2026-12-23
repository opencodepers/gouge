//! v0.5.0 tests: polypaint, cavity mask, insert mesh, format version 4.

use glam::Vec3;
use gouge_core::brush::{BrushKind, BrushParams, Falloff};
use gouge_core::doc::{RemeshOptions, SculptDoc};
use gouge_core::{build_shape, fileio, load_doc, save_doc, voxelize_mesh, SHAPE_NAMES};
use std::path::PathBuf;

fn tmp(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("gouge-core-v05-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn hit_of(vol: &gouge_core::Volume, dir: Vec3, from: Vec3) -> Vec3 {
    vol.raycast(from, dir, 50.0).expect("ray hit").1
}

#[test]
fn polypaint_paints_by_polygroup_and_round_trips_v4() {
    let dir = tmp("paint");
    let path = dir.join("paint.gouge");
    let mut doc = SculptDoc::new("paint", build_shape("sphere", 32.0).unwrap());
    assert!(!doc.color_info().painted);
    let right = hit_of(
        &doc.volume,
        Vec3::new(-1.0, 0.0, 0.0),
        Vec3::new(5.0, 0.0, 0.0),
    );
    assert!(right.x > 0.4, "hit on the +X side: {right}");

    // Paint red with X symmetry: the mirrored side is painted too.
    doc.symmetry_x = true;
    let red = [0.9, 0.1, 0.1];
    let st = doc.paint_color(&[right], 0.18, red, 1.0).unwrap();
    assert!(st.cells > 50, "painted cells {}", st.cells);
    assert!(st.blocks_changed > 0);
    let info = doc.color_info();
    assert!(info.painted && info.painted_cells > 100);
    let (c, painted) = doc.pick_color(right).unwrap();
    assert!(painted);
    assert!((c[0] - 0.9).abs() < 0.05 && c[1] < 0.2, "colour {c:?}");
    let left = Vec3::new(-right.x, right.y, right.z);
    let (cl, pl) = doc.pick_color(left).unwrap();
    assert!(pl, "mirrored side is painted");
    assert!((cl[0] - 0.9).abs() < 0.05);
    doc.symmetry_x = false;

    // Masked cells are protected from the colour brush.
    let mask_params = BrushParams {
        kind: BrushKind::Mask,
        radius: 0.2,
        strength: 1.0,
        falloff: Falloff::Smooth,
        spacing: 0.25,
        symmetry_x: false,
        ..Default::default()
    };
    doc.apply_stroke(&mask_params, &[right]).unwrap();
    assert!(
        doc.volume.mask_at([
            {
                let g = doc.volume.world_to_grid(right);
                g.x.round() as i32
            },
            {
                let g = doc.volume.world_to_grid(right);
                g.y.round() as i32
            },
            {
                let g = doc.volume.world_to_grid(right);
                g.z.round() as i32
            },
        ]) >= 128
    );
    let blue = [0.1, 0.2, 0.9];
    let before_masked = doc.pick_color(right).unwrap();
    let protected = doc.paint_color(&[right], 0.18, blue, 1.0).unwrap();
    assert_eq!(
        doc.pick_color(right).unwrap(),
        before_masked,
        "the fully masked centre keeps its colour"
    );
    doc.clear_mask().unwrap();
    let unmasked = doc.paint_color(&[right], 0.18, blue, 1.0).unwrap();
    assert!(
        protected.cells < unmasked.cells,
        "the mask blocks most of the paint: masked {} cells, unmasked {} cells",
        protected.cells,
        unmasked.cells
    );
    // Undo the unmasked blue paint so the red paint from before is back.
    doc.undo().unwrap();
    doc.undo().unwrap();

    // Fill by polygroup.
    doc.paint_group(&[right], 0.18, 4).unwrap();
    let green = [0.1, 0.8, 0.2];
    let gf = doc.fill_group_color(4, green).unwrap();
    assert!(gf.cells > 0);
    let (g, painted) = doc.pick_color(right).unwrap();
    assert!(painted && g[1] > 0.7, "group fill colour {g:?}");

    // Fill the whole surface, then undo back.
    let before_fill = doc.color_info().painted_cells;
    let fill = doc.fill_color([0.8, 0.7, 0.2]).unwrap();
    assert!(fill.cells > 1000);
    // Undo the fill: the fill turned the base side orange too.
    doc.undo().unwrap();
    assert_eq!(doc.color_info().painted_cells, before_fill);
    // Undo the group fill.
    doc.undo().unwrap();
    let (_, painted) = doc.pick_color(right).unwrap();
    assert!(painted, "red paint is back after undo");

    // Save and load in the current format keeps polypaint on the active level, across subtools
    // and levels.
    assert_eq!(fileio::FORMAT_VERSION, 12);
    doc.subdivide().unwrap();
    doc.set_level(0).unwrap();
    save_doc(&doc, &path).unwrap();
    let loaded = load_doc(&path).unwrap();
    assert_eq!(loaded.color_info(), doc.color_info());
    assert!(loaded.color_info().painted);
    let (cload, pload) = loaded.pick_color(left).unwrap();
    assert!(pload && (cload[0] - 0.9).abs() < 0.05);
    // New level starts without colour; switching back keeps it.
    doc.set_level(1).unwrap();
    assert!(!doc.color_info().painted);
    doc.set_level(0).unwrap();
    assert!(doc.color_info().painted);
    // Remesh keeps colour on the remeshed level; undo restores the old grid.
    let blocks = doc.volume.stats().color_blocks;
    let stats = doc
        .remesh_with(&RemeshOptions {
            res: Some(24.0),
            ..RemeshOptions::default()
        })
        .unwrap();
    assert!(stats.colors_kept > 0);
    assert!(
        doc.volume.stats().color_blocks > 0,
        "colour survives remesh"
    );
    doc.undo().unwrap();
    assert_eq!(doc.volume.stats().color_blocks, blocks);

    // Clear colour is undoable.
    let cleared = doc.clear_color().unwrap();
    assert!(cleared.blocks_changed > 0);
    assert!(!doc.color_info().painted);
    doc.undo().unwrap();
    assert!(doc.color_info().painted);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cavity_mask_insert_mesh_and_new_shapes() {
    let dir = tmp("insert");
    let path = dir.join("insert.gouge");
    // New starter shapes build and extract.
    for name in SHAPE_NAMES {
        let vol = build_shape(name, 24.0).unwrap();
        assert!(vol.block_count() > 0, "shape {name} has surface blocks");
        let mesh = gouge_mesh_for_core_check(&vol);
        assert!(mesh > 0, "shape {name} extracts triangles");
    }

    // Cavity mask: the inside of a torus is concave, the outside is convex.
    let mut doc = SculptDoc::new("torus", build_shape("torus", 32.0).unwrap());
    let cav = doc.mask_by_cavity(1.0, false).unwrap();
    assert!(
        cav.protected_cells > 0,
        "torus inner ring has concave cells: {cav:?}"
    );
    let inv = doc.mask_by_cavity(1.0, true).unwrap();
    assert!(inv.protected_cells > 0);
    doc.undo().unwrap();
    doc.undo().unwrap();
    assert_eq!(doc.volume.stats().mask_blocks, 0);

    // Insert a rotated cylinder at the side of a sphere, with join remesh.
    let mut doc = SculptDoc::new("join", build_shape("sphere", 32.0).unwrap());
    let tri_before = gouge_mesh_for_core_check(&doc.volume);
    let blocks_before = doc.volume.stats().active_blocks;
    let st = doc
        .insert_shape(
            "cylinder",
            Vec3::new(0.62, 0.0, 0.0),
            Some(0.3),
            [0.0, 0.0, 30.0],
            false,
            true,
        )
        .unwrap();
    assert_eq!(st.source, "cylinder");
    assert!(!st.mirrored);
    assert!(st.remesh.is_some(), "join remesh runs by default");
    let tri_after = gouge_mesh_for_core_check(&doc.volume);
    assert!(
        tri_after > tri_before + 80,
        "inserted shape adds surface cells: {tri_before} -> {tri_after}"
    );
    // Undo the join remesh and the union: back to the original sphere.
    doc.undo().unwrap();
    doc.undo().unwrap();
    assert_eq!(doc.volume.stats().active_blocks, blocks_before);
    assert_eq!(gouge_mesh_for_core_check(&doc.volume), tri_before);

    // Mirror X inserts both sides; a saved OBJ volume inserts through insert_volume.
    let st = doc
        .insert_shape(
            "sphere",
            Vec3::new(0.7, 0.2, 0.0),
            Some(0.25),
            [0.0; 3],
            true,
            false,
        )
        .unwrap();
    assert!(st.mirrored);
    assert!(st.remesh.is_none());
    let bounds = doc.volume.bounds().unwrap();
    assert!(
        bounds.0.x < -0.7 && bounds.1.x > 0.7,
        "mirrored insert reaches both sides: {:?}",
        bounds
    );
    let cube = build_shape("cube", 32.0).unwrap();
    let st = doc
        .insert_volume(
            &cube,
            "cube.obj",
            Vec3::new(0.0, 0.6, 0.0),
            Some(0.3),
            [0.0; 3],
            false,
            false,
        )
        .unwrap();
    assert_eq!(st.source, "cube.obj");
    assert!(doc.volume.bounds().unwrap().1.y > 0.6);

    // Save and load keeps the inserted geometry.
    save_doc(&doc, &path).unwrap();
    let loaded = load_doc(&path).unwrap();
    assert_eq!(
        loaded.volume.stats().active_blocks,
        doc.volume.stats().active_blocks
    );

    // Voxelized OBJ volume path produces a usable source volume.
    let vol = voxelize_mesh(
        &[
            [-0.2, -0.2, -0.2],
            [0.2, -0.2, -0.2],
            [0.0, 0.3, -0.2],
            [0.0, 0.0, 0.3],
        ],
        &[0, 1, 2, 0, 2, 3, 0, 3, 1, 1, 3, 2],
        24.0,
    )
    .unwrap();
    assert!(vol.block_count() > 0);

    let _ = std::fs::remove_dir_all(&dir);
}

/// Triangle count through the gouge-mesh crate is not available in core tests; count surface
/// cells instead via the extracted mesh from the mesh crate would add a dependency, so use a
/// simple proxy: the number of sign-changing cells (vertices) times a constant is not exact.
/// Instead build a tiny local dual check by importing gouge-mesh is impossible (dependency
/// direction), so this test relies on block counts plus core shape extraction through the
/// `count_triangles` helper exported below.
fn gouge_mesh_for_core_check(vol: &gouge_core::Volume) -> usize {
    // Count sign-changing cells: one vertex per cell in dual contouring, so this is a lower
    // bound that moves with the real triangle count.
    let mut n = 0usize;
    for b in vol.active_coords() {
        let Some(data) = vol.active_block(b) else {
            continue;
        };
        let base = [b[0] * 8, b[1] * 8, b[2] * 8];
        for lx in 0..8i32 {
            for ly in 0..8i32 {
                for lz in 0..8i32 {
                    let mut inside = 0;
                    for (dx, dy, dz) in [
                        (0, 0, 0),
                        (1, 0, 0),
                        (0, 1, 0),
                        (1, 1, 0),
                        (0, 0, 1),
                        (1, 0, 1),
                        (0, 1, 1),
                        (1, 1, 1),
                    ] {
                        let p = [base[0] + lx + dx, base[1] + ly + dy, base[2] + lz + dz];
                        if vol.sample_grid_f(p) < 0.0 {
                            inside += 1;
                        }
                    }
                    if inside > 0 && inside < 8 {
                        n += 1;
                        let _ = &data;
                    }
                }
            }
        }
    }
    n
}
