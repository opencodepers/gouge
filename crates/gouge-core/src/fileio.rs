//! `.gouge` document file format: a small JSON header followed by raw little-endian samples.
//!
//! Layout (format version 2, written by v0.3.0 and later):
//! - magic `GOUGE\0` + format version `u16` (little endian) = 2
//! - header length `u32` (little endian)
//! - UTF-8 JSON header: format tag, version, writer version, name, symmetry flag, active
//!   multires level, and one entry per level (`res`, `origin`, `solid` columns, `blocks`,
//!   `masks`)
//! - for each level in order: 729 `f32` little-endian samples per block, then 729 `u8` mask
//!   values per mask block
//!
//! Format version 1 (v0.1.0 and v0.2.0) has one level and a flat header (`res`, `origin`,
//! `solid`, `blocks`, `masks`); it still loads and becomes a one-level document.

use crate::doc::SculptDoc;
use crate::volume::{BlockSnapshot, Volume, BLOCK_POINTS};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::Path;

pub const MAGIC: &[u8; 6] = b"GOUGE\0";
/// Format version written by this build.
pub const FORMAT_VERSION: u16 = 2;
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

/// Serialize a document into bytes (always format version 2, with every multires level).
pub fn to_bytes(doc: &SculptDoc) -> Vec<u8> {
    let levels = doc.levels();
    let mut level_headers = Vec::with_capacity(levels.len());
    let mut payload: Vec<u8> = Vec::new();
    for vol in levels {
        let active = vol.active_coords();
        let masks = vol.mask_coords();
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
        level_headers.push(LevelHeader {
            res: vol.res,
            origin: vol.origin.to_array(),
            solid: solid_columns_json(vol),
            blocks: active,
            masks,
        });
    }
    let header = HeaderV2 {
        format: "gouge".to_owned(),
        format_version: FORMAT_VERSION,
        gouge_version: env!("CARGO_PKG_VERSION").to_owned(),
        name: doc.name.clone(),
        symmetry_x: doc.symmetry_x,
        active_level: doc.active_level(),
        levels: level_headers,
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
    let need = lh.blocks.len() * BLOCK_POINTS * 4 + lh.masks.len() * BLOCK_POINTS;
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
    Ok(vol)
}

/// Parse a document from bytes. Reads format version 1 (single level) and version 2 (multires).
pub fn from_bytes(bytes: &[u8]) -> Result<SculptDoc, String> {
    if bytes.len() < 12 || &bytes[..6] != MAGIC {
        return Err("not a Gouge document (bad magic)".to_owned());
    }
    let version = u16::from_le_bytes([bytes[6], bytes[7]]);
    if !(OLDEST_FORMAT_VERSION..=FORMAT_VERSION).contains(&version) {
        return Err(format!(
            "unsupported .gouge format version {version} (this build reads versions {OLDEST_FORMAT_VERSION} and {FORMAT_VERSION})"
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
        };
        let vol = read_level(bytes, &mut cursor, &lh)?;
        let mut doc = SculptDoc::new(header.name, vol);
        doc.symmetry_x = header.symmetry_x;
        return Ok(doc);
    }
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
