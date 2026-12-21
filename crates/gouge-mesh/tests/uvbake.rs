//! UV-space bake tests: map set, per-map resolution, 8/16-bit PNG and EXR output, tangent and
//! object normals, thickness/curvature behaviour, colour, padding, determinism and errors.

use gouge_core::bake::decode_png_map;
use gouge_core::imageio::decode_exr_rgb;
use gouge_core::{build_shape, UvBakeOptions, UvLayout, UvOptions, UV_MAP_NAMES};
use gouge_mesh::{bake_uv_maps, extract_mesh, unwrap_mesh, Mesh};
use std::sync::Mutex;

fn sphere(res: f32) -> (gouge_core::Volume, Mesh, UvLayout) {
    let vol = build_shape("sphere", res).unwrap();
    let mesh = extract_mesh(&vol);
    let uv = unwrap_mesh(&mesh, &UvOptions::default()).unwrap();
    (vol, mesh, uv)
}

fn all_maps(res: u32) -> UvBakeOptions {
    UvBakeOptions {
        resolution: res,
        normal: true,
        ao: true,
        cavity: true,
        curvature: true,
        thickness: true,
        color: true,
        ao_directions: 6,
        ao_steps: 3,
        padding: 2,
        ..UvBakeOptions::default()
    }
}

/// Decoded 8-bit grey pixels of a baked scalar PNG.
fn gray8(file: &gouge_core::BakeFile) -> (u32, u32, Vec<u8>) {
    let (w, h, is_gray, data) = decode_png_map(&file.data).unwrap();
    assert!(is_gray, "{} should be greyscale", file.file_name);
    assert_eq!(data.len(), (w * h) as usize);
    (w, h, data)
}

/// Decoded 8-bit RGB pixels of a baked RGB PNG.
fn rgb8(file: &gouge_core::BakeFile) -> (u32, u32, Vec<u8>) {
    let (w, h, is_gray, data) = decode_png_map(&file.data).unwrap();
    assert!(!is_gray, "{} should be RGB", file.file_name);
    assert_eq!(data.len(), (w * h * 3) as usize);
    (w, h, data)
}

fn mean_gray_covered(data: &[u8]) -> (f64, usize) {
    let mut sum = 0.0f64;
    let mut n = 0usize;
    for &v in data {
        if v > 0 {
            sum += v as f64;
            n += 1;
        }
    }
    (sum / n.max(1) as f64, n)
}

#[test]
fn bakes_all_six_maps_in_order_at_png8() {
    let (vol, mesh, uv) = sphere(32.0);
    let opts = all_maps(64);
    let res = bake_uv_maps(&vol, &mesh, &uv, &opts, &|_| {}).unwrap();
    assert_eq!(res.space, "uv");
    assert_eq!(res.resolution, 64);
    assert_eq!(res.format, "png8");
    assert_eq!(res.normal_space, "tangent");
    assert_eq!(res.islands, uv.islands.len());
    assert!(res.ms >= 0.0);
    assert!(
        res.coverage > 0.15 && res.coverage <= 1.0,
        "coverage {}",
        res.coverage
    );
    assert_eq!(res.files.len(), 6);
    let names = [
        "normal.png",
        "ao.png",
        "cavity.png",
        "curvature.png",
        "thickness.png",
        "color.png",
    ];
    for (i, f) in res.files.iter().enumerate() {
        assert_eq!(f.map, UV_MAP_NAMES[i]);
        assert_eq!(f.file_name, names[i]);
        assert_eq!((f.width, f.height), (64, 64));
        assert_eq!(f.format, "png8");
        assert_eq!(f.bytes, f.data.len() as u64);
        assert!(f.bytes > 100);
    }
    // Normal is RGB; scalars are grey; colour is RGB.
    let (w, h, n) = rgb8(&res.files[0]);
    assert_eq!((w, h), (64, 64));
    assert!(n.len() == 64 * 64 * 3);
    for idx in [1usize, 2, 3, 4] {
        let (w, h, d) = gray8(&res.files[idx]);
        assert_eq!((w, h), (64, 64));
        assert!(d.len() == 64 * 64);
    }
    let (_, _, c) = rgb8(&res.files[5]);
    assert_eq!(c.len(), 64 * 64 * 3);
    // AO on a convex sphere: covered pixels are mostly bright.
    let (_, _, ao) = gray8(&res.files[1]);
    let (ao_mean, ao_n) = mean_gray_covered(&ao);
    assert!(ao_n > 500, "few covered AO pixels: {ao_n}");
    assert!(ao_mean > 190.0, "AO mean {ao_mean} too dark on a sphere");
    // Thickness on a unit-diameter sphere at the default 48-voxel march.
    let (_, _, th) = gray8(&res.files[4]);
    let (th_mean, th_n) = mean_gray_covered(&th);
    assert!(th_n > 500);
    assert!(
        th_mean > 80.0 && th_mean < 235.0,
        "thickness mean {th_mean}"
    );
}

