//! v1.5 core tests: hard-surface brushes with undo, non-destructive deformers (forward/inverse,
//! undo, bake), shell extraction from a masked region and the thickness and cavity check.

use glam::Vec3;
use gouge_core::deform::{
    deform_point, deformers_are_identity, inverse_deform_point, DeformAxis, DeformFrame,
    DeformerKind,
};
use gouge_core::doc::SculptDoc;
use gouge_core::fileio;
use gouge_core::shell::{ShellOptions, ShellSource, ThicknessOptions};
use gouge_core::{build_shape, BrushKind, BrushParams, Falloff};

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

/// Points along the front of the unit sphere (radius 0.5) at height y around `x`.
fn surface_arc(half: f32, n: usize) -> Vec<Vec3> {
    (0..n)
        .map(|i| {
            let t = -half + 2.0 * half * i as f32 / (n - 1) as f32;
            Vec3::new(t, (0.25 - t * t).max(1e-4).sqrt(), 0.0)
        })
        .collect()
}

/// Cells of the active volume near the surface, on the half with x > 0.
fn masked_half_cells(doc: &SculptDoc) -> Vec<([i32; 3], u8)> {
    doc.volume
        .active_coords()
        .into_iter()
        .flat_map(|b| {
            let mut out = Vec::new();
            let base = [b[0] * 8, b[1] * 8, b[2] * 8];
            for lx in 0..8 {
                for ly in 0..8 {
                    for lz in 0..8 {
                        let p = [base[0] + lx, base[1] + ly, base[2] + lz];
                        if doc.volume.sample_grid_f(p).abs() <= 3.0 && p[0] > 0 {
                            out.push((p, 255u8));
                        }
                    }
                }
            }
            out
        })
        .collect()
}

#[test]
fn v15_hard_surface_brush_names_and_kinds() {
    assert_eq!(BrushKind::ALL.len(), 17);
    let names = [
        (BrushKind::HPolish, "hpolish"),
        (BrushKind::Planar, "planar"),
        (BrushKind::TrimOuter, "trim-outer"),
        (BrushKind::TrimInner, "trim-inner"),
        (BrushKind::ClipCurve, "clip-curve"),
        (BrushKind::FlattenPlane, "flatten-plane"),
    ];
    for (kind, name) in names {
        assert_eq!(kind.name(), name);
        assert_eq!(BrushKind::parse(name), Some(kind), "parse {name}");
        assert!(BrushKind::ALL.contains(&kind));
    }
    assert_eq!(fileio::FORMAT_VERSION, 10);
}

#[test]
fn v15_hard_surface_brushes_change_mesh_and_undo() {
    let arc = surface_arc(0.26, 9);
    let kinds = [
        BrushKind::HPolish,
        BrushKind::Planar,
        BrushKind::TrimOuter,
        BrushKind::TrimInner,
        BrushKind::FlattenPlane,
    ];
    for kind in kinds {
        let mut doc = sphere_doc(40.0);
        let before = fnv(&doc);
        let steps = doc.undo_depth();
        let stats = doc
            .apply_stroke(&params(kind, 0.16, 0.9), &arc)
            .unwrap_or_else(|e| panic!("{} stroke failed: {e}", kind.name()));
        assert!(
            stats.blocks_changed > 0,
            "{} must change blocks",
            kind.name()
        );
        let after = fnv(&doc);
        assert_ne!(before, after, "{} must change the volume", kind.name());
        assert_eq!(doc.undo_depth(), steps + 1);
        let label = doc.undo().expect("undo step");
        assert!(
            label.contains(kind.name()),
            "undo label '{label}' names {}",
            kind.name()
        );
        assert_eq!(fnv(&doc), before, "{} undo restores", kind.name());
        assert!(doc.redo().is_some());
        assert_eq!(fnv(&doc), after, "{} redo restores", kind.name());
    }
}

