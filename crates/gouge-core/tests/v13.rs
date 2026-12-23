//! v1.3 core tests: image encoders (PNG 8/16, EXR half float), layer reorder/rename undo,
//! UV layout undo and format v7 save/load round trip.

use gouge_core::imageio::{
    decode_exr_rgb, encode_exr_rgb, encode_png_gray16, encode_png_gray8, encode_png_rgb16,
    encode_png_rgb8, f16_to_f32, f32_to_f16,
};
use gouge_core::{build_shape, load_doc, save_doc, SculptDoc, UvIsland, UvLayout, UvOptions};

fn tmp_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("gouge-core-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

/// Read width, height, bit depth and colour type from a PNG IHDR chunk.
fn png_header(bytes: &[u8]) -> (u32, u32, u8, u8) {
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n", "PNG signature");
    assert_eq!(&bytes[12..16], b"IHDR", "IHDR is the first chunk");
    let w = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
    let h = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
    (w, h, bytes[24], bytes[25])
}

#[test]
fn png_encoders_write_the_right_headers() {
    let g8 = encode_png_gray8(3, 2, &[0, 64, 128, 192, 240, 255]).unwrap();
    assert_eq!(png_header(&g8), (3, 2, 8, 0));
    assert_eq!(&g8[g8.len() - 8..g8.len() - 4], b"IEND");

    let rgb8 = encode_png_rgb8(2, 2, &[255; 12]).unwrap();
    assert_eq!(png_header(&rgb8), (2, 2, 8, 2));

    let g16 = encode_png_gray16(2, 1, &[0, 65535]).unwrap();
    assert_eq!(png_header(&g16), (2, 1, 16, 0));

    let rgb16 = encode_png_rgb16(1, 2, &[0; 6]).unwrap();
    assert_eq!(png_header(&rgb16), (1, 2, 16, 2));

    // Invalid dimensions are rejected, not written.
    assert!(encode_png_rgb8(0, 2, &[]).is_err());
}

#[test]
fn exr_round_trips_half_float_values() {
    // 4 x 3 RGB image with signs, zero and values above one.
    let mut data = Vec::new();
    for y in 0..3u32 {
        for x in 0..4u32 {
            data.push(x as f32 * 0.37 - 0.5);
            data.push(y as f32 * 0.61);
            data.push((x + y) as f32 * 0.125 + 1.0);
        }
    }
    let bytes = encode_exr_rgb(4, 3, &data).unwrap();
    assert_eq!(&bytes[..4], &[0x76, 0x2f, 0x31, 0x01], "EXR magic");
    let (w, h, back) = decode_exr_rgb(&bytes).unwrap();
    assert_eq!((w, h), (4, 3));
    assert_eq!(back.len(), data.len());
    for (a, b) in data.iter().zip(back.iter()) {
        assert!((a - b).abs() < 2e-3, "{a} vs {b}");
    }
    // Truncated data is an error, not a panic.
    assert!(decode_exr_rgb(&bytes[..bytes.len() / 2]).is_err());
}

#[test]
fn half_float_conversion_handles_normal_special_and_roundtrip() {
    for v in [
        0.0f32, 1.0, -1.0, 0.5, 2.0, 0.125, 1.5, -0.25, 1024.0, 0.001,
    ] {
        let back = f16_to_f32(f32_to_f16(v));
        assert!((back - v).abs() <= v.abs().max(1.0) * 2e-3, "{v} -> {back}");
    }
    assert!(f16_to_f32(f32_to_f16(f32::INFINITY)).is_infinite());
    let big = f32_to_f16(1.0e6);
    assert!(f16_to_f32(big).is_infinite(), "overflow becomes infinity");
}

#[test]
fn uv_options_validate_and_layout_emptiness() {
    assert!(UvOptions::default().validate().is_ok());
    let bad = UvOptions {
        angle_deg: 5.0,
        ..UvOptions::default()
    };
    assert!(bad.validate().is_err());
    let bad = UvOptions {
        atlas_size: 16,
        ..UvOptions::default()
    };
    assert!(bad.validate().is_err());
    let bad = UvOptions {
        padding_px: -1.0,
        ..UvOptions::default()
    };
    assert!(bad.validate().is_err());
    let bad = UvOptions {
        iterations: 1,
        ..UvOptions::default()
    };
    assert!(bad.validate().is_err());
    assert!(UvLayout::default().is_empty());
}

fn sample_layout() -> UvLayout {
    let mut layout = UvLayout {
        uvs: vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
        atlas_size: 1024,
        angle_deg: 66.0,
        padding_px: 2.0,
        triangles: 1,
        vertices: 3,
        ms: 1.5,
        ..UvLayout::default()
    };
    layout.islands.push(UvIsland {
        index: 0,
        triangles: 1,
        world_area: 0.5,
        uv_area: 0.5,
        bbox: [0.0, 0.0, 1.0, 1.0],
        angle_distortion: 0.0,
        texel_density: 100.0,
        fallback: false,
        tiles: vec![0],
        tile: 0,
    });
    layout
}

#[test]
fn layer_rename_move_and_uv_layout_are_undoable() {
    let mut doc = SculptDoc::new("layers", build_shape("sphere", 16.0).unwrap());
    assert!(
        doc.set_uv_layout(UvLayout::default()).is_err(),
        "empty layout rejected"
    );
    doc.set_uv_layout(sample_layout()).unwrap();
    assert!(doc.uv_layout().is_some());
    assert_eq!(doc.undo_depth(), 1);

    doc.add_layer("first").unwrap();
    doc.add_layer("second").unwrap();
    doc.add_layer("third").unwrap();
    let depth = doc.undo_depth();

    // Rename.
    assert!(doc.rename_layer(0, "  ").is_err());
    assert!(doc.rename_layer(9, "nope").is_err());
    doc.rename_layer(0, "  brow ridge ").unwrap();
    assert_eq!(doc.layers_info().layers[0].name, "brow ridge");
    assert_eq!(doc.undo_depth(), depth + 1);
    // Renaming to the same name is a no-op (no history entry).
    doc.rename_layer(0, "brow ridge").unwrap();
    assert_eq!(doc.undo_depth(), depth + 1);

    // Reorder: select the first layer, move it to the top; selection follows.
    doc.select_layer(Some(0)).unwrap();
    assert!(doc.move_layer(0, 9).is_err());
    assert!(doc.move_layer(9, 0).is_err());
    doc.move_layer(0, 2).unwrap();
    let info = doc.layers_info();
    let names: Vec<_> = info.layers.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["second", "third", "brow ridge"]);
    assert_eq!(
        info.active_layer,
        Some(2),
        "selection follows the moved layer"
    );
    assert_eq!(doc.undo_depth(), depth + 2);
    // Moving onto itself is a no-op.
    doc.move_layer(1, 1).unwrap();
    assert_eq!(doc.undo_depth(), depth + 2);

    // Undo the move and the rename.
    doc.undo().expect("undo move");
    let info = doc.layers_info();
    let names: Vec<_> = info.layers.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, ["brow ridge", "second", "third"]);
    doc.undo().expect("undo rename");
    assert_eq!(doc.layers_info().layers[0].name, "first");
    assert_eq!(doc.undo_depth(), depth, "both layer list edits undone");

    // Clear UVs, then undo brings the layout back.
    let before_clear = doc.undo_depth();
    doc.clear_uv_layout().unwrap();
    assert!(doc.uv_layout().is_none());
    assert_eq!(doc.undo_depth(), before_clear + 1);
    doc.undo().expect("undo clear UVs");
    let back = doc.uv_layout().expect("UV layout restored");
    assert_eq!(back.uvs.len(), 3);
    assert_eq!(back.islands.len(), 1);
    // Clearing again when there are no UVs is a silent no-op.
    doc.clear_uv_layout().unwrap();
    let d = doc.undo_depth();
    doc.clear_uv_layout().unwrap();
    assert_eq!(doc.undo_depth(), d);
}

