//! Mesh extraction golden hash from v0.1.0. v0.2.0 extracts in parallel; the output must stay
//! bit-identical for any worker thread count.

use gouge_core::{build_shape, threads};

const GOLDEN_MESH_HEAD48: u64 = 0x776d6cebdaadccc7;

#[test]
fn golden_mesh_matches_v010_for_any_thread_count() {
    let head = build_shape("head", 48.0).unwrap();
    let mut hashes = Vec::new();
    for n in [1usize, 2, 4] {
        threads::set(n);
        assert_eq!(threads::count(), n);
        let mesh = gouge_mesh::extract_mesh(&head);
        let mut h: u64 = 0xcbf29ce484222325;
        let mut mix = |v: u32| {
            for byte in v.to_le_bytes() {
                h ^= byte as u64;
                h = h.wrapping_mul(0x100000001b3);
            }
        };
        for p in &mesh.positions {
            for a in p {
                mix(a.to_bits());
            }
        }
        for v in &mesh.normals {
            for a in v {
                mix(a.to_bits());
            }
        }
        for i in &mesh.indices {
            mix(*i);
        }
        assert_eq!(h, GOLDEN_MESH_HEAD48, "mesh hash with {n} threads");
        assert_eq!(mesh.triangle_count(), 26228);
        assert_eq!(mesh.vertex_count(), 13116);
        hashes.push(h);
    }
    threads::set(0);
    assert!(hashes.windows(2).all(|w| w[0] == w[1]));
}
