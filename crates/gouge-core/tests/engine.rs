//! Core engine tests: volume, brushes, symmetry, masks, undo/redo, remesh, file format.

use glam::Vec3;
use gouge_core::brush::BrushKind;
use gouge_core::{build_shape, load_doc, save_doc, BrushParams, Falloff, SculptDoc, BAND};
use std::path::PathBuf;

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

fn tmp_path(name: &str) -> PathBuf {
    let mut p = std::env::temp_dir();
    p.push(format!("gouge-test-{}-{name}", std::process::id()));
    p
}

#[test]
fn volume_stores_only_the_surface_band() {
    let vol = build_shape("sphere", 64.0).unwrap();
    let st = vol.stats();
    // The band is a shell: active blocks must be far fewer than the full 32-radius cube.
    assert!(
        st.active_blocks > 100,
        "too few active blocks: {}",
        st.active_blocks
    );
    assert!(
        st.active_blocks < 20_000,
        "active blocks should be sparse, got {}",
        st.active_blocks
    );
    assert!(
        st.solid_blocks > 0,
        "interior blocks must be tracked as solid"
    );
    assert!(st.memory_bytes > 0);
    // Deep inside and far outside are implicit +-BAND.
    assert_eq!(vol.sample_world(Vec3::ZERO), -BAND / 64.0);
    assert_eq!(vol.sample_world(Vec3::new(2.0, 0.0, 0.0)), BAND / 64.0);
    // On the surface the field is close to zero.
    assert!(vol.sample_world(Vec3::new(0.5, 0.0, 0.0)).abs() < 0.02);
}

#[test]
fn snap_projects_onto_surface() {
    let doc = sphere_doc(64.0);
    let p = doc.snap(Vec3::new(0.54, 0.0, 0.0));
    assert!((p.length() - 0.5).abs() < 0.01, "snapped to {p:?}");
    // A point far outside the band cannot snap and is returned unchanged.
    let far = Vec3::new(3.0, 0.0, 0.0);
    assert_eq!(doc.snap(far), far);
}

#[test]
fn draw_adds_material_and_undo_redo_restore_exactly() {
    let mut doc = sphere_doc(48.0);
    let before = gouge_core::fileio::to_bytes(&doc);
    let p = Vec3::new(0.5, 0.0, 0.0);
    let stats = doc
        .apply_stroke(&brush(BrushKind::Draw, 0.12, 0.7), &[p])
        .unwrap();
    assert!(stats.dabs >= 1 && stats.blocks_changed > 0);
    assert!(
        doc.volume.sample_world(Vec3::new(0.55, 0.0, 0.0)) < 0.0,
        "surface should grow outward"
    );
    assert!(doc.can_undo() && !doc.can_redo());

    let after = gouge_core::fileio::to_bytes(&doc);
    assert_ne!(before, after);

    assert_eq!(doc.undo().as_deref(), Some("draw"));
    assert_eq!(
        gouge_core::fileio::to_bytes(&doc),
        before,
        "undo must restore exact state"
    );
    assert!(doc.can_redo());

    assert_eq!(doc.redo().as_deref(), Some("draw"));
    assert_eq!(
        gouge_core::fileio::to_bytes(&doc),
        after,
        "redo must restore exact state"
    );
    assert!(!doc.can_redo());

    // A new edit clears the redo stack.
    doc.undo();
    doc.apply_stroke(
        &brush(BrushKind::Inflate, 0.1, 0.4),
        &[Vec3::new(0.0, 0.5, 0.0)],
    )
    .unwrap();
    assert!(!doc.can_redo());
}

#[test]
fn undo_restores_multiple_steps_in_order() {
    let mut doc = sphere_doc(40.0);
    let s0 = gouge_core::fileio::to_bytes(&doc);
    doc.apply_stroke(
        &brush(BrushKind::Draw, 0.1, 0.6),
        &[Vec3::new(0.5, 0.0, 0.0)],
    )
    .unwrap();
    let s1 = gouge_core::fileio::to_bytes(&doc);
    doc.apply_stroke(
        &brush(BrushKind::Draw, 0.1, 0.6),
        &[Vec3::new(0.0, 0.5, 0.0), Vec3::new(0.0, 0.45, 0.2)],
    )
    .unwrap();
    let s2 = gouge_core::fileio::to_bytes(&doc);
    assert_ne!(s0, s1);
    assert_ne!(s1, s2);
    assert_eq!(doc.undo_depth(), 2);
    doc.undo();
    assert_eq!(gouge_core::fileio::to_bytes(&doc), s1);
    doc.undo();
    assert_eq!(gouge_core::fileio::to_bytes(&doc), s0);
    assert!(doc.undo().is_none());
    doc.redo();
    assert_eq!(gouge_core::fileio::to_bytes(&doc), s1);
    doc.redo();
    assert_eq!(gouge_core::fileio::to_bytes(&doc), s2);
}

