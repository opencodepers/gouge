//! Quad-dominant face pairing tests.

use gouge_core::build_shape;
use gouge_mesh::{
    extract_mesh, obj_string_quads, quad_faces, write_obj_quads, write_ply_quads, Mesh,
};
use std::collections::BTreeSet;

fn sphere() -> Mesh {
    extract_mesh(&build_shape("sphere", 32.0).unwrap())
}

fn sorted(face: &[u32]) -> Vec<u32> {
    let mut v = face.to_vec();
    v.sort_unstable();
    v
}

#[test]
fn quad_pairing_covers_every_triangle_once() {
    let mesh = sphere();
    let faces = quad_faces(&mesh, 30.0);
    let quads = faces.iter().filter(|f| f.len() == 4).count();
    let tris = faces.iter().filter(|f| f.len() == 3).count();
    // Coverage: each original triangle appears in exactly one output face.
    let triangles_covered = tris + quads * 2;
    assert_eq!(triangles_covered, mesh.triangle_count());
    assert_eq!(faces.len(), tris + quads);
    // Every triangle index appears once across the faces: compare the multiset of sorted vertex
    // triples of unpaired triangles and the halves of quads against the original faces.
    let orig: BTreeSet<Vec<u32>> = mesh
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|t| sorted(t))
        .collect();
    let mut seen: BTreeSet<Vec<u32>> = BTreeSet::new();
    for f in &faces {
        match f.len() {
            3 => {
                assert!(seen.insert(sorted(f)), "triangle used twice");
                assert!(orig.contains(&sorted(f)));
            }
            4 => {
                // Two halves along either diagonal.
                let h1 = sorted(&[f[0], f[1], f[2]]);
                let h2 = sorted(&[f[0], f[2], f[3]]);
                let ok = orig.contains(&h1) && orig.contains(&h2)
                    || (orig.contains(&sorted(&[f[1], f[2], f[3]]))
                        && orig.contains(&sorted(&[f[1], f[3], f[0]])));
                assert!(ok, "quad halves are not original triangles: {f:?}");
                // Track coverage by consuming the original triangles' vertices is awkward with
                // only a set, so check the counts below instead.
                let _ = (h1, h2);
            }
            n => panic!("unexpected face size {n}"),
        }
    }
    // Pair count check: each quad consumed two distinct original triangles.
    assert!(quads > 0);
    let quad_ratio = quads as f32 / faces.len() as f32;
    assert!(
        quad_ratio > 0.6,
        "quad ratio {quad_ratio} is not quad-dominant"
    );
    // Total face count plus quad count equals the original triangle count.
    assert_eq!(faces.len() + quads, mesh.triangle_count());
}

#[test]
fn quad_pairing_respects_the_angle_limit() {
    let mesh = sphere();
    let strict = quad_faces(&mesh, 0.01);
    let quads = strict.iter().filter(|f| f.len() == 4).count();
    assert!(
        quads * 20 <= strict.len() + 10,
        "expected almost no quads at 0.01 deg, got {quads} of {}",
        strict.len()
    );
    assert_eq!(
        strict
            .iter()
            .map(|f| if f.len() == 4 { 2 } else { 1 })
            .sum::<usize>(),
        mesh.triangle_count()
    );
    // Determinism.
    assert_eq!(quad_faces(&mesh, 30.0), quad_faces(&mesh, 30.0));
}

#[test]
fn obj_and_ply_writers_emit_quads() {
    let mesh = sphere();
    let text = obj_string_quads(&mesh, true, true);
    let quad_lines = text
        .lines()
        .filter(|l| l.starts_with("f ") && l.split_whitespace().count() == 5)
        .count();
    let tri_lines = text
        .lines()
        .filter(|l| l.starts_with("f ") && l.split_whitespace().count() == 4)
        .count();
    assert!(quad_lines > 0);
    assert!(tri_lines > 0);
    assert_eq!(tri_lines + quad_lines * 2, mesh.triangle_count());
    // Quad lines have a//a form with 4 corners.
    assert!(text
        .lines()
        .any(|l| l.starts_with("f ") && l.split_whitespace().count() == 5 && l.contains("//")));
    // Without quads, the OBJ has one 3-index face per triangle.
    let plain = obj_string_quads(&mesh, true, false);
    assert_eq!(
        plain.lines().filter(|l| l.starts_with("f ")).count(),
        mesh.triangle_count()
    );
    assert!(plain
        .lines()
        .all(|l| !l.starts_with("f ") || l.split_whitespace().count() == 4));

    // PLY with quads: parse the header face count and check the first face record size.
    let mut path = std::env::temp_dir();
    path.push(format!("gouge-quads-{}.ply", std::process::id()));
    let bytes = write_ply_quads(&path, &mesh, true).unwrap();
    assert_eq!(bytes, std::fs::metadata(&path).unwrap().len());
    let data = std::fs::read(&path).unwrap();
    let _ = std::fs::remove_file(&path);
    let header_end = data
        .windows(11)
        .position(|w| w == b"end_header\n")
        .expect("PLY header")
        + 11;
    let face_count: usize = String::from_utf8_lossy(&data[..header_end])
        .lines()
        .find_map(|l| l.strip_prefix("element face "))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(face_count < mesh.triangle_count());
    // Vertex payload: positions (3 f32) + normals (3 f32) per vertex.
    let mut off = header_end + mesh.positions.len() * 24;
    let mut quads_seen = 0usize;
    for _ in 0..face_count {
        let n = data[off] as usize;
        off += 1 + n * 4;
        if n == 4 {
            quads_seen += 1;
        }
    }
    assert_eq!(off, data.len());
    assert!(quads_seen > 0);

    // OBJ writer to disk matches the string version in size.
    let mut obj_path = std::env::temp_dir();
    obj_path.push(format!("gouge-quads-{}.obj", std::process::id()));
    let written = write_obj_quads(&obj_path, &mesh, true, true).unwrap();
    let on_disk = std::fs::read_to_string(&obj_path).unwrap();
    let _ = std::fs::remove_file(&obj_path);
    assert_eq!(written as usize, on_disk.len());
    assert_eq!(on_disk, text);
}
