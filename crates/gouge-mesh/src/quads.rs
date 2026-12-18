//! Quad-dominant face pairing for OBJ and PLY export.
//!
//! The in-memory mesh and STL export stay triangles. For OBJ and PLY, adjacent triangles that
//! share an interior edge can be written as one four-sided face. This is greedy and
//! quad-dominant only: a face is paired when the two triangles are fairly coplanar and the
//! merged quad is convex, so a closed mesh comes out at best with about half of its faces as
//! quads. Nothing here changes vertex positions or normals.

use super::mesh::Mesh;
use glam::Vec3;
use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;

/// Pair triangles into quads where possible.
///
/// Two triangles that share an undirected edge (and no other triangle shares it) become one
/// quad when their face normals differ by at most `max_angle_deg` and the merged quad is
/// convex. Each triangle is used at most once. Shared edges are visited in sorted order, so the
/// result is deterministic. Faces are returned in mesh order: a quad replaces its lower-indexed
/// triangle, unmatched triangles stay triangles.
pub fn quad_faces(mesh: &Mesh, max_angle_deg: f32) -> Vec<Vec<u32>> {
    let tris: Vec<[u32; 3]> = mesh.indices.as_chunks::<3>().0.to_vec();
    let ntris = tris.len();
    let pos = |i: u32| Vec3::from_array(mesh.positions[i as usize]);
    let normal = |t: &[u32; 3]| -> Option<Vec3> {
        let n = (pos(t[1]) - pos(t[0])).cross(pos(t[2]) - pos(t[0]));
        if n.length_squared() > 1e-24 {
            Some(n.normalize())
        } else {
            None
        }
    };
    let cos_limit = max_angle_deg.max(0.0).to_radians().cos();

    // Undirected edge -> triangles that use it, in triangle order.
    let mut edges: BTreeMap<(u32, u32), Vec<usize>> = BTreeMap::new();
    for (ti, t) in tris.iter().enumerate() {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            if a == b {
                continue;
            }
            let key = if a < b { (a, b) } else { (b, a) };
            edges.entry(key).or_default().push(ti);
        }
    }

    let mut pair_with: Vec<Option<(usize, [u32; 4])>> = vec![None; ntris];
    let mut used = vec![false; ntris];
    for (&(ea, eb), tris_on_edge) in &edges {
        if tris_on_edge.len() != 2 {
            continue;
        }
        let (t1i, t2i) = (tris_on_edge[0], tris_on_edge[1]);
        if used[t1i] || used[t2i] {
            continue;
        }
        let (t1, t2) = (tris[t1i], tris[t2i]);
        let Some(n1) = normal(&t1) else { continue };
        let Some(n2) = normal(&t2) else { continue };
        if n1.dot(n2) < cos_limit {
            continue;
        }
        // Rotate both triangles so the shared edge runs (ea -> eb) in t1 and (eb -> ea) in t2.
        let Some(r1) = rotate_to_edge(&t1, ea, eb) else {
            continue;
        };
        let Some(r2) = rotate_to_edge(&t2, eb, ea) else {
            continue;
        };
        // t1 = (ea, eb, c1), t2 = (eb, ea, c2): outer loop is ea -> c2 -> eb -> c1.
        let quad = [r1[0], r2[2], r1[1], r1[2]];
        if !is_convex_quad(&[pos(quad[0]), pos(quad[1]), pos(quad[2]), pos(quad[3])]) {
            continue;
        }
        let first = t1i.min(t2i);
        pair_with[first] = Some((t1i.max(t2i), quad));
        used[t1i] = true;
        used[t2i] = true;
    }

    let mut faces: Vec<Vec<u32>> = Vec::with_capacity(ntris);
    for i in 0..ntris {
        if let Some((_, quad)) = pair_with[i] {
            faces.push(quad.to_vec());
        } else if !used[i] {
            faces.push(tris[i].to_vec());
        }
    }
    faces
}

