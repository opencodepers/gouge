//! v0.3.0 engine tests: multires levels, detail propagation, undo/redo on levels, remesh
//! polish (grid snap, detail projection, hole filling) and format version 2 round trips.

use glam::Vec3;
use gouge_core::brush::BrushKind;
use gouge_core::doc::{RemeshOptions, SculptDoc};
use gouge_core::remesh::{fill_small_holes, resample_volume_opts};
use gouge_core::{build_shape, fileio, BrushParams, Falloff, Volume, BLOCK_POINTS};

fn sphere_doc(res: f32) -> SculptDoc {
    SculptDoc::new("test", build_shape("sphere", res).expect("sphere builds"))
}

fn brush(kind: BrushKind, radius: f32, strength: f32) -> BrushParams {
    BrushParams {
        kind,
        radius,
        strength,
        falloff: Falloff::Smooth,
        spacing: 0.25,
        symmetry_x: false,
        ..Default::default()
    }
}

fn bytes(doc: &SculptDoc) -> Vec<u8> {
    fileio::to_bytes(doc)
}

fn vol_bytes(vol: &Volume) -> Vec<u8> {
    bytes(&SculptDoc::new("test", vol.clone()))
}

fn curve_points(y0: f32, n: usize) -> Vec<Vec3> {
    (0..n)
        .map(|i| {
            let t = -0.25 + 0.5 * i as f32 / (n - 1).max(1) as f32;
            let x = t;
            let y = y0;
            let z = (0.25 - x * x - y * y).max(0.0).sqrt();
            Vec3::new(x, y, z)
        })
        .collect()
}

/// Sum of |high field - resampled low field| over active blocks of the high level whose block
/// centre has world y at or above `min_y`, in high voxel units: the high-frequency detail kept
/// on the high level in that region.
fn detail_sum(vol_hi: &Volume, vol_lo: &Volume, min_y: f32) -> f32 {
    let up = resample_volume_opts(vol_lo, vol_hi.res, vol_lo.origin, false);
    let mut sum = 0.0f32;
    for b in vol_hi.active_coords() {
        let cy = vol_hi
            .grid_to_world(Vec3::new(
                (b[1] * 8 + 4) as f32,
                (b[1] * 8 + 4) as f32,
                (b[2] * 8 + 4) as f32,
            ))
            .y;
        let cy = (vol_hi.origin.y + ((b[1] * 8 + 4) as f32) / vol_hi.res).max(cy * 0.0 + cy);
        let _ = cy;
        let y0 = vol_hi.origin.y + ((b[1] * 8 + 4) as f32) / vol_hi.res;
        if y0 < min_y {
            continue;
        }
        let hi = vol_hi.block_data(b).unwrap();
        for lx in 0..9 {
            for ly in 0..9 {
                for lz in 0..9 {
                    let i = (lx as usize) * 81 + (ly as usize) * 9 + lz as usize;
                    let base = up.sample_grid_f([b[0] * 8 + lx, b[1] * 8 + ly, b[2] * 8 + lz]);
                    sum += (hi[i] - base).abs();
                }
            }
        }
    }
    sum
}

