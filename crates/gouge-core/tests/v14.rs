//! v1.4 core tests: surface curves (draw, sculpt along, edit handles), dynamic topology that
//! keeps sculpt layers, painted mask import cells, mask-aware deformation and format v8.

use glam::Vec3;
use gouge_core::curve::{polyline_length, sample_curve};
use gouge_core::doc::{DynamicTopology, StrokeStats};
use gouge_core::{
    build_shape, load_doc, save_doc, BrushKind, BrushParams, CurveEdit, CurvePoint, Falloff,
    SculptDoc, SplineCurve,
};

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

/// Point on the sphere (radius 0.5 at the origin) at longitude x and height angle `t` in the
/// XY plane facing +Z.
fn on_sphere(x: f32) -> Vec3 {
    let y = (0.25 - x * x).max(0.0).sqrt();
    Vec3::new(x, y, 0.0)
}

fn top_curve(brush: BrushKind, radius: f32, strength: f32) -> SplineCurve {
    let pts: Vec<Vec3> = [-0.3, -0.1, 0.1, 0.3]
        .iter()
        .map(|&x| on_sphere(x))
        .collect();
    SplineCurve::through(&pts, brush, radius, strength)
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
    for b in vol.mask_coords() {
        mix(b[0] as u32);
        mix(b[1] as u32);
        mix(b[2] as u32);
        for v in vol.mask_block_at(b).unwrap().iter() {
            mix(*v as u32);
        }
    }
    h
}

#[test]
fn curve_sampling_honours_points_handles_and_closed() {
    let line = SplineCurve {
        points: vec![
            CurvePoint::new(Vec3::new(0.0, 0.0, 0.0)),
            CurvePoint::new(Vec3::new(1.0, 0.0, 0.0)),
            CurvePoint::new(Vec3::new(2.0, 0.0, 0.0)),
        ],
        samples: 8,
        ..SplineCurve::default()
    };
    let open = sample_curve(&line).unwrap();
    assert_eq!(open.len(), 2 * 8 + 1);
    assert!((open[0] - Vec3::ZERO).length() < 1e-6);
    assert!((open[16] - Vec3::new(2.0, 0.0, 0.0)).length() < 1e-6);
    // Collinear points stay collinear and evenly spaced through the middle.
    for p in &open {
        assert!(p.y.abs() < 1e-6 && p.z.abs() < 1e-6, "collinear sample {p}");
        assert!(p.x >= -1e-6 && p.x <= 2.0 + 1e-6);
    }
    assert!((open[8] - Vec3::new(1.0, 0.0, 0.0)).length() < 1e-5);
    let len = polyline_length(&open);
    assert!((len - 2.0).abs() < 1e-3, "open length {len}");

    // A closed curve with n points returns n * samples points and wraps around.
    let mut closed = line.clone();
    closed.closed = true;
    closed.points[2] = CurvePoint::new(Vec3::new(1.0, 1.0, 0.0));
    let ring = sample_curve(&closed).unwrap();
    assert_eq!(ring.len(), 3 * 8);
    // The wrap-around segment runs from point 2 back to point 0, not a duplicate of point 0.
    assert!((ring[0] - Vec3::ZERO).length() < 1e-6);
    let mid = ring[2 * 8 - 4];
    assert!(
        mid.y > 0.0,
        "the wrap segment passes above the start: {mid}"
    );

    // An explicit out-handle bends the curve off the straight line.
    let mut bent = line.clone();
    bent.points[1] = bent.points[1]
        .clone()
        .with_out_handle(Vec3::new(0.0, 0.8, 0.0));
    let samples = sample_curve(&bent).unwrap();
    let lifted = samples[10].y;
    assert!(lifted > 0.05, "handle lifts the segment: {lifted}");
    let straight = sample_curve(&line).unwrap();
    assert!((samples[10] - straight[10]).length() > 0.02);
    // Handles are stored relative to the point and exposed in world space.
    assert_eq!(bent.points[1].out_world(), Vec3::new(1.0, 0.8, 0.0));
    assert!(!bent.points[1].has_in());

    // Invalid curves are rejected with a clear message.
    let mut bad = line.clone();
    bad.points.truncate(1);
    assert!(sample_curve(&bad).unwrap_err().contains("control points"));
    let mut bad = line.clone();
    bad.brush = "nope".to_owned();
    assert!(sample_curve(&bad).unwrap_err().contains("unknown brush"));
    let mut bad = line.clone();
    bad.samples = 0;
    assert!(sample_curve(&bad).unwrap_err().contains("samples"));
}

