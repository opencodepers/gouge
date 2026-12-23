//! Gouge mesh: dual-contouring surface extraction from the sparse SDF volume, normals, and
//! OBJ / PLY / STL import and export.

use glam::Vec3;
use gouge_core::volume::{li, BCoord, Volume};
use gouge_core::BLOCK;

pub use decimate::{decimate_mesh, decimate_mesh_weighted, DecimateStats};
pub use mesh::{Mesh, MeshError};
pub use obj::{load_obj, obj_string, obj_string_uv, parse_obj, write_obj, write_obj_uv};
pub use ply::{write_ply, write_stl};
pub use quads::{
    obj_string_faces, obj_string_quads, quad_faces, quad_faces_guided, write_obj_faces,
    write_obj_quads, write_ply_faces, write_ply_quads,
};
pub use retopo::{retopo_volume, RetopoOptions, RetopoResult, RetopoStats};
pub use topology::{
    deform_frame, deform_mesh, extract_doc_mesh, extract_doc_mesh_materials, material_index,
    merge_meshes, split_by_polygroup, SplitResult,
};

mod cage;
mod decimate;
mod mirror;
mod overlay;
mod pack;
mod quads;
mod retopo;
mod topology;
mod uv;
mod uv_edit;
mod uvbake;

pub use cage::{auto_cage, cage_inflate, cage_push, cage_smooth, cage_valid};
pub use mirror::{detect_mirror_pairs, MirrorAxis, MirrorPair, UvMirror};
pub use overlay::{cage_wire, seam_segments, selection_colors};
pub use pack::{strong_pack_uv, PackCost, PackCostWeights, StrongPackOptions};
pub use uv::{unwrap_mesh, unwrap_mesh_with_seams};
pub use uv_edit::{
    edit_island, ensure_tri_island, island_triangles, measure_uv_distortion, merge_islands,
    merge_islands_resolved, pick_seam_edge, pick_seam_edge_in_view, repack_uv, resolve_uv_island,
    set_island_tile, stitch_edges, stitch_edges_resolved, tri_island_valid, IslandDistortion,
    IslandEdit, IslandEditResult, IslandMergeResult, ResolveStats, SeamPick, UvDistortionReport,
    UvPackOptions, UvPackStats,
};
pub use uvbake::{bake_cage_maps, bake_uv_maps, export_mask_map, import_mask_map, CageHigh};

mod mesh {
    /// A triangle mesh with per-vertex normals and optional per-vertex colours.
    #[derive(Clone, Debug, Default)]
    pub struct Mesh {
        pub positions: Vec<[f32; 3]>,
        pub normals: Vec<[f32; 3]>,
        /// Per-vertex polypaint colour (0..1 RGB). `None` when the source has no polypaint.
        pub colors: Option<Vec<[f32; 3]>>,
        /// Per-vertex protection mask (0..1). `None` when the source has no mask blocks.
        pub masks: Option<Vec<f32>>,
        /// Per-vertex polygroup id (0 = ungrouped). `None` when the source has no polygroups.
        pub groups: Option<Vec<u8>>,
        pub indices: Vec<u32>,
    }

    #[derive(Debug)]
    pub struct MeshError(pub String);

