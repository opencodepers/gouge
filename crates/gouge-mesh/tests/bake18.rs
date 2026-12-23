//! v1.8.0 mesh bake tests: UDIM tile bakes, per-map coverage, offset-shell cage projection,
//! cone-traced AO with denoise, and 32-bit float EXR output.

use gouge_core::bake::decode_png_map;
use gouge_core::bake::{CageBakeOptions, CageMode, UvBakeOptions};
use gouge_core::imageio::decode_exr_f32;
use gouge_core::{build_shape, SculptDoc, UvOptions};
use gouge_mesh::{bake_cage_maps, bake_uv_maps, extract_mesh, unwrap_mesh, CageHigh};

fn doc_and_mesh(shape: &str, res: f32) -> (SculptDoc, gouge_mesh::Mesh) {
    let doc = SculptDoc::new("v18-mesh", build_shape(shape, res).unwrap());
    let mesh = extract_mesh(&doc.volume);
    (doc, mesh)
}

#[test]
fn uv_bake_reports_map_coverage_and_keeps_single_tile_names() {
    let (doc, mesh) = doc_and_mesh("sphere", 24.0);
    let uv = unwrap_mesh(&mesh, &UvOptions::default()).unwrap();
    assert_eq!(uv.tri_island.len(), mesh.triangle_count());
    assert!(!uv.is_udim());
    let opts = UvBakeOptions {
        resolution: 32,
        normal: true,
        ao: true,
        cavity: false,
        curvature: false,
        ..UvBakeOptions::default()
    };
    let res = bake_uv_maps(&doc.volume, &mesh, &uv, &opts, &|_| {}).unwrap();
    assert_eq!(res.files.len(), 2);
    assert_eq!(res.files[0].file_name, "normal.png");
    assert_eq!(res.files[1].file_name, "ao.png");
    assert_eq!(res.map_coverage.len(), 2);
    for (mc, f) in res.map_coverage.iter().zip(res.files.iter()) {
        assert_eq!(mc.map, f.map);
        assert_eq!(mc.tile, 0);
        assert_eq!(mc.pixels, 32 * 32);
        assert!(mc.covered > 10, "{} covered", mc.map);
        assert!((mc.coverage - mc.covered as f32 / mc.pixels as f32).abs() < 1e-6);
    }
    // Overall coverage is the largest map's coverage (both are 32 px here).
    let largest = res
        .map_coverage
        .iter()
        .map(|m| m.coverage)
        .fold(0.0f32, f32::max);
    assert_eq!(res.coverage, largest);
}