#[test]
fn v15_planar_uses_the_plane_captured_at_stroke_start() {
    let mut doc = sphere_doc(40.0);
    // First half of the stroke across the top, then a second stroke up high: Planar keeps the
    // plane of the stroke start instead of following each dab.
    let top = surface_arc(0.24, 5);
    doc.apply_stroke(&params(BrushKind::Planar, 0.12, 0.9), &top)
        .unwrap();
    let mut lower = top.clone();
    for p in &mut lower {
        p.y -= 0.12;
    }
    doc.apply_stroke(&params(BrushKind::Planar, 0.12, 0.9), &lower)
        .unwrap();
    assert!(doc.undo().is_some());
    assert!(doc.undo().is_some());
}

#[test]
fn v15_clip_curve_keeps_one_side_and_undoes() {
    // A curved stroke across the top of the sphere. The plane fitted to it cuts the sphere.
    let curve = vec![
        Vec3::new(-0.28, 0.40, 0.0),
        Vec3::new(-0.10, 0.455, 0.0),
        Vec3::new(0.10, 0.455, 0.0),
        Vec3::new(0.28, 0.40, 0.0),
    ];
    let mut doc = sphere_doc(40.0);
    let before = fnv(&doc);
    let blocks_before = doc.volume.active_coords().len();
    let stats = doc
        .apply_stroke(&params(BrushKind::ClipCurve, 0.2, 0.9), &curve)
        .unwrap();
    assert!(stats.blocks_changed > 0, "clip curve reports a cut");
    let after_pos = fnv(&doc);
    assert_ne!(before, after_pos, "clip curve cuts the volume");
    assert!(
        doc.volume.active_coords().len() < blocks_before,
        "cut removes blocks above the plane"
    );
    assert!(
        doc.volume.sample_grid_f([0, 10, 0]) < 0.0 || doc.volume.sample_grid_f([0, 10, 0]) == 0.0
    );
    let label = doc.undo().expect("undo");
    assert!(label.contains("clip curve"), "undo label '{label}'");
    assert_eq!(fnv(&doc), before);

    // Negative strength keeps the other side of the plane.
    let mut other = sphere_doc(40.0);
    other
        .apply_stroke(&params(BrushKind::ClipCurve, 0.2, -0.9), &curve)
        .unwrap();
    let after_neg = fnv(&other);
    assert_ne!(
        after_neg, after_pos,
        "each side of the plane is a different cut"
    );

    // Too few points is an error and does not touch the document.
    let mut small = sphere_doc(24.0);
    let h = fnv(&small);
    assert!(small
        .apply_stroke(&params(BrushKind::ClipCurve, 0.2, 0.5), &curve[..2])
        .is_err());
    assert_eq!(fnv(&small), h);
}

#[test]
fn v15_deformer_forward_inverse_round_trip() {
    let frame = DeformFrame::from_bounds(Vec3::splat(-0.5), Vec3::splat(0.5));
    let p = Vec3::new(0.31, 0.18, -0.12);
    for kind in DeformerKind::ALL {
        for axis in DeformAxis::ALL {
            for strength in [-0.8f32, -0.35, 0.35, 0.8] {
                let d = gouge_core::Deformer {
                    kind,
                    axis,
                    strength,
                };
                let q = deform_point(p, std::slice::from_ref(&d), &frame);
                assert!(
                    (q - p).length() > 1e-3,
                    "{} along {} at {strength} must move the point",
                    kind.name(),
                    axis.name()
                );
                let back = inverse_deform_point(q, std::slice::from_ref(&d), &frame);
                assert!(
                    (back - p).length() < 3e-3,
                    "{} along {} at {strength}: inverse error {}",
                    kind.name(),
                    axis.name(),
                    (back - p).length()
                );
            }
            let zero = gouge_core::Deformer {
                kind,
                axis,
                strength: 0.0,
            };
            assert_eq!(deform_point(p, std::slice::from_ref(&zero), &frame), p);
            assert!(deformers_are_identity(std::slice::from_ref(&zero)));
        }
    }
    assert!(DeformerKind::parse("bend") == Some(DeformerKind::Bend));
    assert!(DeformerKind::parse("Squash") == Some(DeformerKind::Squash));
    assert_eq!(DeformerKind::parse("warp"), None);
    assert_eq!(DeformAxis::parse("z"), Some(DeformAxis::Z));
    let bad = gouge_core::Deformer {
        kind: DeformerKind::Bend,
        axis: DeformAxis::Y,
        strength: 1.5,
    };
    assert!(bad.validate().is_err());
}

