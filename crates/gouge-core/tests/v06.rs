//! v0.6.0 blockout tests: prompt grammar determinism/difference, image inflation, mirror,
//! smoothing, document round trip and error cases.

use glam::Vec3;
use gouge_core::{
    build_shape, decode_blockout_image, image_blockout, load_blockout_image, load_doc,
    preset_names, prompt_blockout, provider, save_doc, BlockoutImage, SculptDoc, Volume,
    PROMPT_PRESETS,
};
use std::path::{Path, PathBuf};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/blockout")
}

fn lattice_checksum(vol: &Volume, lo: Vec3, hi: Vec3) -> u64 {
    let n = 14;
    let mut h = 0xcbf29ce484222325u64;
    for ix in 0..n {
        for iy in 0..n {
            for iz in 0..n {
                let t = Vec3::new(
                    ix as f32 / (n - 1) as f32,
                    iy as f32 / (n - 1) as f32,
                    iz as f32 / (n - 1) as f32,
                );
                let p = lo + (hi - lo) * t;
                let f = vol.sample_world(p);
                h ^= (f * 1000.0).round() as i64 as u64;
                h = h.wrapping_mul(0x100000001b3);
            }
        }
    }
    h
}

/// Coarse X-Y silhouette mask: true when the volume is solid at any sampled Z.
fn silhouette(vol: &Volume) -> Vec<bool> {
    let n = 24;
    let mut out = Vec::with_capacity(n * n);
    for iy in 0..n {
        for ix in 0..n {
            let x = -0.72 + 1.44 * ix as f32 / (n - 1) as f32;
            let y = -0.72 + 1.44 * iy as f32 / (n - 1) as f32;
            let mut solid = false;
            for iz in 0..40 {
                let z = -0.8 + 1.6 * iz as f32 / 39.0;
                if vol.sample_world(Vec3::new(x, y, z)) < 0.0 {
                    solid = true;
                    break;
                }
            }
            out.push(solid);
        }
    }
    out
}

fn iou(a: &[bool], b: &[bool]) -> f32 {
    let mut inter = 0.0f32;
    let mut uni = 0.0f32;
    for i in 0..a.len() {
        if a[i] && b[i] {
            inter += 1.0;
        }
        if a[i] || b[i] {
            uni += 1.0;
        }
    }
    if uni == 0.0 {
        0.0
    } else {
        inter / uni
    }
}

fn solid_fraction(vol: &Volume, lo: Vec3, hi: Vec3) -> f32 {
    let n = 20;
    let mut inside = 0;
    for ix in 0..n {
        for iy in 0..n {
            for iz in 0..n {
                let t = Vec3::new(
                    ix as f32 / (n - 1) as f32,
                    iy as f32 / (n - 1) as f32,
                    iz as f32 / (n - 1) as f32,
                );
                let p = lo + (hi - lo) * t;
                if vol.sample_world(p) < 0.0 {
                    inside += 1;
                }
            }
        }
    }
    inside as f32 / (n * n * n) as f32
}

#[test]
fn v06_prompt_deterministic_for_seed_and_varies_with_seed() {
    let (a, ia) = prompt_blockout("mushroom house", 7, 48.0, 1).unwrap();
    let (b, ib) = prompt_blockout("  Mushroom   House ", 7, 48.0, 1).unwrap();
    assert_eq!(ia.preset, "mushroom-house");
    assert_eq!(ib.preset, "mushroom-house");
    assert_eq!(ia.active_blocks, ib.active_blocks);
    assert_eq!(ia.bounds_min, ib.bounds_min);
    assert_eq!(ia.bounds_max, ib.bounds_max);
    let lo = Vec3::from(ia.bounds_min.unwrap());
    let hi = Vec3::from(ia.bounds_max.unwrap());
    assert_eq!(lattice_checksum(&a, lo, hi), lattice_checksum(&b, lo, hi));
    assert!(ia.active_blocks > 20, "blockout has too few blocks: {ia:?}");

    let (c, ic) = prompt_blockout("mushroom house", 8, 48.0, 1).unwrap();
    assert_eq!(ic.preset, "mushroom-house");
    let lo2 = Vec3::from(ic.bounds_min.unwrap());
    let hi2 = Vec3::from(ic.bounds_max.unwrap());
    let changed = ic.bounds_max != ia.bounds_max
        || lattice_checksum(&c, lo2, hi2) != lattice_checksum(&a, lo, hi);
    assert!(changed, "seed 8 gave the same volume as seed 7");
}

