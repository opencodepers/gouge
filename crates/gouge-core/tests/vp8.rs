//! v1.10.0 lossy WebP tests: VP8 keyframe encoder validity, pixel error against libwebp
//! (Pillow), the animated lossy container, quality presets and size against lossless.

use gouge_core::vp8::{encode_vp8_keyframe, quality_to_qindex};
use gouge_core::{
    encode_webp_anim, encode_webp_anim_lossy, webp_preset, WebpPreset, WEBP_QUALITY_MAX,
    WEBP_QUALITY_MIN,
};
use std::path::{Path, PathBuf};
use std::process::Command;

fn frame_rgb(w: usize, h: usize, seed: u32) -> Vec<u8> {
    let mut out = vec![0u8; w * h * 3];
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) * 3;
            let fx = x as f32 / w.max(1) as f32;
            let fy = y as f32 / h.max(1) as f32;
            let cx = fx - 0.5;
            let cy = fy - 0.5;
            let r = (127.0 + 100.0 * (fx * 6.0 + seed as f32).sin() + 28.0 * (cy * 9.0).cos())
                .clamp(0.0, 255.0);
            let g = (127.0 + 90.0 * (fy * 5.0 + cx * 6.0).cos() + 30.0 * (fx * 11.0).sin())
                .clamp(0.0, 255.0);
            let b = (127.0
                + 80.0 * ((fx + fy) * 7.0 + 0.5 * seed as f32).sin()
                + 35.0 * (cx * cy * 28.0).cos())
            .clamp(0.0, 255.0);
            out[i] = r as u8;
            out[i + 1] = g as u8;
            out[i + 2] = b as u8;
        }
    }
    out
}

fn temp_path(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("gouge-vp8-{}-{name}", std::process::id()))
}

/// True when `python3` with Pillow (WebP support) is available to decode and compare.
fn pillow_available() -> bool {
    Command::new("python3")
        .args(["-c", "from PIL import Image; Image.new('RGB',(1,1))"])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// Decode a WebP file with Pillow: returns one RGB frame per image/frame, or an error string.
fn pil_frames(path: &Path) -> Result<Vec<(usize, usize, Vec<u8>)>, String> {
    let raw = path.with_extension("raw");
    let script = r#"
import sys
from PIL import Image
p, out = sys.argv[1], sys.argv[2]
im = Image.open(p)
frames = []
try:
    n = im.n_frames
except AttributeError:
    n = 1
with open(out, 'wb') as f:
    for i in range(n):
        if n > 1:
            im.seek(i)
        fr = im.convert('RGB')
        data = fr.tobytes()
        f.write(len(data).to_bytes(4, 'little'))
        f.write(fr.width.to_bytes(4, 'little'))
        f.write(fr.height.to_bytes(4, 'little'))
        f.write(data)
"#;
    let st = Command::new("python3")
        .args(["-c", script, path.to_str().unwrap(), raw.to_str().unwrap()])
        .output()
        .map_err(|e| format!("python3 failed: {e}"))?;
    if !st.status.success() {
        return Err(format!(
            "Pillow could not decode {}: {}",
            path.display(),
            String::from_utf8_lossy(&st.stderr)
        ));
    }
    let bytes = std::fs::read(&raw).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(&raw);
    let mut frames = Vec::new();
    let mut off = 0usize;
    while off + 12 <= bytes.len() {
        let n = u32::from_le_bytes(bytes[off..off + 4].try_into().unwrap()) as usize;
        let w = u32::from_le_bytes(bytes[off + 4..off + 8].try_into().unwrap()) as usize;
        let h = u32::from_le_bytes(bytes[off + 8..off + 12].try_into().unwrap()) as usize;
        off += 12;
        if off + n > bytes.len() {
            return Err("truncated Pillow output".to_owned());
        }
        frames.push((w, h, bytes[off..off + n].to_vec()));
        off += n;
    }
    Ok(frames)
}

fn mae(a: &[u8], b: &[u8]) -> f64 {
    let n = a.len().min(b.len()).max(1);
    let sum: u64 = a
        .iter()
        .zip(b.iter())
        .map(|(&x, &y)| (x as i32 - y as i32).unsigned_abs() as u64)
        .sum();
    sum as f64 / n as f64
}

fn max_abs(a: &[u8], b: &[u8]) -> i32 {
    a.iter()
        .zip(b.iter())
        .map(|(&x, &y)| (x as i32 - y as i32).abs())
        .max()
        .unwrap_or(0)
}

/// Structural sanity of a RIFF WebP file: returns the top-level chunk FourCCs.
fn riff_chunks(bytes: &[u8]) -> Vec<[u8; 4]> {
    let mut out = Vec::new();
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WEBP" {
        return out;
    }
    let mut off = 12;
    while off + 8 <= bytes.len() {
        let fourcc: [u8; 4] = bytes[off..off + 4].try_into().unwrap();
        let size = u32::from_le_bytes(bytes[off + 4..off + 8].try_into().unwrap()) as usize;
        out.push(fourcc);
        off += 8 + size + (size & 1);
    }
    out
}