/// Pair triangles into quads using a per-vertex tangent direction field (edge-loop guidance).
///
/// Same validity rules as `quad_faces` (shared edge used by exactly two triangles, face
/// normals within `max_angle_deg`, convex merged quad, each triangle used at most once), but
/// candidates are ranked instead of visited in edge order: a candidate scores higher when the
/// quad's edges line up with the direction field averaged over its four vertices, so quads
/// form strips that follow the field (guide tangents and curvature direction). Ties break on
/// the shared edge, so the result is deterministic. Falls back to `quad_faces` when `dirs`
/// is `None` or has the wrong length.
pub fn quad_faces_guided(mesh: &Mesh, max_angle_deg: f32, dirs: Option<&[Vec3]>) -> Vec<Vec<u32>> {
    let Some(dirs) = dirs.filter(|d| d.len() == mesh.positions.len()) else {
        return quad_faces(mesh, max_angle_deg);
    };
    let tris: Vec<[u32; 3]> = mesh.indices.as_chunks::<3>().0.to_vec();
    let ntris = tris.len();
    let pos = |i: u32| Vec3::from_array(mesh.positions[i as usize]);
    let normal = |t: &[u32; 3]| -> Option<Vec3> {
        let n = (pos(t[1]) - pos(t[0])).cross(pos(t[2]) - pos(t[0]));
        if n.length_squared() > 1e-24 {
            Some(n.normalize())
        } else {
            None
        }
    };
    let cos_limit = max_angle_deg.max(0.0).to_radians().cos();
    let mut edges: BTreeMap<(u32, u32), Vec<usize>> = BTreeMap::new();
    for (ti, t) in tris.iter().enumerate() {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            if a == b {
                continue;
            }
            let key = if a < b { (a, b) } else { (b, a) };
            edges.entry(key).or_default().push(ti);
        }
    }
    // (score, edge key, t1, t2, quad)
    type QuadCandidate = (f32, (u32, u32), usize, usize, [u32; 4]);
    let mut cands: Vec<QuadCandidate> = Vec::new();
    for (&(ea, eb), tris_on_edge) in &edges {
        if tris_on_edge.len() != 2 {
            continue;
        }
        let (t1i, t2i) = (tris_on_edge[0], tris_on_edge[1]);
        let (t1, t2) = (tris[t1i], tris[t2i]);
        let Some(n1) = normal(&t1) else { continue };
        let Some(n2) = normal(&t2) else { continue };
        if n1.dot(n2) < cos_limit {
            continue;
        }
        let Some(r1) = rotate_to_edge(&t1, ea, eb) else {
            continue;
        };
        let Some(r2) = rotate_to_edge(&t2, eb, ea) else {
            continue;
        };
        let quad = [r1[0], r2[2], r1[1], r1[2]];
        let p = [pos(quad[0]), pos(quad[1]), pos(quad[2]), pos(quad[3])];
        if !is_convex_quad(&p) {
            continue;
        }
        let mut d = dirs[quad[0] as usize]
            + dirs[quad[1] as usize]
            + dirs[quad[2] as usize]
            + dirs[quad[3] as usize];
        if d.length_squared() < 1e-12 {
            d = n1;
        }
        let d = d.normalize();
        let u = (p[1] - p[0]).normalize_or_zero();
        let v = (p[2] - p[1]).normalize_or_zero();
        let align = u.dot(d).abs().max(v.dot(d).abs());
        let score = 2.0 * align + 0.5 * n1.dot(n2);
        cands.push((score, (ea, eb), t1i, t2i, quad));
    }
    cands.sort_by(|a, b| {
        b.0.partial_cmp(&a.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.1.cmp(&b.1))
    });
    // Every valid candidate pair, stored on both triangles: (partner, quad).
    let mut adj: Vec<Vec<(usize, [u32; 4])>> = vec![Vec::new(); ntris];
    for &(_, _, t1i, t2i, quad) in &cands {
        adj[t1i].push((t2i, quad));
        adj[t2i].push((t1i, quad));
    }
    let mut mate: Vec<Option<(usize, [u32; 4])>> = vec![None; ntris];
    // Phase 1: greedy matching in alignment order (loop-guided quads come first).
    cands.sort_by(|a, b| {
        b.0.partial_cmp(&a.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.1.cmp(&b.1))
    });
    for &(_, _, t1i, t2i, quad) in &cands {
        if mate[t1i].is_none() && mate[t2i].is_none() {
            mate[t1i] = Some((t2i, quad));
            mate[t2i] = Some((t1i, quad));
        }
    }
    // Phase 2: augment with one-step alternating paths from unmatched triangles, so the guided
    // matching pairs as many triangles as the plain greedy pairing (never fewer quads).
    let mut improved = true;
    let mut passes = 0;
    while improved && passes < 8 {
        improved = false;
        passes += 1;
        for t in 0..ntris {
            if mate[t].is_some() {
                continue;
            }
            let mut done = false;
            for &(u, quad_tu) in &adj[t] {
                if mate[u].is_none() {
                    mate[t] = Some((u, quad_tu));
                    mate[u] = Some((t, quad_tu));
                    improved = true;
                    break;
                }
                // u is matched to w; try to re-pair w with a free neighbour x.
                let w = mate[u].map(|p| p.0).unwrap_or(usize::MAX);
                if w == usize::MAX || w == t {
                    continue;
                }
                for &(x, quad_wx) in &adj[w] {
                    if x != u && mate[x].is_none() {
                        mate[w] = Some((x, quad_wx));
                        mate[x] = Some((w, quad_wx));
                        mate[t] = Some((u, quad_tu));
                        mate[u] = Some((t, quad_tu));
                        improved = true;
                        done = true;
                        break;
                    }
                }
                if done {
                    break;
                }
            }
        }
    }
    let mut faces: Vec<Vec<u32>> = Vec::with_capacity(ntris);
    for i in 0..ntris {
        match mate[i] {
            Some((j, quad)) => {
                if i < j {
                    faces.push(quad.to_vec());
                }
            }
            None => faces.push(tris[i].to_vec()),
        }
    }
    faces
}