#[test]
fn inflate_pushes_the_surface_outward() {
    let mut doc = sphere_doc(48.0);
    let p = Vec3::new(0.5, 0.0, 0.0);
    let outer = Vec3::new(0.53, 0.0, 0.0);
    let f_before = doc.volume.sample_world(outer);
    assert!(f_before > 0.0);
    doc.apply_stroke(&brush(BrushKind::Inflate, 0.15, 0.9), &[p])
        .unwrap();
    let f_after = doc.volume.sample_world(outer);
    assert!(
        f_after < f_before,
        "inflate must lower the field outside the surface"
    );
    // Mirror side is untouched without symmetry.
    assert!(doc.volume.sample_world(Vec3::new(-0.53, 0.0, 0.0)) > 0.0);
}

#[test]
fn symmetry_x_mirrors_strokes() {
    let mut doc = sphere_doc(48.0);
    doc.symmetry_x = true;
    let right = Vec3::new(0.53, 0.0, 0.0);
    let left = Vec3::new(-0.53, 0.0, 0.0);
    let before = doc.volume.sample_world(right);
    let mut p = brush(BrushKind::Inflate, 0.15, 0.9);
    p.symmetry_x = true;
    doc.apply_stroke(&p, &[Vec3::new(0.5, 0.0, 0.0)]).unwrap();
    let r = doc.volume.sample_world(right);
    let l = doc.volume.sample_world(left);
    assert!(r < before - 0.01, "right side changed: {before} -> {r}");
    assert!((r - l).abs() < 0.01, "mirror sides must match: {r} vs {l}");
    // A stroke on the mirror plane itself must not double-apply.
    let mut a = sphere_doc(48.0);
    let mut b = sphere_doc(48.0);
    a.symmetry_x = true;
    b.symmetry_x = false;
    let mut sym_draw = brush(BrushKind::Draw, 0.12, 0.8);
    sym_draw.symmetry_x = true;
    a.apply_stroke(&sym_draw, &[Vec3::new(0.0, 0.5, 0.0)])
        .unwrap();
    b.apply_stroke(
        &brush(BrushKind::Draw, 0.12, 0.8),
        &[Vec3::new(0.0, 0.5, 0.0)],
    )
    .unwrap();
    let fa = a.volume.sample_world(Vec3::new(0.0, 0.53, 0.0));
    let fb = b.volume.sample_world(Vec3::new(0.0, 0.53, 0.0));
    assert!(
        (fa - fb).abs() < 1e-4,
        "centre stroke doubled: {fa} vs {fb}"
    );
}

#[test]
fn grab_moves_material_with_the_drag() {
    let mut doc = sphere_doc(48.0);
    let probe = Vec3::new(0.56, 0.0, 0.0);
    let f_before = doc.volume.sample_world(probe);
    assert!(f_before > 0.0, "probe starts outside: {f_before}");
    let params = brush(BrushKind::Grab, 0.2, 1.0);
    doc.apply_stroke(
        &params,
        &[Vec3::new(0.5, 0.0, 0.0), Vec3::new(0.66, 0.0, 0.0)],
    )
    .unwrap();
    let f_after = doc.volume.sample_world(probe);
    assert!(
        f_after < 0.0,
        "grab should pull the surface over the probe: f={f_after}"
    );
    // The far side of the brush is not moved.
    assert!(doc.volume.sample_world(Vec3::new(0.75, 0.0, 0.0)) > 0.0);
}

#[test]
fn smooth_reduces_field_variation_and_flatten_planes_a_bump() {
    let mut doc = sphere_doc(48.0);
    // Build a bump.
    doc.apply_stroke(
        &brush(BrushKind::Draw, 0.12, 0.9),
        &[Vec3::new(0.5, 0.0, 0.0)],
    )
    .unwrap();
    let probe = Vec3::new(0.555, 0.0, 0.0);
    let bump = doc.volume.sample_world(probe);
    assert!(bump < 0.0, "bump should stick out: {bump}");
    doc.apply_stroke(
        &brush(BrushKind::Smooth, 0.2, 1.0),
        &[Vec3::new(0.52, 0.0, 0.0)],
    )
    .unwrap();
    let smoothed = doc.volume.sample_world(probe);
    assert!(
        smoothed > bump,
        "smooth should lower the bump top: {bump} -> {smoothed}"
    );

    // Flatten pulls the surface toward the tangent plane at the brush centre.
    let mut doc = sphere_doc(48.0);
    doc.apply_stroke(
        &brush(BrushKind::Draw, 0.12, 0.9),
        &[Vec3::new(0.5, 0.0, 0.0)],
    )
    .unwrap();
    let top = doc.volume.sample_world(probe);
    assert!(top < 0.0, "bump before flatten: {top}");
    doc.apply_stroke(
        &brush(BrushKind::Flatten, 0.2, 1.0),
        &[Vec3::new(0.555, 0.0, 0.0)],
    )
    .unwrap();
    let flat = doc.volume.sample_world(probe);
    assert!(
        flat > top,
        "flatten should cut the bump toward the plane: {top} -> {flat}"
    );
}

