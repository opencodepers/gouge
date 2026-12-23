//! v1.7.0 core tests: lasso and soft selection, selection/mask copies, manual seams and UV
//! sets, format v10 round trip and the GIF encoder.

use glam::Vec3;
use gouge_core::bake::{CAGE_MAP_NAMES, UV_MAP_NAMES};
use gouge_core::fileio;
use gouge_core::gif::encode_gif;
use gouge_core::select::SelectMode;
use gouge_core::{build_shape, load_doc, save_doc, SculptDoc};

fn tmp_path(tag: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("gouge-v17-{tag}-{}.gouge", std::process::id()))
}

fn sphere_doc(res: f32) -> SculptDoc {
    SculptDoc::new("v17", build_shape("sphere", res).unwrap())
}

fn lasso_loop() -> Vec<Vec3> {
    // A loop on the front of the sphere (plane z = 0.7, larger than the surface) selects a
    // patch of the front hemisphere when projected on the fitted plane.
    let mut pts = Vec::new();
    for i in 0..12 {
        let a = std::f32::consts::TAU * i as f32 / 12.0;
        pts.push(Vec3::new(a.cos() * 0.45, a.sin() * 0.45, 0.8));
    }
    pts
}

#[test]
fn lasso_select_add_subtract_feather_and_mask_copies() {
    let mut doc = sphere_doc(32.0);
    assert_eq!(doc.selection_info().selected_cells, 0);
    let stats = doc
        .lasso_select(&lasso_loop(), SelectMode::Replace, 0.0)
        .unwrap();
    assert_eq!(stats.mode, "replace");
    assert!(stats.inside_cells > 50, "{stats:?}");
    assert!(stats.selected_cells > 50, "{stats:?}");
    assert!(stats.blocks_changed > 0);
    let all = doc.selection_info();
    assert_eq!(
        all.selected_cells, all.full_cells,
        "hard lasso is full weight"
    );
    assert!(all.band_cells >= all.full_cells);

    // Add a second overlapping loop: count grows.
    let mut loop2 = lasso_loop();
    for p in &mut loop2 {
        p.x += 0.15;
    }
    let added = doc.lasso_select(&loop2, SelectMode::Add, 0.0).unwrap();
    assert!(added.selected_cells >= stats.selected_cells, "{added:?}");
    assert!(added.blocks_changed > 0 || added.selected_cells == stats.selected_cells);

    // Soft feather: weights below 255 exist.
    let mut doc2 = sphere_doc(32.0);
    let soft = doc2
        .lasso_select(&lasso_loop(), SelectMode::Replace, 0.2)
        .unwrap();
    assert!(soft.selected_cells > 20, "{soft:?}");
    let info = doc2.selection_info();
    assert!(info.full_cells > 0, "centre of the feather stays full");
    assert!(
        info.selected_cells > info.full_cells,
        "feather adds partial cells: {info:?}"
    );

    // Subtract removes the region.
    let sub = doc
        .lasso_select(&lasso_loop(), SelectMode::Subtract, 0.0)
        .unwrap();
    assert!(sub.selected_cells < added.selected_cells, "{sub:?}");
    doc.clear_selection().unwrap();
    assert_eq!(doc.selection_info().selected_cells, 0);

    // Selection to mask copies cell for cell and mask to selection copies back.
    let sel = doc
        .lasso_select(&lasso_loop(), SelectMode::Replace, 0.0)
        .unwrap();
    doc.selection_to_mask().unwrap();
    doc.clear_selection().unwrap();
    let back = doc.mask_to_selection().unwrap();
    assert_eq!(back.protected_cells, sel.selected_cells);
    let info = doc.selection_info();
    assert_eq!(info.full_cells, sel.selected_cells);

    // Undo restores the cleared state, redo the copy.
    let depth = doc.undo_depth();
    doc.undo();
    assert_eq!(doc.selection_info().selected_cells, 0);
    doc.redo();
    assert_eq!(doc.selection_info().selected_cells, sel.selected_cells);
    assert_eq!(doc.undo_depth(), depth);
}

#[test]
fn lasso_validation_and_select_all() {
    let mut doc = sphere_doc(24.0);
    let err = doc
        .lasso_select(&[Vec3::ZERO, Vec3::X, Vec3::X * 2.0], SelectMode::Add, 0.0)
        .unwrap_err();
    assert!(err.contains("collinear") || err.contains("three"), "{err}");
    let err = doc
        .lasso_select(&lasso_loop(), SelectMode::Add, -1.0)
        .unwrap_err();
    assert!(err.contains("feather"), "{err}");
    let info = doc.select_all().unwrap();
    assert!(info.selected_cells > 100);
    assert_eq!(info.selected_cells, info.full_cells);
}