#[test]
fn format_v7_round_trips_uv_layouts_per_subtool() {
    let dir = tmp_dir("v7");
    let path = dir.join("uv.gouge");
    let mut doc = SculptDoc::new("uv doc", build_shape("sphere", 16.0).unwrap());
    doc.set_uv_layout(sample_layout()).unwrap();
    doc.rename_layer(0, "never").ok();
    doc.add_layer("detail").unwrap();
    let saved = save_doc(&doc, &path).unwrap();
    assert!(saved > 32);
    let bytes = std::fs::read(&path).unwrap();
    // Header: magic "GOUGE", then the format version as a little-endian u16.
    let version = u16::from_le_bytes(bytes[6..8].try_into().unwrap());
    assert_eq!(version, 12, "new files use format version 12");

    let back = load_doc(&path).unwrap();
    let layout = back.uv_layout().expect("UV layout survives save/load");
    assert_eq!(layout.uvs, doc.uv_layout().unwrap().uvs);
    assert_eq!(layout.islands.len(), 1);
    assert_eq!(layout.islands[0].triangles, 1);
    assert_eq!(layout.atlas_size, 1024);
    assert_eq!(layout.angle_deg, 66.0);
    assert_eq!(layout.padding_px, 2.0);
    assert_eq!(back.layers_info().layers.len(), 1);
    assert_eq!(back.layers_info().layers[0].name, "detail");

    // A second subtool without UVs keeps `None`, and each subtool keeps its own layout.
    let mut doc2 = SculptDoc::new("two", build_shape("sphere", 16.0).unwrap());
    doc2.set_uv_layout(sample_layout()).unwrap();
    let other = build_shape("sphere", 12.0).unwrap();
    doc2.add_subtool("small", other, "clay").unwrap();
    // add_subtool makes the new subtool active; it starts without UVs.
    assert!(doc2.uv_layout().is_none());
    let path2 = dir.join("two.gouge");
    save_doc(&doc2, &path2).unwrap();
    let mut back2 = load_doc(&path2).unwrap();
    assert_eq!(back2.subtools_info().count, 2);
    assert!(back2.uv_layout().is_none(), "second subtool has no UVs");
    back2.switch_subtool(0).unwrap();
    assert!(
        back2.uv_layout().is_some(),
        "first subtool keeps its UVs after save/load"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