#[test]
fn udim_layout_bakes_each_tile_in_uv_and_cage_modes() {
    let (low_doc, low_mesh) = doc_and_mesh("sphere", 24.0);
    let high_doc = SculptDoc::new("v18-high", build_shape("sphere", 48.0).unwrap());
    let mut uv = unwrap_mesh(&low_mesh, &UvOptions::default()).unwrap();
    assert!(uv.islands.len() >= 2, "need at least two islands");
    // Since format v12 UVs are global: move odd islands one tile cell over with the real API.
    let odd: Vec<usize> = uv
        .islands
        .iter()
        .filter(|i| i.index % 2 == 1)
        .map(|i| i.index)
        .collect();
    for index in odd {
        gouge_mesh::set_island_tile(&mut uv, index, 1).unwrap();
    }
    assert!(uv.is_udim());
    assert_eq!(uv.tiles_used(), vec![0, 1]);
    let tri_tiles_0 = (0..low_mesh.triangle_count())
        .filter(|&t| uv.triangle_tile(t) == 0)
        .count();
    let tri_tiles_1 = (0..low_mesh.triangle_count())
        .filter(|&t| uv.triangle_tile(t) == 1)
        .count();
    assert!(tri_tiles_0 > 0 && tri_tiles_1 > 0);

    // UV bake: every map once per tile, file names carry the UDIM label.
    let opts = UvBakeOptions {
        resolution: 32,
        normal: true,
        ao: true,
        cavity: false,
        curvature: false,
        ..UvBakeOptions::default()
    };
    let res = bake_uv_maps(&low_doc.volume, &low_mesh, &uv, &opts, &|_| {}).unwrap();
    assert_eq!(res.files.len(), 4, "2 maps x 2 tiles");
    let names: Vec<&str> = res.files.iter().map(|f| f.file_name.as_str()).collect();
    assert_eq!(
        names,
        vec![
            "normal_1001.png",
            "normal_1002.png",
            "ao_1001.png",
            "ao_1002.png"
        ]
    );
    assert!(res.files.iter().all(|f| f.map == "normal" || f.map == "ao"));
    assert_eq!(res.map_coverage.len(), 4);
    for mc in &res.map_coverage {
        assert!(mc.tile <= 1);
        assert_eq!(mc.pixels, 32 * 32);
        assert!(mc.covered > 0, "{} tile {} has texels", mc.map, mc.tile);
        assert!(mc.coverage > 0.0 && mc.coverage <= 1.0);
    }
    assert!(res.map_coverage.iter().any(|m| m.tile == 0));
    assert!(res.map_coverage.iter().any(|m| m.tile == 1));
    // Since format v12 tiles come from the global UV coordinates, so a layout without
    // tri_island information still bakes both tiles (file names carry the UDIM labels).
    let mut flat = uv.clone();
    flat.tri_island.clear();
    assert!(flat.is_udim(), "islands still claim tile 1");
    let res_flat = bake_uv_maps(&low_doc.volume, &low_mesh, &flat, &opts, &|_| {}).unwrap();
    assert_eq!(res_flat.map_coverage.len(), 4);
    assert_eq!(res_flat.files[0].file_name, "normal_1001.png");
    assert!(res_flat
        .map_coverage
        .iter()
        .any(|m| m.tile == 1 && m.covered > 0));
    assert!(res_flat.map_coverage.iter().all(|m| m.covered > 0));

    // Cage bake honours tiles too.
    let cage_opts = CageBakeOptions {
        resolution: 32,
        normal: true,
        ao: true,
        curvature: false,
        envelope: 0.06,
        ..CageBakeOptions::default()
    };
    let crev = bake_cage_maps(
        &low_mesh,
        &uv,
        CageHigh::Volume(&high_doc.volume),
        &cage_opts,
        &|_| {},
    )
    .unwrap();
    let cage_names: Vec<&str> = crev.files.iter().map(|f| f.file_name.as_str()).collect();
    assert_eq!(
        cage_names,
        vec![
            "normal_1001.png",
            "normal_1002.png",
            "ao_1001.png",
            "ao_1002.png"
        ]
    );
    assert_eq!(crev.map_coverage.len(), 4);
    assert!(crev.map_coverage.iter().all(|m| m.covered > 0));
    assert!(crev.coverage > 0.0 && crev.coverage <= 1.0);
}

