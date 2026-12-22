//! Subtool helpers that need mesh extraction: split by polygroup and merged mesh extraction.

use super::{extract_mesh, Mesh};
use glam::Vec3;
use gouge_core::deform::{deform_point, deformers_are_identity, DeformFrame, Deformer};
use gouge_core::volume::{li, BCoord, Volume, BAND, BLOCK, BLOCK_POINTS};
use gouge_core::SculptDoc;
use std::collections::{HashMap, VecDeque};

/// Result of splitting a polygroup off the active subtool.
#[derive(Clone, Debug)]
pub struct SplitResult {
    pub group: u8,
    pub new_subtool: String,
    pub new_triangles: usize,
    pub remaining_triangles: usize,
    /// Multires levels kept on each part (the full stack of the source).
    pub levels: usize,
    /// Mask blocks carried to both parts (per level summed over the stack).
    pub masks_kept: usize,
    /// Polygroup blocks carried to both parts.
    pub groups_kept: usize,
    /// Colour blocks carried to both parts.
    pub colors_kept: usize,
}

fn domain_blocks(vol: &Volume) -> Vec<BCoord> {
    let mut domain: Vec<BCoord> = vol.active_coords();
    for ((x, y), ranges) in vol.solid_columns() {
        for (a, b) in ranges {
            for z in a..b {
                domain.push([x, y, z]);
            }
        }
    }
    domain.sort_unstable();
    domain.dedup();
    domain
}

fn level_has_group(vol: &Volume, group: u8) -> bool {
    vol.group_coords()
        .iter()
        .any(|b| vol.group_block_at(*b).is_some_and(|g| g.contains(&group)))
}

fn copy_attributes(src: &Volume, a: &mut Volume, b: &mut Volume) {
    for blk in src.mask_coords() {
        let d = src.mask_block_at(blk);
        a.set_mask_block(blk, d.clone());
        b.set_mask_block(blk, d);
    }
    for blk in src.group_coords() {
        let d = src.group_block_at(blk);
        a.set_group_block(blk, d.clone());
        b.set_group_block(blk, d);
    }
    for blk in src.color_coords() {
        let d = src.color_block_at(blk);
        a.set_color_block(blk, d.clone());
        b.set_color_block(blk, d);
    }
}

/// Label of a deep-interior grid point. The breadth-first walk stores labels in canonical
/// blocks (`div_euclid`/`rem_euclid`), so edge samples of a block (local index 8) must be read
/// from the next block's local index 0. Reading them from the wrong copy made adjacent blocks
/// disagree at shared grid points and created internal surfaces.
fn interior_label_at(labels: &HashMap<BCoord, Box<[u16; BLOCK_POINTS]>>, p: [i32; 3]) -> u8 {
    let b = [
        p[0].div_euclid(BLOCK),
        p[1].div_euclid(BLOCK),
        p[2].div_euclid(BLOCK),
    ];
    let i = li(
        p[0].rem_euclid(BLOCK),
        p[1].rem_euclid(BLOCK),
        p[2].rem_euclid(BLOCK),
    );
    labels.get(&b).map_or(0, |l| l[i].saturating_sub(1) as u8)
}

/// Dense float grid over the domain of one volume, for fast trilinear sign lookups.
/// Used by the non-reference levels of a split: each sample of a higher level maps into this
/// grid instead of repeating hash-map lookups into the sparse volume.
struct DenseField {
    lo: [i32; 3],
    dims: [usize; 3],
    vals: Vec<f32>,
}