#[test]
fn curve_add_edit_remove_and_undo() {
    let mut doc = sphere_doc(32.0);
    assert!(doc.curves().is_empty());
    // An empty name gets a default name.
    let mut curve = top_curve(BrushKind::Draw, 0.12, 0.6);
    curve.name.clear();
    let info = doc.add_curve(curve).unwrap();
    assert_eq!(info.index, 0);
    assert_eq!(info.name, "curve 1");
    assert_eq!(info.points, 4);
    assert_eq!(info.sample_points, 3 * 12 + 1);
    assert!(info.length > 0.6, "length {}", info.length);
    assert_eq!(doc.curves().len(), 1);

    // Move a point and drag its out handle.
    let edit = CurveEdit {
        point: Some(1),
        pos: Some([-0.1, 0.51, 0.0]),
        out_handle: Some([0.05, 0.1, 0.0]),
        ..CurveEdit::default()
    };
    let info = doc.edit_curve(0, &edit).unwrap();
    assert_eq!(doc.curves()[0].points[1].pos, [-0.1, 0.51, 0.0]);
    assert_eq!(doc.curves()[0].points[1].out_handle, [0.05, 0.1, 0.0]);
    assert!(info.length > 0.6);

    // Insert and remove points, close the curve, change the brush and samples.
    let info = doc
        .edit_curve(
            0,
            &CurveEdit {
                add_point: Some((2, [0.0, 0.52, 0.05])),
                ..CurveEdit::default()
            },
        )
        .unwrap();
    assert_eq!(info.points, 5);
    let info = doc
        .edit_curve(
            0,
            &CurveEdit {
                remove_point: Some(0),
                closed: Some(true),
                brush: Some("inflate".to_owned()),
                radius: Some(0.08),
                strength: Some(-0.4),
                samples: Some(6),
                name: Some("brow".to_owned()),
                ..CurveEdit::default()
            },
        )
        .unwrap();
    assert_eq!(info.name, "brow");
    assert!(info.closed);
    assert_eq!(info.points, 4);
    assert_eq!(info.brush, "inflate");
    assert_eq!(info.samples, 6);
    assert_eq!(info.sample_points, 4 * 6);
    assert!((info.radius - 0.08).abs() < 1e-6);
    assert!((info.strength + 0.4).abs() < 1e-6);

    // Errors leave the curve unchanged.
    assert!(doc
        .edit_curve(
            0,
            &CurveEdit {
                name: Some("  ".to_owned()),
                ..CurveEdit::default()
            }
        )
        .is_err());
    assert!(doc
        .edit_curve(
            0,
            &CurveEdit {
                point: Some(9),
                pos: Some([0.0; 3]),
                ..CurveEdit::default()
            }
        )
        .is_err());
    assert!(doc
        .edit_curve(
            0,
            &CurveEdit {
                brush: Some("unknown".to_owned()),
                ..CurveEdit::default()
            }
        )
        .is_err());
    assert!(doc.edit_curve(5, &CurveEdit::default()).is_err());

    // Undo steps back through every edit, redo returns to the edited curve.
    let before_last = doc.curves()[0].clone();
    assert!(doc.undo().unwrap().contains("edit brow"));
    assert!(doc.curves()[0].name == "curve 1");
    assert!(!doc.curves()[0].closed);
    assert_eq!(doc.curves()[0].points.len(), 5);
    assert!(doc.redo().is_some());
    assert_eq!(doc.curves()[0], before_last);

    // Removing a curve is undoable.
    let removed = doc.remove_curve(0).unwrap();
    assert_eq!(removed.name, "brow");
    assert!(doc.curves().is_empty());
    assert!(doc.remove_curve(0).is_err());
    assert!(doc.undo().unwrap().contains("remove brow"));
    assert_eq!(doc.curves().len(), 1);
    assert_eq!(doc.curves()[0], before_last);
}