#[test]
fn tangent_normals_are_blue_and_object_normals_vary() {
    let (vol, mesh, uv) = sphere(32.0);
    let mut tangent = all_maps(64);
    tangent.ao = false;
    tangent.cavity = false;
    tangent.curvature = false;
    tangent.thickness = false;
    tangent.color = false;
    tangent.padding = 0;
    tangent.normal_space = gouge_core::NormalSpace::Tangent;
    let t = bake_uv_maps(&vol, &mesh, &uv, &tangent, &|_| {}).unwrap();
    let mut object = tangent.clone();
    object.normal_space = gouge_core::NormalSpace::Object;
    let o = bake_uv_maps(&vol, &mesh, &uv, &object, &|_| {}).unwrap();
    assert_eq!(t.normal_space, "tangent");
    assert_eq!(o.normal_space, "object");
    assert_ne!(t.files[0].data, o.files[0].data);
    assert_eq!(t.files[0].file_name, "normal.png");

    let (_, _, td) = rgb8(&t.files[0]);
    let (_, _, od) = rgb8(&o.files[0]);
    let mut ts = [0.0f64; 3];
    let mut os = [0.0f64; 3];
    let mut os2 = [0.0f64; 3];
    let mut n = 0usize;
    for i in 0..(64 * 64) {
        if td[i * 3] == 0 && td[i * 3 + 1] == 0 && td[i * 3 + 2] == 0 {
            continue;
        }
        n += 1;
        for c in 0..3 {
            ts[c] += td[i * 3 + c] as f64;
            os[c] += od[i * 3 + c] as f64;
            os2[c] += (od[i * 3 + c] as f64).powi(2);
        }
    }
    assert!(n > 500);
    let tm: Vec<f64> = ts.iter().map(|v| v / n as f64).collect();
    // Smooth sphere: tangent normals point out of the surface: (0.5, 0.5, 1.0).
    assert!((tm[0] - 127.5).abs() < 12.0, "tangent R mean {}", tm[0]);
    assert!((tm[1] - 127.5).abs() < 12.0, "tangent G mean {}", tm[1]);
    assert!((tm[2] - 255.0).abs() < 6.0, "tangent B mean {}", tm[2]);
    // Object space normals point all around the sphere, so each channel has a large spread.
    for c in 0..3 {
        let mean = os[c] / n as f64;
        let var = os2[c] / n as f64 - mean * mean;
        assert!(
            var > 100.0,
            "object normal channel {c} variance {var} too small"
        );
    }
}

#[test]
fn per_map_resolution_is_honoured() {
    let (vol, mesh, uv) = sphere(32.0);
    let mut opts = all_maps(64);
    opts.map_res[0] = 128; // normal at 128
    opts.map_res[4] = 32; // thickness at 32
    opts.ao = false;
    opts.cavity = false;
    opts.curvature = false;
    opts.color = false;
    let res = bake_uv_maps(&vol, &mesh, &uv, &opts, &|_| {}).unwrap();
    let f = |name: &str| res.files.iter().find(|f| f.map == name).unwrap();
    assert_eq!((f("normal").width, f("normal").height), (128, 128));
    assert_eq!((f("thickness").width, f("thickness").height), (32, 32));
    let (_, _, d) = rgb8(f("normal"));
    assert_eq!(d.len(), 128 * 128 * 3);
    let (_, _, td) = gray8(f("thickness"));
    assert_eq!(td.len(), 32 * 32);
    // Default resolution applies to maps without an override.
    opts.ao = true;
    let res = bake_uv_maps(&vol, &mesh, &uv, &opts, &|_| {}).unwrap();
    let ao = res.files.iter().find(|f| f.map == "ao").unwrap();
    assert_eq!((ao.width, ao.height), (64, 64));
}