impl DenseField {
    fn from_volume(vol: &Volume) -> Self {
        let domain = domain_blocks(vol);
        let mut lo = [i32::MAX; 3];
        let mut hi = [i32::MIN; 3];
        for b in &domain {
            for a in 0..3 {
                lo[a] = lo[a].min(b[a] * BLOCK);
                hi[a] = hi[a].max(b[a] * BLOCK + BLOCK);
            }
        }
        let dims = [
            (hi[0] - lo[0] + 1) as usize,
            (hi[1] - lo[1] + 1) as usize,
            (hi[2] - lo[2] + 1) as usize,
        ];
        let mut vals = vec![BAND; dims[0] * dims[1] * dims[2]];
        let idx = |x: usize, y: usize, z: usize| (x * dims[1] + y) * dims[2] + z;
        for b in &domain {
            let own = vol.block_values_at(*b);
            let base = [
                b[0] * BLOCK - lo[0],
                b[1] * BLOCK - lo[1],
                b[2] * BLOCK - lo[2],
            ];
            for lx in 0..=BLOCK {
                for ly in 0..=BLOCK {
                    for lz in 0..=BLOCK {
                        let p = [b[0] * BLOCK + lx, b[1] * BLOCK + ly, b[2] * BLOCK + lz];
                        let f = if lx < BLOCK && ly < BLOCK && lz < BLOCK {
                            own[li(lx, ly, lz)]
                        } else {
                            vol.sample_grid_f(p)
                        };
                        vals[idx(
                            (base[0] + lx) as usize,
                            (base[1] + ly) as usize,
                            (base[2] + lz) as usize,
                        )] = f;
                    }
                }
            }
        }
        Self { lo, dims, vals }
    }

    /// Trilinear sample at a grid position of the source volume. Outside the stored domain
    /// the value is air (`+BAND`).
    fn sample(&self, x: f32, y: f32, z: f32) -> f32 {
        let x0 = x.floor();
        let y0 = y.floor();
        let z0 = z.floor();
        let fx = x - x0;
        let fy = y - y0;
        let fz = z - z0;
        let (xi, yi, zi) = (x0 as i32, y0 as i32, z0 as i32);
        let mut c = [BAND; 8];
        for dz in 0..2 {
            for dy in 0..2 {
                for dx in 0..2 {
                    let px = xi + dx - self.lo[0];
                    let py = yi + dy - self.lo[1];
                    let pz = zi + dz - self.lo[2];
                    if px >= 0
                        && py >= 0
                        && pz >= 0
                        && (px as usize) < self.dims[0]
                        && (py as usize) < self.dims[1]
                        && (pz as usize) < self.dims[2]
                    {
                        c[(dx + 2 * (dy + 2 * dz)) as usize] =
                            self.vals[((px as usize) * self.dims[1] + py as usize) * self.dims[2]
                                + pz as usize];
                    }
                }
            }
        }
        let c00 = c[0] + (c[1] - c[0]) * fx;
        let c10 = c[2] + (c[3] - c[2]) * fx;
        let c01 = c[4] + (c[5] - c[4]) * fx;
        let c11 = c[6] + (c[7] - c[6]) * fx;
        let c0 = c00 + (c10 - c00) * fy;
        let c1 = c01 + (c11 - c01) * fy;
        c0 + (c1 - c0) * fz
    }
}