#[test]
fn presets_and_quality_mapping() {
    assert_eq!(WebpPreset::Small.quality(), 50);
    assert_eq!(WebpPreset::Web.quality(), 75);
    assert_eq!(WebpPreset::Quality.quality(), 90);
    assert_eq!(WebpPreset::Small.name(), "small");
    assert_eq!(WebpPreset::Web.name(), "web");
    assert_eq!(WebpPreset::Quality.name(), "quality");
    assert_eq!(webp_preset("small"), Some(WebpPreset::Small));
    assert_eq!(webp_preset(" WEB "), Some(WebpPreset::Web));
    assert_eq!(webp_preset("Quality"), Some(WebpPreset::Quality));
    assert_eq!(webp_preset("ultra"), None);
    assert_eq!(WEBP_QUALITY_MIN, 50);
    assert_eq!(WEBP_QUALITY_MAX, 95);
    // Higher quality means a lower quantiser index.
    assert!(quality_to_qindex(50) > quality_to_qindex(75));
    assert!(quality_to_qindex(75) > quality_to_qindex(90));
    assert_eq!(quality_to_qindex(0), 110);
    assert_eq!(quality_to_qindex(100), 4);
}

#[test]
fn keyframe_header_and_error_checks() {
    let rgb = frame_rgb(64, 48, 1);
    let vp8 = encode_vp8_keyframe(64, 48, &rgb, 75).unwrap();
    assert!(vp8.len() > 32);
    // Frame tag: key frame (bit 0 = 0), version 0, show_frame = 1.
    assert_eq!(vp8[0] & 1, 0);
    assert_eq!((vp8[0] >> 1) & 7, 0);
    assert_eq!((vp8[0] >> 4) & 1, 1);
    // Keyframe start code and picture size.
    assert_eq!(&vp8[3..6], &[0x9d, 0x01, 0x2a]);
    assert_eq!(u16::from_le_bytes([vp8[6], vp8[7]]) & 0x3fff, 64);
    assert_eq!(u16::from_le_bytes([vp8[8], vp8[9]]) & 0x3fff, 48);
    // Error paths.
    assert!(encode_vp8_keyframe(0, 16, &[], 75).is_err());
    assert!(encode_vp8_keyframe(16, 16, &[0; 6], 75).is_err());
    // Dimensions that are not a multiple of 16 pad without error.
    assert!(encode_vp8_keyframe(23, 17, &vec![128u8; 23 * 17 * 3], 75).is_ok());
}

#[test]
fn keyframe_decodes_with_libwebp_and_matches_pixels() {
    if !pillow_available() {
        eprintln!("skipping Pillow decode check: python3 with Pillow is not available");
        return;
    }
    for (w, h, seed) in [(64usize, 48usize, 1u32), (128, 96, 2)] {
        let rgb = frame_rgb(w, h, seed);
        for &q in &[50u8, 75, 90, 95] {
            let vp8 = encode_vp8_keyframe(w as u32, h as u32, &rgb, q).unwrap();
            let path = temp_path(&format!("single-{w}x{h}-q{q}.webp"));
            // Wrap the keyframe in a simple lossless-style one-frame RIFF WebP container.
            let mut file = Vec::new();
            file.extend_from_slice(b"RIFF");
            let mut body = Vec::new();
            body.extend_from_slice(b"WEBP");
            body.extend_from_slice(b"VP8 ");
            body.extend_from_slice(&(vp8.len() as u32).to_le_bytes());
            body.extend_from_slice(&vp8);
            if vp8.len() % 2 == 1 {
                body.push(0);
            }
            let riff = (body.len()) as u32;
            file.extend_from_slice(&riff.to_le_bytes());
            file.extend_from_slice(&body);
            std::fs::write(&path, &file).unwrap();
            let frames = pil_frames(&path).unwrap_or_else(|e| panic!("{e}"));
            let _ = std::fs::remove_file(&path);
            assert_eq!(frames.len(), 1);
            let (dw, dh, decoded) = &frames[0];
            assert_eq!((*dw, *dh), (w, h));
            let err = mae(&rgb, decoded);
            let limit = match q {
                50 => 10.0,
                75 => 6.0,
                90 => 4.0,
                _ => 3.5,
            };
            eprintln!(
                "{w}x{h} q{q}: {} bytes, MAE {err:.2}, max {}",
                vp8.len(),
                max_abs(&rgb, decoded)
            );
            assert!(err < limit, "{w}x{h} q{q}: MAE {err:.2} exceeds {limit}");
        }
    }
}