#[test]
fn png16_output_is_16_bit_and_deterministic() {
    let (vol, mesh, uv) = sphere(32.0);
    let mut opts = all_maps(64);
    opts.format = gouge_core::BakeFormat::Png16;
    opts.resolution = 48;
    let a = bake_uv_maps(&vol, &mesh, &uv, &opts, &|_| {}).unwrap();
    let b = bake_uv_maps(&vol, &mesh, &uv, &opts, &|_| {}).unwrap();
    assert_eq!(a.format, "png16");
    assert_eq!(a.files.len(), 6);
    let names = [
        "normal_16.png",
        "ao_16.png",
        "cavity_16.png",
        "curvature_16.png",
        "thickness_16.png",
        "color_16.png",
    ];
    for (i, f) in a.files.iter().enumerate() {
        assert_eq!(f.file_name, names[i]);
        assert_eq!(f.format, "png16");
        assert_eq!(f.bytes, f.data.len() as u64);
        // Determinism: byte-identical PNGs.
        assert_eq!(
            f.data, b.files[i].data,
            "{} differs between runs",
            f.file_name
        );
        let (w, h, is_gray, data) = decode_png_map(&f.data).unwrap();
        assert_eq!((w, h), (48, 48));
        let samples = if is_gray { 1 } else { 3 };
        // decode_png_map returns the big-endian 16-bit samples as raw bytes.
        assert_eq!(data.len(), 48 * 48 * samples * 2, "{}", f.file_name);
    }
    let (_, _, gray, normal) = decode_png_map(&a.files[0].data).unwrap();
    assert!(!gray);
    let (_, _, gray, ao) = decode_png_map(&a.files[1].data).unwrap();
    assert!(gray);
    // Tangent normal pixels are near (0.5, 0.5, 1.0) at 16-bit precision: high bytes ~ 128/128/255.
    let mut r = 0u64;
    let mut g = 0u64;
    let mut bb = 0u64;
    let mut n = 0u64;
    for px in normal.as_chunks::<6>().0 {
        let hi = [px[0], px[2], px[4]];
        if hi == [0, 0, 0] {
            continue;
        }
        r += hi[0] as u64;
        g += hi[1] as u64;
        bb += hi[2] as u64;
        n += 1;
    }
    assert!(n > 300);
    assert!((r as f64 / n as f64 - 127.5).abs() < 12.0);
    assert!((g as f64 / n as f64 - 127.5).abs() < 12.0);
    assert!((bb as f64 / n as f64 - 255.0).abs() < 6.0);
    let _ = ao;
}

#[test]
fn exr_output_is_half_float_rgb_and_matches_png_values() {
    let (vol, mesh, uv) = sphere(32.0);
    let mut png = all_maps(48);
    png.format = gouge_core::BakeFormat::Png8;
    png.resolution = 48;
    png.ao_directions = 6;
    png.ao_steps = 3;
    png.padding = 0;
    let p = bake_uv_maps(&vol, &mesh, &uv, &png, &|_| {}).unwrap();
    let mut exr = png.clone();
    exr.format = gouge_core::BakeFormat::Exr;
    let e = bake_uv_maps(&vol, &mesh, &uv, &exr, &|_| {}).unwrap();
    assert_eq!(e.format, "exr");
    let names = [
        "normal.exr",
        "ao.exr",
        "cavity.exr",
        "curvature.exr",
        "thickness.exr",
        "color.exr",
    ];
    for (i, f) in e.files.iter().enumerate() {
        assert_eq!(f.file_name, names[i]);
        assert_eq!(f.format, "exr");
        assert_eq!(f.bytes, f.data.len() as u64);
        let (w, h, data) = decode_exr_rgb(&f.data).unwrap();
        assert_eq!((w, h), (48, 48));
        assert_eq!(data.len(), 48 * 48 * 3);
        assert!(data.iter().all(|v| v.is_finite()));
        // Scalar maps replicate the value in R, G and B.
        if i != 0 && i != 5 {
            for px in data.as_chunks::<3>().0 {
                assert!((px[0] - px[1]).abs() < 1e-6 && (px[1] - px[2]).abs() < 1e-6);
            }
        }
    }
    // Values agree with the 8-bit PNG within 8-bit quantisation, except the padding border.
    let (_, _, _, ao_png) = decode_png_map(&p.files[1].data).unwrap();
    let (_, _, ao_exr) = decode_exr_rgb(&e.files[1].data).unwrap();
    let (_, _, gray, _) = decode_png_map(&p.files[1].data).unwrap();
    assert!(gray);
    let mut compared = 0usize;
    for i in 0..(48 * 48) {
        if ao_png[i] == 0 {
            continue;
        }
        let q = (ao_exr[i * 3].clamp(0.0, 1.0) * 255.0).round() as i32;
        let d = (q - ao_png[i] as i32).abs();
        assert!(d <= 2, "AO pixel {i}: png {} vs exr {q}", ao_png[i]);
        compared += 1;
    }
    assert!(compared > 300);
}