/// Split one level by polygroup directly on the voxel grid (no triangle-soup voxelization).
///
/// Surface points of `group` stay in the selected part, surface points of other groups stay in
/// the kept part, and the solid interior is labelled from the surface by a breadth-first walk
/// through deep-interior grid points. Selected samples keep their exact field value; samples of
/// the other side become air (`+BAND`). Returns `(selected, kept, selected_surface_samples,
/// kept_surface_samples)`.
fn split_level_by_group(src: &Volume, group: u8) -> (Volume, Volume, usize, usize) {
    let domain = domain_blocks(src);
    // Label the deep interior from the nearest surface grid point: a breadth-first walk starts
    // at every surface point (labelled with its polygroup, 0 = ungrouped) and claims each
    // deep-interior grid point the first time it is reached. First arrival in a breadth-first
    // search is the smallest grid distance, so the interior is split near the bisector between
    // the surface regions instead of being flooded by one region.
    let mut labels: HashMap<BCoord, Box<[u16; BLOCK_POINTS]>> = HashMap::new();
    let mut queue: VecDeque<([i32; 3], u8)> = VecDeque::new();
    for b in src.active_coords() {
        let Some(vals) = src.block_data(b) else {
            continue;
        };
        let base = [b[0] * BLOCK, b[1] * BLOCK, b[2] * BLOCK];
        for lx in 0..BLOCK {
            for ly in 0..BLOCK {
                for lz in 0..BLOCK {
                    if vals[li(lx, ly, lz)] > -BAND {
                        let p = [base[0] + lx, base[1] + ly, base[2] + lz];
                        queue.push_back((p, src.group_at(p)));
                    }
                }
            }
        }
    }
    const DIRS: [[i32; 3]; 6] = [
        [1, 0, 0],
        [-1, 0, 0],
        [0, 1, 0],
        [0, -1, 0],
        [0, 0, 1],
        [0, 0, -1],
    ];
    while let Some((p, g)) = queue.pop_front() {
        for d in &DIRS {
            let q = [p[0] + d[0], p[1] + d[1], p[2] + d[2]];
            let qb = [
                q[0].div_euclid(BLOCK),
                q[1].div_euclid(BLOCK),
                q[2].div_euclid(BLOCK),
            ];
            let ql = li(
                q[0].rem_euclid(BLOCK),
                q[1].rem_euclid(BLOCK),
                q[2].rem_euclid(BLOCK),
            );
            let deep = match src.active_block(qb) {
                Some(data) => data[ql] <= -BAND,
                None => src.is_solid_block(qb),
            };
            if !deep {
                continue;
            }
            let slot = labels
                .entry(qb)
                .or_insert_with(|| Box::new([0u16; BLOCK_POINTS]));
            if slot[ql] == 0 {
                slot[ql] = g as u16 + 1;
                queue.push_back((q, g));
            }
        }
    }
    let mut sel = Volume::new(src.res, src.origin);
    let mut kept = Volume::new(src.res, src.origin);
    let mut sel_surface = 0usize;
    let mut kept_surface = 0usize;
    for b in &domain {
        let vals = src.block_values_at(*b);
        let base = [b[0] * BLOCK, b[1] * BLOCK, b[2] * BLOCK];
        let mut sa = [BAND; BLOCK_POINTS];
        let mut ka = [BAND; BLOCK_POINTS];
        let mut any_s = false;
        let mut any_k = false;
        for lx in 0..=BLOCK {
            for ly in 0..=BLOCK {
                for lz in 0..=BLOCK {
                    let i = li(lx, ly, lz);
                    let p = [base[0] + lx, base[1] + ly, base[2] + lz];
                    // Index 8 on any axis is the shared ghost sample owned by the next block;
                    // read it from the canonical field so neighbouring blocks agree.
                    let f = if lx < BLOCK && ly < BLOCK && lz < BLOCK {
                        vals[i]
                    } else {
                        src.sample_grid_f(p)
                    };
                    let label = if f <= -BAND {
                        interior_label_at(&labels, p)
                    } else {
                        let g = src.group_at(p);
                        if f.abs() < BAND {
                            if g == group {
                                sel_surface += 1;
                            } else {
                                kept_surface += 1;
                            }
                        }
                        g
                    };
                    if label == group {
                        sa[i] = f;
                        any_s |= f < BAND;
                    } else {
                        ka[i] = f;
                        any_k |= f < BAND;
                    }
                }
            }
        }
        if any_s {
            sel.put_block(*b, sa);
        }
        if any_k {
            kept.put_block(*b, ka);
        }
    }
    copy_attributes(src, &mut sel, &mut kept);
    (sel, kept, sel_surface, kept_surface)
}

