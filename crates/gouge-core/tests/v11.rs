//! v1.1.0 tests: full symmetry (X, Y and Z mirror planes, radial copies around the Y axis),
//! lazy mouse strokes and .gouge format version 6.

use glam::Vec3;
use gouge_core::brush::{BrushKind, BrushParams, Falloff};
use gouge_core::doc::{SculptDoc, StrokeSpec};
use gouge_core::volume::BCoord;
use gouge_core::{build_shape, fileio, load_doc, save_doc, Symmetry, Volume};
use std::path::PathBuf;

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

fn tmp(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("gouge-core-v11-{tag}-{}", std::process::id()));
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

fn grid(p: Vec3) -> [i32; 3] {
    let g = p;
    [g.x.round() as i32, g.y.round() as i32, g.z.round() as i32]
}

#[test]
fn mirror_y_and_z_mirror_strokes_like_x() {
    // Y mirror: an inflate stroke on the top front repeats on the bottom front.
    let mut doc = sphere_doc(48.0);
    let mut p = params(BrushKind::Inflate, 0.15, 0.9);
    p.symmetry_y = true;
    let top = Vec3::new(0.45, 0.21, 0.0);
    let bottom = Vec3::new(0.45, -0.21, 0.0);
    let before_top = doc.volume.sample_world(top);
    let before_bottom = doc.volume.sample_world(bottom);
    let stats = doc.apply_stroke(&p, &[top]).unwrap();
    assert_eq!(stats.dabs, 2, "one dab and its Y mirror");
    let after_top = doc.volume.sample_world(top);
    let after_bottom = doc.volume.sample_world(bottom);
    assert!(
        after_top < before_top - 0.01,
        "top changed: {before_top} -> {after_top}"
    );
    assert!(
        after_bottom < before_bottom - 0.01,
        "bottom mirror changed: {before_bottom} -> {after_bottom}"
    );
    assert!(
        (after_top - after_bottom).abs() < 1e-3,
        "Y mirror sides match: {after_top} vs {after_bottom}"
    );

    // Z mirror: a stroke on the +Z front repeats on the -Z back.
    let mut doc = sphere_doc(48.0);
    let mut p = params(BrushKind::Inflate, 0.15, 0.9);
    p.symmetry_z = true;
    let front = Vec3::new(0.17, 0.09, 0.45);
    let back = Vec3::new(0.17, 0.09, -0.45);
    let before_front = doc.volume.sample_world(front);
    let before_back = doc.volume.sample_world(back);
    doc.apply_stroke(&p, &[front]).unwrap();
    let after_front = doc.volume.sample_world(front);
    let after_back = doc.volume.sample_world(back);
    assert!(after_front < before_front - 0.01);
    assert!(after_back < before_back - 0.01, "back mirror changed");
    assert!((after_front - after_back).abs() < 1e-3);

    // X, Y and Z together give eight image dabs; a second stroke on the X = 0 plane gives four.
    let mut doc = sphere_doc(32.0);
    let mut p = params(BrushKind::Inflate, 0.1, 0.5);
    p.symmetry_x = true;
    p.symmetry_y = true;
    p.symmetry_z = true;
    let off = doc.apply_stroke(&p, &[Vec3::new(0.35, 0.2, 0.3)]).unwrap();
    assert_eq!(off.dabs, 8, "three mirror planes give eight dabs");
    let on_plane = doc.apply_stroke(&p, &[Vec3::new(0.0, 0.2, 0.45)]).unwrap();
    assert_eq!(on_plane.dabs, 4, "a point on X = 0 is not doubled");
}

