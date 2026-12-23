//! v1.8.0 media tests: per-frame GIF palettes and the animated WebP encoder.
#![allow(clippy::chunks_exact_to_as_chunks)]

use gouge_core::{encode_gif, encode_gif_with, encode_webp_anim};

fn solid_frames(w: u32, h: u32, colours: &[[u8; 4]]) -> Vec<Vec<u8>> {
    colours
        .iter()
        .map(|c| {
            let mut f = Vec::with_capacity((w * h * 4) as usize);
            for _ in 0..w * h {
                f.extend_from_slice(c);
            }
            f
        })
        .collect()
}

/// Parse GIF blocks: returns (has_global_table, frame descriptors' flags, delays, frame count).
fn parse_gif(bytes: &[u8]) -> (bool, Vec<u8>, Vec<u16>) {
    assert_eq!(&bytes[..6], b"GIF89a");
    let packed = bytes[10];
    let has_gct = packed & 0x80 != 0;
    let mut pos = 13usize;
    if has_gct {
        pos += 3 * (1 << ((packed & 0x07) + 1));
    }
    let mut flags = Vec::new();
    let mut delays = Vec::new();
    loop {
        match bytes[pos] {
            0x3B => break,
            0x21 => {
                let label = bytes[pos + 1];
                pos += 2;
                if label == 0xF9 {
                    delays.push(u16::from_le_bytes([bytes[pos + 2], bytes[pos + 3]]));
                }
                loop {
                    let len = bytes[pos] as usize;
                    pos += 1;
                    if len == 0 {
                        break;
                    }
                    pos += len;
                }
            }
            0x2C => {
                let f = bytes[pos + 9];
                flags.push(f);
                pos += 10;
                if f & 0x80 != 0 {
                    pos += 3 * (1 << ((f & 0x07) + 1));
                }
                pos += 1; // LZW minimum code size
                loop {
                    let len = bytes[pos] as usize;
                    pos += 1;
                    if len == 0 {
                        break;
                    }
                    pos += len;
                }
            }
            other => panic!("unexpected GIF block 0x{other:02X} at {pos}"),
        }
    }
    (has_gct, flags, delays)
}

#[test]
fn gif_global_and_per_frame_palettes() {
    let colours = [[220, 40, 40, 255], [40, 200, 60, 255], [50, 70, 230, 255]];
    let frames = solid_frames(16, 12, &colours);
    let global = encode_gif(16, 12, &frames, 4).unwrap();
    let same = encode_gif_with(16, 12, &frames, 4, false).unwrap();
    assert_eq!(
        global, same,
        "encode_gif is byte-identical to encode_gif_with(.., false)"
    );
    let (has_gct, flags, delays) = parse_gif(&global);
    assert!(has_gct);
    assert_eq!(flags.len(), 3);
    assert!(
        flags.iter().all(|f| f & 0x80 == 0),
        "global table frames carry no local table"
    );
    assert_eq!(delays, vec![4, 4, 4]);

    let local = encode_gif_with(16, 12, &frames, 7, true).unwrap();
    assert_eq!(local[10], 0x70, "no global colour table");
    let (has_gct, flags, delays) = parse_gif(&local);
    assert!(!has_gct);
    assert_eq!(flags.len(), 3);
    assert!(
        flags.iter().all(|&f| f == 0x87),
        "every frame has a 256-entry local table"
    );
    assert_eq!(delays, vec![7, 7, 7]);
    assert_ne!(global.len(), local.len());
    assert!(local.ends_with(&[0x3B]));
}

#[test]
fn gif_rejects_bad_input() {
    assert!(encode_gif_with(0, 8, &[vec![]], 4, true).is_err());
    assert!(encode_gif_with(8, 8, &[vec![0; 10]], 4, true).is_err());
    assert!(encode_gif_with(8, 8, &[], 4, true).is_err());
}

fn chunks(bytes: &[u8]) -> Vec<([u8; 4], usize, usize)> {
    assert_eq!(&bytes[0..4], b"RIFF");
    assert_eq!(&bytes[8..12], b"WEBP");
    let end = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize + 8;
    assert_eq!(end, bytes.len(), "RIFF size covers the file");
    let mut pos = 12usize;
    let mut out = Vec::new();
    while pos + 8 <= bytes.len() {
        let fourcc = [bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]];
        let size = u32::from_le_bytes([
            bytes[pos + 4],
            bytes[pos + 5],
            bytes[pos + 6],
            bytes[pos + 7],
        ]) as usize;
        let data = pos + 8;
        assert!(data + size <= bytes.len(), "chunk fits");
        assert_eq!(size % 2, 0, "chunk {fourcc:?} payload is padded to even");
        out.push((fourcc, data, size));
        pos = data + size;
    }
    assert_eq!(pos, bytes.len());
    out
}

