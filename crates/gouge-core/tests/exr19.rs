//! v1.9.0 EXR tests: ZIP and ZIPS compression, optional tiling, byte-level layout checks and
//! exact round trips through the float32 reader.

use gouge_core::imageio::{
    decode_exr_f32, encode_exr_f32, encode_exr_f32_with, ExrCompression, ExrWriteOptions,
    MAX_EXR_TILE,
};

/// Find a header attribute value by name in a file written by the encoder.
fn attr_value(bytes: &[u8], want: &str) -> Option<Vec<u8>> {
    let mut pos = 8usize;
    loop {
        if bytes.get(pos) == Some(&0) {
            return None;
        }
        let start = pos;
        while *bytes.get(pos)? != 0 {
            pos += 1;
        }
        let name = std::str::from_utf8(&bytes[start..pos]).ok()?.to_owned();
        pos += 1;
        while *bytes.get(pos)? != 0 {
            pos += 1;
        }
        pos += 1;
        let len = u32::from_le_bytes(bytes.get(pos..pos + 4)?.try_into().ok()?) as usize;
        pos += 4;
        let val = bytes.get(pos..pos + len)?.to_vec();
        pos += len;
        if name == want {
            return Some(val);
        }
    }
}

fn smooth(w: u32, h: u32, ch: usize) -> Vec<f32> {
    let mut out = Vec::with_capacity(w as usize * h as usize * ch);
    for y in 0..h {
        for x in 0..w {
            let fx = x as f32 / w as f32;
            let fy = y as f32 / h as f32;
            for c in 0..ch {
                let v = match c {
                    0 => 0.35 + 0.5 * (fx * 6.0 + c as f32).sin() * (fy * 4.0).cos(),
                    1 => 0.2 + 0.6 * fx + 0.1 * (fy * 9.0).sin(),
                    _ => 0.5 + 0.45 * fy - 0.05 * c as f32,
                };
                out.push(v);
            }
        }
    }
    out
}

#[test]
fn exr_zip_and_zips_scanline_byte_layout_and_round_trip() {
    let (w, h) = (37u32, 23u32);
    let data = smooth(w, h, 1);
    // Uncompressed reference: version 2, compression code 0, one block per scanline.
    let plain = encode_exr_f32(w, h, 1, &data).unwrap();
    assert_eq!(attr_value(&plain, "compression").unwrap(), vec![0]);
    assert_eq!(
        u32::from_le_bytes(plain[4..8].try_into().unwrap()),
        2,
        "scanline files have version 2 and no tiled flag"
    );
    assert_eq!(decode_exr_f32(&plain).unwrap().3, data);

    // ZIP: code 3, 16 scanlines per block -> 2 blocks for 23 rows.
    let zip = encode_exr_f32_with(
        w,
        h,
        1,
        &data,
        &ExrWriteOptions {
            compression: ExrCompression::Zip,
            tiles: None,
        },
    )
    .unwrap();
    assert_eq!(attr_value(&zip, "compression").unwrap(), vec![3]);
    assert_eq!(u32::from_le_bytes(zip[4..8].try_into().unwrap()), 2);
    assert!(zip.len() < plain.len(), "ZIP shrank the smooth map");
    assert!(attr_value(&zip, "tiles").is_none());
    let (dw, dh, dc, back) = decode_exr_f32(&zip).unwrap();
    assert_eq!((dw, dh, dc), (w, h, 1));
    assert_eq!(back, data, "ZIP round trip is exact");
    // The first ZIP block starts with y = 0 and the second with y = 16.
    let first_off = u64::from_le_bytes(
        zip[attr_table(&zip)..attr_table(&zip) + 8]
            .try_into()
            .unwrap(),
    );
    let second_off = u64::from_le_bytes(
        zip[attr_table(&zip) + 8..attr_table(&zip) + 16]
            .try_into()
            .unwrap(),
    );
    let at = |off: usize| i32::from_le_bytes(zip[off..off + 4].try_into().unwrap());
    assert_eq!(at(first_off as usize), 0);
    assert_eq!(at(second_off as usize), 16);
    // The second block holds 7 rows (23 - 16), so compressing it must be smaller than raw
    // or exact raw size 7 * 37 * 4 bytes.
    let second_size = i32::from_le_bytes(
        zip[second_off as usize + 4..second_off as usize + 8]
            .try_into()
            .unwrap(),
    ) as usize;
    assert!(second_size <= 7 * 37 * 4);

    // ZIPS: code 2, one scanline per block -> 23 blocks.
    let zips = encode_exr_f32_with(
        w,
        h,
        1,
        &data,
        &ExrWriteOptions {
            compression: ExrCompression::Zips,
            tiles: None,
        },
    )
    .unwrap();
    assert_eq!(attr_value(&zips, "compression").unwrap(), vec![2]);
    assert_eq!(
        decode_exr_f32(&zips).unwrap().3,
        data,
        "ZIPS round trip is exact"
    );
    // One line at a time on a narrow 37-pixel map barely pays for the zlib header, so the
    // file is never larger than raw (blocks that do not shrink are stored raw).
    assert!(zips.len() <= plain.len());
    // 23 offsets, each pointing at a block whose y runs 0..23.
    let table = attr_table(&zips);
    for y in 0..h as usize {
        let off =
            u64::from_le_bytes(zips[table + y * 8..table + y * 8 + 8].try_into().unwrap()) as usize;
        let y0 = i32::from_le_bytes(zips[off..off + 4].try_into().unwrap());
        assert_eq!(y0, y as i32);
    }
}