#[test]
fn radial_symmetry_rotates_around_y_and_dedupes() {
    let mut doc = sphere_doc(48.0);
    let p = BrushParams {
        radial: 4,
        ..params(BrushKind::Inflate, 0.15, 0.9)
    };
    // Four points of the 90-degree orbit of (0.5, 0.1, 0), and a point between them.
    let orbit = [
        Vec3::new(0.53, 0.1, 0.0),
        Vec3::new(0.0, 0.1, -0.53),
        Vec3::new(-0.53, 0.1, 0.0),
        Vec3::new(0.0, 0.1, 0.53),
    ];
    let between = Vec3::new(0.375, 0.1, 0.375);
    let before: Vec<f32> = orbit.iter().map(|&q| doc.volume.sample_world(q)).collect();
    let before_between = doc.volume.sample_world(between);
    let stats = doc.apply_stroke(&p, &[Vec3::new(0.48, 0.09, 0.0)]).unwrap();
    assert_eq!(stats.dabs, 4, "radial 4 gives four dabs");
    let after: Vec<f32> = orbit.iter().map(|&q| doc.volume.sample_world(q)).collect();
    for i in 0..4 {
        assert!(
            after[i] < before[i] - 0.01,
            "orbit point {i} changed: {} -> {}",
            before[i],
            after[i]
        );
        assert!(
            (after[i] - after[0]).abs() < 1e-3,
            "orbit points match: {} vs {}",
            after[i],
            after[0]
        );
    }
    assert!(
        (doc.volume.sample_world(between) - before_between).abs() < 1e-6,
        "a point between the radial copies is untouched"
    );

    // A point on the Y axis has one image. Radial 4 with X mirror on the +X axis gives four
    // unique images, not eight; off the axes it gives eight.
    let mut a = sphere_doc(32.0);
    let on_axis = a.apply_stroke(&p, &[Vec3::new(0.0, 0.5, 0.0)]).unwrap();
    assert_eq!(on_axis.dabs, 1, "points on the Y axis are not repeated");
    let mut b = sphere_doc(32.0);
    let px = BrushParams {
        symmetry_x: true,
        ..p.clone()
    };
    let on_x = b.apply_stroke(&px, &[Vec3::new(0.5, 0.0, 0.0)]).unwrap();
    assert_eq!(on_x.dabs, 4, "radial 4 plus X mirror overlaps on the axes");
    let mut c = sphere_doc(32.0);
    let off = c.apply_stroke(&px, &[Vec3::new(0.4, 0.1, 0.25)]).unwrap();
    assert_eq!(off.dabs, 8, "radial 4 plus X mirror off the axes");
}

#[test]
fn symmetry_applies_to_polygroups_and_polypaint() {
    let mut doc = sphere_doc(32.0);
    doc.set_symmetry(Symmetry {
        y: true,
        radial: 2,
        ..Default::default()
    });
    let hit = doc
        .volume
        .raycast(Vec3::new(0.3, 2.0, 0.1), Vec3::NEG_Y, 10.0)
        .unwrap()
        .1;
    // Radial 2 about Y turns (x, y, z) into (-x, y, -z); the Y mirror flips y.
    let images = [
        hit,
        Vec3::new(-hit.x, hit.y, -hit.z),
        Vec3::new(hit.x, -hit.y, hit.z),
        Vec3::new(-hit.x, -hit.y, -hit.z),
    ];

    // Polygroup paint repeats under the symmetry.
    doc.paint_group(&[hit], 0.12, 3).unwrap();
    for (i, &q) in images.iter().enumerate() {
        let g = doc.volume.world_to_grid(q);
        let cell = grid(g);
        assert_eq!(
            doc.volume.group_at(cell),
            3,
            "polygroup copy {i} at {q} must be painted"
        );
    }

    // Polypaint repeats under the symmetry too.
    doc.paint_color(&[hit], 0.12, [0.9, 0.1, 0.2], 1.0).unwrap();
    for (i, &q) in images.iter().enumerate() {
        let (c, painted) = doc.pick_color(q).unwrap();
        assert!(painted, "paint copy {i} at {q} must exist");
        assert!(c[0] > 0.5, "paint copy {i} is red: {c:?}");
    }
}

#[test]
fn symmetry_round_trips_in_format_v6_and_v5_files_open() {
    let dir = tmp("v6");
    let path = dir.join("sym.gouge");
    let mut doc = sphere_doc(24.0);
    doc.set_symmetry(Symmetry {
        x: true,
        y: true,
        z: false,
        radial: 6,
    });
    save_doc(&doc, &path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    assert_eq!(&bytes[..6], &b"GOUGE\0"[..]);
    assert_eq!(u16::from_le_bytes([bytes[6], bytes[7]]), 11);
    assert_eq!(fileio::FORMAT_VERSION, 11);
    let loaded = load_doc(&path).unwrap();
    assert_eq!(
        loaded.symmetry(),
        Symmetry {
            x: true,
            y: true,
            z: false,
            radial: 6
        }
    );

    // Radial counts are clamped to 1 to 32, and a stroke spec restores what it overrides.
    doc.set_symmetry(Symmetry {
        radial: 99,
        ..Default::default()
    });
    assert_eq!(doc.radial_count(), 32);
    let spec: StrokeSpec = serde_json::from_str(
        r#"{"brush":"draw","radius":0.1,"strength":0.5,"radial":0,"lazy":0.05,
            "strokes":[{"points":[[0.0,0.5,0.0]]}]}"#,
    )
    .unwrap();
    let mut d2 = sphere_doc(24.0);
    d2.symmetry_z = true;
    d2.apply_spec(&spec).unwrap();
    assert_eq!(
        d2.symmetry(),
        Symmetry {
            x: false,
            y: false,
            z: true,
            radial: 1
        },
        "spec overrides are restored on the document"
    );

    // A version 5 header has no Y/Z mirror or radial fields and still opens with them off.
    let vol = &d2.volume;
    let header = serde_json::json!({
        "format": "gouge",
        "format_version": 5,
        "gouge_version": "1.0.0",
        "name": "old v5",
        "symmetry_x": true,
        "active_subtool": 0,
        "subtools": [{
            "name": "base",
            "visible": true,
            "material": "clay",
            "active_level": 0,
            "levels": [{
                "res": vol.res,
                "origin": vol.origin.to_array(),
                "solid": [],
                "blocks": [],
                "masks": [],
                "groups": [],
                "colors": []
            }],
            "layers": [],
            "active_layer": null
        }]
    });
    let json = serde_json::to_vec(&header).unwrap();
    let mut file = Vec::new();
    file.extend_from_slice(b"GOUGE\0");
    file.extend_from_slice(&5u16.to_le_bytes());
    file.extend_from_slice(&(json.len() as u32).to_le_bytes());
    file.extend_from_slice(&json);
    let old = fileio::from_bytes(&file).expect("a v5 file still opens");
    assert_eq!(old.name, "old v5");
    assert_eq!(
        old.symmetry(),
        Symmetry {
            x: true,
            y: false,
            z: false,
            radial: 1
        }
    );
}

