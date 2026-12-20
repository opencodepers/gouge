//! Golden hashes recorded from v0.1.0. The v0.2.0 parallel field edits, remesh and history must
//! give bit-identical fields for any worker thread count. One test function owns the process-wide
//! thread setting (other tests live in separate test binaries).

use glam::Vec3;
use gouge_core::doc::{SculptDoc, StrokeSpec};
use gouge_core::{build_shape, threads, BrushKind, BrushParams, Falloff};

/// FNV-1a over the resolution, active block coordinates and data, mask blocks and solid columns.
fn fnv_volume(doc: &SculptDoc) -> u64 {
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
        let d = vol.block_data(b).unwrap();
        for v in d.iter() {
            mix(v.to_bits());
        }
    }
    for b in vol.mask_coords() {
        mix(b[0] as u32);
        mix(b[1] as u32);
        mix(b[2] as u32);
        let m = vol.mask_block_at(b).unwrap();
        for v in m.iter() {
            mix(*v as u32);
        }
    }
    for (col, list) in vol.solid_columns() {
        mix(col.0 as u32);
        mix(col.1 as u32);
        for (a, b) in list {
            mix(a as u32);
            mix(b as u32);
        }
    }
    h
}

fn params(kind: BrushKind, radius: f32, strength: f32) -> BrushParams {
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

fn stone_spec() -> StrokeSpec {
    let text = std::fs::read_to_string("../../examples/strokes/stone.json").unwrap();
    serde_json::from_str(&text).unwrap()
}

fn head_stone() -> (SculptDoc, usize, usize) {
    let vol = build_shape("head", 64.0).unwrap();
    let mut doc = SculptDoc::new("head", vol);
    let stats = doc.apply_spec(&stone_spec()).unwrap();
    let blocks: usize = stats.iter().map(|s| s.blocks_changed).sum();
    let dabs: usize = stats.iter().map(|s| s.dabs).sum();
    (doc, blocks, dabs)
}

fn sphere_mix() -> SculptDoc {
    let mut doc = SculptDoc::new("sphere", build_shape("sphere", 48.0).unwrap());
    let pts = [
        Vec3::new(0.0, 0.5, 0.0),
        Vec3::new(0.12, 0.48, 0.0),
        Vec3::new(0.24, 0.44, 0.0),
    ];
    doc.apply_stroke(&params(BrushKind::Draw, 0.12, 0.6), &pts)
        .unwrap();
    doc.apply_stroke(&params(BrushKind::Inflate, 0.15, -0.5), &pts)
        .unwrap();
    doc.apply_stroke(&params(BrushKind::Smooth, 0.15, 0.7), &pts)
        .unwrap();
    doc.apply_stroke(&params(BrushKind::Flatten, 0.12, 0.5), &pts)
        .unwrap();
    doc.apply_stroke(&params(BrushKind::Pinch, 0.1, 0.5), &pts)
        .unwrap();
    doc.apply_stroke(
        &params(BrushKind::Grab, 0.15, 0.8),
        &[Vec3::new(0.0, 0.5, 0.0), Vec3::new(0.05, 0.62, 0.03)],
    )
    .unwrap();
    doc.apply_stroke(&params(BrushKind::Mask, 0.12, 0.8), &pts)
        .unwrap();
    doc.apply_stroke(&params(BrushKind::Unmask, 0.1, 0.5), &pts)
        .unwrap();
    doc
}

const GOLDEN_A_HEAD64_STONE: u64 = 0x49aa4738b710eae4;
const GOLDEN_B_SPHERE48_MIX: u64 = 0x62cf650c2d9c2da2;
const GOLDEN_C_SPHERE48_REMESH72: u64 = 0xe61079671fe9577b;
const GOLDEN_D_HEAD64_STONE_REMESH96: u64 = 0xe431b979da2ce47d;

#[test]
fn golden_hashes_match_v010_for_any_thread_count() {
    let mut results = Vec::new();
    for threads_n in [1usize, 4] {
        threads::set(threads_n);
        assert_eq!(threads::count(), threads_n);

        let (doc, blocks, dabs) = head_stone();
        assert_eq!(dabs, 267, "stroke dab count");
        // v0.1.0 reported 212 changed blocks; v0.2.0 does not write unchanged blocks back, so the
        // field is identical while the count is smaller.
        assert_eq!(blocks, 190, "changed blocks with skip-unchanged writes");

        let b = fnv_volume(&sphere_mix());

        let mut doc3 = SculptDoc::new("sphere", build_shape("sphere", 48.0).unwrap());
        doc3.remesh(72.0).unwrap();

        let mut doc4 = SculptDoc::new("head", build_shape("head", 64.0).unwrap());
        doc4.apply_spec(&stone_spec()).unwrap();
        doc4.remesh(96.0).unwrap();

        results.push((
            threads_n,
            fnv_volume(&doc),
            b,
            fnv_volume(&doc3),
            fnv_volume(&doc4),
        ));
    }
    threads::set(0);

    for (n, a, b, c, d) in &results {
        assert_eq!(*a, GOLDEN_A_HEAD64_STONE, "golden A with {n} threads");
        assert_eq!(*b, GOLDEN_B_SPHERE48_MIX, "golden B with {n} threads");
        assert_eq!(*c, GOLDEN_C_SPHERE48_REMESH72, "golden C with {n} threads");
        assert_eq!(
            *d, GOLDEN_D_HEAD64_STONE_REMESH96,
            "golden D with {n} threads"
        );
    }
    let (_, a1, b1, c1, d1) = &results[0];
    let (_, a4, b4, c4, d4) = &results[1];
    assert_eq!(
        (a1, b1, c1, d1),
        (a4, b4, c4, d4),
        "thread count changed the field"
    );
}

#[test]
fn map_chunks_keeps_order_and_visits_every_item() {
    let items: Vec<u32> = (0..1000).collect();
    for n in [1usize, 2, 3, 8] {
        threads::set(n);
        let out = threads::map_chunks(&items, |part| part.iter().map(|v| v * 2).collect());
        let want: Vec<u32> = items.iter().map(|v| v * 2).collect();
        assert_eq!(out, want, "map_chunks with {n} threads");
    }
    threads::set(0);
    // Small inputs run on the caller thread and still return every result in order.
    let small = [3u32, 1, 2];
    assert_eq!(threads::map_chunks(&small, |part| part.to_vec()), small);
}