#[test]
fn sculpt_along_curve_applies_brush_and_follows_symmetry() {
    let mut doc = sphere_doc(48.0);
    let before = fnv(&doc);
    let curve = top_curve(BrushKind::Draw, 0.12, 0.6);
    doc.add_curve(curve).unwrap();
    // Adding a curve alone does not change the field.
    assert_eq!(fnv(&doc), before);

    let stats = doc.apply_curve(0).unwrap();
    assert_eq!(stats.brush, "curve draw");
    assert!(stats.dabs > 4, "dabs {}", stats.dabs);
    assert!(stats.blocks_changed > 0);
    let after = fnv(&doc);
    assert_ne!(after, before);
    assert_eq!(stats.dyn_topo_steps, 0);
    // The top of the sphere near the curve grew outward.
    let top = doc.volume.snap_world(Vec3::new(0.0, 0.5, 0.0)).unwrap();
    assert!(top.y > 0.505, "surface at the curve top moved out: {top}");

    // Undo restores the field exactly.
    assert_eq!(doc.undo().unwrap(), "draw");
    assert_eq!(fnv(&doc), before);

    // Closed curve sculpting works (a ring around the front of the sphere).
    let ring = SplineCurve {
        closed: true,
        points: vec![
            CurvePoint::new(on_sphere(-0.2)),
            CurvePoint::new(on_sphere(0.2)),
            CurvePoint::new(Vec3::new(0.0, 0.2, 0.458)),
        ],
        ..SplineCurve::through(&[Vec3::ZERO; 2], BrushKind::Inflate, 0.1, 0.5)
    };
    let info = doc.add_curve(ring).unwrap();
    assert_eq!(info.index, 1);
    assert_eq!(info.sample_points, 3 * 12);
    let stats = doc.apply_curve(1).unwrap();
    assert!(stats.dabs > 4);
    assert_ne!(fnv(&doc), before);

    // Symmetry mirrors the curve stroke across X.
    let mut doc = sphere_doc(48.0);
    doc.set_symmetry(gouge_core::Symmetry {
        x: true,
        ..Default::default()
    });
    let pts: Vec<Vec3> = [0.2, 0.3].iter().map(|&x| on_sphere(x)).collect();
    doc.add_curve(SplineCurve::through(&pts, BrushKind::Draw, 0.1, 0.7))
        .unwrap();
    doc.apply_curve(0).unwrap();
    let left = doc.volume.snap_world(Vec3::new(-0.2, 0.458, 0.0)).unwrap();
    let plain = {
        let mut d = sphere_doc(48.0);
        d.add_curve(SplineCurve::through(&pts, BrushKind::Draw, 0.1, 0.7))
            .unwrap();
        d.apply_curve(0).unwrap();
        d.volume.snap_world(Vec3::new(-0.2, 0.458, 0.0)).unwrap()
    };
    assert!(
        left.distance(Vec3::new(-0.2, 0.458, 0.0))
            > plain.distance(Vec3::new(-0.2, 0.458, 0.0)) + 1e-3,
        "mirrored side also grew: {left} vs {plain}"
    );
}

