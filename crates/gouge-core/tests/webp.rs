//! v1.9.0 WebP encoder tests: LZ77, colour cache and subtract-green transform in the VP8L
//! bitstream. Pixel exactness is checked against Pillow by `dump_webp_cases_for_pillow` (see
//! `/tmp/gouge-v19-webp/`); the tests here check the container, the VP8L header fields, the
//! validation errors and that repeated and flat pixels compress far below the raw size.

use gouge_core::webp::encode_webp_anim;

fn frame(w: usize, h: usize, seed: u32, alpha: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(w * h * 4);
    let mut state = seed.wrapping_mul(2654435761).wrapping_add(1);
    for y in 0..h {
        for x in 0..w {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            let v = (state >> 24) as u8;
            // Large flat regions with some variation so both LZ77 copies and literals occur.
            let r = if (x / 7 + y / 5) % 3 == 0 { 40 } else { v };
            let g = if y < h / 2 { 90 } else { v.wrapping_add(40) };
            let b = ((x * 3 + y * 5) % 256) as u8;
            let a = if alpha { (x * 9 + y * 3) as u8 } else { 255 };
            out.extend_from_slice(&[r, g, b, a]);
        }
    }
    out
}

fn base64_chars(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::new();
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        s.push(TABLE[((n >> 18) & 63) as usize] as char);
        s.push(TABLE[((n >> 12) & 63) as usize] as char);
        s.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        s.push(if chunk.len() > 2 {
            TABLE[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    s
}

fn parse_chunks(bytes: &[u8]) -> Vec<([u8; 4], &[u8])> {
    let mut out = Vec::new();
    assert_eq!(&bytes[..4], b"RIFF");
    assert_eq!(&bytes[8..12], b"WEBP");
    let total = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize + 8;
    assert_eq!(total, bytes.len(), "RIFF size covers the file");
    let mut pos = 12usize;
    while pos + 8 <= bytes.len() {
        let fourcc: [u8; 4] = bytes[pos..pos + 4].try_into().unwrap();
        let len = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap()) as usize;
        let data = &bytes[pos + 8..pos + 8 + len];
        out.push((fourcc, data));
        pos += 8 + len + (len % 2);
    }
    assert_eq!(pos, bytes.len(), "chunks end exactly at the RIFF end");
    out
}

#[test]
fn validation_matches_v18_contract() {
    let f = vec![0u8; 4];
    assert!(encode_webp_anim(0, 1, std::slice::from_ref(&f), 40, 0).is_err());
    assert!(encode_webp_anim(1, 0, std::slice::from_ref(&f), 40, 0).is_err());
    assert!(encode_webp_anim(16384, 1, std::slice::from_ref(&f), 40, 0).is_err());
    assert!(encode_webp_anim(1, 1, &[], 40, 0).is_err());
    assert!(encode_webp_anim(1, 1, &[vec![0u8; 3]], 40, 0).is_err());
    assert!(encode_webp_anim(1, 1, std::slice::from_ref(&f), 0x100_0000, 0).is_err());
    let many = vec![f; 721];
    assert!(encode_webp_anim(1, 1, &many, 40, 0).is_err());
}

#[test]
fn container_has_expected_chunks_and_vp8l_header() {
    let w = 32u32;
    let h = 16u32;
    let frames = vec![
        frame(w as usize, h as usize, 1, false),
        frame(w as usize, h as usize, 2, false),
    ];
    let bytes = encode_webp_anim(w, h, &frames, 83, 0).unwrap();
    let chunks = parse_chunks(&bytes);
    let kinds: Vec<[u8; 4]> = chunks.iter().map(|(k, _)| *k).collect();
    assert_eq!(kinds[0], *b"VP8X");
    assert_eq!(kinds[1], *b"ANIM");
    assert_eq!(&kinds[2..], &[*b"ANMF", *b"ANMF"]);
    let (_, vp8x) = &chunks[0];
    assert_eq!(vp8x[0] & 0x02, 0x02, "animation flag set");
    assert_eq!(vp8x[0] & 0x10, 0, "opaque frames clear the alpha flag");
    let (_, anim) = &chunks[1];
    assert_eq!(u16::from_le_bytes([anim[4], anim[5]]), 0);
    for (_, anmf) in &chunks[2..] {
        let dur = u32::from_le_bytes([anmf[12], anmf[13], anmf[14], 0]);
        assert_eq!(dur, 83);
        assert_eq!(&anmf[16..20], b"VP8L");
        let vlen = u32::from_le_bytes(anmf[20..24].try_into().unwrap()) as usize;
        let vp8l = &anmf[24..24 + vlen];
        assert_eq!(vp8l[0], 0x2F, "VP8L signature");
        // Bits after the byte signature: width-1 (14), height-1 (14), alpha (1), version (3).
        let mut bitpos = 8usize;
        let mut read = |n: u32| -> u32 {
            let mut v = 0u32;
            for k in 0..n {
                let byte = vp8l[bitpos / 8];
                let bit = (byte >> (bitpos % 8)) & 1;
                v |= (bit as u32) << k;
                bitpos += 1;
            }
            v
        };
        assert_eq!(read(14) + 1, w);
        assert_eq!(read(14) + 1, h);
        assert_eq!(read(1), 0, "alpha_is_used is clear for opaque frames");
        assert_eq!(read(3), 0, "version 0");
        // Subtract-green transform (type 2) first.
        assert_eq!(read(1), 1, "a transform is present");
        assert_eq!(read(2), 2, "subtract green");
        // An optional predictor transform (type 0) may follow for smooth frames; skip its
        // uniform single-block image so the header check works for both cases.
        let mut next = read(1);
        while next == 1 {
            assert_eq!(read(2), 0, "predictor transform");
            let bits = read(3) + 2;
            let bw = (w.div_ceil(1 << bits)).max(1);
            let bh = (h.div_ceil(1 << bits)).max(1);
            let _ = (bw, bh);
            // Uniform predictor image: no colour cache, five single-symbol prefix codes.
            assert_eq!(read(1), 0, "no predictor colour cache");
            for _ in 0..5 {
                assert_eq!(read(1), 1, "simple prefix code");
                let count = read(1) + 1;
                let eight = read(1);
                let _sym = read(if eight == 0 { 1 } else { 8 });
                if count == 2 {
                    let _second = read(8);
                }
            }
            next = read(1);
        }
        assert_eq!(next, 0, "end of transforms");
        // Colour cache used with the fixed 8-bit cache size, then one prefix code group.
        assert_eq!(read(1), 1);
        assert_eq!(read(4), 8);
        assert_eq!(read(1), 0);
    }
}

#[test]
fn alpha_frames_set_the_alpha_flag() {
    let f = vec![10u8, 20, 30, 128];
    let bytes = encode_webp_anim(1, 1, &[f], 40, 0).unwrap();
    let chunks = parse_chunks(&bytes);
    assert_eq!(chunks[0].1[0] & 0x10, 0x10);
    let anmf = chunks[2].1;
    let vlen = u32::from_le_bytes(anmf[20..24].try_into().unwrap()) as usize;
    let vp8l = &anmf[24..24 + vlen];
    let alpha_bit = (vp8l[36 / 8] >> (36 % 8)) & 1;
    assert_eq!(alpha_bit, 1);
}

#[test]
fn deterministic_and_smaller_than_raw_on_flat_and_repeating_frames() {
    let w = 64usize;
    let h = 64usize;
    // A flat colour with one stripe: LZ77 copies and cache hits must make it tiny.
    let mut flat = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            if y == 10 {
                flat.extend_from_slice(&[200, 10, 30, 255]);
            } else {
                flat.extend_from_slice(&[10, 20, 30, 255]);
            }
            let _ = x;
        }
    }
    let raw = w * h * 4;
    let a = encode_webp_anim(w as u32, h as u32, &[flat.clone()], 40, 0).unwrap();
    let b = encode_webp_anim(w as u32, h as u32, &[flat.clone()], 40, 0).unwrap();
    assert_eq!(a, b, "same input gives the same bytes");
    assert!(
        a.len() < raw / 10,
        "flat frame {} bytes against {raw} raw",
        a.len()
    );

    // Random noise cannot compress much but must still stay below raw RGBA size plus a
    // header-sized margin: each pixel is at least one entropy symbol.
    let mut state = 7u32;
    let mut noise = Vec::with_capacity(raw);
    for _ in 0..w * h {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        let v = (state >> 24) as u8;
        noise.extend_from_slice(&[v, v.wrapping_mul(3), v.wrapping_add(77), 255]);
    }
    let n = encode_webp_anim(w as u32, h as u32, &[noise], 40, 0).unwrap();
    assert!(
        n.len() < raw + 1024,
        "noise frame {} bytes against {raw} raw",
        n.len()
    );
    let _ = base64_chars;
}