#[test]
fn pinch_pulls_surface_toward_the_brush_centre() {
    let mut doc = sphere_doc(48.0);
    let off_axis = Vec3::new(0.48, 0.14, 0.0);
    let f_before = doc.volume.sample_world(off_axis);
    assert!(f_before > 0.0);
    let params = brush(BrushKind::Pinch, 0.2, 1.0);
    doc.apply_stroke(&params, &[Vec3::new(0.5, 0.0, 0.0)])
        .unwrap();
    let f_after = doc.volume.sample_world(off_axis);
    assert!(
        f_after < f_before,
        "pinch should pull material toward the centre: {f_before} -> {f_after}"
    );
}

#[test]
fn mask_protects_area_until_unmasked() {
    let mut doc = sphere_doc(48.0);
    let target = Vec3::new(0.5, 0.0, 0.0);
    doc.apply_stroke(&brush(BrushKind::Mask, 0.15, 1.0), &[target])
        .unwrap();
    assert!(doc.volume.mask_block_count() > 0);
    let before = gouge_core::fileio::to_bytes(&doc);
    doc.apply_stroke(&brush(BrushKind::Draw, 0.12, 0.9), &[target])
        .unwrap();
    doc.apply_stroke(&brush(BrushKind::Inflate, 0.15, 0.9), &[target])
        .unwrap();
    let after_protected = gouge_core::fileio::to_bytes(&doc);
    // The masked area is unchanged: only the drag/other ops would differ. Compare the field.
    let mut reference = SculptDoc::new("test", build_shape("sphere", 48.0).unwrap());
    reference
        .apply_stroke(&brush(BrushKind::Mask, 0.15, 1.0), &[target])
        .unwrap();
    assert_eq!(before, gouge_core::fileio::to_bytes(&reference));
    let field = doc.volume.sample_world(Vec3::new(0.52, 0.0, 0.0));
    assert!(
        field > 0.0,
        "protected surface must not move outward: {field}"
    );
    let _ = after_protected;

    // Unmask clears protection, then the brush works again.
    doc.apply_stroke(&brush(BrushKind::Unmask, 0.2, 1.0), &[target])
        .unwrap();
    doc.apply_stroke(&brush(BrushKind::Draw, 0.12, 0.9), &[target])
        .unwrap();
    assert!(doc.volume.sample_world(Vec3::new(0.54, 0.0, 0.0)) < 0.0);
    // Mask edits are undoable.
    let mut doc2 = sphere_doc(32.0);
    doc2.apply_stroke(
        &brush(BrushKind::Mask, 0.15, 1.0),
        &[Vec3::new(0.5, 0.0, 0.0)],
    )
    .unwrap();
    assert!(doc2.volume.mask_block_count() > 0);
    doc2.undo();
    assert_eq!(doc2.volume.mask_block_count(), 0);
}

#[test]
fn remesh_keeps_the_shape_and_resolution_changes() {
    let mut doc = sphere_doc(32.0);
    let before = doc.volume.stats();
    // Upsample 32 -> 64.
    let stats = doc.remesh(64.0).unwrap();
    assert_eq!(stats.new_res, 64.0);
    assert_eq!(doc.volume.res, 64.0);
    assert!(doc.volume.block_count() > before.active_blocks);
    assert!(doc.volume.sample_world(Vec3::new(0.5, 0.0, 0.0)).abs() < 0.03);
    assert!(doc.volume.sample_world(Vec3::new(0.0, 0.0, 0.0)) < -0.04);
    assert!(doc.volume.sample_world(Vec3::new(0.6, 0.0, 0.0)) > 0.03);
    // Downsample 64 -> 24 keeps the shape too.
    doc.remesh(24.0).unwrap();
    assert_eq!(doc.volume.res, 24.0);
    assert!(doc.volume.sample_world(Vec3::new(0.5, 0.0, 0.0)).abs() < 0.05);
    assert!(doc.volume.sample_world(Vec3::new(0.0, 0.0, 0.0)) < -0.03);
    // Undo remesh restores the previous resolution and data.
    doc.undo();
    assert_eq!(doc.volume.res, 64.0);
    doc.undo();
    assert_eq!(doc.volume.res, 32.0);
}