#[test]
fn dynamic_topology_refines_in_place_and_keeps_sculpt_layers() {
    let mut doc = sphere_doc(32.0);
    let top = Vec3::new(0.0, 0.5, 0.0);
    // A sculpt layer with recorded detail on the base level.
    doc.add_layer("detail").unwrap();
    let stats = doc
        .apply_stroke(&params(BrushKind::Draw, 0.12, 0.6), &[top])
        .unwrap();
    assert!(stats.blocks_changed > 0);
    let layers = doc.layers_info();
    assert_eq!(layers.layers.len(), 1);
    let original_blocks = layers.layers[0].blocks;
    assert!(original_blocks > 0);
    assert!(layers.layers[0].recording);
    let layer_before = doc.active_layers().0[0].clone();

    // Dynamic topology settings validate their ranges.
    assert!(!DynamicTopology::default().enabled);
    let bad_low = DynamicTopology {
        enabled: true,
        min_radius_voxels: 0.5,
        ..DynamicTopology::default()
    };
    assert!(doc.set_dynamic_topology(bad_low).is_err());
    let bad_res = DynamicTopology {
        enabled: true,
        max_res: 4.0,
        ..DynamicTopology::default()
    };
    assert!(doc.set_dynamic_topology(bad_res).is_err());
    let bad_steps = DynamicTopology {
        enabled: true,
        max_res: 128.0,
        max_steps: 9,
        ..DynamicTopology::default()
    };
    assert!(doc.set_dynamic_topology(bad_steps).is_err());
    let dt = DynamicTopology {
        enabled: true,
        min_radius_voxels: 4.0,
        max_res: 128.0,
        max_steps: 3,
    };
    doc.set_dynamic_topology(dt.clone()).unwrap();
    assert_eq!(doc.dynamic_topology(), &dt);

    // With the setting off nothing refines even for a tiny brush.
    doc.set_dynamic_topology(DynamicTopology::default())
        .unwrap();
    let stats = doc
        .apply_stroke(&params(BrushKind::Draw, 0.02, 0.8), &[top])
        .unwrap();
    assert_eq!(stats.dyn_topo_steps, 0);
    assert_eq!(doc.volume.res, 32.0);
    doc.undo();

    // Mask brushes never refine.
    doc.set_dynamic_topology(dt.clone()).unwrap();
    let stats = doc
        .apply_stroke(&params(BrushKind::Mask, 0.02, 0.5), &[top])
        .unwrap();
    assert_eq!(stats.dyn_topo_steps, 0);
    assert_eq!(doc.volume.res, 32.0);
    doc.undo();

    eprintln!(
        "DBG before tiny: res={} level={} layers={} active_layer={:?}",
        doc.volume.res,
        doc.active_level(),
        doc.layers_info().layers.len(),
        doc.layers_info().active_layer
    );
    // A tiny draw stroke with dynamic topology on refines the active level in place:
    // 0.02 * 32 = 0.64 voxels, 0.02 * 64 = 1.28, 0.02 * 128 = 2.56, capped at 128.
    // A tiny draw stroke on the untouched front pole with dynamic topology on refines the
    // active level in place: 0.02 * 32 = 0.64 voxels, 0.02 * 64 = 1.28, 0.02 * 128 = 2.56,
    // capped at 128.
    let front = Vec3::new(0.0, 0.0, 0.5);
    let stats = doc
        .apply_stroke(&params(BrushKind::Draw, 0.02, 0.8), &[front])
        .unwrap();
    assert_eq!(stats.dyn_topo_steps, 2, "two doublings to res 128");
    assert_eq!(stats.dyn_topo_res, Some(128.0));
    assert_eq!(doc.volume.res, 128.0);
    assert_eq!(doc.level_count(), 1, "refined in place, no extra level");
    assert!(stats.blocks_changed > 0, "the tiny stroke still sculpts");
    assert_eq!(doc.next_undo_label(), Some("draw"));

    // The sculpt layer survived: same name, same level, selected, still holding detail.
    let layers = doc.layers_info();
    assert_eq!(layers.layers.len(), 1);
    assert_eq!(layers.layers[0].name, "detail");
    assert_eq!(layers.layers[0].level, 0);
    assert!(layers.layers[0].selected);
    assert!(layers.layers[0].recording);
    assert!(layers.layers[0].blocks >= original_blocks);
    let layer_after_tiny = doc.active_layers().0[0].clone();
    let sum = |l: &gouge_core::doc::Layer| -> f64 {
        l.deltas
            .values()
            .flat_map(|b| b.iter())
            .map(|v| v.abs() as f64)
            .sum()
    };
    assert!(sum(&layer_after_tiny) > 0.0);

    // The resampled layer still changes the visible field when it is muted (checked on a
    // clone so the history of the main document stays untouched).
    let hash_on = fnv(&doc);
    let mut probe = doc.clone();
    probe.set_layer_muted(0, true).unwrap();
    assert_ne!(
        hash_on,
        fnv(&probe),
        "the resampled layer still shapes the field"
    );

    // Undo 1 removes the tiny stroke: the layer and the field are back to the refined state.
    assert_eq!(doc.undo().unwrap(), "draw");
    let hash_refined = fnv(&doc);
    assert_ne!(hash_refined, hash_on, "undo removed the tiny stroke");
    assert_eq!(doc.volume.res, 128.0);
    // Redo 1 replays the tiny stroke exactly (same field and same layer deltas).
    assert_eq!(doc.redo().unwrap(), "draw");
    assert_eq!(fnv(&doc), hash_on);
    let refined_layer = doc.active_layers().0[0].clone();
    assert_eq!(refined_layer.deltas, layer_after_tiny.deltas);
    // Undo 1 again, then undo 2 and 3 step back through the two refinements: res 64, then
    // res 32 with the exact original layer deltas.
    assert_eq!(doc.undo().unwrap(), "draw");
    assert_eq!(fnv(&doc), hash_refined);
    assert!(doc.undo().unwrap().contains("res 128"));
    assert_eq!(doc.volume.res, 64.0);
    assert!(doc.undo().unwrap().contains("res 64"));
    assert_eq!(doc.volume.res, 32.0);
    let restored = doc.active_layers().0[0].clone();
    assert_eq!(restored.deltas, layer_before.deltas);
    assert_eq!(restored.name, "detail");
    // Undo 4 removes the first recorded stroke; the layer is empty again.
    assert_eq!(doc.undo().unwrap(), "draw");
    assert!(doc.active_layers().0[0].deltas.is_empty());
    // Redo replays the tiny stroke, both refinements and the first stroke deterministically.
    for _ in 0..4 {
        assert!(doc.redo().is_some());
    }
    assert_eq!(doc.volume.res, 128.0);
    let redone = doc.active_layers().0[0].clone();
    assert_eq!(redone.deltas, layer_after_tiny.deltas);
    assert_eq!(redone.name, "detail");
    assert!(doc.layers_info().layers[0].selected);
    assert_eq!(fnv(&doc), hash_on);
}

