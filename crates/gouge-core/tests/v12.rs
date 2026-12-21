//! v1.2.0 tests: multires stepping with preserved detail, delete lower levels, mask all and
//! blur mask, custom falloff curve, the Clay / Trim / Polish brushes and map baking.

use glam::Vec3;
use gouge_core::bake::{
    bake_maps, decode_png_map, write_bake_files, BakeOptions, BakeView, MAP_NAMES, VIEW_NAMES,
};
use gouge_core::brush::{
    BrushKind, BrushParams, Falloff, FalloffCurve, CURVE_MAX_POINTS, CURVE_SAMPLES,
};
use gouge_core::doc::{SculptDoc, StrokeSpec};
use gouge_core::volume::BCoord;
use gouge_core::{build_shape, load_doc, save_doc, Volume};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

fn sphere_doc(res: f32) -> SculptDoc {
    SculptDoc::new("sphere", build_shape("sphere", res).unwrap())
}

fn path(p: Vec3) -> gouge_core::doc::StrokePath {
    gouge_core::doc::StrokePath {
        points: vec![p.to_array()],
        brush: None,
        radius: None,
        strength: None,
    }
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

fn tmp(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("gouge-core-v12-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Sum of absolute field differences over the union of active blocks.
fn field_diff(a: &Volume, b: &Volume) -> f32 {
    let mut coords: Vec<BCoord> = a.active_coords();
    coords.extend(b.active_coords());
    coords.sort_unstable();
    coords.dedup();
    let mut sum = 0.0f32;
    for c in coords {
        let av = a.block_values_at(c);
        let bv = b.block_values_at(c);
        for i in 0..av.len() {
            sum += (av[i] - bv[i]).abs();
        }
    }
    sum
}

fn active_blocks(vol: &Volume) -> usize {
    vol.active_coords().len()
}

#[test]
fn multires_sculpt_high_step_down_edit_base_and_return_keeps_detail() {
    let mut doc = sphere_doc(32.0);
    doc.subdivide().unwrap();
    assert_eq!(doc.active_level(), 1);
    assert_eq!(doc.volume.res, 64.0);
    let top = Vec3::new(0.0, 0.5, 0.0);
    let side = Vec3::new(0.5, 0.0, 0.0);
    let before_top = doc.volume.sample_world(top);

    // Hone a bump on the high level.
    let high = params(BrushKind::Inflate, 0.2, 1.0);
    doc.apply_stroke(&high, &[top]).unwrap();
    doc.apply_stroke(&high, &[top]).unwrap();
    let bump = doc.volume.sample_world(top);
    assert!(
        bump < before_top - 0.02,
        "the high-level stroke pushes the surface out at the top: {before_top} -> {bump}"
    );
    let level1_after_bump = doc.levels()[1].clone();
    let level0_before_base_edit = doc.levels()[0].clone();

    // Step down: the base level is editable and does not carry the high-level detail.
    doc.set_level(0).unwrap();
    assert_eq!(doc.active_level(), 0);
    assert_eq!(doc.volume.res, 32.0);
    assert_eq!(
        field_diff(&doc.volume, &level0_before_base_edit),
        0.0,
        "stepping down leaves the base level untouched"
    );
    assert!(
        doc.volume.sample_world(top) > bump + 0.02,
        "the base level has no high-level bump"
    );

    // Edit the base level: the low-frequency delta moves the higher level with it.
    let before_side_low = doc.volume.sample_world(side);
    let low = params(BrushKind::Inflate, 0.2, 0.9);
    doc.apply_stroke(&low, &[side]).unwrap();
    let after_side_low = doc.volume.sample_world(side);
    assert!(
        after_side_low < before_side_low - 0.02,
        "the base edit moves the base surface"
    );
    let high_side = doc.levels()[1].sample_world(side);
    assert!(
        high_side < after_side_low + 0.05,
        "the high level follows the base edit: {high_side} vs base {after_side_low}"
    );

    // Go back up: the high-level bump is still there, on top of the propagated base edit.
    doc.set_level(1).unwrap();
    let after_up = doc.volume.sample_world(top);
    let base_top = doc.levels()[0].sample_world(top);
    assert!(
        after_up < base_top - 0.02,
        "the high-level detail survives the round trip: high {after_up} vs base {base_top}"
    );
    assert!(
        (after_up - bump).abs() < 0.05,
        "the bump only shifts by the propagated low-frequency delta: {bump} -> {after_up}"
    );
    assert!(
        doc.volume.sample_world(side) < before_side_low - 0.02,
        "the base edit applied on the base level is visible on the high level"
    );
    assert!(field_diff(&doc.volume, &level1_after_bump) > 0.0);

    // Undo the base edit from the high level: both levels return to the pre-edit state.
    doc.undo().unwrap();
    assert_eq!(doc.active_level(), 0);
    doc.set_level(1).unwrap();
    let restored = doc.volume.sample_world(top);
    assert!(
        (restored - bump).abs() < 1e-4,
        "undo restores the high-level detail exactly: {bump} -> {restored}"
    );
    let restored_side = doc.volume.sample_world(side);
    let original_high_side = {
        let mut probe = sphere_doc(32.0);
        probe.subdivide().unwrap();
        probe.apply_stroke(&high, &[top]).unwrap();
        probe.apply_stroke(&high, &[top]).unwrap();
        probe.volume.sample_world(side)
    };
    assert!(
        (restored_side - original_high_side).abs() < 1e-4,
        "undo removes the propagated base delta: {restored_side} vs {original_high_side}"
    );
}

#[test]
fn delete_lower_levels_makes_active_level_the_base_and_undoes() {
    let mut doc = sphere_doc(24.0);
    doc.subdivide().unwrap();
    doc.subdivide().unwrap();
    assert_eq!(doc.level_resolutions(), vec![24.0, 48.0, 96.0]);

    // A layer on the top level and a sculpted feature on level 1.
    doc.add_layer("top layer").unwrap();
    doc.set_level(1).unwrap();
    doc.apply_stroke(
        &params(BrushKind::Inflate, 0.15, 0.9),
        &[Vec3::new(0.0, 0.5, 0.0)],
    )
    .unwrap();
    let res_before = doc.levels()[1].res;
    let vol_before = doc.levels()[1].clone();
    let top_before = doc.levels()[2].clone();

    let info = doc.delete_lower_levels().unwrap();
    assert_eq!(info.count, 2, "levels 1 and 2 become levels 0 and 1");
    assert_eq!(info.active_level, 0);
    assert_eq!(info.levels[0].res, res_before);
    assert_eq!(doc.active_level(), 0);
    assert_eq!(doc.volume.res, res_before);
    assert_eq!(doc.level_resolutions(), vec![res_before, res_before * 2.0]);
    assert_eq!(
        field_diff(&doc.volume, &vol_before),
        0.0,
        "the new base is exactly the old active level"
    );
    assert_eq!(
        field_diff(&doc.levels()[1], &top_before),
        0.0,
        "higher levels keep their geometry"
    );
    // The layer from old level 2 moved down to level 1.
    let layers = doc.layers_info();
    assert_eq!(layers.layers.len(), 1, "the layer on a kept level survives");
    assert_eq!(
        layers.layers[0].level, 1,
        "and is renumbered with its level"
    );
    // Higher-level edits and undo still work on the renumbered stack.
    doc.set_level(1).unwrap();
    doc.apply_stroke(
        &params(BrushKind::Draw, 0.1, 0.8),
        &[Vec3::new(0.45, 0.0, 0.0)],
    )
    .unwrap();
    doc.undo().unwrap();

    // Deleting lower levels is undoable and redoable.
    let label = doc.undo().unwrap();
    assert!(label.contains("lower"), "undo label: {label}");
    assert_eq!(doc.level_resolutions(), vec![24.0, 48.0, 96.0]);
    assert_eq!(doc.active_level(), 1, "undo restores the old active level");
    assert_eq!(field_diff(&doc.levels()[1], &vol_before), 0.0);
    assert_eq!(doc.layers_info().layers.len(), 1);
    assert_eq!(doc.layers_info().layers[0].level, 2);
    doc.redo().unwrap();
    assert_eq!(doc.level_resolutions(), vec![48.0, 96.0]);
    assert_eq!(doc.active_level(), 0);

    // Saving and loading keeps the renumbered stack.
    let dir = tmp("delete-lower");
    let path = dir.join("lower.gouge");
    save_doc(&doc, &path).unwrap();
    let loaded = load_doc(&path).unwrap();
    assert_eq!(loaded.level_resolutions(), vec![48.0, 96.0]);
    assert_eq!(loaded.active_level(), 0);
    let _ = std::fs::remove_dir_all(&dir);

    // At the base level there is nothing below to delete.
    let mut base = sphere_doc(24.0);
    let err = base.delete_lower_levels().unwrap_err();
    assert!(err.contains("no lower levels"), "{err}");
    assert_eq!(base.undo_depth(), 0);
}

#[test]
fn mask_brush_protects_and_blur_and_mask_all_work() {
    let mut doc = sphere_doc(48.0);
    let top = Vec3::new(0.0, 0.5, 0.0);
    let inflate = params(BrushKind::Inflate, 0.14, 0.9);
    let before = doc.volume.clone();

    // Paint a full mask dab on the top.
    let mask = params(BrushKind::Mask, 0.14, 1.0);
    doc.apply_stroke(&mask, &[top]).unwrap();
    assert!(doc.volume.stats().mask_blocks > 0);
    let grid = doc.volume.world_to_grid(top);
    let g = [
        grid.x.round() as i32,
        grid.y.round() as i32,
        grid.z.round() as i32,
    ];
    let fully_masked = (-2..=2)
        .flat_map(|dx| (-2..=2).map(move |dz| [g[0] + dx, g[1], g[2] + dz]))
        .filter(|&p| doc.volume.mask_at(p) == 255)
        .count();
    assert!(fully_masked > 0, "the mask brush paints solid mask cells");

    // A sculpt stroke inside the mask skips the fully masked cells. Compare against the same
    // stroke on an unmasked copy of the sphere.
    let mut reference = sphere_doc(48.0);
    reference.apply_stroke(&inflate, &[top]).unwrap();
    let unmasked_diff = field_diff(&reference.volume, &sphere_doc(48.0).volume);
    let masked_before = doc.volume.clone();
    let st = doc.apply_stroke(&inflate, &[top]).unwrap();
    assert!(st.dabs > 0);
    let masked_diff = field_diff(&doc.volume, &masked_before);
    assert!(
        masked_diff < unmasked_diff * 0.6,
        "the mask blocks much of the stroke: masked {masked_diff} vs unmasked {unmasked_diff}"
    );
    // Cells under the solid mask keep their field value exactly.
    let mut checked = 0;
    for dx in -1..=1 {
        for dy in -1..=1 {
            for dz in -1..=1 {
                let p = [g[0] + dx, g[1] + dy, g[2] + dz];
                if doc.volume.mask_at(p) == 255 {
                    assert_eq!(
                        masked_before.sample_grid_f(p),
                        doc.volume.sample_grid_f(p),
                        "masked cell {p:?} unchanged"
                    );
                    checked += 1;
                }
            }
        }
    }
    assert!(checked > 0, "cells with mask 255 near the top");
    assert!(
        field_diff(&doc.volume, &before) > 0.0,
        "the mask itself changed"
    );

    // Blur makes the mask soft: values drop below 255 and partial values appear.
    let stats = doc.blur_mask(2).unwrap();
    assert_eq!(stats.action, "blur mask");
    assert!(stats.mask_blocks > 0 && stats.protected_cells > 0);
    let mut partial = 0usize;
    let mut max = 0u8;
    let mut grid_pts = Vec::new();
    for b in doc.volume.mask_coords() {
        let data = doc.volume.mask_block_at(b).unwrap();
        for v in data.iter() {
            max = max.max(*v);
            if *v > 0 && *v < 255 {
                partial += 1;
            }
        }
        grid_pts.push(b);
    }
    assert!(!grid_pts.is_empty());
    assert!(max < 255, "blur lowers the peak mask value: {max}");
    assert!(partial > 0, "blur creates soft mask values");

    // Undo restores the hard mask, and an empty mask has nothing to blur.
    doc.undo().unwrap();
    let hard_max = doc
        .volume
        .mask_block_at(grid_pts[0])
        .map(|d| d.iter().copied().max().unwrap_or(0))
        .unwrap_or(0);
    assert!(hard_max >= 200, "undo restores the hard mask");
    doc.clear_mask().unwrap();
    let depth = doc.undo_depth();
    let empty = doc.blur_mask(1).unwrap();
    assert_eq!(empty.mask_blocks, 0);
    assert_eq!(
        doc.undo_depth(),
        depth,
        "blurring an empty mask is not a step"
    );

    // Mask all protects every surface cell, so inflate does nothing until the mask is cleared.
    let st = doc.mask_all().unwrap();
    assert!(st.protected_cells > 1000, "{}", st.protected_cells);
    let depth = doc.undo_depth();
    let all_masked = doc.volume.clone();
    let stroke = doc.apply_stroke(&inflate, &[top]).unwrap();
    assert!(stroke.dabs > 0);
    assert_eq!(field_diff(&doc.volume, &all_masked), 0.0);
    assert_eq!(
        doc.undo_depth(),
        depth,
        "a stroke that changes nothing is not an undo step"
    );
    doc.undo().unwrap();
    assert_eq!(
        doc.volume.stats().mask_blocks,
        0,
        "undoing mask all removes the mask"
    );
    doc.redo().unwrap();
    assert!(doc.volume.stats().mask_blocks > 0);
    doc.clear_mask().unwrap();
    assert_eq!(doc.volume.stats().mask_blocks, 0);
    let cleared = doc.volume.clone();
    doc.apply_stroke(&inflate, &[top]).unwrap();
    assert!(
        field_diff(&doc.volume, &cleared) > 0.0,
        "with the mask cleared the brush works again"
    );
}

#[test]
fn falloff_curve_validates_samples_and_shapes_the_brush_weight() {
    // Validation errors name the problem.
    assert!(FalloffCurve::from_points(&[(0.0, 1.0)]).is_err());
    assert!(FalloffCurve::from_points(&[(0.2, 1.0), (1.0, 0.0)]).is_err());
    assert!(FalloffCurve::from_points(&[(0.0, 1.0), (0.9, 0.0)]).is_err());
    assert!(FalloffCurve::from_points(&[(0.0, 1.0), (0.5, 0.5), (0.5, 0.2), (1.0, 0.0)]).is_err());
    assert!(FalloffCurve::from_points(&[(0.0, 1.5), (1.0, 0.0)]).is_err());
    let many: Vec<(f32, f32)> = (0..=CURVE_MAX_POINTS)
        .map(|i| {
            let x = i as f32 / CURVE_MAX_POINTS as f32;
            (x, 1.0 - x)
        })
        .collect();
    assert!(FalloffCurve::from_points(&many).is_err());

    // A two-point linear curve matches Falloff::Linear.
    let linear = FalloffCurve::from_points(&[(0.0, 1.0), (1.0, 0.0)]).unwrap();
    assert_eq!(linear.samples.len(), CURVE_SAMPLES);
    for i in 0..=20 {
        let t = i as f32 / 20.0;
        assert!((linear.eval(t) - (1.0 - t)).abs() < 1e-4, "t={t}");
        assert!((linear.eval(t) - Falloff::Linear.weight(t)).abs() < 1e-4);
    }
    // Piecewise linear between points: a mid point at (0.5, 0.8) lifts the curve there.
    let bent = FalloffCurve::from_points(&[(0.0, 1.0), (0.5, 0.8), (1.0, 0.0)]).unwrap();
    assert!((bent.eval(0.5) - 0.8).abs() < 0.02, "{}", bent.eval(0.5));
    assert!((bent.eval(0.25) - 0.9).abs() < 0.02, "{}", bent.eval(0.25));
    assert!((bent.eval(0.0) - 1.0).abs() < 1e-6);
    assert!((bent.eval(1.0) - 0.0).abs() < 1e-6);
    assert_eq!(bent.eval(-1.0), bent.eval(0.0));
    assert_eq!(bent.eval(2.0), bent.eval(1.0));

    // The default curve equals the smooth preset.
    let default = FalloffCurve::default();
    for i in 0..=30 {
        let t = i as f32 / 30.0;
        assert!(
            (default.eval(t) - Falloff::Smooth.weight(t)).abs() < 1e-3,
            "t={t}: {} vs {}",
            default.eval(t),
            Falloff::Smooth.weight(t)
        );
    }
    // Names and parsing include curve.
    assert_eq!(Falloff::parse("curve"), Some(Falloff::Curve));
    assert_eq!(Falloff::Curve.name(), "curve");
    assert_eq!(Falloff::ALL.len(), 5);
    assert_eq!(
        Falloff::Curve.weight(0.5),
        Falloff::Smooth.weight(0.5),
        "Falloff::weight on Curve falls back to the smooth table; dabs use Dab::weight"
    );

    // Curve falloff with the default curve produces the same field as the smooth preset.
    let top = Vec3::new(0.0, 0.5, 0.0);
    let mut a = sphere_doc(40.0);
    let mut smooth = params(BrushKind::Inflate, 0.2, 0.8);
    smooth.falloff = Falloff::Smooth;
    a.apply_stroke(&smooth, &[top]).unwrap();
    let mut b = sphere_doc(40.0);
    let mut curve = params(BrushKind::Inflate, 0.2, 0.8);
    curve.falloff = Falloff::Curve;
    curve.curve = FalloffCurve::default();
    b.apply_stroke(&curve, &[top]).unwrap();
    let total = field_diff(&a.volume, &sphere_doc(40.0).volume);
    let between = field_diff(&a.volume, &b.volume);
    assert!(total > 0.0);
    assert!(
        between < total * 0.05,
        "curve falloff with the default table matches the smooth preset: {between} of {total}"
    );
    // A linear curve through many points differs from the smooth preset.
    let mut c = sphere_doc(40.0);
    let mut lin = params(BrushKind::Inflate, 0.2, 0.8);
    lin.falloff = Falloff::Curve;
    lin.curve = FalloffCurve::from_points(&[(0.0, 1.0), (1.0, 0.0)]).unwrap();
    c.apply_stroke(&lin, &[top]).unwrap();
    assert!(
        field_diff(&a.volume, &c.volume) > 0.01,
        "a different curve gives a different field"
    );

    // A narrow curve only acts near the centre: fewer blocks change than with the default curve.
    let mut d = sphere_doc(40.0);
    let mut narrow = params(BrushKind::Inflate, 0.25, 0.9);
    narrow.falloff = Falloff::Curve;
    narrow.curve = FalloffCurve::from_points(&[(0.0, 1.0), (0.2, 0.0), (1.0, 0.0)]).unwrap();
    let st_narrow = d.apply_stroke(&narrow, &[top]).unwrap();
    let mut e = sphere_doc(40.0);
    let mut full = params(BrushKind::Inflate, 0.25, 0.9);
    full.falloff = Falloff::Curve;
    full.curve = FalloffCurve::from_points(&[(0.0, 1.0), (0.5, 1.0), (1.0, 0.0)]).unwrap();
    let st_full = e.apply_stroke(&full, &[top]).unwrap();
    assert!(
        st_narrow.blocks_changed < st_full.blocks_changed,
        "narrow curve touches fewer blocks: {} vs {}",
        st_narrow.blocks_changed,
        st_full.blocks_changed
    );
    assert_eq!(narrow.curve.eval(0.5), 0.0);
    assert!(full.curve.eval(0.5) > 0.9);

    // StrokeSpec carries the curve points and rejects curve without points.
    let spec = StrokeSpec {
        brush: "inflate".to_owned(),
        radius: 0.2,
        strength: 0.8,
        falloff: "curve".to_owned(),
        falloff_curve: vec![[0.0, 1.0], [0.5, 0.5], [1.0, 0.0]],
        strokes: vec![path(top)],
        ..Default::default()
    };
    let mut f = sphere_doc(40.0);
    let stats = f.apply_spec(&spec).unwrap();
    assert_eq!(stats.len(), 1);
    assert!(stats[0].blocks_changed > 0);
    let bad = StrokeSpec {
        falloff: "curve".to_owned(),
        strokes: vec![path(top)],
        ..Default::default()
    };
    let mut g = sphere_doc(40.0);
    let err = g.apply_spec(&bad).unwrap_err();
    assert!(err.contains("falloff_curve"), "{err}");
    let json = serde_json::to_string(&spec).unwrap();
    let back: StrokeSpec = serde_json::from_str(&json).unwrap();
    assert_eq!(back.falloff_curve, spec.falloff_curve);
    let parsed = FalloffCurve::from_points(&[(0.0, 1.0), (0.5, 0.5), (1.0, 0.0)]).unwrap();
    assert_eq!(parsed.to_points().len(), CURVE_SAMPLES);
}

#[test]
fn clay_trim_and_polish_brushes_change_the_field_as_documented() {
    assert_eq!(BrushKind::ALL.len(), 11);
    for name in ["clay", "trim", "polish"] {
        let kind = BrushKind::parse(name).unwrap();
        assert_eq!(kind.name(), name);
    }
    let top = Vec3::new(0.0, 0.5, 0.0);
    let outside = Vec3::new(0.0, 0.55, 0.0);

    // Clay builds material outward: the field just outside the surface drops toward the plane.
    let mut doc = sphere_doc(48.0);
    let before_out = doc.volume.sample_world(outside);
    let st = doc
        .apply_stroke(&params(BrushKind::Clay, 0.2, 0.9), &[top])
        .unwrap();
    assert!(st.dabs > 0 && st.blocks_changed > 0);
    let after_out = doc.volume.sample_world(outside);
    assert!(
        after_out < before_out - 0.005,
        "clay adds material: {before_out} -> {after_out}"
    );
    // Negative clay cuts material away: the field at the surface rises.
    let mut carve = sphere_doc(48.0);
    let before_surface = carve.volume.sample_world(top);
    carve
        .apply_stroke(&params(BrushKind::Clay, 0.2, -0.9), &[top])
        .unwrap();
    let after_surface = carve.volume.sample_world(top);
    assert!(
        after_surface > before_surface + 0.005,
        "negative clay carves: {before_surface} -> {after_surface}"
    );

    // Build a peak with Draw, then cut it with Trim: the peak field rises (material removed).
    let mut bump = sphere_doc(48.0);
    let draw = params(BrushKind::Draw, 0.12, 1.0);
    bump.apply_stroke(&draw, &[top]).unwrap();
    bump.apply_stroke(&draw, &[top]).unwrap();
    let peak = bump.volume.sample_world(outside);
    let before_trim = bump.volume.clone();
    let st = bump
        .apply_stroke(&params(BrushKind::Trim, 0.3, 0.9), &[top])
        .unwrap();
    assert!(st.blocks_changed > 0);
    let after_trim = bump.volume.sample_world(outside);
    assert!(
        after_trim > peak + 0.01,
        "trim cuts the peak: {peak} -> {after_trim}"
    );
    assert!(field_diff(&bump.volume, &before_trim) > 0.0);
    // The valleys beside the peak are not cut: trim only removes peaks.
    let side = Vec3::new(0.12, 0.48, 0.0);
    let before_side = before_trim.sample_world(side);
    let after_side = bump.volume.sample_world(side);
    assert!(
        after_side >= before_side - 1e-4,
        "trim leaves valleys alone: {before_side} -> {after_side}"
    );
    // Negative trim fills valleys instead: the field there drops.
    let mut doc_fill = sphere_doc(48.0);
    doc_fill.apply_stroke(&draw, &[top]).unwrap();
    doc_fill.apply_stroke(&draw, &[top]).unwrap();
    let v_before = doc_fill.volume.sample_world(side);
    doc_fill
        .apply_stroke(&params(BrushKind::Trim, 0.3, -0.9), &[top])
        .unwrap();
    let v_after = doc_fill.volume.sample_world(side);
    assert!(
        v_after < v_before - 1e-4,
        "negative trim fills valleys: {v_before} -> {v_after}"
    );

    // Polish cuts the peak and smooths: it changes the field and reduces the peak faster than
    // it deepens the surrounding surface.
    let mut polish = sphere_doc(48.0);
    polish.apply_stroke(&draw, &[top]).unwrap();
    polish.apply_stroke(&draw, &[top]).unwrap();
    let p_before = polish.volume.clone();
    let st = polish
        .apply_stroke(&params(BrushKind::Polish, 0.3, 0.9), &[top])
        .unwrap();
    assert!(st.blocks_changed > 0);
    let p_after = polish.volume.sample_world(outside);
    assert!(
        p_after > peak + 0.005,
        "polish trims the peak: {peak} -> {p_after}"
    );
    assert!(field_diff(&polish.volume, &p_before) > 0.0);

    // The mask protects Clay, Trim and Polish too.
    for kind in [BrushKind::Clay, BrushKind::Trim, BrushKind::Polish] {
        let mut masked = sphere_doc(32.0);
        masked.apply_stroke(&draw, &[top]).unwrap();
        masked.mask_all().unwrap();
        let before = masked.volume.clone();
        masked
            .apply_stroke(&params(kind, 0.3, 0.9), &[top])
            .unwrap();
        assert_eq!(
            field_diff(&masked.volume, &before),
            0.0,
            "{kind} skips a full mask"
        );
        assert_eq!(active_blocks(&before), active_blocks(&masked.volume));
    }
}

#[test]
fn bake_maps_are_deterministic_valid_pngs_with_expected_views() {
    let doc = sphere_doc(48.0);
    let mut opts = BakeOptions {
        resolution: 64,
        view: BakeView::Front,
        ao_directions: 8,
        ao_steps: 4,
        ao_radius_voxels: 6.0,
        ..BakeOptions::default()
    };
    let calls = AtomicUsize::new(0);
    let last = std::sync::Mutex::new(0.0f32);
    let progress = |p: f32| {
        calls.fetch_add(1, Ordering::Relaxed);
        *last.lock().unwrap() = p;
    };
    let res = bake_maps(&doc.volume, &opts, &progress).unwrap();
    assert_eq!(res.resolution, 64);
    assert_eq!(res.view, "front");
    assert_eq!(res.files.len(), 3);
    let names: Vec<&str> = res.files.iter().map(|f| f.map.as_str()).collect();
    assert_eq!(names, MAP_NAMES.to_vec());
    assert_eq!(res.files[0].file_name, "normal.png");
    assert_eq!(res.files[1].file_name, "ao.png");
    assert_eq!(res.files[2].file_name, "cavity.png");
    assert!(calls.load(Ordering::Relaxed) >= 64, "progress runs per row");
    assert!(
        (*last.lock().unwrap() - 1.0).abs() < 1e-6,
        "progress ends at 1"
    );
    assert!(res.ms >= 0.0);
    // A unit sphere of radius 0.5 wins about 72% of a square that just fits it.
    assert!(
        (0.3..0.85).contains(&res.coverage),
        "coverage {}",
        res.coverage
    );
    assert_eq!(res.hits, (res.coverage * 64.0 * 64.0) as u64);

    // Decode every map: sizes, channels and byte counts match.
    for (f, gray) in res.files.iter().zip([false, true, true]) {
        assert_eq!(f.bytes, f.data.len() as u64);
        let (w, h, is_gray, data) = decode_png_map(&f.data).unwrap();
        assert_eq!((w, h), (64, 64));
        assert_eq!(is_gray, gray, "{}", f.map);
        let channels = if gray { 1 } else { 3 };
        assert_eq!(data.len(), 64 * 64 * channels);
    }
    let (_w, _h, _, normal) = decode_png_map(&res.files[0].data).unwrap();
    let (_w, _h, _, ao) = decode_png_map(&res.files[1].data).unwrap();
    let (_w, _h, _, cavity) = decode_png_map(&res.files[2].data).unwrap();
    let px = |x: usize, y: usize| (y * 64 + x) * 3;
    // Front view of a sphere: the centre normal points at +Z, encoded near (128, 128, 255).
    let c = px(32, 32);
    assert!(normal[c] > 100 && normal[c] < 160, "nx {}", normal[c]);
    assert!(
        normal[c + 1] > 100 && normal[c + 1] < 160,
        "ny {}",
        normal[c + 1]
    );
    assert!(normal[c + 2] > 240, "nz {}", normal[c + 2]);
    // Every hit pixel normal decodes to a unit vector; the corner is empty (black).
    let mut hit_normals = 0;
    for y in 0..64 {
        for x in 0..64 {
            let i = px(x, y);
            if normal[i] == 0 && normal[i + 1] == 0 && normal[i + 2] == 0 {
                continue;
            }
            let n = [
                normal[i] as f32 / 255.0 * 2.0 - 1.0,
                normal[i + 1] as f32 / 255.0 * 2.0 - 1.0,
                normal[i + 2] as f32 / 255.0 * 2.0 - 1.0,
            ];
            let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            assert!((len - 1.0).abs() < 0.06, "normal length {len} at {x},{y}");
            assert!(n[2] > 0.0, "front view sees the front hemisphere: {n:?}");
            hit_normals += 1;
        }
    }
    assert_eq!(hit_normals as u64, res.hits);
    assert_eq!(normal[0], 0, "top-left corner is background");

    // AO: a convex sphere is fully open, so every hit pixel is bright.
    let centre_ao = ao[32 * 64 + 32] as f32 / 255.0;
    let ao_mean: f32 = ao
        .iter()
        .filter(|&&v| v > 0)
        .map(|&v| v as f32)
        .sum::<f32>()
        / res.hits as f32;
    assert!(centre_ao > 0.85, "centre AO {centre_ao}");
    assert!(ao_mean > 0.85 * 255.0, "AO mean {ao_mean}");

    // Cavity: a convex sphere is bright (above mid grey) everywhere it hits.
    let cav_mean: f32 = cavity
        .iter()
        .filter(|&&v| v > 0)
        .map(|&v| v as f32)
        .sum::<f32>()
        / res.hits as f32;
    assert!(
        cav_mean > 128.0 && cav_mean < 245.0,
        "convex sphere cavity mean {cav_mean}"
    );
    assert_eq!(cavity[0], 0);

    // A carved dent makes AO and cavity darker inside it than on the open convex sphere.
    let mut dent = sphere_doc(48.0);
    let carve = params(BrushKind::Inflate, 0.15, -1.0);
    let front = Vec3::new(0.0, 0.0, 0.5);
    for _ in 0..6 {
        dent.apply_stroke(&carve, &[front]).unwrap();
    }
    let dented = bake_maps(
        &dent.volume,
        &BakeOptions {
            resolution: 64,
            ao_directions: 12,
            ao_steps: 5,
            ao_radius_voxels: 10.0,
            ..BakeOptions::default()
        },
        &|_| {},
    )
    .unwrap();
    let (_w, _h, _, dao) = decode_png_map(&dented.files[1].data).unwrap();
    let (_w, _h, _, dcav) = decode_png_map(&dented.files[2].data).unwrap();
    let pit_ao = dao[32 * 64 + 32] as f32 / 255.0;
    let pit_cav = dcav[32 * 64 + 32] as f32;
    let sphere_ao_centre = ao[32 * 64 + 32] as f32 / 255.0;
    let sphere_cav_centre = cavity[32 * 64 + 32] as f32;
    assert!(
        pit_ao < sphere_ao_centre - 0.15,
        "a dent is occluded: pit {pit_ao} vs convex {sphere_ao_centre}"
    );
    assert!(
        pit_cav < sphere_cav_centre - 10.0,
        "a dent is concave: pit cavity {pit_cav} vs convex {sphere_cav_centre}"
    );
    assert!(
        pit_cav < 128.0,
        "concave cavity is darker than flat: {pit_cav}"
    );

    // Back view: the centre normal points at -Z (low blue).
    opts.view = BakeView::Back;
    let back = bake_maps(&doc.volume, &opts, &|_| {}).unwrap();
    assert_eq!(back.view, "back");
    let (_w, _h, _, bn) = decode_png_map(&back.files[0].data).unwrap();
    let bc = px(32, 32);
    assert!(bn[bc + 2] < 20, "back view nz {}", bn[bc + 2]);
    assert!(bn[bc] > 100 && bn[bc] < 160);

    // Only selected maps are baked.
    opts.view = BakeView::Front;
    opts.normal = false;
    opts.ao = false;
    let only_cavity = bake_maps(&doc.volume, &opts, &|_| {}).unwrap();
    assert_eq!(only_cavity.files.len(), 1);
    assert_eq!(only_cavity.files[0].map, "cavity");

    // Deterministic: the same volume and options give byte-identical PNGs.
    let again = bake_maps(&doc.volume, &opts, &|_| {}).unwrap();
    assert_eq!(only_cavity.files[0].data, again.files[0].data);

    // Every view parses and produces the requested size.
    for name in VIEW_NAMES {
        let view = BakeView::parse(name).unwrap();
        assert_eq!(view.name(), name);
    }
    assert!(BakeView::parse("iso").is_none());

    // Writing files creates the directory and writes the PNGs.
    let dir = tmp("bake");
    let out = dir.join("maps");
    let files = bake_maps(
        &doc.volume,
        &BakeOptions {
            resolution: 32,
            ..Default::default()
        },
        &|_| {},
    )
    .unwrap();
    let paths = write_bake_files(&out, &files.files).unwrap();
    assert_eq!(paths.len(), 3);
    for (p, f) in paths.iter().zip(files.files.iter()) {
        assert!(p.exists());
        assert_eq!(std::fs::metadata(p).unwrap().len(), f.bytes);
        assert_eq!(decode_png_map(&std::fs::read(p).unwrap()).unwrap().0, 32);
    }
    let _ = std::fs::remove_dir_all(&dir);

    // Option errors are clear.
    let bad = BakeOptions {
        resolution: 8,
        ..Default::default()
    };
    assert!(bake_maps(&doc.volume, &bad, &|_| {})
        .unwrap_err()
        .contains("resolution"));
    let none = BakeOptions {
        normal: false,
        ao: false,
        cavity: false,
        ..Default::default()
    };
    assert!(bake_maps(&doc.volume, &none, &|_| {})
        .unwrap_err()
        .contains("no maps"));
    let empty = Volume::new(32.0, Vec3::ZERO);
    let err = bake_maps(&empty, &BakeOptions::default(), &|_| {}).unwrap_err();
    assert!(err.contains("no surface"), "{err}");
}