/// Split polygroup `group` off the active subtool.
///
/// Both parts are built directly on the voxel grids of every multires level of the source, so
/// the split runs in grid time instead of voxelizing two triangle soups. The full level stack
/// is kept on both parts, and masks, polygroups and polypaint are copied to both. Surface
/// points labelled `group` form the selected part (new subtool `<name> · group <id>`); all
/// other surface points, with the solid interior labelled from the surface, stay in the
/// source. The cut follows the voxel-grid boundary between the polygroup labels at the
/// reference level (the active level when it has the group, else the nearest level that has
/// it). Levels without the group take the region of the reference level (sample of its
/// selected field at the level's grid points). Layers are dropped on both parts. Undoable as
/// one step.
pub fn split_by_polygroup(doc: &mut SculptDoc, group: u8) -> Result<SplitResult, String> {
    if group == 0 {
        return Err("polygroup id must be 1 to 255 (0 means ungrouped)".to_owned());
    }
    let levels: Vec<Volume> = doc.levels().to_vec();
    let active = doc.active_level();
    let ref_level = (0..levels.len())
        .filter(|&l| level_has_group(&levels[l], group))
        .min_by_key(|&l| (l.abs_diff(active), l))
        .ok_or_else(|| {
            format!("polygroup {group} has no faces on the active subtool; paint or fill it first")
        })?;
    let (sel_ref, kept_ref, sel_surface, kept_surface) =
        split_level_by_group(&levels[ref_level], group);
    if sel_surface == 0 {
        return Err(format!(
            "polygroup {group} has no faces on the active subtool; paint or fill it first"
        ));
    }
    if kept_surface == 0 {
        return Err(format!(
            "polygroup {group} covers the whole surface; nothing would remain in the source subtool"
        ));
    }
    let new_triangles = extract_mesh(&sel_ref).triangle_count();
    let remaining_triangles = extract_mesh(&kept_ref).triangle_count();
    let sel_ref_dense = DenseField::from_volume(&sel_ref);
    let mut kept_levels = Vec::with_capacity(levels.len());
    let mut new_levels = Vec::with_capacity(levels.len());
    let mut masks_kept = 0usize;
    let mut groups_kept = 0usize;
    let mut colors_kept = 0usize;
    for (l, v) in levels.iter().enumerate() {
        if l == ref_level {
            masks_kept += v.mask_block_count();
            groups_kept += v.group_block_count();
            colors_kept += v.color_block_count();
            kept_levels.push(kept_ref.clone());
            new_levels.push(sel_ref.clone());
            continue;
        }
        let mut s = Volume::new(v.res, v.origin);
        let mut k = Volume::new(v.res, v.origin);
        for b in domain_blocks(v) {
            let vals = v.block_values_at(b);
            let base = [b[0] * BLOCK, b[1] * BLOCK, b[2] * BLOCK];
            let mut sa = [BAND; BLOCK_POINTS];
            let mut ka = [BAND; BLOCK_POINTS];
            let mut any_s = false;
            let mut any_k = false;
            for lx in 0..=BLOCK {
                for ly in 0..=BLOCK {
                    for lz in 0..=BLOCK {
                        let i = li(lx, ly, lz);
                        let p = [base[0] + lx, base[1] + ly, base[2] + lz];
                        let f = if lx < BLOCK && ly < BLOCK && lz < BLOCK {
                            vals[i]
                        } else {
                            v.sample_grid_f(p)
                        };
                        // Map the level grid point into the reference level grid and test it
                        // against the dense field of the selected part.
                        let w = v.grid_to_world(Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32));
                        let g = (w - sel_ref.origin) * sel_ref.res;
                        if sel_ref_dense.sample(g.x, g.y, g.z) < 0.0 {
                            sa[i] = f;
                            any_s |= f < BAND;
                        } else {
                            ka[i] = f;
                            any_k |= f < BAND;
                        }
                    }
                }
            }
            if any_s {
                s.put_block(b, sa);
            }
            if any_k {
                k.put_block(b, ka);
            }
        }
        copy_attributes(v, &mut s, &mut k);
        masks_kept += v.mask_block_count();
        groups_kept += v.group_block_count();
        colors_kept += v.color_block_count();
        kept_levels.push(k);
        new_levels.push(s);
    }
    let name = format!("{} · group {}", doc.name, group);
    let material = doc
        .subtool_meta()
        .get(doc.active_subtool())
        .map(|m| m.2.clone())
        .unwrap_or_else(|| "clay".to_owned());
    doc.apply_split_levels(kept_levels, active, &name, new_levels, active, &material)?;
    Ok(SplitResult {
        group,
        new_subtool: name,
        new_triangles,
        remaining_triangles,
        levels: levels.len(),
        masks_kept,
        groups_kept,
        colors_kept,
    })
}

/// Concatenate meshes into one (positions and normals offset, triangle indices rebased).
pub fn merge_meshes(meshes: &[Mesh]) -> Mesh {
    let mut positions: Vec<[f32; 3]> = Vec::new();
    let mut normals: Vec<[f32; 3]> = Vec::new();
    let mut indices: Vec<u32> = Vec::new();
    let any_colors = meshes.iter().any(|m| m.colors.is_some());
    let any_masks = meshes.iter().any(|m| m.masks.is_some());
    let any_groups = meshes.iter().any(|m| m.groups.is_some());
    let mut colors: Vec<[f32; 3]> = Vec::new();
    let mut masks: Vec<f32> = Vec::new();
    let mut groups: Vec<u8> = Vec::new();
    for m in meshes {
        let base = positions.len() as u32;
        positions.extend_from_slice(&m.positions);
        normals.extend_from_slice(&m.normals);
        indices.extend(m.indices.iter().map(|i| i + base));
        if any_colors {
            let n = m.positions.len();
            match &m.colors {
                Some(c) if c.len() == n => colors.extend_from_slice(c),
                _ => colors.extend(std::iter::repeat_n(gouge_core::PAINT_BASE, n)),
            }
        }
        if any_masks {
            let n = m.positions.len();
            match &m.masks {
                Some(v) if v.len() == n => masks.extend_from_slice(v),
                _ => masks.extend(std::iter::repeat_n(0.0, n)),
            }
        }
        if any_groups {
            let n = m.positions.len();
            match &m.groups {
                Some(v) if v.len() == n => groups.extend_from_slice(v),
                _ => groups.extend(std::iter::repeat_n(0u8, n)),
            }
        }
    }
    if normals.len() != positions.len() {
        normals = Mesh::compute_normals(&positions, &indices);
    }
    Mesh {
        positions,
        normals,
        colors: any_colors.then_some(colors),
        masks: any_masks.then_some(masks),
        groups: any_groups.then_some(groups),
        indices,
    }
}

