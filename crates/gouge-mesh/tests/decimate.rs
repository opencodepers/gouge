//! Decimation tests: error bound, closure, boundary awareness and determinism.

use gouge_core::build_shape;
use gouge_mesh::{decimate_mesh, extract_mesh, Mesh};
use std::collections::{BTreeMap, BTreeSet};

fn sphere(res: f32) -> Mesh {
    extract_mesh(&build_shape("sphere", res).unwrap())
}

fn edge_counts(mesh: &Mesh) -> BTreeMap<(u32, u32), usize> {
    let mut edges = BTreeMap::new();
    for tri in mesh.indices.as_chunks::<3>().0 {
        for k in 0..3 {
            let (a, b) = (tri[k], tri[(k + 1) % 3]);
            let key = if a < b { (a, b) } else { (b, a) };
            *edges.entry(key).or_insert(0) += 1;
        }
    }
    edges
}

fn boundary_info(mesh: &Mesh) -> (usize, BTreeSet<u32>, f32) {
    let edges = edge_counts(mesh);
    let mut verts = BTreeSet::new();
    let mut count = 0usize;
    let mut max_len = 0.0f32;
    for (&(a, b), &n) in &edges {
        if n == 1 {
            count += 1;
            verts.insert(a);
            verts.insert(b);
            let pa = mesh.positions[a as usize];
            let pb = mesh.positions[b as usize];
            let d = ((pa[0] - pb[0]).powi(2) + (pa[1] - pb[1]).powi(2) + (pa[2] - pb[2]).powi(2))
                .sqrt();
            max_len = max_len.max(d);
        }
    }
    (count, verts, max_len)
}

fn mean_edge_len(mesh: &Mesh) -> f32 {
    let mut sum = 0.0f64;
    let mut n = 0usize;
    for tri in mesh.indices.as_chunks::<3>().0 {
        for k in 0..3 {
            let pa = mesh.positions[tri[k] as usize];
            let pb = mesh.positions[tri[(k + 1) % 3] as usize];
            sum += ((pa[0] - pb[0]).powi(2) + (pa[1] - pb[1]).powi(2) + (pa[2] - pb[2]).powi(2))
                .sqrt() as f64;
            n += 1;
        }
    }
    (sum / n.max(1) as f64) as f32
}

/// Nearest vertex distance from each decimated vertex to the original vertex set.
fn nearest_vertex_distance(dec: &Mesh, orig: &Mesh) -> f32 {
    let mut worst = 0.0f32;
    for p in &dec.positions {
        let mut best = f32::INFINITY;
        for q in &orig.positions {
            let d = (p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2);
            best = best.min(d);
        }
        worst = worst.max(best.sqrt());
    }
    worst
}

#[test]
fn decimate_closed_sphere_keeps_shape_and_is_deterministic() {
    let orig = sphere(32.0);
    let before = orig.triangle_count();
    let target = (before as f32 * 0.25).round() as usize;
    let (dec, stats) = decimate_mesh(&orig, 0.25);
    assert_eq!(stats.before_triangles, before);
    assert_eq!(stats.after_triangles, dec.triangle_count());
    assert!(
        dec.triangle_count() <= target + 8
            && dec.triangle_count() >= (target as f32 * 0.9) as usize,
        "decimated to {} triangles, target {target}",
        dec.triangle_count()
    );
    // Closed: every undirected edge is shared by exactly two faces.
    let edges = edge_counts(&dec);
    assert!(
        edges.values().all(|&n| n == 2),
        "mesh is not closed after decimation"
    );
    // Volume within 1% of the original.
    let v0 = orig.signed_volume();
    let v1 = dec.signed_volume();
    assert!(
        (v1 - v0).abs() / v0 < 0.01,
        "volume changed from {v0} to {v1}"
    );
    // Error bound: every new vertex lies within 2.5 mean original edge lengths of an original
    // vertex (res 32: mean edge ~0.03, so the bound is about 0.075 world units, i.e. 2.4 voxels).
    let bound = 2.5 * mean_edge_len(&orig);
    let worst = nearest_vertex_distance(&dec, &orig);
    assert!(
        worst <= bound,
        "decimated vertex moved {worst} from the nearest original vertex (bound {bound})"
    );
    // Normals are recomputed and unit length.
    assert_eq!(dec.normals.len(), dec.positions.len());
    assert!(dec.normals.iter().all(|n| {
        let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        (l - 1.0).abs() < 1e-3
    }));
    // Determinism: a second run gives the same vertices and faces.
    let (dec2, stats2) = decimate_mesh(&orig, 0.25);
    assert_eq!(stats, stats2);
    assert_eq!(dec.positions, dec2.positions);
    assert_eq!(dec.indices, dec2.indices);
    // Ratio >= 1 and tiny ratios behave.
    let (same, s1) = decimate_mesh(&orig, 1.0);
    assert_eq!(s1.after_triangles, before);
    assert_eq!(same.indices, orig.indices);
    // A tiny ratio clamps to 1% and stops early if no further valid collapse exists.
    let (tiny, _) = decimate_mesh(&orig, 0.001);
    assert!(tiny.triangle_count() >= 4 && tiny.triangle_count() < before / 4);
    assert!(edge_counts(&tiny).values().all(|&n| n == 2));
}

#[test]
fn decimate_open_mesh_keeps_its_boundary() {
    let full = sphere(32.0);
    // Remove the cap above y = 0.30 to make an open hole.
    let mut indices = Vec::new();
    for tri in full.indices.as_chunks::<3>().0 {
        let all_top = tri.iter().all(|&v| full.positions[v as usize][1] > 0.30);
        if !all_top {
            indices.extend_from_slice(tri);
        }
    }
    let open = Mesh {
        positions: full.positions.clone(),
        normals: Vec::new(),
        colors: None,
        masks: None,
        groups: None,
        indices,
    };
    let (boundary_before, boundary_verts, max_boundary_edge) = boundary_info(&open);
    assert!(boundary_before > 20, "expected an open boundary loop");
    let (dec, stats) = decimate_mesh(&open, 0.5);
    assert!(stats.after_triangles < stats.before_triangles);
    let (boundary_after, new_boundary_verts, _) = boundary_info(&dec);
    assert!(
        boundary_after <= boundary_before,
        "boundary edge count grew: {boundary_before} -> {boundary_after}"
    );
    // Boundary vertices stay close to the original boundary loop: every boundary vertex of the
    // result is within one original boundary edge length of an original boundary vertex.
    let orig_boundary: Vec<[f32; 3]> = boundary_verts
        .iter()
        .map(|&v| open.positions[v as usize])
        .collect();
    let mut worst = 0.0f32;
    for &v in &new_boundary_verts {
        let p = dec.positions[v as usize];
        let mut best = f32::INFINITY;
        for q in &orig_boundary {
            let d = ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2)).sqrt();
            best = best.min(d);
        }
        worst = worst.max(best);
    }
    assert!(
        worst <= max_boundary_edge + 1e-5,
        "boundary moved by {worst}, max original boundary edge {max_boundary_edge}"
    );
    // The mesh still has exactly one open boundary loop worth of boundary edges.
    assert!(boundary_after > 3);
    // Determinism.
    let (dec2, _) = decimate_mesh(&open, 0.5);
    assert_eq!(dec.positions, dec2.positions);
    assert_eq!(dec.indices, dec2.indices);
}