fn rotate_to_edge(t: &[u32; 3], a: u32, b: u32) -> Option<[u32; 3]> {
    for k in 0..3 {
        if t[k] == a && t[(k + 1) % 3] == b {
            return Some([t[k], t[(k + 1) % 3], t[(k + 2) % 3]]);
        }
    }
    None
}

fn is_convex_quad(p: &[Vec3; 4]) -> bool {
    let n = (p[2] - p[0]).cross(p[3] - p[1]);
    if n.length_squared() <= 1e-24 {
        return false;
    }
    for k in 0..4 {
        let e0 = p[(k + 1) % 4] - p[k];
        let e1 = p[(k + 2) % 4] - p[(k + 1) % 4];
        if e0.cross(e1).dot(n) <= 0.0 {
            return false;
        }
    }
    true
}

/// Serialize a mesh as Wavefront OBJ, optionally writing paired triangles as quads.
pub fn obj_string_quads(mesh: &Mesh, with_normals: bool, quads: bool) -> String {
    let faces: Vec<Vec<u32>> = if quads {
        quad_faces(mesh, 30.0)
    } else {
        mesh.indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|t| t.to_vec())
            .collect()
    };
    obj_string_faces(mesh, with_normals, &faces)
}

/// Serialize a mesh as Wavefront OBJ with an explicit face list (for example the loop-guided
/// faces returned by retopology, so the exported quads match the reported stats).
pub fn obj_string_faces(mesh: &Mesh, with_normals: bool, faces: &[Vec<u32>]) -> String {
    use std::fmt::Write as _;
    let mut s = String::with_capacity(mesh.vertex_count() * 48 + faces.len() * 28);
    let _ = writeln!(s, "# Gouge v{} OBJ export", env!("CARGO_PKG_VERSION"));
    let _ = writeln!(
        s,
        "# {} vertices, {} triangles, {} faces written{}",
        mesh.vertex_count(),
        mesh.triangle_count(),
        faces.len(),
        if faces.iter().any(|f| f.len() == 4) {
            " (quad-dominant pairing)"
        } else {
            ""
        }
    );
    let _ = writeln!(s, "o gouge");
    let colors = mesh
        .colors
        .as_ref()
        .filter(|c| c.len() == mesh.positions.len());
    for (i, p) in mesh.positions.iter().enumerate() {
        if let Some(c) = colors {
            let _ = writeln!(
                s,
                "v {:.6} {:.6} {:.6} {:.5} {:.5} {:.5}",
                p[0],
                p[1],
                p[2],
                c[i][0].clamp(0.0, 1.0),
                c[i][1].clamp(0.0, 1.0),
                c[i][2].clamp(0.0, 1.0)
            );
        } else {
            let _ = writeln!(s, "v {:.6} {:.6} {:.6}", p[0], p[1], p[2]);
        }
    }
    let with_vn = with_normals && mesh.normals.len() == mesh.positions.len();
    if with_vn {
        for n in &mesh.normals {
            let _ = writeln!(s, "vn {:.5} {:.5} {:.5}", n[0], n[1], n[2]);
        }
    }
    for face in faces {
        s.push('f');
        for &v in face {
            let i = v + 1;
            if with_vn {
                let _ = write!(s, " {i}//{i}");
            } else {
                let _ = write!(s, " {i}");
            }
        }
        s.push('\n');
    }
    s
}

