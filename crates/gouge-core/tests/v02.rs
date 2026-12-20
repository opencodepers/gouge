//! v0.2.0 engine tests: local undo, stroke sessions, history budget, remesh options and
//! v0.1.0 file compatibility.

use glam::Vec3;
use gouge_core::brush::BrushKind;
use gouge_core::doc::{
    res_for_voxel_mm, voxel_mm_for_res, RemeshOptions, SculptDoc, MIN_HISTORY_BUDGET_BYTES,
    MM_PER_UNIT,
};
use gouge_core::{build_shape, fileio, BrushParams, Falloff, StrokeSpec};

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

fn surface_points(y0: f32, n: usize) -> Vec<Vec3> {
    (0..n)
        .map(|i| {
            let t = -0.25 + 0.5 * i as f32 / (n - 1).max(1) as f32;
            let x = t;
            let y = y0;
            let z = (0.25 - x * x - y * y).max(0.0).sqrt();
            Vec3::new(x, y, z + 0.0)
        })
        .collect()
}

#[test]
fn local_undo_stores_only_touched_blocks_and_replays_exactly() {
    let mut doc = sphere_doc(64.0);
    let pristine = bytes(&doc);
    let volume_bytes = doc.volume.stats().memory_bytes;
    let save_bytes = pristine.len();

    let pts = surface_points(0.05, 12);
    let stats = doc
        .apply_stroke(&brush(BrushKind::Draw, 0.15, 0.7), &pts)
        .unwrap();
    let edited = bytes(&doc);
    assert_ne!(edited, pristine, "stroke must change the field");

    let history = doc.history_bytes();
    assert_eq!(doc.undo_depth(), 1);
    assert!(history > 0);
    assert!(
        history < 4 * 1024 * 1024,
        "one stroke entry should be a few MiB at most, got {history}"
    );
    assert!(
        history * 4 < volume_bytes,
        "local entry {history} should be far smaller than the volume ({volume_bytes})"
    );
    assert!(
        history * 4 < save_bytes,
        "local entry {history} should be far smaller than a full save ({save_bytes})"
    );
    assert!(stats.blocks_changed > 0);

    // Undo restores the exact v0.1.0-equivalent document; redo replays the same dabs.
    assert_eq!(doc.undo().as_deref(), Some("draw"));
    assert_eq!(bytes(&doc), pristine, "undo must restore the exact field");
    assert_eq!(
        doc.history_bytes(),
        history,
        "undo moves the entry, it does not copy it"
    );
    assert_eq!(doc.redo().as_deref(), Some("draw"));
    assert_eq!(bytes(&doc), edited, "redo must give the exact field again");
    assert_eq!(doc.undo_depth(), 1);
    assert_eq!(doc.redo_depth(), 0);
}

#[test]
fn stroke_session_matches_apply_stroke_and_skips_applied_dabs() {
    let pts_full = surface_points(0.0, 9);
    let params = BrushParams {
        symmetry_x: true,
        ..brush(BrushKind::Draw, 0.12, 0.6)
    };
    let mut a = sphere_doc(40.0);
    let mut b = a.clone();
    let start_a = bytes(&a);

    a.apply_stroke(&params, &pts_full).unwrap();

    let mut session = b.begin_stroke(&params, &pts_full[..1]).unwrap();
    let first = b.step_stroke(&mut session, &pts_full[..1]).unwrap();
    assert!(first > 0);
    assert_eq!(session.applied_dabs(), session.dab_count());
    let mut changed = first;
    let mut max_dabs = session.dab_count();
    for i in 2..=pts_full.len() {
        let step = b.step_stroke(&mut session, &pts_full[..i]).unwrap();
        changed += step;
        assert_eq!(session.applied_dabs(), session.dab_count());
        max_dabs = max_dabs.max(session.dab_count());
    }
    // Repeating the same point list applies nothing new.
    assert_eq!(b.step_stroke(&mut session, &pts_full).unwrap(), 0);
    assert!(changed > 0);
    let stats = b.finish_stroke(session, &pts_full);

    assert!(
        bytes(&b) == bytes(&a),
        "session stroke must equal apply_stroke"
    );
    assert_eq!(b.undo_depth(), 1);
    assert!(stats.dabs >= max_dabs, "the tip dab is added on commit");

    // Undo and redo are exact for both paths.
    let mut a2 = a.clone();
    let edited = bytes(&a);
    a2.undo();
    assert_eq!(bytes(&a2), start_a);
    a2.redo();
    assert_eq!(bytes(&a2), edited);
    b.undo();
    assert_eq!(bytes(&b), start_a);
    b.redo();
    assert_eq!(bytes(&b), edited);
}