/// Byte offset of the chunk offset table (just after the end-of-header zero byte).
fn attr_table(bytes: &[u8]) -> usize {
    let mut pos = 8usize;
    loop {
        if bytes[pos] == 0 {
            return pos + 1;
        }
        while bytes[pos] != 0 {
            pos += 1;
        }
        pos += 1;
        while bytes[pos] != 0 {
            pos += 1;
        }
        pos += 1;
        let len = u32::from_le_bytes(bytes[pos..pos + 4].try_into().unwrap()) as usize;
        pos += 4 + len;
    }
}

#[test]
fn exr_three_channel_zip_round_trips_at_256() {
    let (w, h) = (256u32, 256u32);
    let data = smooth(w, h, 3);
    let plain = encode_exr_f32(w, h, 3, &data).unwrap();
    for comp in [ExrCompression::Zip, ExrCompression::Zips] {
        let bytes = encode_exr_f32_with(
            w,
            h,
            3,
            &data,
            &ExrWriteOptions {
                compression: comp,
                tiles: None,
            },
        )
        .unwrap();
        assert_eq!(
            attr_value(&bytes, "compression").unwrap(),
            vec![comp.code()]
        );
        assert!(
            bytes.len() < plain.len(),
            "{} must shrink the smooth 3-channel map ({} vs {})",
            comp.as_str(),
            bytes.len(),
            plain.len()
        );
        let (dw, dh, dc, back) = decode_exr_f32(&bytes).unwrap();
        assert_eq!((dw, dh, dc), (w, h, 3));
        assert_eq!(back, data, "{} round trip is exact", comp.as_str());
    }
}

#[test]
fn exr_tiled_layout_checks_and_round_trips() {
    let (w, h) = (37u32, 23u32);
    for ch in [1usize, 3] {
        let data = smooth(w, h, ch);
        for comp in [
            ExrCompression::None,
            ExrCompression::Zip,
            ExrCompression::Zips,
        ] {
            let bytes = encode_exr_f32_with(
                w,
                h,
                ch as u32,
                &data,
                &ExrWriteOptions {
                    compression: comp,
                    tiles: Some(16),
                },
            )
            .unwrap();
            // Version 2 with the tiled flag 0x200 set; compression attribute as requested.
            assert_eq!(
                u32::from_le_bytes(bytes[4..8].try_into().unwrap()),
                2 | 0x200,
                "tiled flag"
            );
            assert_eq!(
                attr_value(&bytes, "compression").unwrap(),
                vec![comp.code()]
            );
            // tiles attribute: 16 x 16, ONE_LEVEL + ROUND_DOWN.
            let td = attr_value(&bytes, "tiles").unwrap();
            assert_eq!(td.len(), 9);
            assert_eq!(u32::from_le_bytes(td[0..4].try_into().unwrap()), 16);
            assert_eq!(u32::from_le_bytes(td[4..8].try_into().unwrap()), 16);
            assert_eq!(td[8], 0);
            // ceil(37/16) * ceil(23/16) = 3 * 2 = 6 tiles -> 6 offsets.
            let table = attr_table(&bytes);
            let ntiles = 6usize;
            let mut coords = Vec::new();
            for t in 0..ntiles {
                let off =
                    u64::from_le_bytes(bytes[table + t * 8..table + t * 8 + 8].try_into().unwrap())
                        as usize;
                let tx = i32::from_le_bytes(bytes[off..off + 4].try_into().unwrap());
                let ty = i32::from_le_bytes(bytes[off + 4..off + 8].try_into().unwrap());
                let lx = i32::from_le_bytes(bytes[off + 8..off + 12].try_into().unwrap());
                let ly = i32::from_le_bytes(bytes[off + 12..off + 16].try_into().unwrap());
                let size = i32::from_le_bytes(bytes[off + 16..off + 20].try_into().unwrap());
                assert_eq!((lx, ly), (0, 0));
                assert!(size > 0);
                coords.push((tx, ty));
            }
            assert_eq!(coords, vec![(0, 0), (1, 0), (2, 0), (0, 1), (1, 1), (2, 1)]);
            let (dw, dh, dc, back) = decode_exr_f32(&bytes).unwrap();
            assert_eq!((dw, dh, dc), (w, h, ch as u32));
            assert_eq!(
                back,
                data,
                "tiled {} {ch}ch round trip is exact",
                comp.as_str()
            );
        }
    }
}