    impl std::fmt::Display for MeshError {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str(&self.0)
        }
    }

    impl std::error::Error for MeshError {}

    impl Mesh {
        pub fn vertex_count(&self) -> usize {
            self.positions.len()
        }

        pub fn triangle_count(&self) -> usize {
            self.indices.len() / 3
        }

        /// Axis-aligned bounds as `(min, max)`.
        pub fn bounds(&self) -> Option<([f32; 3], [f32; 3])> {
            if self.positions.is_empty() {
                return None;
            }
            let mut lo = [f32::INFINITY; 3];
            let mut hi = [f32::NEG_INFINITY; 3];
            for p in &self.positions {
                for a in 0..3 {
                    lo[a] = lo[a].min(p[a]);
                    hi[a] = hi[a].max(p[a]);
                }
            }
            Some((lo, hi))
        }

        /// Area-weighted smooth vertex normals. Returns one normal per position.
        pub fn compute_normals(positions: &[[f32; 3]], indices: &[u32]) -> Vec<[f32; 3]> {
            let mut acc = vec![glam::Vec3::ZERO; positions.len()];
            for tri in indices.as_chunks::<3>().0 {
                let (a, b, c) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
                if a >= positions.len() || b >= positions.len() || c >= positions.len() {
                    continue;
                }
                let pa = glam::Vec3::from_array(positions[a]);
                let pb = glam::Vec3::from_array(positions[b]);
                let pc = glam::Vec3::from_array(positions[c]);
                let n = (pb - pa).cross(pc - pa);
                acc[a] += n;
                acc[b] += n;
                acc[c] += n;
            }
            acc.into_iter()
                .map(|n| {
                    if n.length_squared() > 1e-20 {
                        n.normalize().to_array()
                    } else {
                        [0.0, 1.0, 0.0]
                    }
                })
                .collect()
        }

        /// Signed volume of a closed triangle mesh (positive when outward-facing).
        pub fn signed_volume(&self) -> f64 {
            let mut v = 0.0f64;
            for tri in self.indices.as_chunks::<3>().0 {
                let a = self.positions[tri[0] as usize];
                let b = self.positions[tri[1] as usize];
                let c = self.positions[tri[2] as usize];
                let (a, b, c) = (
                    (a[0] as f64, a[1] as f64, a[2] as f64),
                    (b[0] as f64, b[1] as f64, b[2] as f64),
                    (c[0] as f64, c[1] as f64, c[2] as f64),
                );
                v += (a.0 * (b.1 * c.2 - b.2 * c.1)
                    + a.1 * (b.2 * c.0 - b.0 * c.2)
                    + a.2 * (b.0 * c.1 - b.1 * c.0))
                    / 6.0;
            }
            v
        }
    }
}

mod obj {
    use super::mesh::Mesh;
    use std::fmt::Write as _;
    use std::io::Write;
    use std::path::Path;

    /// Serialize a mesh as Wavefront OBJ (positions, normals, triangles).
    pub fn obj_string(mesh: &Mesh, with_normals: bool) -> String {
        obj_string_uv(mesh, with_normals, None)
    }

    /// Serialize a mesh as Wavefront OBJ with one UV coordinate per triangle corner.
    ///
    /// When `uvs` holds three entries per triangle (the layout order of
    /// `gouge_core::UvLayout::uvs`), the writer emits `vt u v` lines with the OBJ convention
    /// `v = 1 - uv.y` and faces reference them as `f v/vt/vn` (or `f v/vt` when normals are
    /// off). Without UV data the output is byte-identical to [`obj_string`].
    pub fn obj_string_uv(mesh: &Mesh, with_normals: bool, uvs: Option<&[[f32; 2]]>) -> String {
        let tris = mesh.triangle_count();
        let uvs = uvs.filter(|u| u.len() == tris * 3);
        let mut s = String::with_capacity(
            mesh.vertex_count() * 48 + tris * 24 + uvs.map_or(0, |u| u.len() * 24),
        );
        let _ = writeln!(s, "# Gouge v{} OBJ export", env!("CARGO_PKG_VERSION"));
        let _ = writeln!(s, "# {} vertices, {} triangles", mesh.vertex_count(), tris);
        if uvs.is_some() {
            let _ = writeln!(s, "# UV layout: {} corner coordinates", tris * 3);
        }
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
        if let Some(uvs) = uvs {
            for uv in uvs {
                let _ = writeln!(s, "vt {:.6} {:.6}", uv[0], 1.0 - uv[1]);
            }
        }
        let normals = with_normals && mesh.normals.len() == mesh.positions.len();
        if normals {
            for n in &mesh.normals {
                let _ = writeln!(s, "vn {:.5} {:.5} {:.5}", n[0], n[1], n[2]);
            }
        }
        for (ti, tri) in mesh.indices.as_chunks::<3>().0.iter().enumerate() {
            let (a, b, c) = (tri[0] + 1, tri[1] + 1, tri[2] + 1);
            match (uvs.is_some(), normals) {
                (true, true) => {
                    let (ta, tb, tc) = (ti * 3 + 1, ti * 3 + 2, ti * 3 + 3);
                    let _ = writeln!(s, "f {a}/{ta}/{a} {b}/{tb}/{b} {c}/{tc}/{c}");
                }
                (true, false) => {
                    let (ta, tb, tc) = (ti * 3 + 1, ti * 3 + 2, ti * 3 + 3);
                    let _ = writeln!(s, "f {a}/{ta} {b}/{tb} {c}/{tc}");
                }
                (false, true) => {
                    let _ = writeln!(s, "f {a}//{a} {b}//{b} {c}//{c}");
                }
                (false, false) => {
                    let _ = writeln!(s, "f {a} {b} {c}");
                }
            }
        }
        s
    }