#[test]
fn history_budget_drops_oldest_entries_and_keeps_the_newest() {
    let mut doc = sphere_doc(40.0);
    let start = bytes(&doc);
    doc.set_history_budget(1);
    assert_eq!(doc.history_budget(), MIN_HISTORY_BUDGET_BYTES);
    doc.set_history_budget(MIN_HISTORY_BUDGET_BYTES);

    let mut labels = Vec::new();
    for i in 0..14 {
        let y = -0.3 + 0.05 * (i % 10) as f32;
        let pts = surface_points(y, 4);
        let kind = if i % 2 == 0 {
            BrushKind::Draw
        } else {
            BrushKind::Inflate
        };
        let s = doc.apply_stroke(&brush(kind, 0.2, 0.5), &pts).unwrap();
        labels.push(s.brush);
        let hb = doc.history_bytes();
        if doc.undo_depth() > 1 {
            assert!(
                hb <= doc.history_budget(),
                "history {hb} exceeds budget {} at step {i}",
                doc.history_budget()
            );
        }
    }
    assert!(doc.undo_depth() >= 1);
    assert!(
        doc.undo_depth() < 14,
        "small budget must drop old entries, depth is {}",
        doc.undo_depth()
    );
    assert_eq!(doc.next_undo_label(), labels.last().map(String::as_str));

    // Every remaining step can be undone, and the oldest kept step is the first one in history.
    let depth = doc.undo_depth();
    let mut undone = 0;
    while doc.undo().is_some() {
        undone += 1;
    }
    assert_eq!(undone, depth);
    assert_ne!(
        bytes(&doc),
        start,
        "dropped entries are gone, so undo stops early"
    );
    assert!(doc.can_redo());
    while doc.redo().is_some() {}
    assert_eq!(doc.undo_depth(), depth);
}