#[test]
fn offset_shell_cage_projects_with_per_vertex_margin() {
    let (_low_doc, low_mesh) = doc_and_mesh("sphere", 24.0);
    let high_doc = SculptDoc::new("v18-high", build_shape("sphere", 48.0).unwrap());
    let (_hd, high_mesh) = doc_and_mesh("sphere", 48.0);
    let uv = unwrap_mesh(&low_mesh, &UvOptions::default()).unwrap();

    // Ray mode stays the default and covers the mesh.
    let ray = CageBakeOptions {
        resolution: 40,
        envelope: 0.06,
        normal: true,
        ao: true,
        curvature: true,
        ..CageBakeOptions::default()
    };
    assert_eq!(ray.mode, CageMode::Ray);
    let rres = bake_cage_maps(
        &low_mesh,
        &uv,
        CageHigh::Volume(&high_doc.volume),
        &ray,
        &|_| {},
    )
    .unwrap();
    assert_eq!(rres.files.len(), 3);
    assert_eq!(rres.files[0].file_name, "normal.png");
    assert_eq!(rres.map_coverage.len(), 3);
    assert!(rres.coverage > 0.2, "ray coverage {}", rres.coverage);

    // Offset shell: margin 0, positive and negative all project and report coverage.
    for margin in [0.0f32, 0.05, -0.02] {
        let off = CageBakeOptions {
            resolution: 40,
            mode: CageMode::Offset,
            margin,
            rays: 5,
            cone_deg: 20.0,
            ..ray.clone()
        };
        off.validate().unwrap();
        let res = bake_cage_maps(
            &low_mesh,
            &uv,
            CageHigh::Volume(&high_doc.volume),
            &off,
            &|_| {},
        )
        .unwrap();
        assert_eq!(res.files.len(), 3);
        assert_eq!(res.map_coverage.len(), 3);
        assert!(res.map_coverage.iter().all(|m| m.covered > 0));
        assert!(
            res.coverage > 0.15,
            "margin {margin}: coverage {}",
            res.coverage
        );
        let normal = decode_png_map(&res.files[0].data).unwrap().3;
        let covered = normal
            .as_chunks::<3>()
            .0
            .iter()
            .filter(|p| **p != [0, 0, 0])
            .count();
        assert!(covered > 100, "margin {margin}: {covered} covered texels");
        // AO and curvature are finite and in 0..=1 (encoded 8-bit).
        let ao = decode_png_map(&res.files[1].data).unwrap().3;
        let curv = decode_png_map(&res.files[2].data).unwrap().3;
        assert!(ao.iter().any(|&v| v != 0) && curv.iter().any(|&v| v != 0));
    }
    // Single ray offset (rays 1) works too.
    let single = CageBakeOptions {
        resolution: 32,
        mode: CageMode::Offset,
        rays: 1,
        cone_deg: 0.0,
        ao: false,
        curvature: false,
        ..ray.clone()
    };
    let sres = bake_cage_maps(
        &low_mesh,
        &uv,
        CageHigh::Volume(&high_doc.volume),
        &single,
        &|_| {},
    )
    .unwrap();
    assert!(
        sres.coverage > 0.15,
        "single ray coverage {}",
        sres.coverage
    );

    // Separate high mesh: normal only, with the offset shell.
    let mesh_off = CageBakeOptions {
        resolution: 40,
        mode: CageMode::Offset,
        ao: false,
        curvature: false,
        ..ray.clone()
    };
    let mres = bake_cage_maps(
        &low_mesh,
        &uv,
        CageHigh::Mesh(&high_mesh),
        &mesh_off,
        &|_| {},
    )
    .unwrap();
    assert_eq!(mres.files.len(), 1);
    assert!(mres.coverage > 0.15);
    let err = bake_cage_maps(
        &low_mesh,
        &uv,
        CageHigh::Mesh(&high_mesh),
        &CageBakeOptions {
            mode: CageMode::Offset,
            ..ray.clone()
        },
        &|_| {},
    )
    .unwrap_err();
    assert!(err.contains("normal map only"), "{err}");

    // Validation of the new option ranges.
    let mut bad = ray.clone();
    bad.margin = 0.75;
    assert!(bad.validate().is_err());
    bad.margin = -0.75;
    assert!(bad.validate().is_err());
    bad.margin = 0.0;
    bad.rays = 0;
    assert!(bad.validate().is_err());
    bad.rays = 5;
    bad.cone_deg = 70.0;
    assert!(bad.validate().is_err());
    bad.cone_deg = 20.0;
    bad.ao_samples = 0;
    assert!(bad.validate().is_err());
}

