//! v1.6 core tests: clip-curve stroke dabs with dynamic topology, deformer bake keeping
//! higher multires levels and layers, shell copies of mask/colour/polygroups/layers, and the
//! multi-ray thickness check with void detection.

use glam::Vec3;
use gouge_core::brush::BrushKind;
use gouge_core::deform::{DeformAxis, DeformerKind};
use gouge_core::doc::SculptDoc;
use gouge_core::shell::{ShellOptions, ShellSource, ThicknessOptions};
use gouge_core::volume::{li, BAND, BLOCK, BLOCK_POINTS};
use gouge_core::{build_shape, BrushParams, ClipMode, DynamicTopology, Falloff, Volume};

fn sphere_doc(res: f32) -> SculptDoc {
    SculptDoc::new("sphere", build_shape("sphere", res).unwrap())
}

fn params(kind: BrushKind, radius: f32, strength: f32) -> BrushParams {
    BrushParams {
        kind,
        radius,
        strength,
        falloff: Falloff::Smooth,
        spacing: 0.25,
        ..Default::default()
    }
}

fn fnv(doc: &SculptDoc) -> u64 {
    let vol = &doc.volume;
    let mut h: u64 = 0xcbf29ce484222325;
    let mut mix = |v: u32| {
        for b in v.to_le_bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
    };
    mix(vol.res.to_bits());
    for b in vol.active_coords() {
        mix(b[0] as u32);
        mix(b[1] as u32);
        mix(b[2] as u32);
        for v in vol.block_data(b).unwrap().iter() {
            mix(v.to_bits());
        }
    }
    h
}

fn clip_path() -> Vec<Vec3> {
    vec![
        Vec3::new(-0.28, 0.40, 0.0),
        Vec3::new(-0.10, 0.455, 0.0),
        Vec3::new(0.10, 0.455, 0.0),
        Vec3::new(0.28, 0.40, 0.0),
    ]
}

/// Cells near the surface on the +x half of the sphere.
fn masked_half_cells(doc: &SculptDoc) -> Vec<([i32; 3], u8)> {
    let vol = &doc.volume;
    let mut out = Vec::new();
    for b in vol.active_coords() {
        let base = [b[0] * 8, b[1] * 8, b[2] * 8];
        for lx in 0..8 {
            for ly in 0..8 {
                for lz in 0..8 {
                    let p = [base[0] + lx, base[1] + ly, base[2] + lz];
                    if p[0] > 0 && vol.sample_grid_f(p).abs() <= 2.5 {
                        out.push((p, 255u8));
                    }
                }
            }
        }
    }
    out
}