#[test]
fn remesh_options_cover_mm_voxels_smoothing_and_errors() {
    // Unit conversion: 1 world unit = 100 mm.
    assert_eq!(MM_PER_UNIT, 100.0);
    assert!((res_for_voxel_mm(2.0) - 50.0).abs() < 1e-4);
    assert!((voxel_mm_for_res(50.0) - 2.0).abs() < 1e-4);
    assert!((voxel_mm_for_res(res_for_voxel_mm(0.4)) - 0.4).abs() < 1e-3);

    let mut doc = sphere_doc(32.0);
    let before = bytes(&doc);

    assert!(doc.remesh_with(&RemeshOptions::default()).is_err());
    assert!(doc
        .remesh_with(&RemeshOptions {
            res: Some(50.0),
            voxel_size_mm: Some(3.0),
            smooth: 0,
            ..RemeshOptions::default()
        })
        .is_err());
    assert!(doc
        .remesh_with(&RemeshOptions {
            res: None,
            voxel_size_mm: Some(0.0),
            smooth: 0,
            ..RemeshOptions::default()
        })
        .is_err());

    let stats = doc
        .remesh_with(&RemeshOptions {
            res: None,
            voxel_size_mm: Some(2.5),
            smooth: 0,
            ..RemeshOptions::default()
        })
        .unwrap();
    assert_eq!(stats.new_res, 40.0);
    assert!((stats.voxel_size_mm - 2.5).abs() < 1e-4);
    assert_eq!(stats.voxel_size_mm, voxel_mm_for_res(stats.new_res));
    assert_eq!(stats.smooth_passes, 0);
    assert_eq!(stats.old_res, 32.0);
    let from_mm = bytes(&doc);

    // res and voxel_size_mm that agree are accepted.
    let mut doc_agree = sphere_doc(32.0);
    doc_agree
        .remesh_with(&RemeshOptions {
            res: Some(40.0),
            voxel_size_mm: Some(2.5),
            smooth: 0,
            ..RemeshOptions::default()
        })
        .unwrap();
    assert_eq!(bytes(&doc_agree), from_mm);

    // Remesh undo restores the volume exactly; redo gives the same volume again.
    doc.undo();
    assert_eq!(bytes(&doc), before);
    doc.redo();
    assert_eq!(bytes(&doc), from_mm);

    // Smoothing is applied on top of the resample, clamped to 4 passes, and undo/redo replay it.
    let mut plain = sphere_doc(32.0);
    plain.remesh(48.0).unwrap();
    let mut opts0 = sphere_doc(32.0);
    opts0
        .remesh_with(&RemeshOptions {
            res: Some(48.0),
            voxel_size_mm: None,
            smooth: 0,
            ..RemeshOptions::default()
        })
        .unwrap();
    assert_eq!(bytes(&plain), bytes(&opts0));

    let mut sm = sphere_doc(32.0);
    let sm_start = bytes(&sm);
    let s2 = sm
        .remesh_with(&RemeshOptions {
            res: Some(48.0),
            voxel_size_mm: None,
            smooth: 2,
            ..RemeshOptions::default()
        })
        .unwrap();
    assert_eq!(s2.smooth_passes, 2);
    assert_ne!(bytes(&sm), bytes(&plain), "smoothing changes the field");
    let smoothed_bytes = bytes(&sm);
    // Shape is kept: same bounds within one voxel.
    let (lo0, hi0) = plain.volume.bounds().unwrap();
    let (lo1, hi1) = sm.volume.bounds().unwrap();
    for a in 0..3 {
        assert!((lo0[a] - lo1[a]).abs() < 1.0 / 48.0 + 1e-4);
        assert!((hi0[a] - hi1[a]).abs() < 1.0 / 48.0 + 1e-4);
    }
    sm.undo();
    assert_eq!(bytes(&sm), sm_start);
    sm.redo();
    assert_eq!(bytes(&sm), smoothed_bytes);

    let mut clamp = sphere_doc(32.0);
    let clamped = clamp
        .remesh_with(&RemeshOptions {
            res: Some(36.0),
            voxel_size_mm: None,
            smooth: 99,
            ..RemeshOptions::default()
        })
        .unwrap();
    assert_eq!(clamped.smooth_passes, 4);
}

