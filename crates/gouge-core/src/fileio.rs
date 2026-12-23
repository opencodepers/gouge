//! `.gouge` document file format: a small JSON header followed by raw little-endian samples.
//!
//! Layout (format version 11, written by v1.8.0 and later; version 10 (v1.7.0) differs in
//! the UV header: v11 adds per-island `tile` (UDIM), per-layout `tri_island`, `active_tile`
//! and `rotate_to_fit`, and appends one little-endian `u32` island index per triangle after
//! each UV set's coordinates in the data section). Versions 7 to 9 differ only in
//! the header JSON and the data section: v8 adds `curves` per subtool and `dyn_topo`, v9 adds
//! `deformers`, v10 stores `uv_sets` with `active_uv_set` instead of one `uv`, `seams` per
//! subtool and selection blocks per level in the data section). For v1.7.0 the JSON header
//! carries `uv_sets` (one entry per UV set with the same fields as the old `uv`), the active
//! set index and the painted `seams`; the data section adds 729 `u8` selection values per
//! selection block after the colour blocks, and appends the UV coordinates of every set in
//! order. Format version 9 (v1.5.0, v1.6.0) has one `uv` per subtool and no selection blocks;
//! all older versions still load with defaults (no seams, no selection).
//! - magic `GOUGE\0` + format version `u16` (little endian) = 6
//! - header length `u32` (little endian)
//! - UTF-8 JSON header: format tag, version, writer version, name, the symmetry settings
//!   (`symmetry_x`, `symmetry_y`, `symmetry_z`, `radial`), `active_subtool`, and `subtools`: one entry per subtool with `name`, `visible`,
//!   `material`, `active_level`, `levels` (one entry per multires level: `res`, `origin`,
//!   `solid` columns, `blocks`, `masks`, `groups`, `colors`), `layers` (one entry per morph
//!   layer: `name`, `level`, `strength`, `muted`, `deltas` block coordinates) and
//!   `active_layer`, and `uv` (when the subtool has a UV layout: island list and stats with
//!   `uvs` flags; the coordinates are in the data section)
//! - for each subtool, for each level in order: 729 `f32` samples per active block, 729 `u8`
//!   mask values per mask block, 729 `u8` polygroup labels per group block, 729 RGB triples
//!   (3 x `u8`) per colour block; then for each layer of the subtool in order: 729 `f32`
//!   delta samples per listed delta block; then, when the subtool has a UV layout, two
//!   little-endian `u16` values (u, v scaled to 0..65535) per triangle corner
//!
//! Format version 6 (v1.1.0, v1.2.0) has no `uv` block; format version 5 (v1.0.0) has the same header without the Y/Z mirror and radial fields;
//! format version 4 (v0.5.0, v0.6.0) has the same header without layers; version 3 (v0.4.0)
//! has no colour blocks; version 2 (v0.3.0) has one level stack and no groups or colours;
//! version 1 (v0.1.0, v0.2.0) has one flat level. All still load.

use crate::doc::{Layer, SculptDoc, SubTool};
use crate::uv::{UvIsland, UvLayout};
use crate::volume::{BlockSnapshot, Volume, BLOCK_POINTS, COLOR_BLOCK_BYTES};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::Path;

pub const MAGIC: &[u8; 6] = b"GOUGE\0";
/// Format version written by this build. Version 12 stores global UDIM UVs (islands may
/// span tiles), the painted per-vertex bake margins and the editable cage mesh.
pub const FORMAT_VERSION: u16 = 12;
/// Oldest format version this build can read.
pub const OLDEST_FORMAT_VERSION: u16 = 1;

#[derive(Serialize, Deserialize)]
struct SolidColumn {
    x: i32,
    y: i32,
    ranges: Vec<[i32; 2]>,
}

#[derive(Serialize, Deserialize)]
struct LevelHeader {
    res: f32,
    origin: [f32; 3],
    solid: Vec<SolidColumn>,
    blocks: Vec<[i32; 3]>,
    masks: Vec<[i32; 3]>,
    #[serde(default)]
    groups: Vec<[i32; 3]>,
    #[serde(default)]
    colors: Vec<[i32; 3]>,
    /// Selection blocks of this level (format version 10).
    #[serde(default)]
    selection: Vec<[i32; 3]>,
}