#[test]
fn v06_different_prompts_give_clearly_different_volumes() {
    let prompts = [
        ("mushroom house", "mushroom-house"),
        ("dragon skull", "dragon-skull"),
        ("round vase with handles", "round-vase"),
        ("robot torso", "robot-torso"),
    ];
    let mut built = Vec::new();
    for (p, preset) in prompts {
        let (vol, info) = prompt_blockout(p, 3, 48.0, 0).unwrap();
        assert_eq!(info.preset, preset, "{p}");
        let lo = Vec3::from(info.bounds_min.unwrap());
        let hi = Vec3::from(info.bounds_max.unwrap());
        let sil = silhouette(&vol);
        let frac = solid_fraction(&vol, lo, hi);
        println!(
            "{p}: bounds_size={:?} min={:?} max={:?} blocks={} solid_frac={:.3} sil_px={}",
            info.bounds_size,
            info.bounds_min.unwrap(),
            info.bounds_max.unwrap(),
            info.active_blocks,
            frac,
            sil.iter().filter(|&&b| b).count()
        );
        built.push((p, vol, info, sil, frac));
    }
    for i in 0..built.len() {
        for j in i + 1..built.len() {
            let (pa, va, ia, sa, fa) = &built[i];
            let (pb, vb, ib, sb, fb) = &built[j];
            // Bounding boxes differ clearly on at least one size or centre axis.
            let size_diff = (0..3)
                .map(|k| (ia.bounds_size[k] - ib.bounds_size[k]).abs())
                .fold(0.0f32, f32::max);
            let centre_a =
                (Vec3::from(ia.bounds_min.unwrap()) + Vec3::from(ia.bounds_max.unwrap())) * 0.5;
            let centre_b =
                (Vec3::from(ib.bounds_min.unwrap()) + Vec3::from(ib.bounds_max.unwrap())) * 0.5;
            let centre_diff = (centre_a - centre_b).length();
            assert!(
                size_diff > 0.12 || centre_diff > 0.08,
                "{pa} vs {pb}: bounds too similar size_diff={size_diff:.3} centre_diff={centre_diff:.3}"
            );
            let overlap = iou(sa, sb);
            assert!(
                overlap < 0.62,
                "{pa} vs {pb}: silhouette overlap too high IoU={overlap:.3}"
            );
            let vol_diff = (fa - fb).abs();
            assert!(
                vol_diff > 0.015 || ia.active_blocks.abs_diff(ib.active_blocks) > 20,
                "{pa} vs {pb}: volume too similar frac {fa:.3} vs {fb:.3}, blocks {} vs {}",
                ia.active_blocks,
                ib.active_blocks
            );
            // Vertex sets actually differ.
            let la = Vec3::from(ia.bounds_min.unwrap());
            let ha = Vec3::from(ia.bounds_max.unwrap());
            let lb = Vec3::from(ib.bounds_min.unwrap());
            let hb = Vec3::from(ib.bounds_max.unwrap());
            assert_ne!(
                lattice_checksum(va, la, ha),
                lattice_checksum(vb, lb, hb),
                "{pa} and {pb} produced identical fields"
            );
        }
    }
}