#[test]
fn webp_container_structure() {
    let frames = solid_frames(20, 10, &[[10, 20, 30, 255], [200, 100, 50, 255]]);
    let webp = encode_webp_anim(20, 10, &frames, 42, 0).unwrap();
    let cs = chunks(&webp);
    let names: Vec<[u8; 4]> = cs.iter().map(|c| c.0).collect();
    assert_eq!(names[0], *b"VP8X");
    assert_eq!(names[1], *b"ANIM");
    assert_eq!(names.len(), 4, "VP8X, ANIM and two ANMF chunks");
    let (_, vp8x, _) = cs[0];
    assert_eq!(webp[vp8x], 0x02, "animation flag, no alpha");
    assert_eq!(webp[vp8x + 4], 19, "canvas width - 1 (24-bit LE)");
    assert_eq!(webp[vp8x + 7], 9, "canvas height - 1");
    let (_, anim, _) = cs[1];
    assert_eq!(&webp[anim + 4..anim + 6], &[0, 0], "loop forever");
    for (i, (fourcc, data, size)) in cs[2..].iter().enumerate() {
        assert_eq!(fourcc, b"ANMF");
        assert_eq!(webp[data + 6], 19, "frame {i} width - 1");
        assert_eq!(webp[data + 9], 9, "frame {i} height - 1");
        assert_eq!(&webp[data + 12..data + 15], &[42, 0, 0], "duration 42 ms");
        assert_eq!(webp[data + 15], 0x02, "do not blend");
        assert_eq!(&webp[data + 16..data + 20], b"VP8L", "VP8L sub-chunk");
        let vp8l_size = u32::from_le_bytes([
            webp[data + 20],
            webp[data + 21],
            webp[data + 22],
            webp[data + 23],
        ]) as usize;
        assert_eq!(
            data + 16 + 8 + vp8l_size + (vp8l_size % 2),
            data + size,
            "ANMF holds only the VP8L chunk plus its even pad byte"
        );
        assert_eq!(webp[data + 24], 0x2F, "VP8L signature");
    }
    // Alpha flag is set when a frame has a translucent pixel.
    let mut translucent = frames.clone();
    translucent[0][3] = 128;
    let wa = encode_webp_anim(20, 10, &translucent, 42, 3).unwrap();
    let vp8x = chunks(&wa)[0].1;
    assert_eq!(wa[vp8x], 0x12, "animation + alpha flags");
    assert_eq!(
        &wa[chunks(&wa)[1].1 + 4..chunks(&wa)[1].1 + 6],
        &[3, 0],
        "loop count 3"
    );
    // Deterministic.
    assert_eq!(webp, encode_webp_anim(20, 10, &frames, 42, 0).unwrap());
}

#[test]
fn webp_rejects_bad_input() {
    assert!(encode_webp_anim(0, 8, &[vec![]], 42, 0).is_err());
    assert!(encode_webp_anim(8, 8, &[], 42, 0).is_err());
    assert!(encode_webp_anim(8, 8, &[vec![0; 8 * 8 * 4 - 1]], 42, 0).is_err());
    let frames = solid_frames(8, 8, &[[1, 2, 3, 255]]);
    assert!(encode_webp_anim(8, 8, &frames, 0x100_0000, 0).is_err());
}

/// Helper for a manual Pillow decode check: writes sample files to the temp directory.
#[test]
#[ignore]
fn dump_media_for_pillow() {
    let dir = std::env::temp_dir();
    let colours = [
        [220, 40, 40, 255],
        [40, 200, 60, 255],
        [50, 70, 230, 255],
        [250, 240, 10, 255],
    ];
    let frames = solid_frames(64, 48, &colours);
    std::fs::write(
        dir.join("gouge-v18-check.gif"),
        encode_gif_with(64, 48, &frames, 5, true).unwrap(),
    )
    .unwrap();
    // Gradient frames so the Huffman trees see many symbols.
    let mut grad: Vec<Vec<u8>> = Vec::new();
    for f in 0..3u32 {
        let mut frame = Vec::with_capacity(64 * 48 * 4);
        for y in 0..48u32 {
            for x in 0..64u32 {
                frame.extend_from_slice(&[
                    (x * 4 + f * 20) as u8,
                    (y * 5 + f * 10) as u8,
                    ((x + y) * 2) as u8,
                    if (x + y + f) % 17 == 0 { 200 } else { 255 },
                ]);
            }
        }
        grad.push(frame);
    }
    std::fs::write(
        dir.join("gouge-v18-grad.webp"),
        encode_webp_anim(64, 48, &grad, 83, 0).unwrap(),
    )
    .unwrap();
    std::fs::write(
        dir.join("gouge-v18-solid.webp"),
        encode_webp_anim(64, 48, &frames, 83, 2).unwrap(),
    )
    .unwrap();
    std::fs::write(
        dir.join("gouge-v18-grad.gif"),
        encode_gif_with(64, 48, &grad, 5, true).unwrap(),
    )
    .unwrap();
}