#[test]
fn refine_active_level_removes_higher_levels_and_undo_restores_them() {
    let mut doc = sphere_doc(32.0);
    doc.add_layer("base layer").unwrap();
    doc.apply_stroke(
        &params(BrushKind::Draw, 0.12, 0.6),
        &[Vec3::new(0.0, 0.5, 0.0)],
    )
    .unwrap();
    doc.subdivide().unwrap();
    doc.add_layer("high layer").unwrap();
    doc.apply_stroke(
        &params(BrushKind::Draw, 0.08, 0.6),
        &[Vec3::new(0.1, 0.48, 0.0)],
    )
    .unwrap();
    // Go back to the base level and refine it in place.
    doc.set_level(0).unwrap();
    let before_hash = fnv(&doc);
    assert_eq!(doc.levels()[0].res, 32.0);
    let new_res = doc.refine_active_level().unwrap();
    assert_eq!(new_res, 64.0);
    assert_eq!(doc.level_count(), 1);
    let names: Vec<String> = doc
        .layers_info()
        .layers
        .iter()
        .map(|l| l.name.clone())
        .collect();
    assert_eq!(names, vec!["base layer".to_owned()]);
    // The shape is unchanged by refinement: sample the field at the same world points.
    for p in [
        Vec3::new(0.0, 0.5, 0.0),
        Vec3::new(0.3, 0.4, 0.0),
        Vec3::new(0.0, 0.0, 0.5),
    ] {
        let a = doc.volume.sample_world(p);
        assert!(a.abs() < 0.2, "surface sample stays near the surface: {a}");
    }
    // Undo brings back both levels and the high layer with its deltas.
    let label = doc.undo().unwrap();
    assert!(label.contains("dynamic topology refine"));
    assert_eq!(doc.level_count(), 2);
    assert_eq!(doc.active_level(), 0);
    assert_eq!(doc.layers_info().layers.len(), 2);
    assert!(doc.layers_info().layers[1].blocks > 0);
    let _ = before_hash;
}

