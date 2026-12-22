//! v1.4 mesh tests: painted mask export and import through the UV layout.

use gouge_core::bake::decode_png_map;
use gouge_core::imageio::encode_png_rgb8;
use gouge_core::{build_shape, SculptDoc, UvOptions};
use gouge_mesh::{export_mask_map, extract_mesh, import_mask_map, unwrap_mesh};

fn sphere(res: f32) -> (SculptDoc, gouge_mesh::Mesh) {
    let vol = build_shape("sphere", res).unwrap();
    let mesh = extract_mesh(&vol);
    (SculptDoc::new("sphere", vol), mesh)
}

fn half_mask_cells(doc: &SculptDoc) -> Vec<([i32; 3], u8)> {
    let mut out = Vec::new();
    for x in -40..=40 {
        for y in 0..=40 {
            for z in -40..=40 {
                let p = [x, y, z];
                if doc.volume.sample_grid_f(p).abs() <= 3.0 && p[0] < 0 {
                    out.push((p, 255u8));
                }
            }
        }
    }
    out
}

#[test]
fn mask_round_trips_through_uv_png() {
    let (mut doc, mesh) = sphere(32.0);
    let opts = UvOptions::default();
    let uv = unwrap_mesh(&mesh, &opts).unwrap();
    doc.paint_mask_cells(&half_mask_cells(&doc)).unwrap();
    let protected = doc.volume.stats().mask_blocks;
    assert!(protected > 0);

    let png = export_mask_map(&doc.volume, &mesh, &uv, 128).unwrap();
    let (w, h, gray, data) = decode_png_map(&png).unwrap();
    assert_eq!((w, h), (128, 128));
    assert!(gray, "mask PNG is greyscale");
    assert_eq!(data.len(), 128 * 128);
    assert_eq!(
        export_mask_map(&doc.volume, &mesh, &uv, 128).unwrap(),
        png,
        "export is deterministic"
    );
    let covered = data.iter().filter(|&&v| v > 0).count();
    let full = data.iter().filter(|&&v| v >= 250).count();
    assert!(covered > 500, "masked texels are written: {covered}");
    assert!(full > 200, "fully masked texels are white: {full}");
    assert!(
        data.contains(&0),
        "unmasked regions and background stay black"
    );

    // Import the PNG into a fresh copy of the same document.
    let (mut doc2, mesh2) = sphere(32.0);
    assert_eq!(doc2.volume.mask_block_count(), 0);
    let cells = import_mask_map(&doc2.volume, &mesh2, &uv, &png).unwrap();
    assert!(!cells.is_empty());
    let stats = doc2.paint_mask_cells(&cells).unwrap();
    assert_eq!(stats.action, "import mask");
    assert!(
        stats.protected_cells > 20,
        "imported cells {}",
        stats.protected_cells
    );
    // The -x side came back masked, the +x side stayed free.
    let left = [-16, 0, 0];
    let right = [16, 0, 0];
    assert!(
        doc2.volume.mask_at(left) > 200,
        "masked side imported: {}",
        doc2.volume.mask_at(left)
    );
    assert_eq!(doc2.volume.mask_at(right), 0, "free side stays free");
    // The imported mask exports to nearly the same image as the original.
    let png2 = export_mask_map(&doc2.volume, &mesh2, &uv, 128).unwrap();
    let (_, _, _, data2) = decode_png_map(&png2).unwrap();
    let diff: u64 = data
        .iter()
        .zip(data2.iter())
        .map(|(a, b)| (*a as i32 - *b as i32).unsigned_abs() as u64)
        .sum();
    let mean = diff as f64 / data.len() as f64;
    assert!(mean < 30.0, "import/export round trip mean error {mean:.2}");
    assert!(png2.len() > 100);

    // Import is undoable through paint_mask_cells.
    assert_eq!(doc2.undo().unwrap(), "import mask");
    assert_eq!(doc2.volume.mask_block_count(), 0);
}

#[test]
fn rgb_mask_png_reads_the_red_channel_and_bad_inputs_fail() {
    let (mut doc, mesh) = sphere(24.0);
    let opts = UvOptions::default();
    let uv = unwrap_mesh(&mesh, &opts).unwrap();
    // A 64 x 64 RGB PNG: red = 255 everywhere, green and blue = 17. The red channel is the
    // mask, so every cell under the mesh must import as fully masked.
    let n = 64 * 64;
    let mut rgb = Vec::with_capacity(n * 3);
    for _ in 0..n {
        rgb.extend_from_slice(&[255, 17, 17]);
    }
    let png = encode_png_rgb8(64, 64, &rgb).unwrap();
    let cells = import_mask_map(&doc.volume, &mesh, &uv, &png).unwrap();
    assert!(!cells.is_empty());
    assert!(cells.iter().all(|&(_, v)| v == 255), "red channel is read");
    doc.paint_mask_cells(&cells).unwrap();
    assert!(doc.volume.stats().mask_blocks > 0);

    // A grey 32 x 32 PNG with value 0 imports zero cells (no change, not an error).
    let zero = gouge_core::imageio::encode_png_gray8(32, 32, &[0u8; 32 * 32]).unwrap();
    let cells = import_mask_map(&doc.volume, &mesh, &uv, &zero).unwrap();
    let stats = doc.paint_mask_cells(&cells).unwrap();
    assert_eq!(stats.action, "import mask");

    // Garbage and mismatched layouts are errors.
    assert!(import_mask_map(&doc.volume, &mesh, &uv, b"not a png").is_err());
    let cube = extract_mesh(&build_shape("cube", 24.0).unwrap());
    let err = export_mask_map(&doc.volume, &cube, &uv, 64).unwrap_err();
    assert!(err.contains("does not match the mesh"), "{err}");
    let err = import_mask_map(&doc.volume, &cube, &uv, &png).unwrap_err();
    assert!(err.contains("does not match the mesh"), "{err}");
    assert!(export_mask_map(&doc.volume, &mesh, &uv, 8).is_err());
    let empty = gouge_mesh::Mesh::default();
    let err = export_mask_map(&doc.volume, &empty, &uv, 64).unwrap_err();
    assert!(err.contains("does not match the mesh"), "{err}");
}