#[derive(Serialize, Deserialize)]
struct HeaderV1 {
    format: String,
    format_version: u16,
    gouge_version: String,
    name: String,
    res: f32,
    origin: [f32; 3],
    symmetry_x: bool,
    solid: Vec<SolidColumn>,
    blocks: Vec<[i32; 3]>,
    masks: Vec<[i32; 3]>,
}

#[derive(Serialize, Deserialize)]
struct HeaderV2 {
    format: String,
    format_version: u16,
    gouge_version: String,
    name: String,
    symmetry_x: bool,
    #[serde(default)]
    active_level: usize,
    levels: Vec<LevelHeader>,
}

#[derive(Serialize, Deserialize)]
struct LayerHeader {
    name: String,
    level: usize,
    #[serde(default = "default_strength")]
    strength: f32,
    #[serde(default)]
    muted: bool,
    deltas: Vec<[i32; 3]>,
}

fn default_strength() -> f32 {
    1.0
}

#[derive(Serialize, Deserialize)]
struct UvHeader {
    vertices: usize,
    triangles: usize,
    atlas_size: u32,
    angle_deg: f32,
    padding_px: f32,
    angle_distortion: f32,
    max_angle_distortion: f32,
    texel_density: f32,
    texel_density_min: f32,
    texel_density_max: f32,
    coverage: f32,
    fallback_islands: usize,
    ms: f64,
    islands: Vec<UvIsland>,
    /// UDIM fields below are format version 11; older files default to one tile.
    #[serde(default)]
    tri_island: Vec<u32>,
    #[serde(default)]
    active_tile: u32,
    #[serde(default = "default_true")]
    rotate_to_fit: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Serialize, Deserialize)]
struct SubToolHeader {
    name: String,
    visible: bool,
    material: String,
    active_level: usize,
    levels: Vec<LevelHeader>,
    #[serde(default)]
    layers: Vec<LayerHeader>,
    #[serde(default)]
    active_layer: Option<usize>,
    #[serde(default)]
    uv: Option<UvHeader>,
    /// UV sets of the subtool (format version 10); older files use `uv` as the first set.
    #[serde(default)]
    uv_sets: Vec<UvHeader>,
    #[serde(default)]
    active_uv_set: usize,
    /// Painted seam segments as world-space endpoint pairs (format version 10).
    #[serde(default)]
    seams: Vec<[[f32; 3]; 2]>,
    /// Surface curves of the subtool (format version 8).
    #[serde(default)]
    curves: Vec<crate::curve::SplineCurve>,
    /// Non-destructive deformers of the subtool (format version 9).
    #[serde(default)]
    deformers: Vec<crate::deform::Deformer>,
    /// Edited cage mesh vertices stored in the payload (format version 12); 0 = auto shell.
    #[serde(default)]
    cage_verts: usize,
    /// Painted bake margin values stored in the payload (format version 12); 0 = none.
    #[serde(default)]
    margin_verts: usize,
}

fn default_radial() -> u32 {
    1
}

#[derive(Serialize, Deserialize)]
struct HeaderV3 {
    format: String,
    format_version: u16,
    gouge_version: String,
    name: String,
    symmetry_x: bool,
    #[serde(default)]
    symmetry_y: bool,
    #[serde(default)]
    symmetry_z: bool,
    #[serde(default = "default_radial")]
    radial: u32,
    /// Dynamic topology settings (format version 8).
    #[serde(default)]
    dyn_topo: crate::doc::DynamicTopology,
    active_subtool: usize,
    subtools: Vec<SubToolHeader>,
}

fn solid_columns_json(vol: &Volume) -> Vec<SolidColumn> {
    vol.solid_columns()
        .into_iter()
        .map(|((x, y), ranges)| SolidColumn {
            x,
            y,
            ranges: ranges.into_iter().map(|(a, b)| [a, b]).collect(),
        })
        .collect()
}

fn uv_header(u: &UvLayout) -> UvHeader {
    UvHeader {
        vertices: u.vertices,
        triangles: u.triangles,
        atlas_size: u.atlas_size,
        angle_deg: u.angle_deg,
        padding_px: u.padding_px,
        angle_distortion: u.angle_distortion,
        max_angle_distortion: u.max_angle_distortion,
        texel_density: u.texel_density,
        texel_density_min: u.texel_density_min,
        texel_density_max: u.texel_density_max,
        coverage: u.coverage,
        fallback_islands: u.fallback_islands,
        ms: u.ms,
        islands: u.islands.clone(),
        tri_island: u.tri_island.clone(),
        active_tile: u.active_tile,
        rotate_to_fit: u.rotate_to_fit,
    }
}