#[test]
fn v16_clip_curve_stroke_uses_dabs_symmetry_and_mask() {
    // Plane mode is the old whole-solid cut with no dabs.
    let mut doc = sphere_doc(32.0);
    let before = fnv(&doc);
    let plane = doc
        .apply_stroke(&params(BrushKind::ClipCurve, 0.2, 0.9), &clip_path())
        .unwrap();
    assert_eq!(plane.dabs, 0, "plane cut uses no dabs");
    assert!(plane.blocks_changed > 0);
    let plane_fn = fnv(&doc);
    doc.undo().unwrap();
    assert_eq!(fnv(&doc), before);

    // Stroke mode runs through the dab pipeline along the path.
    let mut p = params(BrushKind::ClipCurve, 0.18, 0.9);
    p.clip_mode = ClipMode::Stroke;
    let bottom_before = doc.volume.sample_grid_f([0, -14, 0]);
    let stats = doc.apply_stroke(&p, &clip_path()).unwrap();
    assert!(stats.dabs > 2, "stroke clip reports dabs: {}", stats.dabs);
    assert!(stats.blocks_changed > 0, "stroke clip cuts blocks");
    let stroke_fn = fnv(&doc);
    assert_ne!(stroke_fn, plane_fn, "stroke cut differs from plane cut");
    assert_eq!(
        doc.volume.sample_grid_f([0, -14, 0]),
        bottom_before,
        "cells far from the path stay untouched"
    );
    let label = doc.undo().unwrap();
    assert!(label.to_lowercase().contains("clip"), "label '{label}'");
    assert_eq!(fnv(&doc), before, "undo restores the sphere");
    doc.redo().unwrap();
    assert_eq!(fnv(&doc), stroke_fn, "redo replays the stroke clip");

    // Symmetry doubles the mirrored dabs.
    let mut plain = sphere_doc(32.0);
    let d1 = plain.apply_stroke(&p, &clip_path()).unwrap().dabs;
    let mut mirrored = sphere_doc(32.0);
    let mut ps = p.clone();
    ps.symmetry_x = true;
    let d2 = mirrored.apply_stroke(&ps, &clip_path()).unwrap().dabs;
    assert!(d2 > d1, "x symmetry adds mirrored dabs: {d1} -> {d2}");

    // A fully masked surface is not cut at all.
    let mut masked = sphere_doc(32.0);
    masked.mask_all().unwrap();
    let h = fnv(&masked);
    let m = masked.apply_stroke(&p, &clip_path()).unwrap();
    assert_eq!(m.blocks_changed, 0, "mask blocks the clip stroke");
    assert_eq!(fnv(&masked), h);

    // Dabs need a non-degenerate path, like the plane mode.
    let mut small = sphere_doc(24.0);
    let h = fnv(&small);
    assert!(small
        .apply_stroke(&p, &[Vec3::new(0.0, 0.5, 0.0), Vec3::new(0.1, 0.49, 0.0)])
        .unwrap_err()
        .contains("collinear"));
    assert_eq!(fnv(&small), h);
}

#[test]
fn v16_clip_curve_stroke_refines_with_dynamic_topology() {
    let mut doc = sphere_doc(24.0);
    let dt = DynamicTopology {
        enabled: true,
        min_radius_voxels: 4.0,
        max_res: 96.0,
        ..DynamicTopology::default()
    };
    doc.set_dynamic_topology(dt).unwrap();
    let mut p = params(BrushKind::ClipCurve, 0.1, 0.9);
    p.clip_mode = ClipMode::Stroke;
    // 0.1 * 24 = 2.4 voxels < 4, so the level refines to 48 before the dabs.
    let stats = doc.apply_stroke(&p, &clip_path()).unwrap();
    assert!(stats.dyn_topo_steps >= 1, "{stats:?}");
    assert!(doc.volume.res >= 48.0, "res {}", doc.volume.res);
    assert_eq!(stats.dyn_topo_res, Some(doc.volume.res));
    assert!(stats.dabs > 0);
    assert!(stats.blocks_changed > 0);

    // Plane mode still skips refinement (it cuts the whole solid on the grid).
    let mut plane_doc = sphere_doc(24.0);
    let dt = DynamicTopology {
        enabled: true,
        min_radius_voxels: 4.0,
        max_res: 96.0,
        ..DynamicTopology::default()
    };
    plane_doc.set_dynamic_topology(dt).unwrap();
    let st = plane_doc
        .apply_stroke(&params(BrushKind::ClipCurve, 0.1, 0.9), &clip_path())
        .unwrap();
    assert_eq!(st.dyn_topo_steps, 0);
    assert_eq!(plane_doc.volume.res, 24.0);
}

#[test]
fn v16_stroke_spec_clip_mode() {
    let mut doc = sphere_doc(32.0);
    let spec: gouge_core::StrokeSpec = serde_json::from_value(serde_json::json!({
        "brush": "clip-curve",
        "radius": 0.18,
        "strength": 0.9,
        "clip_mode": "stroke",
        "strokes": [{ "points": clip_path().iter().map(|p| p.to_array()).collect::<Vec<_>>() }]
    }))
    .unwrap();
    let stats = doc.apply_spec(&spec).unwrap();
    assert_eq!(stats.len(), 1);
    assert!(stats[0].dabs > 2, "{:?}", stats[0]);
    assert!(stats[0].blocks_changed > 0);

    let bad: gouge_core::StrokeSpec = serde_json::from_value(serde_json::json!({
        "brush": "clip-curve",
        "clip_mode": "diagonal",
        "strokes": [{ "points": clip_path().iter().map(|p| p.to_array()).collect::<Vec<_>>() }]
    }))
    .unwrap();
    let err = doc.apply_spec(&bad).unwrap_err();
    assert!(err.contains("clip mode"), "{err}");
}