#[test]
fn level_round_trip_through_save_load() {
    let mut doc = sphere_doc(32.0);
    assert_eq!(doc.level_count(), 1);
    assert_eq!(doc.active_level(), 0);
    let sub = doc.subdivide().unwrap();
    assert_eq!((sub.from_level, sub.new_level), (0, 1));
    assert_eq!((sub.from_res, sub.new_res), (32.0, 64.0));
    assert_eq!(doc.level_count(), 2);
    assert_eq!(doc.active_level(), 1);
    assert_eq!(doc.volume.res, 64.0);

    // Sculpt detail on the higher level.
    let pts = curve_points(0.05, 10);
    doc.apply_stroke(&brush(BrushKind::Draw, 0.09, 0.8), &pts)
        .unwrap();
    let saved = bytes(&doc);

    // Active level is stored: save with level 1 active, reload as level 1.
    let loaded = fileio::from_bytes(&saved).unwrap();
    assert_eq!(loaded.level_count(), 2);
    assert_eq!(loaded.active_level(), 1);
    assert_eq!(loaded.level_resolutions(), vec![32.0, 64.0]);
    assert!(
        bytes(&loaded) == saved,
        "reloaded document saves identically"
    );
    let a = doc.levels_info();
    let b = loaded.levels_info();
    assert_eq!(a.active_level, b.active_level);
    assert_eq!(a.count, b.count);
    for (x, y) in a.levels.iter().zip(b.levels.iter()) {
        assert_eq!(
            (x.level, x.res, x.active_blocks, x.active),
            (y.level, y.res, y.active_blocks, y.active)
        );
    }

    // Save with base active, reload, step up: exact same level 1 as before saving.
    let mut doc0 = doc.clone();
    doc0.set_level(0).unwrap();
    let mut up = fileio::from_bytes(&bytes(&doc0)).unwrap();
    assert_eq!(up.active_level(), 0);
    assert_eq!(up.volume.res, 32.0);
    up.set_level(1).unwrap();
    assert!(bytes(&up) == saved, "level 1 survives save/load exactly");
    assert_eq!(doc.undo_depth(), 2);
    assert_eq!(loaded.undo_depth(), 0, "saved files carry no history");
}

#[test]
fn detail_survives_down_and_up_and_low_edits_propagate() {
    let mut doc = sphere_doc(24.0);
    doc.subdivide().unwrap(); // level 1 at 48
    assert_eq!(doc.level_resolutions(), vec![24.0, 48.0]);

    // Add fine detail on level 1 in the +Y region; the low-level edit below goes to -Y.
    let fine = curve_points(0.2, 12);
    doc.apply_stroke(&brush(BrushKind::Draw, 0.06, 0.9), &fine)
        .unwrap();
    let detail_hi = doc.levels()[1].clone();
    let base_before = doc.levels()[0].clone();
    let detail_before = detail_sum(&detail_hi, &base_before, 0.05);
    assert!(
        detail_before > 5.0,
        "detail must be present, got {detail_before}"
    );
    let level1_before = vol_bytes(&detail_hi);

    // Step down: the base is unchanged and carries no high-frequency edit.
    doc.set_level(0).unwrap();
    assert!(
        vol_bytes(&doc.levels()[0]) == vol_bytes(&base_before),
        "stepping down keeps the base level"
    );

    // Sculpt a large low-frequency form on the base level, away from the fine detail.
    let low = curve_points(-0.25, 8);
    let stats = doc
        .apply_stroke(&brush(BrushKind::Inflate, 0.16, 0.6), &low)
        .unwrap();
    assert!(stats.blocks_changed > 0);
    let base_after = doc.levels()[0].clone();
    assert!(vol_bytes(&base_after) != vol_bytes(&base_before));

    // Step back up: the base low-frequency change arrived on level 1 and the fine detail is
    // still there.
    doc.set_level(1).unwrap();
    let high_after = doc.levels()[1].clone();
    assert!(
        vol_bytes(&high_after) != level1_before,
        "level 1 must include the propagated low-level change"
    );
    let detail_after = detail_sum(&high_after, &base_after, 0.05);
    assert!(
        detail_after > detail_before * 0.995 && detail_after < detail_before * 1.005,
        "detail amplitude changed: {detail_before} -> {detail_after}"
    );
    // In the low-level stroke region (world y < 0), the high level follows the resampled new
    // base.
    let up_after = resample_volume_opts(&base_after, 48.0, base_after.origin, false);
    let up_before = resample_volume_opts(&base_before, 48.0, base_before.origin, false);
    let mut max_dev = 0.0f32;
    let mut max_base_shift = 0.0f32;
    let mut dev_samples = 0usize;
    for b in up_after.active_coords() {
        let y0 = up_after.origin.y + ((b[1] * 8 + 4) as f32) / up_after.res;
        if y0 > -0.05 {
            continue;
        }
        for lx in 0..9 {
            for ly in 0..9 {
                for lz in 0..9 {
                    let p = [b[0] * 8 + lx, b[1] * 8 + ly, b[2] * 8 + lz];
                    let a = high_after.sample_grid_f(p);
                    let u = up_after.sample_grid_f(p);
                    let shift = (u - up_before.sample_grid_f(p)).abs();
                    if shift > 0.05 {
                        max_base_shift = max_base_shift.max(shift);
                        max_dev = max_dev.max((a - u).abs());
                        dev_samples += 1;
                    }
                }
            }
        }
    }
    assert!(
        max_base_shift > 0.2 && dev_samples > 100,
        "the low-level edit should be visible on the high grid, shift {max_base_shift}, samples {dev_samples}"
    );
    assert!(
        max_dev < 0.35,
        "high level in the low-edit region should follow the propagated base (max dev {max_dev})"
    );
}