#[test]
fn v06_every_preset_builds_and_unknown_prompts_differ() {
    assert_eq!(PROMPT_PRESETS.len(), preset_names().len());
    let mut checks = Vec::new();
    for (name, prompt) in PROMPT_PRESETS {
        let (vol, info) = prompt_blockout(prompt, 1, 40.0, 0).unwrap();
        assert_eq!(info.preset, name, "{prompt}");
        assert!(info.active_blocks > 8, "{name} has no surface blocks");
        let lo = Vec3::from(info.bounds_min.unwrap());
        let hi = Vec3::from(info.bounds_max.unwrap());
        checks.push(lattice_checksum(&vol, lo, hi));
    }
    checks.sort_unstable();
    checks.dedup();
    assert_eq!(checks.len(), PROMPT_PRESETS.len(), "preset volumes collide");

    // Unknown prompts fall back to the deterministic grammar and differ from each other.
    let calls = [
        "quantum toaster",
        "ancient library",
        "floating garden",
        "cloud fortress",
    ];
    let mut sils = Vec::new();
    for c in calls {
        let (vol, info) = prompt_blockout(c, 5, 40.0, 0).unwrap();
        assert_eq!(info.preset, "grammar");
        assert!(info.active_blocks > 8);
        sils.push(silhouette(&vol));
    }
    for i in 0..sils.len() {
        for j in i + 1..sils.len() {
            let ov = iou(&sils[i], &sils[j]);
            println!("fallback {} vs {}: IoU={ov:.3}", calls[i], calls[j]);
            assert!(
                ov < 0.85,
                "fallback prompts {} and {} are too similar: IoU={ov:.3}",
                calls[i],
                calls[j]
            );
        }
    }
}

#[test]
fn v06_image_fixtures_decode_and_inflate() {
    let dir = fixtures();
    for (file, w, h, min_cov) in [
        ("mushroom.png", 64usize, 64usize, 0.12f32),
        ("arrow.png", 48, 48, 0.07),
        ("tower.pgm", 48, 64, 0.15),
        ("diamond.bmp", 40, 40, 0.2),
    ] {
        let img = load_blockout_image(&dir.join(file)).unwrap_or_else(|e| panic!("{file}: {e}"));
        assert_eq!((img.width, img.height), (w, h), "{file}");
        let covered = img.mask.iter().filter(|&&m| m > 0.5).count() as f32 / (w * h) as f32;
        assert!(
            covered > min_cov && covered < 0.85,
            "{file}: foreground coverage {covered:.3} out of range"
        );
        assert!(img.depth.iter().all(|&d| (0.0..=1.0).contains(&d)));
        let (_vol, info) = image_blockout(&img, 48.0, 0.4, 1, false).unwrap();
        assert!(info.active_blocks > 10, "{file}: too few blocks");
        assert_eq!(info.image_width, Some(w));
        assert_eq!(info.image_height, Some(h));
        let sz = info.bounds_size;
        let widest = sz[0].max(sz[1]);
        assert!(
            (0.35..=1.05).contains(&widest),
            "{file}: width {widest:.3} should fit inside the 1 world unit image extent"
        );
        assert!(sz[2] <= 0.42, "{file}: thickness {:.3} is too large", sz[2]);
        assert!(
            sz[2] > 0.05,
            "{file}: thickness {:.3} is too thin (not inflated)",
            sz[2]
        );
    }
}

#[test]
fn v06_image_mirror_makes_volume_symmetric() {
    let img = load_blockout_image(&fixtures().join("arrow.png")).unwrap();
    let (plain, ip) = image_blockout(&img, 40.0, 0.35, 1, false).unwrap();
    let (mirror, im) = image_blockout(&img, 40.0, 0.35, 1, true).unwrap();
    assert!(!ip.mirrored && im.mirrored);
    let c_plain = (ip.bounds_min.unwrap()[0] + ip.bounds_max.unwrap()[0]) * 0.5;
    let c_mirror = (im.bounds_min.unwrap()[0] + im.bounds_max.unwrap()[0]) * 0.5;
    assert!(
        c_plain < -0.04,
        "arrow silhouette should sit left of centre, got {c_plain}"
    );
    assert!(
        c_mirror.abs() < 0.02,
        "mirrored silhouette should centre on X = 0, got {c_mirror}"
    );
    // The mirrored volume is symmetric: for every sampled (x, y, z), f(x) and f(-x) agree
    // close to the surface.
    let mut diff_sum = 0.0;
    let mut count = 0;
    let mut plain_diff = 0.0;
    for iy in 0..9 {
        for iz in 0..9 {
            let y = -0.4 + 0.8 * iy as f32 / 8.0;
            let z = -0.16 + 0.32 * iz as f32 / 8.0;
            for ix in 0..10 {
                let x = 0.04 + 0.40 * ix as f32 / 9.0;
                let a = mirror.sample_world(Vec3::new(x, y, z));
                let b = mirror.sample_world(Vec3::new(-x, y, z));
                diff_sum += (a - b).abs();
                let pa = plain.sample_world(Vec3::new(x, y, z));
                let pb = plain.sample_world(Vec3::new(-x, y, z));
                plain_diff += (pa - pb).abs();
                count += 1;
            }
        }
    }
    assert!(
        diff_sum / (count as f32) < 0.02,
        "mirrored volume is not symmetric: mean |f(x)-f(-x)| = {:.4}",
        diff_sum / (count as f32)
    );
    assert!(
        plain_diff > diff_sum * 4.0,
        "plain volume should be clearly asymmetric"
    );
    assert!(
        (im.active_blocks as i32 - ip.active_blocks as i32).abs() > 0
            || (im.bounds_size[0] - ip.bounds_size[0]).abs() > 0.005,
        "mirror did not change the geometry"
    );
}