#[test]
fn v16_bake_keeps_higher_levels_and_resamples_layers() {
    let mut doc = sphere_doc(16.0);
    doc.subdivide().unwrap();
    doc.subdivide().unwrap();
    assert_eq!(doc.level_count(), 3);
    let resolutions = doc.level_resolutions();
    doc.set_level(0).unwrap();

    // Record a stroke into a layer on the active level, then add deformers.
    doc.add_layer("morph").unwrap();
    let top = vec![Vec3::new(-0.1, 0.49, 0.0), Vec3::new(0.1, 0.49, 0.0)];
    doc.apply_stroke(&params(BrushKind::Draw, 0.2, 0.7), &top)
        .unwrap();
    let li_before = doc.layers_info();
    assert_eq!(li_before.layers.len(), 1);
    assert!(li_before.layers[0].blocks > 0, "layer recorded deltas");
    doc.add_deformer(DeformerKind::Taper, DeformAxis::Y, 0.6)
        .unwrap();
    let before_fn = fnv(&doc);
    let before_high = doc.levels()[2].clone();

    let stats = doc.bake_deformers().unwrap();
    assert_eq!(stats.deformers_baked, 1);
    assert_eq!(stats.levels_baked, 3, "active and both higher levels baked");
    assert_eq!(stats.higher_levels_kept, 2, "higher levels are kept");
    assert_eq!(doc.level_count(), 3);
    assert_eq!(doc.level_resolutions(), resolutions);
    assert_eq!(doc.active_level(), 0);
    assert!(doc.deformers().is_empty());
    assert!(stats.layers_resampled >= 1);

    let li_after = doc.layers_info();
    assert_eq!(li_after.layers.len(), 1, "layer survives the bake");
    assert_eq!(li_after.layers[0].level, 0);
    assert!(
        li_after.layers[0].blocks > 0,
        "layer deltas resampled: {:?}",
        li_after.layers[0]
    );
    assert_ne!(fnv(&doc), before_fn, "baked active level changed");
    // The top level carries the deformed shape too (taper changes x/z with height).
    let mut max_diff = 0.0f32;
    for p in [
        Vec3::new(-0.42, -0.4, 0.0),
        Vec3::new(0.42, 0.4, 0.0),
        Vec3::new(0.0, 0.45, 0.3),
    ] {
        max_diff =
            max_diff.max((before_high.sample_world(p) - doc.levels()[2].sample_world(p)).abs());
    }
    assert!(max_diff > 1e-3, "top level resampled: max diff {max_diff}");

    // One undo restores levels, layers, deformers and the field.
    let label = doc.undo().unwrap();
    assert!(label.contains("bake"), "label '{label}'");
    assert_eq!(doc.level_count(), 3);
    assert_eq!(doc.deformers().len(), 1);
    assert_eq!(fnv(&doc), before_fn);
    assert_eq!(
        doc.layers_info().layers[0].blocks,
        li_before.layers[0].blocks
    );

    // Baking the identity deformer keeps everything as well.
    doc.remove_deformer(0).unwrap();
    doc.add_deformer(DeformerKind::Twist, DeformAxis::Y, 0.0)
        .unwrap();
    let lc = doc.level_count();
    let id_stats = doc.bake_deformers().unwrap();
    assert_eq!(id_stats.levels_baked, 0);
    assert_eq!(id_stats.higher_levels_kept, lc - 1);
    assert_eq!(doc.level_count(), lc);
    assert!(doc.deformers().is_empty());
}