#[test]
fn lazy_mouse_smooths_jitter_reaches_the_end_and_matches_a_growing_session() {
    // Arc along the equator from x = -0.3 to x = 0.3 on the +Z side of the unit-diameter
    // sphere, with or without a saw-tooth jitter of +-0.04 in Z.
    let path = |jitter: bool| -> Vec<Vec3> {
        (0..=48)
            .map(|i| {
                let t = i as f32 / 48.0;
                let x = -0.3 + 0.6 * t;
                let z = (0.25 - x * x).max(0.0).sqrt()
                    + if jitter {
                        0.04 * if i % 2 == 0 { 1.0 } else { -1.0 }
                    } else {
                        0.0
                    };
                Vec3::new(x, 0.0, z)
            })
            .collect()
    };
    let mut straight = sphere_doc(64.0);
    let plain_params = params(BrushKind::Inflate, 0.05, 0.8);
    straight.apply_stroke(&plain_params, &path(false)).unwrap();
    let straight_vol = straight.volume.clone();

    // Jitter without lazy mouse touches more blocks and moves the surface further from the
    // straight stroke than jitter with lazy mouse.
    let mut plain = straight.clone();
    let plain_stats = plain.apply_stroke(&plain_params, &path(true)).unwrap();
    let lazy_params = BrushParams {
        lazy: 0.15,
        ..plain_params.clone()
    };
    let mut lazy = straight.clone();
    let lazy_stats = lazy.apply_stroke(&lazy_params, &path(true)).unwrap();
    assert!(
        plain_stats.blocks_changed > lazy_stats.blocks_changed,
        "lazy mouse must skip jitter blocks: plain {} vs lazy {}",
        plain_stats.blocks_changed,
        lazy_stats.blocks_changed
    );
    assert!(lazy_stats.blocks_changed > 0);
    let plain_dev = field_diff(&plain.volume, &straight_vol);
    let lazy_dev = field_diff(&lazy.volume, &straight_vol);
    assert!(
        lazy_dev < plain_dev * 0.75,
        "lazy stroke stays closer to the straight stroke: lazy {lazy_dev} vs plain {plain_dev}"
    );

    // The lazy anchor catches up at the end: the stroke reaches the last cursor point.
    let last = *path(true).last().unwrap();
    let before = straight_vol.sample_world(last);
    let after = lazy.volume.sample_world(last);
    assert!(
        after < before - 0.005,
        "lazy stroke must reach the last point: {before} -> {after}"
    );

    // Deterministic: the same stroke twice gives the same field.
    let mut again = straight.clone();
    again.apply_stroke(&lazy_params, &path(true)).unwrap();
    assert_eq!(fileio::to_bytes(&again), fileio::to_bytes(&lazy));

    // A growing interactive session gives the same result as one apply_stroke call.
    let pts = path(true);
    let mut session_doc = straight.clone();
    let mut session = session_doc.begin_stroke(&lazy_params, &pts[..1]).unwrap();
    for k in 2..=pts.len() {
        session_doc.step_stroke(&mut session, &pts[..k]).unwrap();
    }
    session_doc.finish_stroke(session, &pts);
    assert_eq!(
        fileio::to_bytes(&session_doc),
        fileio::to_bytes(&lazy),
        "incremental lazy stroke must match a single call"
    );

    // Zero lazy leaves the stroke identical to the same parameters without the field set.
    let mut z = straight.clone();
    let zero_lazy = BrushParams {
        lazy: 0.0,
        ..plain_params.clone()
    };
    z.apply_stroke(&zero_lazy, &path(true)).unwrap();
    assert_eq!(fileio::to_bytes(&z), fileio::to_bytes(&plain));
}