#[test]
fn mask_aware_deformation_blends_edges_and_pins_masked_interior() {
    // Mask every surface cell with world x < 0, leave the +x side free.
    let mut doc = sphere_doc(48.0);
    let res = doc.volume.res;
    let cells: Vec<([i32; 3], u8)> = doc
        .volume
        .active_coords()
        .into_iter()
        .flat_map(|b| {
            let mut out = Vec::new();
            let base = [b[0] * 8, b[1] * 8, b[2] * 8];
            for lx in 0..8 {
                for ly in 0..8 {
                    for lz in 0..8 {
                        let p = [base[0] + lx, base[1] + ly, base[2] + lz];
                        if doc.volume.sample_grid_f(p).abs() <= 3.0 && p[0] < 0 {
                            out.push((p, 255u8));
                        }
                    }
                }
            }
            out
        })
        .collect();
    assert!(cells.len() > 100);
    let stats = doc.paint_mask_cells(&cells).unwrap();
    assert!(stats.protected_cells > 100);
    let _ = res;

    // Grab the free side near the mask boundary and pull along +x.
    let center = Vec3::new(2.0 / 48.0, 0.0, 0.0);
    let grab_center = {
        // Surface point at grid gx = 2 in the XY plane.
        doc.volume
            .snap_world(Vec3::new(2.0 / 48.0, 0.47, 0.0))
            .unwrap()
    };
    let _ = center;
    let delta_vox = 4.0f32;
    let mut gp = params(BrushKind::Grab, 0.35, 1.0);
    gp.spacing = 1.0;
    let target = doc
        .volume
        .snap_world(Vec3::new(2.0 / 48.0 + delta_vox / 48.0, 0.47, 0.0))
        .unwrap();
    // Single grab dab from the surface point toward the target.
    let free = [2, 24, 0];
    let boundary = [-1, 24, 0];
    let deep = [-8, 23, 0];
    assert_eq!(doc.volume.mask_at(free), 0);
    assert_eq!(doc.volume.mask_at(boundary), 255);
    assert_eq!(doc.volume.mask_at(deep), 255);
    let f_before = [
        doc.volume.sample_grid_f(free),
        doc.volume.sample_grid_f(boundary),
        doc.volume.sample_grid_f(deep),
    ];
    // Use a stroke that moves from the grab centre to the target so the grab delta is along +x.
    doc.apply_stroke(&gp, &[grab_center, target]).unwrap();
    let f_after = [
        doc.volume.sample_grid_f(free),
        doc.volume.sample_grid_f(boundary),
        doc.volume.sample_grid_f(deep),
    ];
    let d_free = (f_after[0] - f_before[0]).abs();
    let d_boundary = (f_after[1] - f_before[1]).abs();
    let d_deep = (f_after[2] - f_before[2]).abs();
    assert!(d_free > 0.01, "free side moved: {d_free}");
    assert!(
        d_boundary > 1e-4 && d_boundary < d_free,
        "masked edge blends the pull: boundary {d_boundary} vs free {d_free}"
    );
    assert_eq!(d_deep, 0.0, "masked interior stays pinned: {d_deep}");

    // Draw is mask-aware too: a fully masked surface is untouched, while a blurred (partial)
    // mask gets a proportional share of the deposit instead of a hard skip.
    let mut doc = sphere_doc(32.0);
    doc.mask_all().unwrap();
    let f0 = doc.volume.sample_grid_f([0, 16, 0]);
    let p_top = doc.volume.snap_world(Vec3::new(0.0, 0.5, 0.0)).unwrap();
    let no_undo = doc.undo_depth();
    doc.apply_stroke(&params(BrushKind::Draw, 0.12, 0.8), &[p_top])
        .unwrap();
    assert_eq!(
        doc.volume.sample_grid_f([0, 16, 0]),
        f0,
        "fully masked surface does not move under Draw"
    );
    assert_eq!(
        doc.undo_depth(),
        no_undo,
        "nothing changed, so no undo step"
    );

    // Mask only the -x half of a fresh sphere and blur it: boundary cells on the +x side get a
    // partial mask value.
    let mut doc = sphere_doc(32.0);
    let half: Vec<([i32; 3], u8)> = (-32..=32)
        .flat_map(|gx| (0..=32).map(move |gy| [gx, gy, 0]))
        .filter(|p| p[0] < 0 && doc.volume.sample_grid_f(*p).abs() <= 3.0)
        .map(|p| (p, 255u8))
        .collect();
    doc.paint_mask_cells(&half).unwrap();
    // Mask only the -x side of a fresh sphere and blur it: cells near the mask edge inside
    // the mask blocks become partially masked.
    let mut doc = sphere_doc(32.0);
    let half: Vec<([i32; 3], u8)> = (-32..=32)
        .flat_map(|gx| (0..=32).map(move |gy| [gx, gy, 0]))
        .filter(|p| p[0] < 0 && doc.volume.sample_grid_f(*p).abs() <= 3.0)
        .map(|p| (p, 255u8))
        .collect();
    doc.paint_mask_cells(&half).unwrap();
    doc.blur_mask(2).unwrap();
    let partial_cell = (-8..=2)
        .flat_map(|gx| (10..=22).map(move |gy| [gx, gy, 0]))
        .find(|p| {
            let m = doc.volume.mask_at(*p);
            m > 20 && m < 235 && doc.volume.sample_grid_f(*p).abs() <= 1.0
        })
        .expect("a partially masked surface cell near the mask edge");
    let partial = doc.volume.mask_at(partial_cell);
    let world = doc.volume.grid_to_world(Vec3::new(
        partial_cell[0] as f32,
        partial_cell[1] as f32,
        partial_cell[2] as f32,
    ));
    let p = doc.volume.snap_world(world).unwrap_or(world);
    let before = doc.volume.sample_grid_f(partial_cell);
    doc.apply_stroke(&params(BrushKind::Draw, 0.12, 0.8), &[p])
        .unwrap();
    assert!(
        (doc.volume.sample_grid_f(partial_cell) - before).abs() > 0.01,
        "partially masked cell (mask {partial}) gets a soft share of Draw"
    );
}