#[test]
fn animated_lossy_container_decodes_and_shrinks_with_quality() {
    let (w, h) = (96usize, 64usize);
    let frames: Vec<Vec<u8>> = (0..4u32).map(|s| frame_rgb(w, h, s + 10)).collect();
    let small = encode_webp_anim_lossy(w as u32, h as u32, &frames, 83, 50).unwrap();
    let web = encode_webp_anim_lossy(w as u32, h as u32, &frames, 83, 75).unwrap();
    let quality = encode_webp_anim_lossy(w as u32, h as u32, &frames, 83, 90).unwrap();
    let chunks = riff_chunks(&web);
    assert_eq!(chunks[0], *b"VP8X");
    assert_eq!(chunks[1], *b"ANIM");
    assert_eq!(chunks.iter().filter(|c| **c == *b"ANMF").count(), 4);
    // VP8X animation flag is set and alpha is not.
    assert_eq!(web[20] & 0x02, 0x02);
    assert_eq!(web[20] & 0x10, 0);
    assert!(
        small.len() < web.len(),
        "q50 {} vs q75 {}",
        small.len(),
        web.len()
    );
    assert!(
        web.len() < quality.len(),
        "q75 {} vs q90 {}",
        web.len(),
        quality.len()
    );
    // Error paths.
    assert!(encode_webp_anim_lossy(0, 4, &frames, 83, 75).is_err());
    assert!(encode_webp_anim_lossy(w as u32, h as u32, &[], 83, 75).is_err());
    assert!(encode_webp_anim_lossy(w as u32, h as u32, &[vec![0; 10]], 83, 75).is_err());

    if !pillow_available() {
        eprintln!("skipping Pillow animation decode check: Pillow is not available");
        return;
    }
    let path = temp_path("anim-lossy.webp");
    std::fs::write(&path, &web).unwrap();
    let decoded = pil_frames(&path).unwrap_or_else(|e| panic!("{e}"));
    let _ = std::fs::remove_file(&path);
    assert_eq!(decoded.len(), 4, "four frames decode");
    for (i, (dw, dh, data)) in decoded.iter().enumerate() {
        assert_eq!((*dw, *dh), (w, h));
        let err = mae(&frames[i], data);
        eprintln!("anim frame {i}: MAE {err:.2}");
        assert!(err < 8.0, "frame {i} MAE {err:.2}");
    }
}

#[test]
fn lossy_webp_is_far_smaller_than_lossless_webp() {
    let (w, h) = (128usize, 96usize);
    let rgba: Vec<Vec<u8>> = (0..4u32)
        .map(|s| {
            frame_rgb(w, h, s + 30)
                .as_chunks::<3>()
                .0
                .iter()
                .flat_map(|p| [p[0], p[1], p[2], 255])
                .collect()
        })
        .collect();
    let rgb: Vec<Vec<u8>> = (0..4u32).map(|s| frame_rgb(w, h, s + 30)).collect();
    let lossless = encode_webp_anim(w as u32, h as u32, &rgba, 83, 0).unwrap();
    let lossy = encode_webp_anim_lossy(w as u32, h as u32, &rgb, 83, 75).unwrap();
    eprintln!(
        "lossless {} bytes, lossy q75 {} bytes ({:.1}x smaller)",
        lossless.len(),
        lossy.len(),
        lossless.len() as f64 / lossy.len() as f64
    );
    assert!(
        lossy.len() * 3 < lossless.len(),
        "lossy {} should be far below lossless {}",
        lossy.len(),
        lossless.len()
    );
}
