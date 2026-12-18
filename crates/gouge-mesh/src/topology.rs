//! Subtool helpers that need mesh extraction: split by polygroup and merged mesh extraction.

use super::{extract_mesh, Mesh};
use glam::Vec3;
use gouge_core::paint::transfer_colors;
use gouge_core::{voxelize_mesh, SculptDoc};

/// Result of splitting a polygroup off the active subtool.
#[derive(Clone, Debug)]
pub struct SplitResult {
    pub group: u8,
    pub new_subtool: String,
    pub new_triangles: usize,
    pub remaining_triangles: usize,
}

/// Split polygroup `group` off the active subtool.
///
/// The active level is extracted, every triangle is labelled by the polygroup of the cell at
/// its centroid, and the triangles of `group` and of all other groups are voxelized separately
/// at the active level's resolution. The selected group becomes a new subtool named
/// `<name> · group <id>`; the source subtool keeps the remaining triangles. Both parts become
/// single-level volumes, so higher multires levels, masks and polygroups of the source are
/// cleared by the split (undo restores them). Undoable as one step.
pub fn split_by_polygroup(doc: &mut SculptDoc, group: u8) -> Result<SplitResult, String> {
    if group == 0 {
        return Err("polygroup id must be 1 to 255 (0 means ungrouped)".to_owned());
    }
    let vol = doc.volume.clone();
    let mesh = extract_mesh(&vol);
    let nverts = mesh.positions.len();
    let pos: Vec<Vec3> = mesh
        .positions
        .iter()
        .map(|p| Vec3::from_array(*p))
        .collect();
    let mut sel: Vec<u32> = Vec::new();
    let mut rest: Vec<u32> = Vec::new();
    for tri in mesh.indices.as_chunks::<3>().0 {
        if tri.iter().any(|&v| v as usize >= nverts) {
            continue;
        }
        let c = (pos[tri[0] as usize] + pos[tri[1] as usize] + pos[tri[2] as usize]) / 3.0;
        let g = vol.world_to_grid(c);
        let cell = [g.x.round() as i32, g.y.round() as i32, g.z.round() as i32];
        if vol.group_at(cell) == group {
            sel.extend_from_slice(tri);
        } else {
            rest.extend_from_slice(tri);
        }
    }
    if sel.is_empty() {
        return Err(format!(
            "polygroup {group} has no faces on the active level; paint or fill it first"
        ));
    }
    if rest.is_empty() {
        return Err(format!(
            "polygroup {group} covers the whole surface; nothing would remain in the source subtool"
        ));
    }
    let mut new_volume = voxelize_mesh(&mesh.positions, &sel, vol.res)?;
    let mut kept_volume = voxelize_mesh(&mesh.positions, &rest, vol.res)?;
    // Polypaint follows the surface: both parts sample the source colours at their new cells.
    transfer_colors(&vol, &mut new_volume);
    transfer_colors(&vol, &mut kept_volume);
    let new_triangles = sel.len() / 3;
    let remaining_triangles = rest.len() / 3;
    let name = format!("{} · group {}", doc.name, group);
    let material = doc
        .subtool_meta()
        .get(doc.active_subtool())
        .map(|m| m.2.clone())
        .unwrap_or_else(|| "clay".to_owned());
    doc.apply_split(kept_volume, &name, new_volume, &material)?;
    Ok(SplitResult {
        group,
        new_subtool: name,
        new_triangles,
        remaining_triangles,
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

/// Extract a mesh for the active subtool, or for every visible subtool merged together when
/// `all_visible` is true. Subtool order is index order, so the merged mesh is deterministic.
pub fn extract_doc_mesh(doc: &SculptDoc, all_visible: bool) -> Mesh {
    if !all_visible {
        return extract_mesh(&doc.volume);
    }
    let meta = doc.subtool_meta();
    let mut parts = Vec::new();
    for (i, (_name, visible, _mat)) in meta.iter().enumerate() {
        if !visible {
            continue;
        }
        if let Some(vol) = doc.subtool_active_volume(i) {
            parts.push(extract_mesh(&vol));
        }
    }
    merge_meshes(&parts)
}