#[test]
fn v06_smoothing_changes_field_and_keeps_shape() {
    let img = load_blockout_image(&fixtures().join("mushroom.png")).unwrap();
    let (raw, ir) = image_blockout(&img, 48.0, 0.4, 0, false).unwrap();
    let (smooth, is) = image_blockout(&img, 48.0, 0.4, 3, false).unwrap();
    assert_eq!(ir.smooth, 0);
    assert_eq!(is.smooth, 3);
    let lo = Vec3::from(ir.bounds_min.unwrap()) - Vec3::splat(0.1);
    let hi = Vec3::from(ir.bounds_max.unwrap()) + Vec3::splat(0.1);
    assert_ne!(
        lattice_checksum(&raw, lo, hi),
        lattice_checksum(&smooth, lo, hi),
        "smoothing passes did not change the field"
    );
    // Smoothing keeps the overall silhouette.
    let sil_iou = iou(&silhouette(&raw), &silhouette(&smooth));
    println!("smoothing silhouette IoU raw vs smooth3 = {sil_iou:.3}");
    assert!(
        sil_iou > 0.65,
        "smoothing changed the silhouette too much: {sil_iou:.3}"
    );
    // And it lowers the field gradient near the surface (Laplacian smoothing shrinks the
    // distance ramp on both sides of the surface).
    let grad = |vol: &Volume| -> f32 {
        let n = 22;
        let eps = 1.0 / vol.res;
        let mut sum = 0.0;
        let mut cnt = 0;
        let mut near = 0;
        for ix in 0..n {
            for iy in 0..n {
                for iz in 0..n {
                    let p = Vec3::new(
                        -0.45 + 0.9 * ix as f32 / (n - 1) as f32,
                        -0.55 + 0.95 * iy as f32 / (n - 1) as f32,
                        -0.26 + 0.52 * iz as f32 / (n - 1) as f32,
                    );
                    let c = vol.sample_world(p);
                    if c.abs() > 0.04 {
                        continue;
                    }
                    near += 1;
                    let g = Vec3::new(
                        (vol.sample_world(p + Vec3::X * eps) - vol.sample_world(p - Vec3::X * eps))
                            * 0.5,
                        (vol.sample_world(p + Vec3::Y * eps) - vol.sample_world(p - Vec3::Y * eps))
                            * 0.5,
                        (vol.sample_world(p + Vec3::Z * eps) - vol.sample_world(p - Vec3::Z * eps))
                            * 0.5,
                    );
                    sum += g.length() / (2.0 * eps);
                    cnt += 1;
                }
            }
        }
        println!(
            "near-surface samples={near} avg gradient={:.3}",
            sum / cnt.max(1) as f32
        );
        sum / cnt.max(1) as f32
    };
    let g_raw = grad(&raw);
    let g_smooth = grad(&smooth);
    println!("mean gradient raw={g_raw:.4} smooth={g_smooth:.4}");
    assert!(
        g_smooth < g_raw * 0.97,
        "smoothing did not lower the gradient: raw={g_raw:.4} smooth={g_smooth:.4}"
    );
}