#[test]
fn v16_shell_copies_mask_colour_groups_and_layers() {
    let mut doc = sphere_doc(32.0);
    doc.paint_color(&[Vec3::new(0.45, 0.1, 0.0)], 0.15, [0.9, 0.2, 0.1], 1.0)
        .unwrap();
    doc.paint_group(&[Vec3::new(0.45, 0.1, 0.0)], 0.15, 2)
        .unwrap();
    let cells = masked_half_cells(&doc);
    doc.paint_mask_cells(&cells).unwrap();
    doc.add_layer("morph").unwrap();
    let top = vec![Vec3::new(-0.05, 0.495, 0.0), Vec3::new(0.08, 0.495, 0.0)];
    doc.apply_stroke(&params(BrushKind::Draw, 0.15, 0.6), &top)
        .unwrap();
    assert_eq!(doc.layers_info().layers.len(), 1);

    let opts = ShellOptions {
        thickness: 0.06,
        smooth: 1,
        source: ShellSource::Mask,
        copy: true,
    };
    let stats = doc.extract_shell(&opts).unwrap();
    assert!(stats.copy);
    assert!(stats.masks_copied > 0, "masks copied: {stats:?}");
    assert!(stats.color_cells > 0, "colour copied: {stats:?}");
    assert!(stats.groups_copied > 0, "groups copied: {stats:?}");
    assert_eq!(stats.layers_copied, 1, "layer copied: {stats:?}");
    assert_eq!(doc.subtools_info().count, 2);
    assert!(
        !doc.volume.mask_coords().is_empty(),
        "shell has mask blocks"
    );
    assert!(doc.volume.color_block_count() > 0, "shell has colour");
    assert!(doc.volume.group_block_count() > 0, "shell has groups");
    let li = doc.layers_info();
    assert_eq!(li.layers.len(), 1);
    assert_eq!(li.layers[0].level, 0);
    assert!(li.layers[0].blocks > 0, "shell layer has deltas");
    // The copied layer evaluates on the shell: muting it changes the field back toward base.
    let with_layer = fnv(&doc);
    doc.set_layer_muted(0, true).unwrap();
    assert_ne!(fnv(&doc), with_layer, "copied layer evaluates on the shell");
    doc.undo().unwrap();
    // Undo the mute and then the shell extraction.
    let label = doc.undo().unwrap();
    assert!(label.contains("shell"), "label '{label}'");
    assert_eq!(doc.subtools_info().count, 1);
    assert_eq!(doc.active_subtool(), 0);

    // copy: false leaves the shell bare.
    let bare_opts = ShellOptions {
        copy: false,
        ..opts.clone()
    };
    let bare = doc.extract_shell(&bare_opts).unwrap();
    assert!(!bare.copy);
    assert_eq!(bare.masks_copied, 0);
    assert_eq!(bare.color_cells, 0);
    assert_eq!(bare.groups_copied, 0);
    assert_eq!(bare.layers_copied, 0);
    assert!(doc.volume.mask_coords().is_empty());
    assert_eq!(doc.volume.color_block_count(), 0);
    assert_eq!(doc.volume.group_block_count(), 0);
    assert!(doc.layers_info().layers.is_empty());
}

/// Hollow sphere with an inner core: solid at 0.4 <= r <= 0.5, air at 0.2 < r < 0.4, solid
/// inside r <= 0.2. A normal ray from the outer surface crosses a wall, an air gap and then
/// solid again.
fn hollow_doc(res: f32) -> SculptDoc {
    let mut vol = Volume::new(res, Vec3::splat(-0.5));
    let lo = vol.world_to_grid(Vec3::splat(-0.56));
    let hi = vol.world_to_grid(Vec3::splat(0.56));
    for bx in (lo.x.floor() as i32 / 8)..=(hi.x.floor() as i32 / 8) {
        for by in (lo.y.floor() as i32 / 8)..=(hi.y.floor() as i32 / 8) {
            for bz in (lo.z.floor() as i32 / 8)..=(hi.z.floor() as i32 / 8) {
                let mut arr = [BAND; BLOCK_POINTS];
                for lx in 0..9 {
                    for ly in 0..9 {
                        for lz in 0..9 {
                            let g = Vec3::new(
                                (bx * BLOCK + lx) as f32,
                                (by * BLOCK + ly) as f32,
                                (bz * BLOCK + lz) as f32,
                            );
                            let w = vol.grid_to_world(g);
                            let r = w.length();
                            let f = (r - 0.5).max(0.4 - r).min(r - 0.2) * res;
                            arr[li(lx, ly, lz)] = f.clamp(-BAND, BAND);
                        }
                    }
                }
                vol.put_block([bx, by, bz], arr);
            }
        }
    }
    SculptDoc::new("hollow", vol)
}