#[test]
fn remesh_preserves_sculpted_detail() {
    let mut doc = sphere_doc(40.0);
    doc.apply_stroke(
        &brush(BrushKind::Draw, 0.15, 0.9),
        &[Vec3::new(0.5, 0.0, 0.0)],
    )
    .unwrap();
    let probe = Vec3::new(0.545, 0.0, 0.0);
    let bump = doc.volume.sample_world(probe);
    assert!(bump < 0.0, "bump before remesh: {bump}");
    doc.remesh(80.0).unwrap();
    let bump_hi = doc.volume.sample_world(probe);
    assert!(bump_hi < 0.0, "bump survives remesh: {bump_hi}");
    assert!(
        (bump_hi - bump).abs() < 0.06,
        "bump depth changed: {bump} -> {bump_hi}"
    );
}

#[test]
fn stroke_spec_applies_multiple_strokes() {
    let mut doc = sphere_doc(40.0);
    let spec: gouge_core::StrokeSpec = serde_json::from_str(
        r#"{
            "brush": "draw",
            "radius": 0.12,
            "strength": 0.7,
            "falloff": "smooth",
            "spacing": 0.25,
            "symmetry_x": true,
            "strokes": [
                {"points": [[0.5, 0.0, 0.0], [0.45, 0.2, 0.1]]},
                {"points": [[0.0, 0.5, 0.0]], "brush": "inflate", "radius": 0.1}
            ]
        }"#,
    )
    .unwrap();
    let stats = doc.apply_spec(&spec).unwrap();
    assert_eq!(stats.len(), 2);
    assert_eq!(doc.undo_depth(), 2);
    assert_eq!(stats[0].brush, "draw");
    assert_eq!(stats[1].brush, "inflate");
    // symmetry_x from the spec is applied and then restored on the document.
    assert!(!doc.symmetry_x);
    assert!(doc.volume.sample_world(Vec3::new(-0.54, 0.0, 0.0)) < 0.0);
}

#[test]
fn determinism_identical_inputs_give_identical_documents() {
    let spec: gouge_core::StrokeSpec = serde_json::from_str(
        r#"{
            "brush": "draw", "radius": 0.12, "strength": 0.6, "symmetry_x": true,
            "strokes": [
                {"points": [[0.5, 0.0, 0.0], [0.4, 0.25, 0.15], [0.2, 0.42, 0.2]]},
                {"points": [[0.1, 0.48, 0.1], [0.0, 0.46, 0.2]], "brush": "smooth"}
            ]
        }"#,
    )
    .unwrap();
    let mut a = sphere_doc(48.0);
    let mut b = sphere_doc(48.0);
    a.apply_spec(&spec).unwrap();
    b.apply_spec(&spec).unwrap();
    assert!(gouge_core::fileio::to_bytes(&a) == gouge_core::fileio::to_bytes(&b));
    a.remesh(56.0).unwrap();
    b.remesh(56.0).unwrap();
    assert!(gouge_core::fileio::to_bytes(&a) == gouge_core::fileio::to_bytes(&b));
}

#[test]
fn gouge_file_round_trip() {
    let mut doc = sphere_doc(32.0);
    doc.name = "round trip".to_owned();
    doc.symmetry_x = true;
    doc.apply_stroke(
        &brush(BrushKind::Draw, 0.12, 0.7),
        &[Vec3::new(0.5, 0.0, 0.0)],
    )
    .unwrap();
    doc.apply_stroke(
        &brush(BrushKind::Mask, 0.1, 1.0),
        &[Vec3::new(0.45, 0.1, 0.0)],
    )
    .unwrap();
    let path = tmp_path("roundtrip.gouge");
    let bytes = save_doc(&doc, &path).unwrap();
    assert_eq!(bytes, std::fs::metadata(&path).unwrap().len());
    let loaded = load_doc(&path).unwrap();
    assert_eq!(loaded.name, "round trip");
    assert!(loaded.symmetry_x);
    assert_eq!(
        gouge_core::fileio::to_bytes(&loaded),
        gouge_core::fileio::to_bytes(&doc)
    );
    let _ = std::fs::remove_file(&path);
    assert!(load_doc(&tmp_path("missing.gouge")).is_err());
    assert!(gouge_core::fileio::from_bytes(b"not a gouge file").is_err());
}

#[test]
fn starter_shapes_build() {
    for name in gouge_core::SHAPE_NAMES {
        let vol = build_shape(name, 24.0).unwrap();
        assert!(vol.block_count() > 20, "{name} has too few blocks");
        assert!(vol.bounds().is_some());
    }
    assert!(build_shape("teapot", 24.0).is_err());
}