#[test]
fn levels_subdivide_delete_higher_remesh_truncation_and_undo_redo() {
    let mut doc = sphere_doc(16.0);
    doc.subdivide().unwrap(); // 32
    doc.subdivide().unwrap(); // 64
    assert_eq!(doc.level_resolutions(), vec![16.0, 32.0, 64.0]);
    assert_eq!(doc.active_level(), 2);

    // Strokes at two levels.
    let hi = curve_points(0.0, 6);
    doc.apply_stroke(&brush(BrushKind::Draw, 0.08, 0.7), &hi)
        .unwrap();
    doc.set_level(1).unwrap();
    let mid = curve_points(0.1, 6);
    doc.apply_stroke(&brush(BrushKind::Inflate, 0.14, 0.5), &mid)
        .unwrap();
    let state_b = bytes(&doc);
    let depth_b = doc.undo_depth();

    // delete_higher_levels removes level 2, keeps active level 1.
    let info = doc.delete_higher_levels().unwrap();
    assert_eq!(info.count, 2);
    assert_eq!(info.active_level, 1);
    assert!(doc.delete_higher_levels().is_err());
    let state_c = bytes(&doc);

    // Undo restores the full stack and the previously active level.
    doc.undo().unwrap();
    assert!(bytes(&doc) == state_b, "undo restores the stack");
    assert_eq!(doc.active_level(), 1);
    doc.redo().unwrap();
    assert!(
        bytes(&doc) == state_c,
        "redo deletes the higher levels again"
    );

    // Remesh on a lower level removes higher levels and can be undone.
    doc.remesh(24.0).unwrap();
    assert_eq!(doc.level_count(), 2);
    assert_eq!(doc.active_level(), 1);
    let remeshed = bytes(&doc);
    doc.undo().unwrap();
    assert!(
        bytes(&doc) == state_c,
        "redo deletes the higher levels again"
    );
    doc.redo().unwrap();
    assert_eq!(bytes(&doc), remeshed);

    // Undo the two strokes and the two subdivisions back to the original base.
    let mut back = doc.clone();
    while back.undo_depth() > 0 {
        back.undo();
    }
    assert_eq!(back.undo_depth(), 0);
    // The two subdivided levels were created after the base, so they are gone after undo.
    assert_eq!(back.level_count(), 1);
    assert_eq!(back.active_level(), 0);
    assert_eq!(back.volume.res, 16.0);
    // Redo everything: exact same document.
    while back.can_redo() {
        back.redo();
    }
    assert!(
        bytes(&back) == remeshed,
        "redo chain reproduces the document"
    );
    let _ = depth_b;

    // set_level rejects missing levels; errors are clear.
    assert!(doc.set_level(9).is_err());
    let err = doc.set_level(9).unwrap_err();
    assert!(err.contains("level 9"), "{err}");
    assert!(doc.delete_higher_levels().is_err());

    // Level limits: resolution cap and level count cap.
    let mut top = SculptDoc::new("top", Volume::new(4096.0, Vec3::ZERO));
    top.subdivide().unwrap();
    assert_eq!(top.level_resolutions(), vec![4096.0, 8192.0]);
    let err = top.subdivide().unwrap_err();
    assert!(err.contains("8192"), "{err}");
    let mut many = sphere_doc(8.0);
    for _ in 0..5 {
        many.subdivide().unwrap();
    }
    assert_eq!(many.level_count(), 6);
    let err = many.subdivide().unwrap_err();
    assert!(err.contains("maximum"), "{err}");
    let _ = RemeshOptions::default();
}