#[test]
fn v010_files_still_load_and_history_is_not_saved() {
    let mut doc = sphere_doc(24.0);
    doc.name = "from v0.1.0".to_owned();
    let spec: StrokeSpec = serde_json::from_str(
        r#"{"brush": "draw", "radius": 0.12, "strength": 0.6, "symmetry_x": true,
            "strokes": [{"points": [[0.5, 0.0, 0.0], [0.4, 0.25, 0.15]]}]}"#,
    )
    .unwrap();
    doc.apply_spec(&spec).unwrap();
    assert_eq!(doc.undo_depth(), 1);

    let saved = bytes(&doc);
    // Header: magic + current format version (v3 header with subtools, v4 adds colour blocks).
    assert_eq!(&saved[..6], &b"GOUGE\0"[..]);
    assert_eq!(
        u16::from_le_bytes([saved[6], saved[7]]),
        fileio::FORMAT_VERSION
    );

    // A file in the old version 1 layout (single level, flat header) still opens and rewrites
    // in the current format with the same field.
    let vol = &doc.volume;
    let active = vol.active_coords();
    let masks = vol.mask_coords();
    let solid: Vec<serde_json::Value> = vol
        .solid_columns()
        .into_iter()
        .map(|((x, y), ranges)| {
            serde_json::json!({"x": x, "y": y, "ranges": ranges.into_iter().map(|(a, b)| [a, b]).collect::<Vec<_>>()})
        })
        .collect();
    let header = serde_json::json!({
        "format": "gouge", "format_version": 1, "gouge_version": "0.1.0",
        "name": doc.name, "res": vol.res, "origin": vol.origin.to_array(),
        "symmetry_x": false, "solid": solid, "blocks": active, "masks": masks
    });
    let json = serde_json::to_vec(&header).unwrap();
    let mut old = Vec::new();
    old.extend_from_slice(b"GOUGE\0");
    old.extend_from_slice(&1u16.to_le_bytes());
    old.extend_from_slice(&(json.len() as u32).to_le_bytes());
    old.extend_from_slice(&json);
    for b in &active {
        for v in vol.block_data(*b).unwrap().iter() {
            old.extend_from_slice(&v.to_le_bytes());
        }
    }
    for b in &masks {
        let m = vol.mask_block_at(*b).unwrap();
        old.extend_from_slice(&m[..]);
    }
    let old_loaded = fileio::from_bytes(&old).unwrap();
    assert_eq!(old_loaded.name, doc.name);
    assert_eq!(old_loaded.level_count(), 1);
    assert_eq!(old_loaded.active_level(), 0);
    assert_eq!(bytes(&old_loaded), saved);

    // History is never serialized: a doc with history saves the same bytes as one without.
    let fresh = SculptDoc::new(doc.name.clone(), doc.volume.clone());
    assert!(
        saved == bytes(&fresh),
        "saved file must not contain history"
    );

    let loaded = fileio::from_bytes(&saved).unwrap();
    assert_eq!(loaded.name, "from v0.1.0");
    // apply_spec restores the document symmetry flag after the stroke.
    assert!(!loaded.symmetry_x);
    assert_eq!(loaded.undo_depth(), 0, "history is not part of the file");
    assert_eq!(bytes(&loaded), saved);

    // A future format version is rejected with a clear message.
    let mut future = saved.clone();
    future[6] = (fileio::FORMAT_VERSION + 1) as u8;
    let err = match fileio::from_bytes(&future) {
        Ok(_) => panic!("future format version must be rejected"),
        Err(e) => e,
    };
    assert!(err.contains("format version"), "{err}");
    assert!(fileio::from_bytes(&saved[..saved.len() / 2]).is_err());
}

#[test]
fn multi_dab_stroke_undo_and_redo_restore_solid_columns() {
    // Regression: a stroke that turns interior solid blocks into active blocks and back used to
    // corrupt the solid z-ranges on undo (solid_add was not idempotent), which made redo replay
    // the dabs against a wrong field.
    let mut doc = sphere_doc(600.0);
    let pristine = bytes(&doc);
    let pts = [
        Vec3::new(0.10, 0.30, 0.38),
        Vec3::new(0.22, 0.24, 0.36),
        Vec3::new(0.30, 0.10, 0.33),
    ];
    let stats = doc
        .apply_stroke(&brush(BrushKind::Draw, 0.12, 0.8), &pts)
        .unwrap();
    assert!(stats.dabs > 1);
    let edited = bytes(&doc);
    assert_ne!(edited, pristine);

    doc.undo();
    assert_eq!(
        bytes(&doc),
        pristine,
        "undo must restore blocks, masks and solid columns"
    );
    doc.redo();
    assert_eq!(
        bytes(&doc),
        edited,
        "redo replay must match the original stroke"
    );
}

#[test]
fn solid_columns_stay_canonical_under_add_and_remove() {
    use gouge_core::{Volume, BAND};
    let mut vol = Volume::new(8.0, Vec3::ZERO);
    let solid = [(-BAND); gouge_core::BLOCK_POINTS];
    let empty = [BAND; gouge_core::BLOCK_POINTS];
    // Build a column of solid blocks z = 0..6, then punch holes and refill them in many orders.
    for z in 0..6 {
        vol.put_block([0, 0, z], solid);
    }
    let canonical = vol.solid_columns();
    for z in [0, 2, 3, 5] {
        vol.put_block([0, 0, z], empty);
    }
    for z in [5, 3, 2, 0] {
        vol.put_block([0, 0, z], solid);
    }
    assert_eq!(
        vol.solid_columns(),
        canonical,
        "add/remove must be canonical and order-free"
    );
    // Re-adding an existing solid block is a no-op.
    vol.put_block([0, 0, 3], solid);
    assert_eq!(vol.solid_columns(), canonical);
}