/// Write a mesh to a Wavefront OBJ file, optionally with quad-dominant faces.
pub fn write_obj_quads(
    path: &Path,
    mesh: &Mesh,
    with_normals: bool,
    quads: bool,
) -> Result<u64, String> {
    let faces: Vec<Vec<u32>> = if quads {
        quad_faces(mesh, 30.0)
    } else {
        mesh.indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|t| t.to_vec())
            .collect()
    };
    write_obj_faces(path, mesh, with_normals, &faces)
}

/// Write a mesh to a Wavefront OBJ file with an explicit face list.
pub fn write_obj_faces(
    path: &Path,
    mesh: &Mesh,
    with_normals: bool,
    faces: &[Vec<u32>],
) -> Result<u64, String> {
    let text = obj_string_faces(mesh, with_normals, faces);
    let mut w = std::io::BufWriter::new(
        std::fs::File::create(path).map_err(|e| format!("cannot write {}: {e}", path.display()))?,
    );
    w.write_all(text.as_bytes())
        .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    w.flush()
        .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    Ok(text.len() as u64)
}

/// Write a binary little-endian PLY file, optionally with quad-dominant faces.
pub fn write_ply_quads(path: &Path, mesh: &Mesh, quads: bool) -> Result<u64, String> {
    let faces: Vec<Vec<u32>> = if quads {
        quad_faces(mesh, 30.0)
    } else {
        mesh.indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|t| t.to_vec())
            .collect()
    };
    write_ply_faces(path, mesh, &faces)
}

/// Write a binary little-endian PLY file with an explicit face list.
pub fn write_ply_faces(path: &Path, mesh: &Mesh, faces: &[Vec<u32>]) -> Result<u64, String> {
    let f =
        std::fs::File::create(path).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    let mut w = std::io::BufWriter::new(f);
    let colors = mesh
        .colors
        .as_ref()
        .filter(|c| c.len() == mesh.positions.len());
    let mut header = String::new();
    header.push_str("ply\nformat binary_little_endian 1.0\n");
    header.push_str(&format!(
        "comment Gouge v{} PLY export\n",
        env!("CARGO_PKG_VERSION")
    ));
    header.push_str(&format!("element vertex {}\n", mesh.positions.len()));
    header.push_str("property float x\nproperty float y\nproperty float z\n");
    let with_vn = mesh.normals.len() == mesh.positions.len();
    if with_vn {
        header.push_str("property float nx\nproperty float ny\nproperty float nz\n");
    }
    if colors.is_some() {
        header.push_str("property uchar red\nproperty uchar green\nproperty uchar blue\n");
    }
    header.push_str(&format!("element face {}\n", faces.len()));
    header.push_str("property list uchar int vertex_indices\nend_header\n");
    let mut bytes = header.into_bytes();
    for (i, p) in mesh.positions.iter().enumerate() {
        for a in p {
            bytes.extend_from_slice(&a.to_le_bytes());
        }
        if with_vn {
            for a in &mesh.normals[i] {
                bytes.extend_from_slice(&a.to_le_bytes());
            }
        }
        if let Some(c) = colors {
            for a in c[i] {
                bytes.push((a.clamp(0.0, 1.0) * 255.0).round() as u8);
            }
        }
    }
    for face in faces {
        bytes.push(face.len() as u8);
        for &v in face {
            bytes.extend_from_slice(&(v as i32).to_le_bytes());
        }
    }
    w.write_all(&bytes)
        .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    w.flush()
        .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    Ok(bytes.len() as u64)
}