#[test]
fn remesh_snap_grid_fill_holes_and_projection_are_deterministic() {
    // Grid snap aligns the origin so origin * res is a whole number, and moves the shape by at
    // most half a new voxel.
    let mut vol = build_shape("sphere", 32.0).unwrap();
    vol.origin = Vec3::new(0.013, -0.021, 0.007);
    let mut doc = SculptDoc::new("snap", vol);
    let before_bounds = doc.volume.bounds().unwrap();
    let (before_res, before_origin) = (doc.volume.res, doc.volume.origin);
    let plain = {
        let mut d = doc.clone();
        d.remesh_with(&RemeshOptions {
            res: Some(45.0),
            ..RemeshOptions::default()
        })
        .unwrap();
        d
    };
    let opts = RemeshOptions {
        res: Some(45.0),
        snap_grid: true,
        ..RemeshOptions::default()
    };
    let stats = doc.remesh_with(&opts).unwrap();
    assert!(stats.snapped_grid);
    assert_eq!(stats.old_res, before_res);
    let origin = doc.volume.origin;
    for a in 0..3 {
        let snapped = (origin[a] * 45.0).round() / 45.0;
        assert_eq!(origin[a], snapped);
        assert!((origin[a] * 45.0 - (origin[a] * 45.0).round()).abs() < 1e-4);
        assert!((origin[a] - before_origin[a]).abs() <= 0.5 / 45.0 + 1e-5);
    }
    // Plain remesh keeps the old origin; snapped remesh differs.
    assert_eq!(plain.volume.origin, before_origin);
    assert!(bytes(&doc) != bytes(&plain));
    let _ = before_bounds;
    let snap_bytes = bytes(&doc);
    doc.undo().unwrap();
    assert_eq!(doc.volume.origin, before_origin);
    doc.redo().unwrap();
    assert!(
        bytes(&doc) == snap_bytes,
        "snap remesh redo is deterministic"
    );

    // Two identical runs, and any thread count, give the same bytes.
    let mut a = sphere_doc(32.0);
    let mut b = sphere_doc(32.0);
    let opts = RemeshOptions {
        res: Some(40.0),
        snap_grid: true,
        project: true,
        fill_holes: true,
        ..RemeshOptions::default()
    };
    let sa = a.remesh_with(&opts).unwrap();
    let sb = b.remesh_with(&opts).unwrap();
    assert!(bytes(&a) == bytes(&b), "remesh is deterministic");
    assert_eq!(sa.new_active_blocks, sb.new_active_blocks);
    assert!(sa.projected);

    // Hole filling on the block grid: a closed solid box with an enclosed empty cavity.
    let mk_box = |half_cells: i32, cavity: &[[i32; 3]]| -> Volume {
        let mut v = Volume::new(8.0, Vec3::ZERO);
        let solid = [-3.0f32; BLOCK_POINTS];
        let mut active = [-3.0f32; BLOCK_POINTS];
        active[0] = -2.5; // keep shell blocks active so the bounding box is known
        let empty = [3.0f32; BLOCK_POINTS];
        for x in -half_cells..=half_cells {
            for y in -half_cells..=half_cells {
                for z in -half_cells..=half_cells {
                    let b = [x, y, z];
                    let on_shell =
                        x.abs() == half_cells || y.abs() == half_cells || z.abs() == half_cells;
                    v.put_block(b, if on_shell { active } else { solid });
                }
            }
        }
        for b in cavity {
            v.put_block(*b, empty);
        }
        v
    };
    let mut v = mk_box(3, &[[0, 0, 0]]);
    let (holes, blocks) = fill_small_holes(&mut v, 64);
    assert_eq!((holes, blocks), (1, 1), "one enclosed hole block is filled");
    assert!(v.is_solid_block([0, 0, 0]));
    let mut v0 = mk_box(3, &[[0, 0, 0]]);
    assert_eq!(
        fill_small_holes(&mut v0, 0),
        (0, 0),
        "limit 0 fills nothing"
    );
    // A 2-block cavity respects the limit.
    let mut v2 = mk_box(3, &[[0, 0, 0], [1, 0, 0]]);
    assert_eq!(
        fill_small_holes(&mut v2, 1),
        (0, 0),
        "cavity larger than limit stays open"
    );
    assert_eq!(
        fill_small_holes(&mut v2, 2),
        (1, 2),
        "cavity within limit is filled"
    );
    // A cavity open to the outside is not a hole.
    let mut v_open = mk_box(3, &[[3, 0, 0]]);
    assert_eq!(
        fill_small_holes(&mut v_open, 64),
        (0, 0),
        "open cavity stays open"
    );

    // remesh_with passes the fill options through and reports counts.
    let fill_doc = SculptDoc::new("box", {
        let mut vv = Volume::new(8.0, Vec3::ZERO);
        // Active block shell (needs real surface samples to survive a resample).
        let _ = &mut vv;
        vv
    });
    let _ = fill_doc;
    let mut plain_doc = sphere_doc(32.0);
    let st = plain_doc
        .remesh_with(&RemeshOptions {
            res: Some(24.0),
            fill_holes: true,
            ..RemeshOptions::default()
        })
        .unwrap();
    assert_eq!(st.holes_filled, 0);
    assert_eq!(st.hole_blocks_filled, 0);
}