/// Serialize a document into bytes (always the current format version, with every subtool,
/// level, morph layer and UV layout).
pub fn to_bytes(doc: &SculptDoc) -> Vec<u8> {
    let meta = doc.subtool_meta();
    let mut sub_headers = Vec::with_capacity(meta.len());
    let mut payload: Vec<u8> = Vec::new();
    for (si, (name, visible, material)) in meta.into_iter().enumerate() {
        let owned = if si == doc.active_subtool() {
            None
        } else {
            Some(doc.subtool_snapshot(si).expect("subtool exists"))
        };
        let (levels, active_level): (&[Volume], usize) = match &owned {
            Some(st) => (&st.levels, st.active_level),
            None => (doc.levels(), doc.active_level()),
        };
        let (layers, active_layer) = match &owned {
            Some(st) => (st.layers.as_slice(), st.active_layer),
            None => doc.active_layers(),
        };
        let uv_sets: Vec<UvLayout> = match &owned {
            Some(st) => st.uv_sets.clone(),
            None => doc.uv_sets().to_vec(),
        };
        let uv_active = match &owned {
            Some(st) => st.active_uv_set,
            None => doc.active_uv_set(),
        };
        let seams = match &owned {
            Some(st) => st.seams.clone(),
            None => doc.seams().to_vec(),
        };
        let curves = match &owned {
            Some(st) => st.curves.clone(),
            None => doc.curves().to_vec(),
        };
        let deformers = match &owned {
            Some(st) => st.deformers.clone(),
            None => doc.deformers().to_vec(),
        };
        let (cage, margins) = match &owned {
            Some(st) => (st.cage.clone(), st.bake_margins.clone()),
            None => (doc.cage_mesh().to_vec(), doc.bake_margins().to_vec()),
        };
        let mut level_headers = Vec::with_capacity(levels.len());
        for vol in levels {
            let active = vol.active_coords();
            let masks = vol.mask_coords();
            let groups = vol.group_coords();
            let colors = vol.color_coords();
            let selection = vol.selection_coords();
            for b in &active {
                let data = vol.block_data(*b).expect("active block has data");
                for v in data.iter() {
                    payload.extend_from_slice(&v.to_le_bytes());
                }
            }
            for b in &masks {
                let m = vol.mask_block_at(*b).expect("mask block has data");
                payload.extend_from_slice(&m[..]);
            }
            for b in &groups {
                let g = vol.group_block_at(*b).expect("group block has data");
                payload.extend_from_slice(&g[..]);
            }
            for b in &colors {
                let c = vol.color_block_at(*b).expect("colour block has data");
                payload.extend_from_slice(&c[..]);
            }
            for b in &selection {
                let s = vol
                    .selection_block_at(*b)
                    .expect("selection block has data");
                payload.extend_from_slice(&s[..]);
            }
            level_headers.push(LevelHeader {
                res: vol.res,
                origin: vol.origin.to_array(),
                solid: solid_columns_json(vol),
                blocks: active,
                masks,
                groups,
                colors,
                selection,
            });
        }
        let mut layer_headers = Vec::with_capacity(layers.len());
        for layer in layers {
            let deltas: Vec<[i32; 3]> = layer.deltas.keys().copied().collect();
            for data in layer.deltas.values() {
                for v in data.iter() {
                    payload.extend_from_slice(&v.to_le_bytes());
                }
            }
            layer_headers.push(LayerHeader {
                name: layer.name.clone(),
                level: layer.level,
                strength: layer.strength,
                muted: layer.muted,
                deltas,
            });
        }
        let mut uv_headers = Vec::with_capacity(uv_sets.len());
        for u in &uv_sets {
            for c in &u.uvs {
                // Format version 12: global UDIM UVs as exact little-endian f32 pairs over
                // 0..UDIM_GRID (tile offset included).
                let max = crate::uv::UDIM_GRID as f32;
                payload.extend_from_slice(&c[0].clamp(0.0, max).to_le_bytes());
                payload.extend_from_slice(&c[1].clamp(0.0, max).to_le_bytes());
            }
            // Format version 11: island index of every triangle.
            for t in 0..u.triangles {
                let isl = u.tri_island.get(t).copied().unwrap_or(0);
                payload.extend_from_slice(&isl.to_le_bytes());
            }
            uv_headers.push(uv_header(u));
        }
        // Format version 12: edited cage mesh positions and painted bake margins.
        for p in &cage {
            for c in p {
                payload.extend_from_slice(&c.to_le_bytes());
            }
        }
        for m in &margins {
            payload.extend_from_slice(&m.to_le_bytes());
        }
        let active_uv_set = if uv_sets.is_empty() {
            0
        } else {
            uv_active.min(uv_sets.len() - 1)
        };
        sub_headers.push(SubToolHeader {
            name,
            visible,
            material,
            active_level,
            levels: level_headers,
            layers: layer_headers,
            active_layer,
            uv: None,
            uv_sets: uv_headers,
            active_uv_set,
            seams,
            curves,
            deformers,
            cage_verts: cage.len(),
            margin_verts: margins.len(),
        });
    }
    let header = HeaderV3 {
        format: "gouge".to_owned(),
        format_version: FORMAT_VERSION,
        gouge_version: env!("CARGO_PKG_VERSION").to_owned(),
        name: doc.name.clone(),
        symmetry_x: doc.symmetry_x,
        symmetry_y: doc.symmetry_y,
        symmetry_z: doc.symmetry_z,
        radial: doc.radial_count(),
        dyn_topo: doc.dynamic_topology().clone(),
        active_subtool: doc.active_subtool(),
        subtools: sub_headers,
    };
    let json = serde_json::to_vec(&header).expect("header serializes");
    let mut out = Vec::with_capacity(json.len() + payload.len() + 1024);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
    out.extend_from_slice(&(json.len() as u32).to_le_bytes());
    out.extend_from_slice(&json);
    out.extend_from_slice(&payload);
    out
}