#[test]
fn uv_sets_and_seams_round_trip_in_format_v10() {
    let mut doc = sphere_doc(24.0);
    let layout = |tag: f32| gouge_core::UvLayout {
        uvs: vec![[0.1 * tag, 0.2], [0.3, 0.2 * tag], [0.1, 0.4]],
        vertices: 1,
        triangles: 1,
        atlas_size: 1024,
        angle_deg: 66.0,
        coverage: 0.25 * tag,
        ..gouge_core::UvLayout::default()
    };
    doc.set_uv_layout(layout(1.0)).unwrap();
    assert_eq!(doc.uv_set_count(), 1);
    assert_eq!(doc.active_uv_set(), 0);
    let idx = doc.add_uv_set(layout(2.0)).unwrap();
    assert_eq!(idx, 1);
    assert_eq!(doc.uv_set_count(), 2);
    assert_eq!(doc.active_uv_set(), 1);
    assert_eq!(doc.uv_layout().unwrap().coverage, 0.5);
    doc.activate_uv_set(0).unwrap();
    assert_eq!(doc.uv_layout().unwrap().coverage, 0.25);
    let info = doc.uv_sets_info();
    assert_eq!(info.count, 2);
    assert!(info.sets[0].active);
    assert!(!info.sets[1].active);

    // Painted seams: duplicates and zero-length segments are ignored.
    let a = Vec3::new(-0.5, 0.0, 0.5);
    let b = Vec3::new(0.5, 0.0, 0.5);
    let stats = doc
        .add_seams(&[[a.to_array(), b.to_array()], [b.to_array(), a.to_array()]])
        .unwrap();
    assert_eq!(stats.added, 1);
    assert_eq!(stats.segments, 1);
    assert!(stats.total_length > 0.99 && stats.total_length < 1.01);
    let zero = doc.add_seams(&[[a.to_array(), a.to_array()]]).unwrap();
    assert_eq!(zero.added, 0);

    // Selection is persisted in format v10.
    doc.lasso_select(&lasso_loop(), SelectMode::Replace, 0.0)
        .unwrap();
    let selected = doc.selection_info().selected_cells;
    let path = tmp_path("roundtrip");
    save_doc(&doc, &path).unwrap();
    let bytes = std::fs::read(&path).unwrap();
    assert_eq!(&bytes[..6], b"GOUGE\0");
    assert_eq!(u16::from_le_bytes([bytes[6], bytes[7]]), 10);
    assert_eq!(fileio::FORMAT_VERSION, 10);
    let loaded = load_doc(&path).unwrap();
    assert_eq!(loaded.uv_set_count(), 2);
    assert_eq!(loaded.active_uv_set(), 0);
    assert_eq!(loaded.uv_layout_at(1).unwrap().coverage, 0.5);
    assert_eq!(loaded.seams().len(), 1);
    assert_eq!(loaded.seams()[0][0], a.to_array());
    assert_eq!(loaded.selection_info().selected_cells, selected);
    let _ = std::fs::remove_file(&path);

    // Remove sets and undo/redo.
    let mut doc = loaded;
    doc.remove_uv_set(0).unwrap();
    assert_eq!(doc.uv_set_count(), 1);
    assert_eq!(doc.active_uv_set(), 0);
    assert_eq!(doc.uv_layout().unwrap().coverage, 0.5);
    doc.clear_seams().unwrap();
    assert_eq!(doc.seams().len(), 0);
    doc.undo();
    assert_eq!(doc.seams().len(), 1);
    doc.undo();
    assert_eq!(doc.uv_set_count(), 2);
    assert!(doc.clear_uv_layout().is_ok());
    assert_eq!(doc.uv_set_count(), 0);
    assert!(doc.uv_layout().is_none());
    assert!(doc.activate_uv_set(0).is_err());
}

#[test]
fn map_names_and_option_validation() {
    assert_eq!(UV_MAP_NAMES.len(), 8);
    assert_eq!(&UV_MAP_NAMES[6..], &["ao_wide", "curvature_wide"]);
    assert_eq!(CAGE_MAP_NAMES, ["normal", "ao", "curvature"]);
    let mut opts = gouge_core::UvBakeOptions::default();
    opts.map_res[6] = 64;
    assert_eq!(opts.res_for("ao_wide"), 64);
    assert_eq!(opts.res_for("ao"), opts.resolution);
    assert!(!opts.enabled("ao_wide"));
    opts.ao_wide = true;
    assert!(opts.enabled("ao_wide"));
    opts.map_res[7] = 8;
    assert!(opts.validate().is_err(), "16 px minimum");
    let mut cage = gouge_core::CageBakeOptions::default();
    assert!(cage.validate().is_ok());
    cage.envelope = -1.0;
    assert!(cage.validate().is_err());
    cage.envelope = 0.1;
    cage.normal = false;
    cage.ao = false;
    cage.curvature = false;
    assert!(cage.validate().is_err());
}