#[test]
fn v06_prompt_document_round_trip() {
    let (vol, info) = prompt_blockout("round vase with handles", 11, 48.0, 1).unwrap();
    let mut doc = SculptDoc::new("vase", vol.clone());
    // Adding a second blockout subtool is one undo step and makes it active.
    let (vol2, _) = prompt_blockout("robot torso", 11, 48.0, 1).unwrap();
    doc.add_subtool("robot", vol2, "clay").unwrap();
    assert_eq!(doc.subtools_info().subtools.len(), 2);
    let label = doc.undo().unwrap();
    assert!(
        label.contains("add subtool"),
        "unexpected undo label: {label}"
    );
    assert_eq!(doc.subtools_info().subtools.len(), 1);
    let _ = doc.redo().unwrap();
    assert_eq!(doc.subtools_info().subtools.len(), 2);
    doc.undo().unwrap();

    let path =
        std::env::temp_dir().join(format!("gouge-v06-roundtrip-{}.gouge", std::process::id()));
    let _ = std::fs::remove_file(&path);
    save_doc(&doc, &path).unwrap();
    let loaded = load_doc(&path).unwrap();
    let st = loaded.volume.stats();
    assert_eq!(st.active_blocks, info.active_blocks);
    assert_eq!(st.solid_blocks, info.solid_blocks);
    assert_eq!(loaded.volume.res, info.res);
    let lo = Vec3::from(info.bounds_min.unwrap());
    let hi = Vec3::from(info.bounds_max.unwrap());
    assert_eq!(
        lattice_checksum(&vol, lo, hi),
        lattice_checksum(&loaded.volume, lo, hi)
    );
    // The loaded document works with a brush right away.
    let _ = std::fs::remove_file(&path);
}

#[test]
fn v06_errors_are_clear() {
    assert!(prompt_blockout("   ", 0, 48.0, 0).is_err());
    assert!(prompt_blockout("!!!", 0, 48.0, 0).is_err());
    let missing = load_blockout_image(Path::new("examples/blockout/does-not-exist.png"));
    let err = missing.unwrap_err();
    assert!(err.contains("cannot read image"), "unexpected error: {err}");
    let bad = decode_blockout_image(b"not an image at all", "sketch.png").unwrap_err();
    assert!(
        bad.contains(".png") || bad.contains("unsupported"),
        "unexpected error: {bad}"
    );
    let bad2 = decode_blockout_image(b"hello world", "notes.txt").unwrap_err();
    assert!(
        bad2.contains("unsupported image format"),
        "unexpected error: {bad2}"
    );
    let short_pgm = decode_blockout_image(b"P5\n4 4\n255\nab", "x.pgm").unwrap_err();
    assert!(
        short_pgm.contains("too short"),
        "unexpected error: {short_pgm}"
    );
    let bad_bmp = decode_blockout_image(b"BM1234", "x.bmp").unwrap_err();
    assert!(bad_bmp.contains("BMP"), "unexpected error: {bad_bmp}");

    let img = BlockoutImage {
        width: 4,
        height: 4,
        mask: vec![0.0; 16],
        depth: vec![0.0; 16],
        source: "empty".to_owned(),
    };
    assert!(image_blockout(&img, 32.0, 0.4, 0, false).is_err());
    let img_full = BlockoutImage {
        width: 4,
        height: 4,
        mask: vec![1.0; 16],
        depth: vec![1.0; 16],
        source: "full".to_owned(),
    };
    assert!(image_blockout(&img_full, 32.0, 0.0, 0, false).is_err());

    // Provider name list and key lookup contract (no key is touched here when unset).
    assert_eq!(provider::PROVIDERS, ["stability"]);
    assert_eq!(provider::PROVIDER_KEY_ENV, "GOUGE_STABILITY_KEY");
    assert!(provider::STABILITY_URL.starts_with("https://api.stability.ai/"));

    // Plain shape still builds alongside the new module.
    let sphere = build_shape("sphere", 32.0).unwrap();
    assert!(sphere.stats().active_blocks > 0);
}