fn read_level(bytes: &[u8], cursor: &mut usize, lh: &LevelHeader) -> Result<Volume, String> {
    let mut vol = Volume::new(lh.res, Vec3::from_array(lh.origin));
    for col in &lh.solid {
        for [a, b] in &col.ranges {
            for z in *a..*b {
                vol.mark_solid([col.x, col.y, z]);
            }
        }
    }
    let need = lh.blocks.len() * BLOCK_POINTS * 4
        + lh.masks.len() * BLOCK_POINTS
        + lh.groups.len() * BLOCK_POINTS
        + lh.colors.len() * COLOR_BLOCK_BYTES
        + lh.selection.len() * BLOCK_POINTS;
    if bytes.len() < *cursor + need {
        return Err("truncated .gouge data section".to_owned());
    }
    for b in &lh.blocks {
        let mut data = [0.0f32; BLOCK_POINTS];
        for v in data.iter_mut() {
            *v = f32::from_le_bytes([
                bytes[*cursor],
                bytes[*cursor + 1],
                bytes[*cursor + 2],
                bytes[*cursor + 3],
            ]);
            *cursor += 4;
        }
        vol.insert_active_block(*b, Box::new(data));
    }
    for b in &lh.masks {
        let mut m = Box::new([0u8; BLOCK_POINTS]);
        m[..].copy_from_slice(&bytes[*cursor..*cursor + BLOCK_POINTS]);
        *cursor += BLOCK_POINTS;
        vol.set_mask_block(*b, Some(m));
    }
    for b in &lh.groups {
        let mut g = Box::new([0u8; BLOCK_POINTS]);
        g[..].copy_from_slice(&bytes[*cursor..*cursor + BLOCK_POINTS]);
        *cursor += BLOCK_POINTS;
        vol.set_group_block(*b, Some(g));
    }
    for b in &lh.colors {
        let mut c = Box::new([0u8; COLOR_BLOCK_BYTES]);
        c[..].copy_from_slice(&bytes[*cursor..*cursor + COLOR_BLOCK_BYTES]);
        *cursor += COLOR_BLOCK_BYTES;
        vol.set_color_block(*b, Some(c));
    }
    for b in &lh.selection {
        let mut s = Box::new([0u8; BLOCK_POINTS]);
        s[..].copy_from_slice(&bytes[*cursor..*cursor + BLOCK_POINTS]);
        *cursor += BLOCK_POINTS;
        vol.set_selection_block(*b, Some(s));
    }
    Ok(vol)
}