#[test]
fn cone_ao_denoise_and_exr32_work() {
    let (doc, mesh) = doc_and_mesh("head", 24.0);
    let uv = unwrap_mesh(&mesh, &UvOptions::default()).unwrap();
    let base = UvBakeOptions {
        resolution: 64,
        normal: false,
        ao: true,
        cavity: false,
        curvature: false,
        format: gouge_core::BakeFormat::Png8,
        ao_cone: true,
        ao_samples: 32,
        ao_cone_deg: 60.0,
        ao_denoise: 0,
        ..UvBakeOptions::default()
    };
    base.validate().unwrap();
    let raw = bake_uv_maps(&doc.volume, &mesh, &uv, &base, &|_| {}).unwrap();
    let den = UvBakeOptions {
        ao_denoise: 2,
        ..base.clone()
    };
    let denoised = bake_uv_maps(&doc.volume, &mesh, &uv, &den, &|_| {}).unwrap();
    let again = bake_uv_maps(&doc.volume, &mesh, &uv, &den, &|_| {}).unwrap();
    assert_eq!(
        denoised.files[0].data, again.files[0].data,
        "cone AO is deterministic"
    );
    assert_ne!(
        raw.files[0].data, denoised.files[0].data,
        "denoise changes the AO map"
    );
    let ao = decode_png_map(&raw.files[0].data).unwrap().3;
    let covered: Vec<u8> = ao.into_iter().filter(|&v| v != 0).collect();
    let mean = covered.iter().map(|&v| v as f64).sum::<f64>() / covered.len() as f64;
    assert!(mean > 120.0 && mean <= 255.0, "cone AO mean {mean}");

    // Denoise is ignored when cone AO is off, so old bakes stay byte-identical.
    let horizon0 = UvBakeOptions {
        ao_cone: false,
        ao_denoise: 0,
        ..base.clone()
    };
    let horizon4 = UvBakeOptions {
        ao_cone: false,
        ao_denoise: 4,
        ..base.clone()
    };
    let h0 = bake_uv_maps(&doc.volume, &mesh, &uv, &horizon0, &|_| {}).unwrap();
    let h4 = bake_uv_maps(&doc.volume, &mesh, &uv, &horizon4, &|_| {}).unwrap();
    assert_eq!(h0.files[0].data, h4.files[0].data);

    // Cage AO with cone tracing and denoise.
    let high_doc = SculptDoc::new("v18-high", build_shape("head", 48.0).unwrap());
    let cage = CageBakeOptions {
        resolution: 48,
        normal: false,
        ao: true,
        curvature: false,
        envelope: 0.06,
        ao_cone: true,
        ao_samples: 24,
        ao_cone_deg: 60.0,
        ao_denoise: 1,
        ..CageBakeOptions::default()
    };
    cage.validate().unwrap();
    let cres = bake_cage_maps(
        &mesh,
        &uv,
        CageHigh::Volume(&high_doc.volume),
        &cage,
        &|_| {},
    )
    .unwrap();
    let cao = decode_png_map(&cres.files[0].data).unwrap().3;
    assert!(cao.iter().any(|&v| v != 0));
    assert!(cres.coverage > 0.1);

    // 32-bit float EXR: AO is one Y channel, normal is three channels, values unclamped.
    let exr = UvBakeOptions {
        resolution: 32,
        normal: true,
        ao: true,
        cavity: false,
        curvature: false,
        format: gouge_core::BakeFormat::Exr32,
        ao_cone: true,
        ao_samples: 16,
        ao_denoise: 1,
        ..UvBakeOptions::default()
    };
    let eres = bake_uv_maps(&doc.volume, &mesh, &uv, &exr, &|_| {}).unwrap();
    assert_eq!(eres.format, "exr32");
    let ao_f = eres.files.iter().find(|f| f.map == "ao").expect("ao file");
    assert_eq!(ao_f.file_name, "ao.exr");
    let (w, h, ch, data) = decode_exr_f32(&ao_f.data).unwrap();
    assert_eq!((w, h, ch), (32, 32, 1));
    assert!(data.iter().all(|v| v.is_finite() && *v >= 0.0 && *v <= 1.0));
    assert!(data.iter().any(|v| *v > 0.5));
    let n_f = eres
        .files
        .iter()
        .find(|f| f.map == "normal")
        .expect("normal file");
    let (w, h, ch, data) = decode_exr_f32(&n_f.data).unwrap();
    assert_eq!((w, h, ch), (32, 32, 3));
    assert!(data.iter().all(|v| v.is_finite()));
}