    /// Write a mesh to a Wavefront OBJ file.
    pub fn write_obj(path: &Path, mesh: &Mesh, with_normals: bool) -> Result<u64, String> {
        write_obj_uv(path, mesh, with_normals, None)
    }

    /// Write a mesh to a Wavefront OBJ file with optional per-corner UVs.
    pub fn write_obj_uv(
        path: &Path,
        mesh: &Mesh,
        with_normals: bool,
        uvs: Option<&[[f32; 2]]>,
    ) -> Result<u64, String> {
        let text = obj_string_uv(mesh, with_normals, uvs);
        let mut w = std::io::BufWriter::new(
            std::fs::File::create(path)
                .map_err(|e| format!("cannot write {}: {e}", path.display()))?,
        );
        w.write_all(text.as_bytes())
            .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        w.flush()
            .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        Ok(text.len() as u64)
    }

    /// Parse a Wavefront OBJ text into a triangle mesh.
    pub fn parse_obj(text: &str) -> Result<Mesh, String> {
        let mut positions: Vec<[f32; 3]> = Vec::new();
        let mut normals: Vec<[f32; 3]> = Vec::new();
        let mut indices: Vec<u32> = Vec::new();
        for (line_no, raw) in text.lines().enumerate() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let mut parts = line.split_whitespace();
            match parts.next() {
                Some("v") => {
                    let vals: Vec<f32> = parts
                        .take(3)
                        .map(|t| t.parse::<f32>())
                        .collect::<Result<_, _>>()
                        .map_err(|_| format!("OBJ line {}: bad vertex", line_no + 1))?;
                    if vals.len() != 3 {
                        return Err(format!("OBJ line {}: vertex needs 3 values", line_no + 1));
                    }
                    positions.push([vals[0], vals[1], vals[2]]);
                }
                Some("vn") => {
                    let vals: Vec<f32> = parts
                        .take(3)
                        .map(|t| t.parse::<f32>())
                        .collect::<Result<_, _>>()
                        .map_err(|_| format!("OBJ line {}: bad normal", line_no + 1))?;
                    if vals.len() == 3 {
                        normals.push([vals[0], vals[1], vals[2]]);
                    }
                }
                Some("f") => {
                    let mut face: Vec<u32> = Vec::new();
                    for tok in parts {
                        let vpart = tok.split('/').next().unwrap_or("");
                        let idx: i64 = vpart
                            .parse()
                            .map_err(|_| format!("OBJ line {}: bad face index", line_no + 1))?;
                        let n = positions.len() as i64;
                        let resolved = if idx > 0 {
                            idx - 1
                        } else if idx < 0 {
                            n + idx
                        } else {
                            return Err(format!("OBJ line {}: zero face index", line_no + 1));
                        };
                        if resolved < 0 || resolved >= n {
                            return Err(format!(
                                "OBJ line {}: face index out of range",
                                line_no + 1
                            ));
                        }
                        face.push(resolved as u32);
                    }
                    if face.len() < 3 {
                        return Err(format!(
                            "OBJ line {}: face needs 3 or more vertices",
                            line_no + 1
                        ));
                    }
                    for i in 1..face.len() - 1 {
                        indices.push(face[0]);
                        indices.push(face[i]);
                        indices.push(face[i + 1]);
                    }
                }
                _ => {}
            }
        }
        if positions.is_empty() || indices.is_empty() {
            return Err("OBJ file has no triangles".to_owned());
        }
        let mesh_normals = if normals.len() == positions.len() {
            normals
        } else {
            Mesh::compute_normals(&positions, &indices)
        };
        Ok(Mesh {
            positions,
            normals: mesh_normals,
            colors: None,
            masks: None,
            groups: None,
            indices,
        })
    }

    /// Load a Wavefront OBJ file.
    pub fn load_obj(path: &std::path::Path) -> Result<Mesh, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        parse_obj(&text)
    }
}

mod ply {
    use super::mesh::Mesh;
    use std::fs::File;
    use std::io::{BufWriter, Write};
    use std::path::Path;