#[test]
fn paint_mask_cells_sets_clears_and_undoes() {
    let mut doc = sphere_doc(32.0);
    let cells = vec![
        ([0, 16, 0], 255u8),
        ([1, 15, 0], 128u8),
        ([2, 15, 0], 0u8),
        ([0, 16, 0], 255u8),
    ];
    let stats = doc.paint_mask_cells(&cells).unwrap();
    assert_eq!(stats.action, "import mask");
    assert!(stats.protected_cells >= 2);
    assert_eq!(doc.volume.mask_at([0, 16, 0]), 255);
    assert_eq!(doc.volume.mask_at([1, 15, 0]), 128);
    assert_eq!(doc.volume.mask_at([2, 15, 0]), 0);
    assert!(doc.paint_mask_cells(&[]).is_err());
    // Undo removes every mask block again.
    assert_eq!(doc.undo().unwrap(), "import mask");
    assert_eq!(doc.volume.mask_at([0, 16, 0]), 0);
    assert_eq!(doc.volume.mask_block_count(), 0);
    // Redo restores the cells.
    doc.redo().unwrap();
    assert_eq!(doc.volume.mask_at([0, 16, 0]), 255);
    // Setting a cell back to zero clears it and drops an empty block.
    let clear: Vec<([i32; 3], u8)> = vec![([0, 16, 0], 0), ([1, 15, 0], 0)];
    doc.paint_mask_cells(&clear).unwrap();
    assert_eq!(doc.volume.mask_at([0, 16, 0]), 0);
    assert_eq!(doc.volume.mask_at([1, 15, 0]), 0);
}