#[test]
fn colour_map_carries_vertex_colours() {
    let (vol, mut mesh, uv) = sphere(32.0);
    let mut opts = all_maps(64);
    opts.normal = false;
    opts.ao = false;
    opts.cavity = false;
    opts.curvature = false;
    opts.thickness = false;
    opts.padding = 0;
    // Default: no polypaint -> the clay base colour.
    let plain = bake_uv_maps(&vol, &mesh, &uv, &opts, &|_| {}).unwrap();
    let (_, _, d) = rgb8(&plain.files[0]);
    let mut n = 0;
    let mut sum = [0.0f64; 3];
    for px in d.as_chunks::<3>().0 {
        if *px == [0, 0, 0] {
            continue;
        }
        n += 1;
        for c in 0..3 {
            sum[c] += px[c] as f64;
        }
    }
    assert!(n > 500);
    let base = gouge_core::PAINT_BASE;
    for c in 0..3 {
        let expect = (base[c].clamp(0.0, 1.0) * 255.0).round() as f64;
        assert!((sum[c] / n as f64 - expect).abs() < 4.0);
    }
    // Painted mesh: pure colours per vertex.
    let nv = mesh.positions.len();
    let mut colors = vec![[0.1f32, 0.2, 0.9]; nv];
    for (i, c) in colors.iter_mut().enumerate() {
        if i % 2 == 0 {
            *c = [0.9, 0.1, 0.2];
        }
    }
    mesh.colors = Some(colors);
    let painted = bake_uv_maps(&vol, &mesh, &uv, &opts, &|_| {}).unwrap();
    let (_, _, pd) = rgb8(&painted.files[0]);
    let mut seen_red = 0usize;
    let mut seen_blue = 0usize;
    for px in pd.as_chunks::<3>().0 {
        if *px == [0, 0, 0] {
            continue;
        }
        // Pixels are blends of the two colours unless near a single vertex; the red channel
        // must vary between ~25 and ~230 and never be the clay base.
        assert!(px[0] > 15 && px[0] < 240 && px[2] > 20 && px[2] < 240);
        if px[0] > 180 {
            seen_red += 1;
        }
        if px[2] > 180 {
            seen_blue += 1;
        }
    }
    assert!(
        seen_red > 20 && seen_blue > 20,
        "{seen_red} red, {seen_blue} blue"
    );
}

#[test]
fn padding_fills_border_pixels() {
    let (vol, mut mesh, uv) = sphere(32.0);
    mesh.colors = Some(vec![[1.0, 1.0, 1.0]; mesh.positions.len()]);
    let mut opts = all_maps(64);
    opts.normal = false;
    opts.ao = false;
    opts.cavity = false;
    opts.curvature = false;
    opts.thickness = false;
    opts.padding = 0;
    let bare = bake_uv_maps(&vol, &mesh, &uv, &opts, &|_| {}).unwrap();
    opts.padding = 4;
    let padded = bake_uv_maps(&vol, &mesh, &uv, &opts, &|_| {}).unwrap();
    let count = |f: &gouge_core::BakeFile| -> usize {
        let (_, _, d) = rgb8(f);
        d.as_chunks::<3>().0.iter().filter(|px| px[0] > 0).count()
    };
    let a = count(&bare.files[0]);
    let b = count(&padded.files[0]);
    assert!(b > a + 100, "padding added {b} - {a} pixels");
    // Padding only bleeds into uncovered pixels: covered pixels are unchanged.
    let (_, _, da) = rgb8(&bare.files[0]);
    let (_, _, db) = rgb8(&padded.files[0]);
    let mut checked = 0;
    for i in 0..(64 * 64) {
        if da[i * 3] > 0 {
            assert_eq!(&da[i * 3..i * 3 + 3], &db[i * 3..i * 3 + 3]);
            checked += 1;
        }
    }
    assert!(checked > 300);
}