#[test]
fn dump_webp_cases_for_pillow() {
    let dir = std::path::Path::new("/tmp/gouge-v19-webp");
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let cases: Vec<(String, u32, u32, Vec<Vec<u8>>)> = vec![
        ("single_opaque".into(), 1, 1, vec![vec![1, 2, 3, 255]]),
        (
            "alpha_1x3".into(),
            1,
            3,
            vec![vec![10, 20, 30, 0, 40, 50, 60, 128, 200, 210, 220, 255]],
        ),
        (
            "odd_3x5_two_frames".into(),
            3,
            5,
            vec![frame(3, 5, 1, true), frame(3, 5, 2, true)],
        ),
        (
            "gradient_48x32_three_frames".into(),
            48,
            32,
            vec![
                frame(48, 32, 3, false),
                frame(48, 32, 4, false),
                frame(48, 32, 5, true),
            ],
        ),
        (
            "flat_64x64".into(),
            64,
            64,
            vec![[7u8, 8, 9, 255].repeat(64 * 64)],
        ),
    ];
    for (name, w, h, frames) in &cases {
        let bytes = encode_webp_anim(*w, *h, frames, 40, 0).unwrap();
        std::fs::write(dir.join(format!("{name}.webp")), &bytes).unwrap();
        // Raw frames as one base64-per-frame text file for the Python checker.
        let mut dump = String::new();
        for f in frames {
            dump.push_str(&base64_chars(f));
            dump.push('\n');
        }
        std::fs::write(dir.join(format!("{name}.rgba.b64")), dump).unwrap();
    }
    let _ = base64_chars(b"");
    let _ = base64_chars(&[1, 2, 3, 4]);
    let _ = base64_chars(&[1, 2, 3, 4, 5, 6, 7]);
}