#[test]
fn format_v8_saves_curves_and_dynamic_topology() {
    let mut doc = sphere_doc(32.0);
    doc.add_layer("fold").unwrap();
    doc.apply_stroke(
        &params(BrushKind::Draw, 0.12, 0.6),
        &[Vec3::new(0.0, 0.5, 0.0)],
    )
    .unwrap();
    doc.paint_mask_cells(&[([0, 16, 0], 255)]).unwrap();
    let dt = DynamicTopology {
        enabled: true,
        min_radius_voxels: 5.0,
        max_res: 512.0,
        max_steps: 2,
    };
    doc.set_dynamic_topology(dt.clone()).unwrap();
    let mut curve = top_curve(BrushKind::Clay, 0.09, 0.35);
    curve.samples = 9;
    curve.name = "ridge".to_owned();
    curve.points[1] = curve.points[1]
        .clone()
        .with_out_handle(Vec3::new(0.02, 0.05, 0.0));
    doc.add_curve(curve.clone()).unwrap();

    let bytes = gouge_core::fileio::to_bytes(&doc);
    let version = u16::from_le_bytes([bytes[6], bytes[7]]);
    assert_eq!(version, 12, "current format version is 12");
    assert_eq!(gouge_core::fileio::FORMAT_VERSION, 12);
    let back = gouge_core::fileio::from_bytes(&bytes).unwrap();
    assert_eq!(back.curves().len(), 1);
    assert_eq!(back.curves()[0], curve);
    assert_eq!(back.dynamic_topology(), &dt);
    assert_eq!(back.volume.mask_at([0, 16, 0]), 255);
    assert_eq!(back.layers_info().layers.len(), 1);
    assert_eq!(
        back.layers_info().layers[0].blocks,
        doc.layers_info().layers[0].blocks
    );

    // File round trip through disk keeps the same bytes and fields.
    let dir = std::env::temp_dir().join(format!("gouge-core-v14-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("v14.gouge");
    save_doc(&doc, &path).unwrap();
    let loaded = load_doc(&path).unwrap();
    assert_eq!(loaded.curves(), doc.curves());
    assert_eq!(loaded.dynamic_topology(), doc.dynamic_topology());
    let _ = std::fs::remove_dir_all(&dir);

    // A default document has dynamic topology off and no curves.
    let plain = sphere_doc(16.0);
    let back = gouge_core::fileio::from_bytes(&gouge_core::fileio::to_bytes(&plain)).unwrap();
    assert!(!back.dynamic_topology().enabled);
    assert!(back.curves().is_empty());
}

#[test]
fn stroke_stats_report_no_refinement_by_default() {
    let mut doc = sphere_doc(32.0);
    let stats: StrokeStats = doc
        .apply_stroke(
            &params(BrushKind::Draw, 0.1, 0.5),
            &[Vec3::new(0.0, 0.5, 0.0)],
        )
        .unwrap();
    assert_eq!(stats.dyn_topo_steps, 0);
    assert_eq!(stats.dyn_topo_res, None);
    // Stroke stats serialize with the new fields for JSON callers.
    let json = serde_json::to_string(&stats).unwrap();
    assert!(json.contains("\"dyn_topo_steps\":0"));
    assert!(json.contains("\"dyn_topo_res\":null"));
}