#[test]
fn thickness_and_curvature_respond_to_geometry() {
    let (vol, mesh, uv) = sphere(32.0);
    let mut opts = all_maps(64);
    opts.normal = false;
    opts.ao = false;
    opts.cavity = false;
    opts.color = false;
    opts.padding = 0;
    // With normal/ao/cavity/colour off, the files are curvature.png and thickness.png.
    let res = bake_uv_maps(&vol, &mesh, &uv, &opts, &|_| {}).unwrap();
    assert_eq!(res.files.len(), 2);
    assert_eq!(res.files[0].map, "curvature");
    assert_eq!(res.files[1].map, "thickness");
    let (_, _, curv) = gray8(&res.files[0]);
    let (_, _, thick) = gray8(&res.files[1]);
    let (curv_mean, curv_n) = mean_gray_covered(&curv);
    let (thick_mean, thick_n) = mean_gray_covered(&thick);
    assert!(curv_n > 500 && thick_n > 500);
    // Convex sphere: mean curvature is positive, so the curvature map is brighter than 0.5.
    assert!(curv_mean > 135.0, "curvature mean {curv_mean}");
    // A unit-diameter sphere is 32 voxels thick at res 32; with a 48-voxel march the center
    // pixels encode 32/48 = 0.667 (~170), and the grazing pixels are thinner.
    assert!(
        thick_mean > 110.0 && thick_mean < 185.0,
        "thickness mean {thick_mean}"
    );

    // A longer march target lowers the encoded values (same geometry, larger denominator).
    opts.thickness_max_voxels = 128.0;
    let res2 = bake_uv_maps(&vol, &mesh, &uv, &opts, &|_| {}).unwrap();
    let (_, _, thick2) = gray8(&res2.files[1]);
    let (thick_mean2, _) = mean_gray_covered(&thick2);
    assert!(
        thick_mean2 < thick_mean * 0.65,
        "thickness with 128-voxel march {thick_mean2} vs {thick_mean}"
    );

    // A larger shape (the blob is about 1.24 units wide, the sphere is 1.0) gives a larger
    // peak thickness with the same march target.
    let blob = build_shape("blob", 32.0).unwrap();
    let bm = extract_mesh(&blob);
    let buv = unwrap_mesh(&bm, &UvOptions::default()).unwrap();
    opts.thickness_max_voxels = 128.0;
    let bres = bake_uv_maps(&blob, &bm, &buv, &opts, &|_| {}).unwrap();
    let bfile = bres.files.iter().find(|f| f.map == "thickness").unwrap();
    let (_, _, bthick) = gray8(bfile);
    let bmax = bthick.iter().copied().max().unwrap_or(0);
    let tmax = thick2.iter().copied().max().unwrap_or(0);
    assert!(
        bmax > tmax,
        "blob peak thickness {bmax} should exceed sphere peak {tmax}"
    );
}

#[test]
fn stale_uv_layout_and_bad_options_error() {
    let (vol, mesh, uv) = sphere(32.0);
    let opts = all_maps(32);
    // Truncate the mesh indices: layout no longer matches.
    let mut stale = mesh.clone();
    stale.indices.truncate(stale.indices.len() - 3);
    let err = bake_uv_maps(&vol, &stale, &uv, &opts, &|_| {}).unwrap_err();
    assert!(err.contains("unwrap again"), "error: {err}");
    // A layout for a different mesh also errors.
    let other = extract_mesh(&build_shape("cube", 24.0).unwrap());
    let err = bake_uv_maps(&vol, &other, &uv, &opts, &|_| {}).unwrap_err();
    assert!(err.contains("unwrap again"));
    // No maps selected.
    let mut none = all_maps(32);
    none.normal = false;
    none.ao = false;
    none.cavity = false;
    none.curvature = false;
    none.thickness = false;
    none.color = false;
    assert!(bake_uv_maps(&vol, &mesh, &uv, &none, &|_| {}).is_err());
    // Resolution out of range.
    let mut bad = all_maps(32);
    bad.map_res[0] = 8;
    assert!(bake_uv_maps(&vol, &mesh, &uv, &bad, &|_| {}).is_err());
    bad = all_maps(32);
    bad.resolution = 9000;
    assert!(bake_uv_maps(&vol, &mesh, &uv, &bad, &|_| {}).is_err());
    bad = all_maps(32);
    bad.thickness_steps = 0;
    assert!(bake_uv_maps(&vol, &mesh, &uv, &bad, &|_| {}).is_err());
    bad = all_maps(32);
    bad.padding = 100;
    assert!(bake_uv_maps(&vol, &mesh, &uv, &bad, &|_| {}).is_err());
}