fn read_uv(
    bytes: &[u8],
    cursor: &mut usize,
    uh: &UvHeader,
    version: u16,
) -> Result<UvLayout, String> {
    let corners = uh.triangles * 3;
    let corner_bytes = if version >= 12 { 8 } else { 4 };
    let need = corners * corner_bytes + if version >= 11 { uh.triangles * 4 } else { 0 };
    if bytes.len() < *cursor + need {
        return Err("truncated .gouge data section".to_owned());
    }
    let mut uvs = Vec::with_capacity(corners);
    if version >= 12 {
        // Format v12 stores exact f32 global UVs over `0..UDIM_GRID`.
        let max = crate::uv::UDIM_GRID as f32;
        for _ in 0..corners {
            let u = f32::from_le_bytes([
                bytes[*cursor],
                bytes[*cursor + 1],
                bytes[*cursor + 2],
                bytes[*cursor + 3],
            ]);
            let v = f32::from_le_bytes([
                bytes[*cursor + 4],
                bytes[*cursor + 5],
                bytes[*cursor + 6],
                bytes[*cursor + 7],
            ]);
            *cursor += 8;
            if !u.is_finite() || !v.is_finite() {
                return Err("UV layout has a non-finite UV coordinate".to_owned());
            }
            uvs.push([u.clamp(0.0, max), v.clamp(0.0, max)]);
        }
    } else {
        // Older formats store tile-local UVs quantised to u16 over `0..1`.
        for _ in 0..corners {
            let qu = u16::from_le_bytes([bytes[*cursor], bytes[*cursor + 1]]);
            let qv = u16::from_le_bytes([bytes[*cursor + 2], bytes[*cursor + 3]]);
            *cursor += 4;
            uvs.push([qu as f32 / 65535.0, qv as f32 / 65535.0]);
        }
    }
    let mut tri_island = Vec::new();
    if version >= 11 {
        tri_island.reserve(uh.triangles);
        for _ in 0..uh.triangles {
            let isl = u32::from_le_bytes([
                bytes[*cursor],
                bytes[*cursor + 1],
                bytes[*cursor + 2],
                bytes[*cursor + 3],
            ]);
            *cursor += 4;
            let isl = if (isl as usize) < uh.islands.len() {
                isl
            } else {
                0
            };
            tri_island.push(isl);
        }
    }
    // Migration: layouts before v12 store tile-local UVs. Shift every corner into global
    // UDIM coordinates by its triangle's island tile, and fill the new per-island tile list.
    if version < 12 {
        let mut shifted = vec![[0.0f32; 2]; corners];
        for t in 0..uh.triangles {
            let tile = tri_island
                .get(t)
                .and_then(|&i| uh.islands.get(i as usize))
                .map(|isl| isl.tile)
                .unwrap_or(0);
            let (cu, cv) = crate::uv::udim_cell(tile);
            for k in 0..3 {
                let c = t * 3 + k;
                if c < corners {
                    shifted[c] = [uvs[c][0] + cu as f32, uvs[c][1] + cv as f32];
                }
            }
        }
        uvs = shifted;
    }
    let mut islands = uh.islands.clone();
    for isl in islands.iter_mut() {
        if isl.tiles.is_empty() {
            isl.tiles = vec![isl.tile];
        }
    }
    Ok(UvLayout {
        uvs,
        islands,
        tri_island,
        active_tile: if version >= 11 { uh.active_tile } else { 0 },
        rotate_to_fit: if version >= 11 {
            uh.rotate_to_fit
        } else {
            true
        },
        atlas_size: uh.atlas_size,
        angle_deg: uh.angle_deg,
        padding_px: uh.padding_px,
        angle_distortion: uh.angle_distortion,
        max_angle_distortion: uh.max_angle_distortion,
        texel_density: uh.texel_density,
        texel_density_min: uh.texel_density_min,
        texel_density_max: uh.texel_density_max,
        coverage: uh.coverage,
        vertices: uh.vertices,
        triangles: uh.triangles,
        fallback_islands: uh.fallback_islands,
        ms: uh.ms,
    })
}