#[test]
fn v16_thickness_multi_ray_and_void_detection() {
    // A thin cube shell: the wall is flat, so diagonal normals at edges read thicker than
    // the wall itself; the cone rays see the wall and find more thin cells than one ray.
    let mut cube = SculptDoc::new("cube", build_shape("cube", 32.0).unwrap());
    cube.mask_all().unwrap();
    let shell_opts = ShellOptions {
        thickness: 0.05,
        smooth: 1,
        source: ShellSource::Mask,
        copy: false,
    };
    cube.extract_shell(&shell_opts).unwrap();
    let single = ThicknessOptions {
        min_thickness: 0.07,
        cavity_threshold: 1.0,
        max_regions: 8,
        rays: 1,
        cone_deg: 0.0,
    };
    let multi = ThicknessOptions {
        rays: 9,
        cone_deg: 50.0,
        ..single.clone()
    };
    single.validate().unwrap();
    multi.validate().unwrap();
    let r1 = cube.thickness_check(&single, false).unwrap();
    let rm = cube.thickness_check(&multi, false).unwrap();
    assert_eq!(r1.rays, 1);
    assert_eq!(r1.cone_deg, 0.0);
    assert_eq!(rm.rays, 9);
    assert_eq!(rm.cone_deg, 50.0);
    assert!(r1.thin_cells > 0, "thin shell wall is thin: {r1:?}");
    assert!(
        rm.thin_cells >= r1.thin_cells,
        "cone rays never miss a thin cell: {} vs {}",
        rm.thin_cells,
        r1.thin_cells
    );
    assert!(
        rm.thin_cells > r1.thin_cells,
        "cone rays find thin cells the normal ray misses: {} vs {}",
        rm.thin_cells,
        r1.thin_cells
    );
    assert!(rm.min_measured <= r1.min_measured + 1e-6);
    assert!(rm.mean_thickness <= r1.mean_thickness + 1e-6);

    // Invalid ray settings are rejected.
    assert!(ThicknessOptions {
        rays: 0,
        ..single.clone()
    }
    .validate()
    .is_err());
    assert!(ThicknessOptions {
        rays: 10,
        ..single.clone()
    }
    .validate()
    .is_err());
    assert!(ThicknessOptions {
        cone_deg: 61.0,
        ..single.clone()
    }
    .validate()
    .is_err());

    // A hollow sphere with an inner core: a ray exits the wall, crosses the air gap and
    // re-enters solid, which is reported as void cells.
    let mut hollow = hollow_doc(32.0);
    let opts = ThicknessOptions {
        min_thickness: 0.5,
        cavity_threshold: 1.0,
        max_regions: 8,
        rays: 5,
        cone_deg: 30.0,
    };
    let report = hollow.thickness_check(&opts, false).unwrap();
    assert!(report.cells_checked > 100, "cells {}", report.cells_checked);
    assert!(report.thin_cells > 0, "0.1 wall is thin: {report:?}");
    assert!(
        report.void_cells > 50,
        "air gap and inner core give void cells: {} of {}",
        report.void_cells,
        report.cells_checked
    );
    assert!(report.void_cells <= report.cells_checked);
    // Rays = 1 along the normal sees the same gap and core on this symmetric shape.
    let one = ThicknessOptions {
        rays: 1,
        cone_deg: 0.0,
        ..opts.clone()
    };
    let r_one = hollow.thickness_check(&one, false).unwrap();
    assert!(
        r_one.void_cells > 50,
        "normal ray re-enters solid: {}",
        r_one.void_cells
    );
}
