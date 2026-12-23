//! v1.10.0 core tests: per-material bake name slugs, WebP presets and the lossy WebP path
//! next to the lossless default.

use gouge_core::bake::material_slug;
use gouge_core::{
    encode_webp_anim, encode_webp_anim_lossy, webp_preset, WebpPreset, WEBP_QUALITY_MAX,
    WEBP_QUALITY_MIN,
};

fn frame_rgb(w: usize, h: usize, seed: u32) -> Vec<u8> {
    let mut out = vec![0u8; w * h * 3];
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) * 3;
            let fx = x as f32 / w.max(1) as f32;
            let fy = y as f32 / h.max(1) as f32;
            let r = (127.0 + 100.0 * (fx * 6.0 + seed as f32).sin()).clamp(0.0, 255.0);
            let g = (127.0 + 90.0 * (fy * 5.0 + fx * 3.0).cos()).clamp(0.0, 255.0);
            let b = (127.0 + 80.0 * ((fx + fy) * 7.0 + seed as f32).sin()).clamp(0.0, 255.0);
            out[i] = r as u8;
            out[i + 1] = g as u8;
            out[i + 2] = b as u8;
        }
    }
    out
}

#[test]
fn material_slug_sanitises_file_names() {
    assert_eq!(material_slug("Steel Armor"), "steel_armor");
    assert_eq!(material_slug("Clay Paint"), "clay_paint");
    assert_eq!(material_slug("  Skin / Face  "), "skin_face");
    assert_eq!(material_slug("Crate 01 (Lid)"), "crate_01_lid");
    assert_eq!(material_slug("Trim-Plate"), "trim-plate");
    assert_eq!(material_slug("CLAY__PAINT"), "clay_paint");
    assert_eq!(material_slug("!!!"), "material");
    assert_eq!(material_slug(""), "material");
    assert_eq!(material_slug("   "), "material");
    assert_eq!(material_slug("Ünïcode"), "n_code");
    assert_eq!(material_slug("a/b\\c"), "a_b_c");
}

#[test]
fn webp_presets_cover_the_quality_range() {
    assert_eq!(WEBP_QUALITY_MIN, 50);
    assert_eq!(WEBP_QUALITY_MAX, 95);
    assert_eq!(WebpPreset::Small.quality(), 50);
    assert_eq!(WebpPreset::Web.quality(), 75);
    assert_eq!(WebpPreset::Quality.quality(), 90);
    assert_eq!(WebpPreset::Small.name(), "small");
    assert_eq!(WebpPreset::Web.name(), "web");
    assert_eq!(WebpPreset::Quality.name(), "quality");
    for (name, preset) in [
        ("small", WebpPreset::Small),
        ("web", WebpPreset::Web),
        ("quality", WebpPreset::Quality),
        (" WEB ", WebpPreset::Web),
        ("Quality", WebpPreset::Quality),
    ] {
        assert_eq!(webp_preset(name), Some(preset), "{name}");
    }
    assert_eq!(webp_preset("ultra"), None);
    for p in [WebpPreset::Small, WebpPreset::Web, WebpPreset::Quality] {
        let q = p.quality();
        assert!((WEBP_QUALITY_MIN..=WEBP_QUALITY_MAX).contains(&q));
    }
}

#[test]
fn lossy_webp_keeps_lossless_available_and_uses_vp8() {
    let (w, h) = (64usize, 48usize);
    let frames: Vec<Vec<u8>> = (0..3u32).map(|s| frame_rgb(w, h, s + 3)).collect();
    // Lossless stays the default path and makes a VP8L file (its input is RGBA).
    let rgba_frames: Vec<Vec<u8>> = frames
        .iter()
        .map(|f| {
            let mut out = Vec::with_capacity(f.len() / 3 * 4);
            for px in f.as_chunks::<3>().0 {
                out.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
            out
        })
        .collect();
    let lossless = encode_webp_anim(w as u32, h as u32, &rgba_frames, 83, 0).unwrap();
    assert_eq!(&lossless[..4], b"RIFF");
    assert_eq!(&lossless[8..12], b"WEBP");
    assert!(
        lossless.windows(4).any(|c| c == b"VP8L"),
        "lossless WebP carries a VP8L chunk"
    );
    // Lossy uses VP8 and is smaller at every export preset.
    for preset in [WebpPreset::Small, WebpPreset::Web, WebpPreset::Quality] {
        let lossy =
            encode_webp_anim_lossy(w as u32, h as u32, &frames, 83, preset.quality()).unwrap();
        assert_eq!(&lossy[..4], b"RIFF");
        assert_eq!(&lossy[8..12], b"WEBP");
        assert_eq!(&lossy[12..16], b"VP8X", "animated RIFF starts with VP8X");
        assert!(
            lossy.windows(4).any(|c| c == b"VP8 "),
            "{} uses a VP8 chunk",
            preset.name()
        );
        assert_eq!(
            lossy.windows(4).filter(|c| *c == b"ANMF").count(),
            3,
            "{}: one ANMF per frame",
            preset.name()
        );
        assert!(
            lossy.len() < lossless.len(),
            "{}: lossy {} bytes vs lossless {} bytes",
            preset.name(),
            lossy.len(),
            lossless.len()
        );
    }
    // Quality is clamped inside the encoder, and bad frames are rejected.
    assert!(encode_webp_anim_lossy(w as u32, h as u32, &frames, 83, 255).is_ok());
    assert!(encode_webp_anim_lossy(w as u32, h as u32, &[], 83, 75).is_err());
    assert!(encode_webp_anim_lossy(0, h as u32, &frames, 83, 75).is_err());
}