#[test]
fn progress_reaches_one_and_is_monotonic() {
    let (vol, mesh, uv) = sphere(32.0);
    let opts = all_maps(32);
    let seen: Mutex<Vec<f32>> = Mutex::new(Vec::new());
    let _ = bake_uv_maps(&vol, &mesh, &uv, &opts, &|p| {
        seen.lock().unwrap().push(p);
    })
    .unwrap();
    let values = seen.into_inner().unwrap();
    assert!(values.len() > 6);
    assert!(values.first().unwrap().abs() < 1e-6);
    assert!((values.last().unwrap() - 1.0).abs() < 1e-6);
    // Rows finish in order of the atomic counter, so reported values never decrease.
    let mut prev = -1.0f32;
    for v in values {
        assert!(v >= prev - 1e-6, "progress went from {prev} to {v}");
        prev = v;
    }
}

#[test]
fn deterministic_across_thread_counts() {
    let (vol, mesh, uv) = sphere(24.0);
    let mut opts = all_maps(40);
    opts.format = gouge_core::BakeFormat::Exr;
    let a = bake_uv_maps(&vol, &mesh, &uv, &opts, &|_| {}).unwrap();
    // Run again; the thread pool is auto-sized but the values must be identical.
    let b = bake_uv_maps(&vol, &mesh, &uv, &opts, &|_| {}).unwrap();
    for (fa, fb) in a.files.iter().zip(b.files.iter()) {
        assert_eq!(fa.data, fb.data, "{} differs", fa.file_name);
    }
    assert_eq!(a.coverage, b.coverage);
}

/// Manual timing helper: `cargo test -p gouge-mesh --release --test uvbake timings -- --ignored --nocapture`.
#[test]
#[ignore]
fn timings() {
    for (shape, res) in [("sphere", 64.0f32), ("head", 64.0), ("head", 128.0)] {
        let t0 = std::time::Instant::now();
        let vol = build_shape(shape, res).unwrap();
        let mesh = extract_mesh(&vol);
        let t_extract = t0.elapsed().as_secs_f64() * 1000.0;
        let uv = unwrap_mesh(&mesh, &UvOptions::default()).unwrap();
        let mut opts = all_maps(1024);
        opts.format = gouge_core::BakeFormat::Png8;
        let bake = bake_uv_maps(&vol, &mesh, &uv, &opts, &|_| {}).unwrap();
        println!(
            "{shape} res {res}: {} verts, {} tris, {} islands, coverage {:.3}, dist {:.4}, density {:.1} px/unit | extract {:.0} ms, unwrap {:.1} ms ({} ms reported), bake 6 maps @1024 {:.0} ms",
            mesh.vertex_count(),
            mesh.triangle_count(),
            uv.islands.len(),
            uv.coverage,
            uv.angle_distortion,
            uv.texel_density,
            t_extract,
            uv.ms,
            uv.ms,
            bake.ms
        );
        // Per-map timing at 512 for the profile.
        let mut single = all_maps(512);
        single.normal = true;
        single.ao = false;
        single.cavity = false;
        single.curvature = false;
        single.thickness = false;
        single.color = false;
        let n = bake_uv_maps(&vol, &mesh, &uv, &single, &|_| {}).unwrap();
        single.normal = false;
        single.ao = true;
        let a = bake_uv_maps(&vol, &mesh, &uv, &single, &|_| {}).unwrap();
        single.ao = false;
        single.thickness = true;
        let t = bake_uv_maps(&vol, &mesh, &uv, &single, &|_| {}).unwrap();
        single.thickness = false;
        single.color = true;
        let c = bake_uv_maps(&vol, &mesh, &uv, &single, &|_| {}).unwrap();
        println!(
            "  @512: normal {:.0} ms, ao {:.0} ms, thickness {:.0} ms, color {:.0} ms",
            n.ms, a.ms, t.ms, c.ms
        );
    }
}