    /// Write a binary little-endian PLY file (positions, normals, optional colours, triangles).
    pub fn write_ply(path: &Path, mesh: &Mesh) -> Result<u64, String> {
        let f = File::create(path).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        let mut w = BufWriter::new(f);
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
        if mesh.normals.len() == mesh.positions.len() {
            header.push_str("property float nx\nproperty float ny\nproperty float nz\n");
        }
        if colors.is_some() {
            header.push_str("property uchar red\nproperty uchar green\nproperty uchar blue\n");
        }
        header.push_str(&format!("element face {}\n", mesh.indices.len() / 3));
        header.push_str("property list uchar int vertex_indices\nend_header\n");
        let mut bytes = header.into_bytes();
        for (i, p) in mesh.positions.iter().enumerate() {
            for a in p {
                bytes.extend_from_slice(&a.to_le_bytes());
            }
            if mesh.normals.len() == mesh.positions.len() {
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
        for tri in mesh.indices.as_chunks::<3>().0 {
            bytes.push(3);
            for &v in tri {
                bytes.extend_from_slice(&(v as i32).to_le_bytes());
            }
        }
        w.write_all(&bytes)
            .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        w.flush()
            .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        Ok(bytes.len() as u64)
    }

    /// Write a binary STL file. Vertex normals are recomputed per triangle.
    pub fn write_stl(path: &Path, mesh: &Mesh) -> Result<u64, String> {
        let f = File::create(path).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        let mut w = BufWriter::new(f);
        let mut header = [0u8; 80];
        let label = format!("Gouge v{} binary STL", env!("CARGO_PKG_VERSION"));
        header[..label.len()].copy_from_slice(label.as_bytes());
        w.write_all(&header)
            .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        let count = (mesh.indices.len() / 3) as u32;
        w.write_all(&count.to_le_bytes())
            .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        for tri in mesh.indices.as_chunks::<3>().0 {
            let a = glam::Vec3::from_array(mesh.positions[tri[0] as usize]);
            let b = glam::Vec3::from_array(mesh.positions[tri[1] as usize]);
            let c = glam::Vec3::from_array(mesh.positions[tri[2] as usize]);
            let n = (b - a).cross(c - a);
            let n = if n.length_squared() > 1e-20 {
                n.normalize()
            } else {
                glam::Vec3::Y
            };
            let mut rec = Vec::with_capacity(50);
            for v in [n, a, b, c] {
                for a in v.to_array() {
                    rec.extend_from_slice(&a.to_le_bytes());
                }
            }
            rec.extend_from_slice(&0u16.to_le_bytes());
            w.write_all(&rec)
                .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        }
        w.flush()
            .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        Ok(84 + count as u64 * 50)
    }
}

const AP: usize = 11;
const APN: usize = AP * AP * AP;

#[inline]
fn ai(x: i32, y: i32, z: i32) -> usize {
    ((x as usize) * AP + y as usize) * AP + z as usize
}

#[inline]
fn cell_index(cx: i32, cy: i32, cz: i32) -> usize {
    ((cx * 8 + cy) * 8 + cz) as usize
}

/// Load the 11x11x11 apron (one grid point of padding on each side) for an active block.
fn load_apron(
    vol: &Volume,
    b: BCoord,
    own: &[f32; gouge_core::BLOCK_POINTS],
    apron: &mut [f32; APN],
) {
    let base = [b[0] * BLOCK, b[1] * BLOCK, b[2] * BLOCK];
    for x in 0..AP as i32 {
        for y in 0..AP as i32 {
            for z in 0..AP as i32 {
                let lx = x - 1;
                let ly = y - 1;
                let lz = z - 1;
                let v = if (0..9).contains(&lx) && (0..9).contains(&ly) && (0..9).contains(&lz) {
                    own[li(lx, ly, lz)]
                } else {
                    vol.sample_grid_f([base[0] + lx, base[1] + ly, base[2] + lz])
                };
                apron[ai(x, y, z)] = v;
            }
        }
    }
}

#[inline]
fn apron_grad(apron: &[f32; APN], x: i32, y: i32, z: i32) -> Vec3 {
    let gx = (apron[ai(x + 1, y, z)] - apron[ai(x - 1, y, z)]) * 0.5;
    let gy = (apron[ai(x, y + 1, z)] - apron[ai(x, y - 1, z)]) * 0.5;
    let gz = (apron[ai(x, y, z + 1)] - apron[ai(x, y, z - 1)]) * 0.5;
    Vec3::new(gx, gy, gz)
}

/// Solve a 3x3 linear system with partial pivoting. Returns `None` if singular.
fn solve3(mut a: [[f32; 3]; 3], mut b: [f32; 3]) -> Option<[f32; 3]> {
    for col in 0..3 {
        let mut piv = col;
        for r in col + 1..3 {
            if a[r][col].abs() > a[piv][col].abs() {
                piv = r;
            }
        }
        if a[piv][col].abs() < 1e-9 {
            return None;
        }
        a.swap(col, piv);
        b.swap(col, piv);
        for r in col + 1..3 {
            let f = a[r][col] / a[col][col];
            for c in col..3 {
                a[r][c] -= f * a[col][c];
            }
            b[r] -= f * b[col];
        }
    }
    let mut x = [0.0f32; 3];
    for r in (0..3).rev() {
        let mut s = b[r];
        for c in r + 1..3 {
            s -= a[r][c] * x[c];
        }
        x[r] = s / a[r][r];
    }
    Some(x)
}

/// Edge corner pairs of a unit cell, encoded as corner bitmasks (x = 1, y = 2, z = 4).
const EDGES: [(usize, usize); 12] = [
    (0, 1),
    (2, 3),
    (4, 5),
    (6, 7),
    (0, 2),
    (1, 3),
    (4, 6),
    (5, 7),
    (0, 4),
    (1, 5),
    (2, 6),
    (3, 7),
];

/// Cells of one active block found by pass 1.
struct BlockCells {
    bits: [u64; 8],
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
}

/// Pass 1 for a single block: one vertex per sign-changing cell.
fn block_cells(
    vol: &Volume,
    b: BCoord,
    own: &[f32; gouge_core::BLOCK_POINTS],
    apron: &mut [f32; APN],
    out: &mut BlockCells,
) {
    load_apron(vol, b, own, apron);
    for cx in 0..8i32 {
        for cy in 0..8i32 {
            for cz in 0..8i32 {
                let mut inside = 0u8;
                for corner in 0..8usize {
                    let dx = (corner & 1) as i32;
                    let dy = ((corner >> 1) & 1) as i32;
                    let dz = ((corner >> 2) & 1) as i32;
                    if apron[ai(cx + 1 + dx, cy + 1 + dy, cz + 1 + dz)] < 0.0 {
                        inside |= 1 << corner;
                    }
                }
                if inside == 0 || inside == 0xff {
                    continue;
                }
                let c = Vec3::new(cx as f32, cy as f32, cz as f32);
                let mut m = [[0.0f32; 3]; 3];
                let mut rhs = Vec3::ZERO;
                let mut mass = Vec3::ZERO;
                let mut nsum = Vec3::ZERO;
                let mut count = 0.0f32;
                for &(ca, cb) in EDGES.iter() {
                    let ia = (
                        (ca & 1) as i32,
                        ((ca >> 1) & 1) as i32,
                        ((ca >> 2) & 1) as i32,
                    );
                    let ib = (
                        (cb & 1) as i32,
                        ((cb >> 1) & 1) as i32,
                        ((cb >> 2) & 1) as i32,
                    );
                    let va = apron[ai(cx + 1 + ia.0, cy + 1 + ia.1, cz + 1 + ia.2)];
                    let vb = apron[ai(cx + 1 + ib.0, cy + 1 + ib.1, cz + 1 + ib.2)];
                    if (va < 0.0) == (vb < 0.0) {
                        continue;
                    }
                    let denom = va - vb;
                    let t = if denom.abs() > 1e-12 {
                        (va / denom).clamp(0.0, 1.0)
                    } else {
                        0.5
                    };
                    let pa = c + Vec3::new(ia.0 as f32, ia.1 as f32, ia.2 as f32);
                    let pb = c + Vec3::new(ib.0 as f32, ib.1 as f32, ib.2 as f32);
                    let p = pa + (pb - pa) * t;
                    let ga = apron_grad(apron, cx + 1 + ia.0, cy + 1 + ia.1, cz + 1 + ia.2);
                    let gb = apron_grad(apron, cx + 1 + ib.0, cy + 1 + ib.1, cz + 1 + ib.2);
                    let mut n = ga + (gb - ga) * t;
                    if n.length_squared() < 1e-10 {
                        n = pb - pa;
                    }
                    if n.length_squared() < 1e-10 {
                        n = Vec3::Y;
                    }
                    let n = n.normalize();
                    let d = n.dot(p);
                    m[0][0] += n.x * n.x;
                    m[0][1] += n.x * n.y;
                    m[0][2] += n.x * n.z;
                    m[1][1] += n.y * n.y;
                    m[1][2] += n.y * n.z;
                    m[2][2] += n.z * n.z;
                    rhs += n * d;
                    mass += p;
                    nsum += n;
                    count += 1.0;
                }
                if count == 0.0 {
                    continue;
                }
                let mass = mass / count;
                m[1][0] = m[0][1];
                m[2][0] = m[0][2];
                m[2][1] = m[1][2];
                let lambda = 0.02 * count;
                m[0][0] += lambda;
                m[1][1] += lambda;
                m[2][2] += lambda;
                let rhs = rhs + mass * lambda;
                let v = solve3(m, rhs.to_array())
                    .map(Vec3::from_array)
                    .unwrap_or(mass);
                // Keep the vertex inside its cell.
                let v = Vec3::new(
                    v.x.clamp(c.x, c.x + 1.0),
                    v.y.clamp(c.y, c.y + 1.0),
                    v.z.clamp(c.z, c.z + 1.0),
                );
                // Smooth normal: interpolated field gradient at the vertex.
                let x0 = (v.x.floor() as i32).clamp(0, 7);
                let y0 = (v.y.floor() as i32).clamp(0, 7);
                let z0 = (v.z.floor() as i32).clamp(0, 7);
                let f = v - Vec3::new(x0 as f32, y0 as f32, z0 as f32);
                let mut nrm = Vec3::ZERO;
                for (dx, dy, dz, w) in [
                    (0, 0, 0, (1.0 - f.x) * (1.0 - f.y) * (1.0 - f.z)),
                    (1, 0, 0, f.x * (1.0 - f.y) * (1.0 - f.z)),
                    (0, 1, 0, (1.0 - f.x) * f.y * (1.0 - f.z)),
                    (1, 1, 0, f.x * f.y * (1.0 - f.z)),
                    (0, 0, 1, (1.0 - f.x) * (1.0 - f.y) * f.z),
                    (1, 0, 1, f.x * (1.0 - f.y) * f.z),
                    (0, 1, 1, (1.0 - f.x) * f.y * f.z),
                    (1, 1, 1, f.x * f.y * f.z),
                ] {
                    nrm += apron_grad(apron, x0 + 1 + dx, y0 + 1 + dy, z0 + 1 + dz) * w;
                }
                let nrm = if nrm.length_squared() > 1e-10 {
                    nrm.normalize()
                } else if nsum.length_squared() > 1e-10 {
                    nsum.normalize()
                } else {
                    Vec3::Y
                };
                let g = Vec3::new(
                    (b[0] * BLOCK) as f32 + v.x,
                    (b[1] * BLOCK) as f32 + v.y,
                    (b[2] * BLOCK) as f32 + v.z,
                );
                let w = vol.grid_to_world(g);
                out.positions.push([w.x, w.y, w.z]);
                out.normals.push([nrm.x, nrm.y, nrm.z]);
                let idx = cell_index(cx, cy, cz);
                out.bits[idx >> 6] |= 1u64 << (idx & 63);
            }
        }
    }
}

/// Extract a triangle mesh from the volume with dual contouring.
///
/// Every cell that straddles the surface gets one vertex placed by a regularised plane fit
/// (QEF) over its edge crossings. Every sign-changing grid edge joins the four surrounding cell
/// vertices into a quad, emitted as two triangles with outward winding.
///
/// Both passes run per block and are split across worker threads (`gouge_core::threads`).
/// Vertices and triangles are combined in block order, so the output is identical for any
/// thread count and identical to the v0.1.0 serial extraction.
pub fn extract_mesh(vol: &Volume) -> Mesh {
    let coords = vol.active_coords();
    let nblocks = coords.len();

    // Pass 1: one vertex per sign-changing cell, in parallel per block.
    let parts: Vec<BlockCells> = gouge_core::threads::map_chunks(&coords, |chunk| {
        let mut apron = [0.0f32; APN];
        chunk
            .iter()
            .map(|&b| {
                let mut cells = BlockCells {
                    bits: [0u64; 8],
                    positions: Vec::new(),
                    normals: Vec::new(),
                };
                if let Some(own) = vol.active_block(b) {
                    block_cells(vol, b, own, &mut apron, &mut cells);
                }
                cells
            })
            .collect()
    });
    let mut masks: Vec<[u64; 8]> = Vec::with_capacity(nblocks);
    let mut bases: Vec<u32> = Vec::with_capacity(nblocks);
    let mut positions: Vec<[f32; 3]> = Vec::new();
    let mut normals: Vec<[f32; 3]> = Vec::new();
    for part in parts {
        bases.push(positions.len() as u32);
        masks.push(part.bits);
        positions.extend(part.positions);
        normals.extend(part.normals);
    }

    // Vertex id lookup for a global cell coordinate.
    let cell_vertex = |cell: [i32; 3]| -> Option<u32> {
        let b = [
            cell[0].div_euclid(BLOCK),
            cell[1].div_euclid(BLOCK),
            cell[2].div_euclid(BLOCK),
        ];
        let bi = coords.binary_search(&b).ok()?;
        let lx = cell[0].rem_euclid(BLOCK);
        let ly = cell[1].rem_euclid(BLOCK);
        let lz = cell[2].rem_euclid(BLOCK);
        let idx = cell_index(lx, ly, lz);
        let word = idx >> 6;
        let bit = idx & 63;
        let m = masks[bi][word];
        if m & (1u64 << bit) == 0 {
            return None;
        }
        let mut rank = 0u32;
        for &m in &masks[bi][..word] {
            rank += m.count_ones();
        }
        rank += (m & ((1u64 << bit) - 1)).count_ones();
        Some(bases[bi] + rank)
    };

    // Pass 2: one quad per sign-changing grid edge, in parallel per block.
    let cell_vertex = &cell_vertex;
    let positions_ref = &positions;
    let coords_ref = &coords;
    let masks_ref = &masks;
    let parts: Vec<Vec<u32>> = gouge_core::threads::map_chunks(coords_ref, |chunk| {
        let mut apron = [0.0f32; APN];
        chunk
            .iter()
            .map(|&bc| {
                let mut indices: Vec<u32> = Vec::new();
                let bi = coords_ref.binary_search(&bc).unwrap_or(0);
                if bi >= masks_ref.len() || masks_ref[bi].iter().all(|&w| w == 0) {
                    return indices;
                }
                let Some(own) = vol.active_block(bc) else {
                    return indices;
                };
                load_apron(vol, bc, own, &mut apron);
                let b = [bc[0] * BLOCK, bc[1] * BLOCK, bc[2] * BLOCK];
                for cx in 0..8i32 {
                    for cy in 0..8i32 {
                        for cz in 0..8i32 {
                            let idx = cell_index(cx, cy, cz);
                            if masks_ref[bi][idx >> 6] & (1u64 << (idx & 63)) == 0 {
                                continue;
                            }
                            let c = [b[0] + cx, b[1] + cy, b[2] + cz];
                            let f0 = apron[ai(cx + 1, cy + 1, cz + 1)];
                            for axis in 0..3 {
                                let f1 = match axis {
                                    0 => apron[ai(cx + 2, cy + 1, cz + 1)],
                                    1 => apron[ai(cx + 1, cy + 2, cz + 1)],
                                    _ => apron[ai(cx + 1, cy + 1, cz + 2)],
                                };
                                if (f0 < 0.0) == (f1 < 0.0) {
                                    continue;
                                }
                                // The four cells around the edge from c along `axis`.
                                let (ua, va) = match axis {
                                    0 => (1, 2),
                                    1 => (0, 2),
                                    _ => (0, 1),
                                };
                                let mut e1 = [0i32; 3];
                                e1[ua] = 1;
                                let mut e2 = [0i32; 3];
                                e2[va] = 1;
                                let cells = [
                                    c,
                                    [c[0] - e1[0], c[1] - e1[1], c[2] - e1[2]],
                                    [
                                        c[0] - e1[0] - e2[0],
                                        c[1] - e1[1] - e2[1],
                                        c[2] - e1[2] - e2[2],
                                    ],
                                    [c[0] - e2[0], c[1] - e2[1], c[2] - e2[2]],
                                ];
                                let mut ids = [0u32; 4];
                                let mut ok = true;
                                for (k, cell) in cells.iter().enumerate() {
                                    match cell_vertex(*cell) {
                                        Some(id) => ids[k] = id,
                                        None => {
                                            ok = false;
                                            break;
                                        }
                                    }
                                }
                                if !ok {
                                    continue;
                                }
                                if ids[0] == ids[2] || ids[1] == ids[3] {
                                    continue;
                                }
                                let p = |i: u32| Vec3::from_array(positions_ref[i as usize]);
                                let n = (p(ids[2]) - p(ids[0])).cross(p(ids[3]) - p(ids[1]));
                                let mut dir = Vec3::ZERO;
                                dir[axis] = if f1 > f0 { 1.0 } else { -1.0 };
                                if n.dot(dir) >= 0.0 {
                                    indices.extend_from_slice(&[
                                        ids[0], ids[1], ids[2], ids[0], ids[2], ids[3],
                                    ]);
                                } else {
                                    indices.extend_from_slice(&[
                                        ids[0], ids[3], ids[2], ids[0], ids[2], ids[1],
                                    ]);
                                }
                            }
                        }
                    }
                }
                indices
            })
            .collect()
    });
    let mut indices: Vec<u32> = Vec::with_capacity(positions.len() * 6);
    for part in parts {
        indices.extend(part);
    }

    // Per-vertex paint, mask and polygroup attributes sampled at the vertex positions (nearest
    // grid cell). Absent attributes stay `None`, so unpainted documents export as before.
    let cell_at = |p: &[f32; 3]| -> [i32; 3] {
        let g = vol.world_to_grid(Vec3::from_array(*p));
        [g.x.round() as i32, g.y.round() as i32, g.z.round() as i32]
    };
    let colors = if vol.color_block_count() > 0 {
        Some(
            positions
                .iter()
                .map(|p| {
                    let c = vol.color_at(cell_at(p));
                    if (c[0] | c[1] | c[2]) == 0 {
                        gouge_core::PAINT_BASE
                    } else {
                        [
                            c[0] as f32 / 255.0,
                            c[1] as f32 / 255.0,
                            c[2] as f32 / 255.0,
                        ]
                    }
                })
                .collect(),
        )
    } else {
        None
    };
    let masks = if vol.mask_block_count() > 0 {
        Some(
            positions
                .iter()
                .map(|p| vol.mask_at(cell_at(p)) as f32 / 255.0)
                .collect(),
        )
    } else {
        None
    };
    let groups = if vol.group_block_count() > 0 {
        Some(positions.iter().map(|p| vol.group_at(cell_at(p))).collect())
    } else {
        None
    };
    Mesh {
        positions,
        normals,
        colors,
        masks,
        groups,
        indices,
    }
}

/// Width of one world unit for the mesh view helpers below.
///
/// Build per-vertex colours for a view mode: `clay` returns `None` (use the material),
/// `painted` uses polypaint (unpainted vertices take the clay base colour), `mask` overlays the
/// protection mask in blue, and `polygroup` gives each polygroup id a distinct palette colour.
pub fn view_colors(mesh: &Mesh, mode: &str) -> Result<Option<Vec<[f32; 3]>>, String> {
    let base = gouge_core::PAINT_BASE;
    let n = mesh.positions.len();
    match mode.to_ascii_lowercase().as_str() {
        "clay" => Ok(None),
        "painted" | "paint" => Ok(Some(match &mesh.colors {
            Some(c) if c.len() == n => c.clone(),
            _ => vec![base; n],
        })),
        "mask" => {
            let mask_col = [0.16, 0.42, 0.95];
            let mut out = Vec::with_capacity(n);
            for i in 0..n {
                let m = mesh
                    .masks
                    .as_ref()
                    .and_then(|v| v.get(i).copied())
                    .unwrap_or(0.0)
                    .clamp(0.0, 1.0);
                let k = 0.85 * m;
                out.push([
                    base[0] + (mask_col[0] - base[0]) * k,
                    base[1] + (mask_col[1] - base[1]) * k,
                    base[2] + (mask_col[2] - base[2]) * k,
                ]);
            }
            Ok(Some(out))
        }
        "polygroup" | "groups" => {
            let mut out = Vec::with_capacity(n);
            for i in 0..n {
                let g = mesh
                    .groups
                    .as_ref()
                    .and_then(|v| v.get(i).copied())
                    .unwrap_or(0);
                if g == 0 {
                    out.push(base);
                } else {
                    let p = polygroup_color(g);
                    out.push([
                        p[0] * 0.85 + base[0] * 0.15,
                        p[1] * 0.85 + base[1] * 0.15,
                        p[2] * 0.85 + base[2] * 0.15,
                    ]);
                }
            }
            Ok(Some(out))
        }
        other => Err(format!(
            "unknown view mode '{other}' (expected clay, painted, mask or polygroup)"
        )),
    }
}

/// View modes accepted by `view_colors`.
pub const VIEW_MODES: [&str; 4] = ["clay", "painted", "mask", "polygroup"];

/// Palette colour for a polygroup id (1..=255), deterministic.
pub fn polygroup_color(group: u8) -> [f32; 3] {
    const PALETTE: [[f32; 3]; 8] = [
        [0.86, 0.36, 0.26],
        [0.24, 0.56, 0.84],
        [0.36, 0.72, 0.40],
        [0.90, 0.70, 0.22],
        [0.64, 0.42, 0.80],
        [0.20, 0.74, 0.74],
        [0.90, 0.50, 0.62],
        [0.56, 0.66, 0.30],
    ];
    PALETTE[(group.max(1) as usize - 1) % PALETTE.len()]
}

/// Number of triangles the current field would extract to, without keeping the mesh.
pub fn count_triangles(vol: &Volume) -> usize {
    extract_mesh(vol).triangle_count()
}