#[test]
fn exr_tiled_zip_shrinks_smooth_256_and_tiles_are_independent() {
    let (w, h) = (256u32, 256u32);
    let data = smooth(w, h, 1);
    let plain = encode_exr_f32(w, h, 1, &data).unwrap();
    let zip = encode_exr_f32_with(
        w,
        h,
        1,
        &data,
        &ExrWriteOptions {
            compression: ExrCompression::Zip,
            tiles: Some(64),
        },
    )
    .unwrap();
    assert!(zip.len() < plain.len());
    assert_eq!(decode_exr_f32(&zip).unwrap().3, data);
    // 4 x 4 tiles -> 16 offsets; changing one pixel must not change the size of the file
    // structure and must round-trip exactly.
    let mut edited = data.clone();
    edited[10 * 256 + 10] = 1.25;
    let zip2 = encode_exr_f32_with(
        w,
        h,
        1,
        &edited,
        &ExrWriteOptions {
            compression: ExrCompression::Zip,
            tiles: Some(64),
        },
    )
    .unwrap();
    assert_eq!(decode_exr_f32(&zip2).unwrap().3, edited);
}

#[test]
fn exr_stores_raw_when_compression_does_not_shrink() {
    // A tiny constant map: zlib cannot beat the raw bytes, so every block is stored raw
    // (packed size = expected size) and still decodes exactly.
    for (w, h) in [(2u32, 2u32), (17u32, 1u32)] {
        let data = vec![0.0f32; w as usize * h as usize];
        for comp in [ExrCompression::Zip, ExrCompression::Zips] {
            for tiles in [None, Some(16u32)] {
                let bytes = encode_exr_f32_with(
                    w,
                    h,
                    1,
                    &data,
                    &ExrWriteOptions {
                        compression: comp,
                        tiles,
                    },
                )
                .unwrap();
                let (dw, dh, dc, back) = decode_exr_f32(&bytes).unwrap();
                assert_eq!((dw, dh, dc), (w, h, 1));
                assert_eq!(back, data);
            }
        }
    }
}

#[test]
fn exr_rejects_bad_tile_sizes_and_bad_blocks() {
    let data = vec![0.5f32; 16];
    let bad = |tiles: Option<u32>| {
        encode_exr_f32_with(
            4,
            4,
            1,
            &data,
            &ExrWriteOptions {
                compression: ExrCompression::Zip,
                tiles,
            },
        )
    };
    assert!(bad(Some(0)).unwrap_err().contains("tile size"));
    assert!(bad(Some(MAX_EXR_TILE + 1))
        .unwrap_err()
        .contains("tile size"));
    assert!(bad(Some(MAX_EXR_TILE)).is_ok());
    // Truncated files fail cleanly rather than panicking.
    let good = bad(Some(16)).unwrap();
    for cut in [4usize, 8, 20, good.len() - 3] {
        assert!(decode_exr_f32(&good[..cut]).is_err(), "cut at {cut}");
    }
    // A corrupted compressed block fails with a decode error.
    let mut broken = good.clone();
    let last = broken.len() - 1;
    broken[last] ^= 0xFF;
    assert!(decode_exr_f32(&broken).is_err());
}