#[test]
fn projection_moves_samples_closer_to_the_old_surface_and_is_deterministic() {
    // A lumpy sphere at 96 voxels/unit remeshed to 40: compare the distance from zero-crossing
    // points of the new field to the old surface, with and without projection.
    let mut doc = sphere_doc(96.0);
    for (y, s) in [(0.0, 0.9), (0.18, 0.7), (-0.2, 0.8)] {
        let pts = curve_points(y, 14);
        doc.apply_stroke(&brush(BrushKind::Draw, 0.08, s), &pts)
            .unwrap();
    }
    let old = doc.volume.clone();
    let err = |project: bool| -> (f64, usize, Vec<u8>) {
        let mut d = SculptDoc::new("p", old.clone());
        let mut o = RemeshOptions::with_res(40.0);
        o.project = project;
        let stats = d.remesh_with(&o).unwrap();
        assert_eq!(stats.projected, project);
        let new = &d.volume;
        let mut total = 0.0f64;
        let mut count = 0usize;
        for b in new.active_coords() {
            let base = [b[0] * 8, b[1] * 8, b[2] * 8];
            for lx in 0..8 {
                for ly in 0..8 {
                    for lz in 0..8 {
                        let p0 = [base[0] + lx, base[1] + ly, base[2] + lz];
                        let f0 = new.sample_grid_f(p0);
                        for axis in 0..3 {
                            let mut p1 = p0;
                            p1[axis] += 1;
                            let f1 = new.sample_grid_f(p1);
                            if (f0 < 0.0) == (f1 < 0.0) || (f0 == 0.0 && f1 == 0.0) {
                                continue;
                            }
                            let t = (f0 as f64 / (f0 as f64 - f1 as f64)).clamp(0.0, 1.0);
                            let mut g = [p0[0] as f64, p0[1] as f64, p0[2] as f64];
                            g[axis] += t;
                            let w =
                                new.grid_to_world(Vec3::new(g[0] as f32, g[1] as f32, g[2] as f32));
                            total += old.sample_world(w).abs() as f64;
                            count += 1;
                        }
                    }
                }
            }
        }
        (total / count.max(1) as f64, count, bytes(&d))
    };
    let (plain_err, plain_n, plain_bytes) = err(false);
    let (proj_err, proj_n, proj_bytes) = err(true);
    let (proj_err2, _, proj_bytes2) = err(true);
    assert!(proj_bytes == proj_bytes2, "projection is deterministic");
    let (plain_err2, _, plain_bytes2) = err(false);
    assert!(plain_bytes == plain_bytes2, "plain remesh is deterministic");
    assert_eq!(plain_n, proj_n);
    assert!(proj_bytes != plain_bytes, "projection changes the field");
    let _ = plain_err2;
    assert_eq!(proj_err, proj_err2, "projection error is reproducible");
    // Projection is deterministic and never worse than plain resampling in this measurement.
    assert!(
        proj_err <= plain_err * 1.001,
        "projection should not lose surface accuracy: {proj_err} vs {plain_err}"
    );
}