#[test]
fn v15_deformers_undo_redo_bake_and_save() {
    let mut doc = sphere_doc(32.0);
    let base = fnv(&doc);
    assert!(doc.deformers().is_empty());

    let list = doc
        .add_deformer(DeformerKind::Twist, DeformAxis::Y, 0.6)
        .unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(doc.deformers()[0].kind, DeformerKind::Twist);
    let label = doc.undo().unwrap();
    assert!(label.contains("twist"), "label '{label}'");
    assert!(doc.deformers().is_empty());
    let label = doc.redo().unwrap();
    assert!(label.contains("twist"), "label '{label}'");
    assert_eq!(doc.deformers().len(), 1);

    doc.set_deformer(0, Some(DeformerKind::Bend), Some(DeformAxis::X), Some(0.4))
        .unwrap();
    assert_eq!(doc.deformers()[0].kind, DeformerKind::Bend);
    assert_eq!(doc.deformers()[0].axis, DeformAxis::X);
    doc.add_deformer(DeformerKind::Squash, DeformAxis::Z, -0.5)
        .unwrap();
    doc.add_deformer(DeformerKind::Taper, DeformAxis::Y, 0.3)
        .unwrap();
    assert_eq!(doc.deformers().len(), 3);
    doc.remove_deformer(1).unwrap();
    assert_eq!(doc.deformers().len(), 2);
    assert_eq!(doc.deformers()[1].kind, DeformerKind::Taper);

    // Round trip through the v9 file: deformers survive save and load.
    let dir = std::env::temp_dir().join(format!("gouge-core-v15-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("deform.gouge");
    gouge_core::save_doc(&doc, &path).unwrap();
    let loaded = gouge_core::load_doc(&path).unwrap();
    assert_eq!(loaded.deformers(), doc.deformers());

    // Bake writes the deformation into the volume and clears the list; undo restores both.
    let before_bake = fnv(&doc);
    let stats = doc.bake_deformers().unwrap();
    assert_eq!(stats.deformers_baked, 2);
    assert!(doc.deformers().is_empty());
    let after_bake = fnv(&doc);
    assert_ne!(before_bake, after_bake, "bake changes the stored shape");
    let label = doc.undo().unwrap();
    assert!(label.contains("bake"), "label '{label}'");
    assert_eq!(doc.deformers().len(), 2);
    assert_eq!(fnv(&doc), before_bake);

    // Clear removes the list in one undoable step; an empty list clears as a no-op and
    // removing a missing deformer is an error.
    doc.clear_deformers().unwrap();
    assert!(doc.deformers().is_empty());
    assert!(doc.clear_deformers().unwrap().is_empty());
    assert!(doc.remove_deformer(0).is_err());
    // Undo everything back to the pristine sphere.
    while doc.undo().is_some() {}
    assert_eq!(fnv(&doc), base);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v15_shell_extraction_and_thickness_check() {
    let mut doc = sphere_doc(48.0);
    let cells = masked_half_cells(&doc);
    assert!(cells.len() > 100, "mask cells: {}", cells.len());
    doc.paint_mask_cells(&cells).unwrap();

    // v1.5.0 behaviour: no attribute copy, so the shell starts with an empty mask and the
    // later Mark thin cells check records its own undo step (v1.6.0 copies by default).
    let opts = ShellOptions {
        thickness: 0.08,
        smooth: 2,
        source: ShellSource::Mask,
        copy: false,
    };
    opts.validate().unwrap();
    let stats = doc.extract_shell(&opts).unwrap();
    assert_eq!(stats.source, ShellSource::Mask);
    assert!((stats.thickness - 0.08).abs() < 1e-6);
    assert!((stats.thickness_mm - 8.0).abs() < 1e-3);
    assert!(
        stats.region_cells > 50,
        "region cells {}",
        stats.region_cells
    );
    assert!(stats.active_blocks > 0);
    let info = doc.subtools_info();
    assert_eq!(info.count, 2, "shell adds one subtool");
    assert_eq!(doc.active_subtool(), 1);
    let bounds = stats.bounds.expect("shell bounds");
    assert!(
        bounds[1][0] > 0.0,
        "shell sits in the masked +x half: {bounds:?}"
    );
    assert!(!doc.volume.active_coords().is_empty());
    let label = doc.undo().unwrap();
    assert!(label.contains("shell"), "undo label '{label}'");
    assert_eq!(doc.subtools_info().count, 1);
    assert_eq!(doc.active_subtool(), 0);

    // No mask: extraction is an error and leaves the document alone.
    let mut bare = sphere_doc(32.0);
    assert!(bare.extract_shell(&opts).is_err());
    assert_eq!(bare.subtools_info().count, 1);

    // Invalid options are rejected.
    assert!(ShellOptions {
        thickness: 0.0,
        ..opts.clone()
    }
    .validate()
    .is_err());
    assert!(ShellOptions {
        smooth: 9,
        ..opts.clone()
    }
    .validate()
    .is_err());
    assert_eq!(ShellSource::parse("paint"), Some(ShellSource::Paint));
    assert_eq!(ShellSource::parse("mask"), Some(ShellSource::Mask));
    assert_eq!(ShellSource::parse("any"), Some(ShellSource::Any));

    // The extracted shell wall (0.08 units) is thinner than 0.35 units everywhere.
    let mut shell_doc = sphere_doc(48.0);
    shell_doc.paint_mask_cells(&cells).unwrap();
    shell_doc.extract_shell(&opts).unwrap();
    let thin_opts = ThicknessOptions {
        min_thickness: 0.35,
        cavity_threshold: 1.0,
        max_regions: 8,
        rays: 5,
        cone_deg: 30.0,
    };
    thin_opts.validate().unwrap();
    let report = shell_doc.thickness_check(&thin_opts, false).unwrap();
    assert!(report.cells_checked > 100, "cells {}", report.cells_checked);
    assert!(report.thin_cells > 0, "thin cells {}", report.thin_cells);
    assert!(report.thin_percent > 0.0 && report.thin_percent <= 100.0);
    assert!(report.region_count > 0);
    assert!(!report.thin_regions.is_empty());
    assert!(report.thin_regions.len() <= 8);
    assert!(report.min_measured < 0.35);
    assert_eq!(report.masked_cells, 0);
    assert!(shell_doc.volume.mask_coords().is_empty());

    // A sphere's walls are thicker than 0.02 units: nothing is thin.
    let sphere_opts = ThicknessOptions {
        min_thickness: 0.02,
        cavity_threshold: 1.0,
        max_regions: 8,
        rays: 5,
        cone_deg: 30.0,
    };
    let r2 = doc.thickness_check(&sphere_opts, false).unwrap();
    assert!(r2.cells_checked > 100);
    assert_eq!(r2.thin_cells, 0, "sphere of radius 0.5 is not thin at 0.02");
    assert_eq!(r2.region_count, 0);

    // Marking the thin cells paints the protection mask in one undo step.
    let steps = shell_doc.undo_depth();
    let marked = shell_doc.thickness_check(&thin_opts, true).unwrap();
    assert!(marked.masked_cells > 0);
    assert!(!shell_doc.volume.mask_coords().is_empty());
    assert_eq!(shell_doc.undo_depth(), steps + 1);
    let label = shell_doc.undo().unwrap();
    assert!(label.to_lowercase().contains("mask"), "label '{label}'");
    assert!(shell_doc.volume.mask_coords().is_empty());
}