/// Parse a document from bytes. Reads format versions 1 to 12.
pub fn from_bytes(bytes: &[u8]) -> Result<SculptDoc, String> {
    if bytes.len() < 12 || &bytes[..6] != MAGIC {
        return Err("not a Gouge document (bad magic)".to_owned());
    }
    let version = u16::from_le_bytes([bytes[6], bytes[7]]);
    if !(OLDEST_FORMAT_VERSION..=FORMAT_VERSION).contains(&version) {
        return Err(format!(
            "unsupported .gouge format version {version} (this build reads versions {OLDEST_FORMAT_VERSION} to {FORMAT_VERSION})"
        ));
    }
    let json_len = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
    let json_end = 12usize
        .checked_add(json_len)
        .filter(|&e| e <= bytes.len())
        .ok_or_else(|| "truncated .gouge header".to_owned())?;
    let json = &bytes[12..json_end];
    let mut cursor = json_end;
    if version == 1 {
        let header: HeaderV1 =
            serde_json::from_slice(json).map_err(|e| format!("invalid .gouge header: {e}"))?;
        if header.format != "gouge" {
            return Err(format!("unexpected .gouge format tag '{}'", header.format));
        }
        let lh = LevelHeader {
            res: header.res,
            origin: header.origin,
            solid: header.solid,
            blocks: header.blocks,
            masks: header.masks,
            groups: Vec::new(),
            colors: Vec::new(),
            selection: Vec::new(),
        };
        let vol = read_level(bytes, &mut cursor, &lh)?;
        if cursor != bytes.len() {
            return Err("invalid .gouge data section: trailing bytes".to_owned());
        }
        let mut doc = SculptDoc::new(header.name, vol);
        doc.symmetry_x = header.symmetry_x;
        return Ok(doc);
    }
    if version == 2 {
        let header: HeaderV2 =
            serde_json::from_slice(json).map_err(|e| format!("invalid .gouge header: {e}"))?;
        if header.format != "gouge" {
            return Err(format!("unexpected .gouge format tag '{}'", header.format));
        }
        if header.levels.is_empty() {
            return Err("invalid .gouge header: no levels".to_owned());
        }
        let mut levels = Vec::with_capacity(header.levels.len());
        for lh in &header.levels {
            levels.push(read_level(bytes, &mut cursor, lh)?);
        }
        if cursor != bytes.len() {
            return Err(format!(
                "invalid .gouge data section: {} trailing bytes",
                bytes.len() - cursor
            ));
        }
        let mut doc = SculptDoc::from_levels(header.name, levels, header.active_level)?;
        doc.symmetry_x = header.symmetry_x;
        return Ok(doc);
    }
    let header: HeaderV3 =
        serde_json::from_slice(json).map_err(|e| format!("invalid .gouge header: {e}"))?;
    if header.format != "gouge" {
        return Err(format!("unexpected .gouge format tag '{}'", header.format));
    }
    if header.subtools.is_empty() {
        return Err("invalid .gouge header: no subtools".to_owned());
    }
    let mut subtools = Vec::with_capacity(header.subtools.len());
    for sh in &header.subtools {
        if sh.levels.is_empty() {
            return Err(format!(
                "invalid .gouge header: subtool '{}' has no levels",
                sh.name
            ));
        }
        let mut levels = Vec::with_capacity(sh.levels.len());
        for lh in &sh.levels {
            levels.push(read_level(bytes, &mut cursor, lh)?);
        }
        let mut layers = Vec::new();
        if version >= 5 {
            for lh in &sh.layers {
                let need = lh.deltas.len() * BLOCK_POINTS * 4;
                if bytes.len() < cursor + need {
                    return Err("truncated .gouge data section".to_owned());
                }
                let mut deltas = BTreeMap::new();
                for b in &lh.deltas {
                    let mut data = [0.0f32; BLOCK_POINTS];
                    for v in data.iter_mut() {
                        *v = f32::from_le_bytes([
                            bytes[cursor],
                            bytes[cursor + 1],
                            bytes[cursor + 2],
                            bytes[cursor + 3],
                        ]);
                        cursor += 4;
                    }
                    deltas.insert(*b, data);
                }
                layers.push(Layer {
                    name: lh.name.clone(),
                    level: lh.level,
                    strength: lh.strength,
                    muted: lh.muted,
                    deltas,
                });
            }
        }
        let mut uv_sets: Vec<UvLayout> = Vec::new();
        let mut uv_active = 0usize;
        if version >= 10 {
            for uh in &sh.uv_sets {
                uv_sets.push(read_uv(bytes, &mut cursor, uh, version)?);
            }
            uv_active = if uv_sets.is_empty() {
                0
            } else {
                sh.active_uv_set.min(uv_sets.len() - 1)
            };
        } else if version >= 7 {
            if let Some(uh) = &sh.uv {
                uv_sets.push(read_uv(bytes, &mut cursor, uh, version)?);
            }
        }
        // Format version 12: edited cage mesh and painted bake margins of the subtool.
        let mut cage: Vec<[f32; 3]> = Vec::new();
        let mut bake_margins: Vec<f32> = Vec::new();
        if version >= 12 {
            let need = sh.cage_verts * 12 + sh.margin_verts * 4;
            if bytes.len() < cursor + need {
                return Err("truncated .gouge data section".to_owned());
            }
            cage.reserve(sh.cage_verts);
            for _ in 0..sh.cage_verts {
                let mut p = [0.0f32; 3];
                for c in p.iter_mut() {
                    *c = f32::from_le_bytes([
                        bytes[cursor],
                        bytes[cursor + 1],
                        bytes[cursor + 2],
                        bytes[cursor + 3],
                    ]);
                    cursor += 4;
                }
                if p.iter().any(|c| !c.is_finite()) {
                    return Err("cage mesh has a non-finite vertex position".to_owned());
                }
                cage.push(p);
            }
            bake_margins.reserve(sh.margin_verts);
            for _ in 0..sh.margin_verts {
                let m = f32::from_le_bytes([
                    bytes[cursor],
                    bytes[cursor + 1],
                    bytes[cursor + 2],
                    bytes[cursor + 3],
                ]);
                cursor += 4;
                bake_margins.push(m);
            }
        }
        subtools.push(SubTool {
            name: sh.name.clone(),
            levels,
            active_level: sh.active_level,
            visible: sh.visible,
            material: sh.material.clone(),
            layers,
            active_layer: if version >= 5 { sh.active_layer } else { None },
            uv_sets,
            active_uv_set: uv_active,
            seams: if version >= 10 {
                sh.seams.clone()
            } else {
                Vec::new()
            },
            curves: if version >= 8 {
                sh.curves.clone()
            } else {
                Vec::new()
            },
            deformers: if version >= 9 {
                sh.deformers.clone()
            } else {
                Vec::new()
            },
            layer_bases: BTreeMap::new(),
            cage,
            bake_margins,
        });
    }
    if cursor != bytes.len() {
        return Err(format!(
            "invalid .gouge data section: {} trailing bytes",
            bytes.len() - cursor
        ));
    }
    let mut doc = SculptDoc::from_subtools(header.name, subtools, header.active_subtool)?;
    doc.symmetry_x = header.symmetry_x;
    // Y and Z mirror and radial symmetry arrive with format version 6; older files default
    // to off.
    if version >= 6 {
        doc.symmetry_y = header.symmetry_y;
        doc.symmetry_z = header.symmetry_z;
        doc.radial = header.radial.clamp(1, 32);
    }
    if version >= 8 {
        // Older files default to dynamic topology off.
        let _ = doc.set_dynamic_topology(header.dyn_topo.clone());
    }
    Ok(doc)
}

/// Save a document to a `.gouge` file.
pub fn save_doc(doc: &SculptDoc, path: &Path) -> Result<u64, String> {
    let bytes = to_bytes(doc);
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
        }
    }
    let file = File::create(path).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    let mut w = BufWriter::new(file);
    w.write_all(&bytes)
        .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    w.flush()
        .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    Ok(bytes.len() as u64)
}

/// Load a document from a `.gouge` file.
pub fn load_doc(path: &Path) -> Result<SculptDoc, String> {
    let file = File::open(path).map_err(|e| format!("cannot open {}: {e}", path.display()))?;
    let mut r = BufReader::new(file);
    let mut bytes = Vec::new();
    r.read_to_end(&mut bytes)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    from_bytes(&bytes)
}

/// Snapshot helper used by tests and tools.
pub fn snapshot_blocks(doc: &SculptDoc) -> BlockSnapshot {
    doc.volume.snapshot(&doc.volume.active_coords())
}