/// Material slot for a subtool material name: 0 clay, 1 stone, 2 terracotta, 3 graphite.
/// Unknown names fall back to clay (0), matching the renderer's default material.
pub fn material_index(name: &str) -> u8 {
    match name {
        "stone" => 1,
        "terracotta" => 2,
        "graphite" => 3,
        _ => 0,
    }
}

/// Reference frame of a subtool's deformers: the bounds of the extracted level volume.
pub fn deform_frame(vol: &Volume) -> Option<DeformFrame> {
    vol.bounds()
        .map(|(lo, hi)| DeformFrame::from_bounds(lo, hi))
}

/// Apply a deformer list to a mesh in place (positions and recomputed smooth normals).
pub fn deform_mesh(mesh: &mut Mesh, deformers: &[Deformer], frame: &DeformFrame) {
    if deformers.is_empty() || deformers_are_identity(deformers) {
        return;
    }
    for p in &mut mesh.positions {
        *p = deform_point(Vec3::from_array(*p), deformers, frame).to_array();
    }
    mesh.normals = Mesh::compute_normals(&mesh.positions, &mesh.indices);
}

fn deform_subtool(mesh: &mut Mesh, vol: &Volume, deformers: &[Deformer]) {
    if deformers.is_empty() || deformers_are_identity(deformers) {
        return;
    }
    if let Some(frame) = deform_frame(vol) {
        deform_mesh(mesh, deformers, &frame);
    }
}

/// Extract every visible subtool merged together, with a per-vertex material slot (see
/// [`material_index`]) so the renderer can shade each subtool with its own material. Subtool
/// order is index order, so the mesh and the slot list are deterministic. A hidden subtool
/// contributes no vertices. When no subtool is visible the result is an empty mesh.
pub fn extract_doc_mesh_materials(doc: &SculptDoc) -> (Mesh, Vec<u8>) {
    let meta = doc.subtool_meta();
    let mut parts = Vec::new();
    let mut slots: Vec<u8> = Vec::new();
    for (i, (_name, visible, material)) in meta.iter().enumerate() {
        if !visible {
            continue;
        }
        if let Some(vol) = doc.subtool_active_volume(i) {
            let mut m = extract_mesh(&vol);
            deform_subtool(&mut m, &vol, doc.subtool_deformers(i));
            slots.extend(std::iter::repeat_n(
                material_index(material),
                m.positions.len(),
            ));
            parts.push(m);
        }
    }
    (merge_meshes(&parts), slots)
}

/// Extract a mesh for the active subtool, or for every visible subtool merged together when
/// `all_visible` is true. Subtool order is index order, so the merged mesh is deterministic.
pub fn extract_doc_mesh(doc: &SculptDoc, all_visible: bool) -> Mesh {
    if !all_visible {
        let mut mesh = extract_mesh(&doc.volume);
        deform_subtool(&mut mesh, &doc.volume, doc.deformers());
        return mesh;
    }
    let meta = doc.subtool_meta();
    let mut parts = Vec::new();
    for (i, (_name, visible, _mat)) in meta.iter().enumerate() {
        if !visible {
            continue;
        }
        if let Some(vol) = doc.subtool_active_volume(i) {
            let mut m = extract_mesh(&vol);
            deform_subtool(&mut m, &vol, doc.subtool_deformers(i));
            parts.push(m);
        }
    }
    merge_meshes(&parts)
}