/// Minimal GIF LZW decoder used to check the encoder writes readable frames.
fn decode_gif_frames(gif: &[u8]) -> (u16, u16, Vec<Vec<u8>>) {
    assert_eq!(&gif[..6], b"GIF89a");
    let w = u16::from_le_bytes([gif[6], gif[7]]);
    let h = u16::from_le_bytes([gif[8], gif[9]]);
    let packed = gif[10];
    let mut pos = 13;
    if packed & 0x80 != 0 {
        pos += 3 * (1 << ((packed & 7) + 1));
    }
    let mut frames = Vec::new();
    while pos < gif.len() {
        match gif[pos] {
            0x21 => {
                // Extension: skip label + sub-blocks.
                pos += 2;
                while pos < gif.len() {
                    let len = gif[pos] as usize;
                    pos += 1;
                    if len == 0 {
                        break;
                    }
                    pos += len;
                }
            }
            0x2C => {
                assert_eq!(gif[pos], 0x2C);
                pos += 10;
                let min = gif[pos] as u32;
                pos += 1;
                let mut data = Vec::new();
                while pos < gif.len() {
                    let len = gif[pos] as usize;
                    pos += 1;
                    if len == 0 {
                        break;
                    }
                    data.extend_from_slice(&gif[pos..pos + len]);
                    pos += len;
                }
                // LZW decode.
                let clear = 1u32 << min;
                let end = clear + 1;
                let mut dict: Vec<Vec<u8>> = (0..clear).map(|i| vec![i as u8]).collect();
                dict.push(Vec::new());
                dict.push(Vec::new());
                let mut width = min + 1;
                let mut bit = 0usize;
                let read = |bit: &mut usize, width: u32| -> Option<u32> {
                    let mut v = 0u32;
                    for i in 0..width {
                        let byte = data.get((*bit + i as usize) / 8)?;
                        let one = (byte >> ((*bit + i as usize) % 8)) & 1;
                        v |= (one as u32) << i;
                    }
                    *bit += width as usize;
                    Some(v)
                };
                let mut out = Vec::new();
                let mut prev: Option<Vec<u8>> = None;
                while let Some(code) = read(&mut bit, width) {
                    if code == clear {
                        dict.truncate(clear as usize + 2);
                        width = min + 1;
                        prev = None;
                        continue;
                    }
                    if code == end {
                        break;
                    }
                    let entry = if (code as usize) < dict.len() {
                        dict[code as usize].clone()
                    } else {
                        let p = prev.clone().expect("code exists");
                        let mut e = p.clone();
                        e.push(p[0]);
                        e
                    };
                    out.extend_from_slice(&entry);
                    if let Some(p) = prev {
                        if dict.len() < 4096 {
                            let mut e = p.clone();
                            e.push(entry[0]);
                            dict.push(e);
                            if dict.len() == (1usize << width) && width < 12 {
                                width += 1;
                            }
                        }
                    }
                    prev = Some(entry);
                }
                frames.push(out);
            }
            0x3B => break,
            other => panic!("unexpected GIF block 0x{other:02x} at {pos}"),
        }
    }
    (w, h, frames)
}

#[test]
fn gif_encoder_writes_readable_looping_frames() {
    let (w, h) = (12u32, 8u32);
    let mut frames = Vec::new();
    for f in 0..3u8 {
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let r = (x * 20) as u8;
                let g = (y * 30) as u8;
                let b = if (x + y) % 2 == 0 { 220 } else { 40 + f * 60 };
                rgba.extend_from_slice(&[r, g, b, 255]);
            }
        }
        frames.push(rgba);
    }
    let gif = encode_gif(w, h, &frames, 4).unwrap();
    assert!(gif.len() > 50);
    assert_eq!(*gif.last().unwrap(), 0x3B);
    assert!(gif.windows(11).any(|w| w == b"NETSCAPE2.0"));
    let (gw, gh, decoded) = decode_gif_frames(&gif);
    assert_eq!((gw as u32, gh as u32), (w, h));
    assert_eq!(decoded.len(), 3);
    for f in &decoded {
        assert_eq!(f.len(), (w * h) as usize);
    }
    // Frames differ where the blue channel changed.
    assert_ne!(decoded[0], decoded[2]);
    // Errors are clear.
    assert!(encode_gif(0, 8, &frames, 4).is_err());
    assert!(encode_gif(8, 8, &frames, 4).is_err(), "wrong frame size");
    assert!(encode_gif(8, 8, &[], 4).is_err());
}
