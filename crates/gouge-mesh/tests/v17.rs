//! v1.7.0 mesh tests: painted seams, multiple UV sets, smoothed tangent normals, cage
//! high-to-low baking, multi-scale maps and selective bakes.

use glam::Vec3;
use gouge_core::bake::decode_png_map;
use gouge_core::bake::{CageBakeOptions, NormalSpace, UvBakeOptions};
use gouge_core::select::SelectMode;
use gouge_core::{build_shape, SculptDoc, UvOptions};
use gouge_mesh::{
    bake_cage_maps, bake_uv_maps, extract_mesh, seam_segments, unwrap_mesh, unwrap_mesh_with_seams,
    CageHigh,
};

fn sphere(res: f32) -> (SculptDoc, gouge_mesh::Mesh) {
    let doc = SculptDoc::new("v17-mesh", build_shape("sphere", res).unwrap());
    let mesh = extract_mesh(&doc.volume);
    (doc, mesh)
}

fn file<'a>(files: &'a [gouge_core::BakeFile], map: &str) -> &'a gouge_core::BakeFile {
    files.iter().find(|f| f.map == map).unwrap_or_else(|| {
        panic!(
            "map '{map}' missing: {:?}",
            files.iter().map(|f| &f.map).collect::<Vec<_>>()
        )
    })
}

fn mean(v: &[u8]) -> f64 {
    v.iter().map(|&b| b as f64).sum::<f64>() / v.len().max(1) as f64
}

#[test]
fn painted_seams_cut_the_unwrap() {
    let (_doc, mesh) = sphere(24.0);
    let opts = UvOptions::default();
    let auto = unwrap_mesh(&mesh, &opts).unwrap();
    // A ring stroke around the equator should paint seam edges along the equator.
    let mut ring = Vec::new();
    for i in 0..=24 {
        let a = std::f32::consts::TAU * i as f32 / 24.0;
        ring.push(Vec3::new(a.cos() * 0.5, 0.0, a.sin() * 0.5));
    }
    let seams = seam_segments(&mesh, &ring, 0.08);
    assert!(
        seams.len() > 20,
        "equator ring picks seam edges: {}",
        seams.len()
    );
    for seg in &seams {
        assert!((Vec3::from_array(seg[0]).length() - 0.5).abs() < 0.15);
        assert!(
            seg[0][1].abs() < 0.2 || seg[1][1].abs() < 0.2,
            "edges hug the equator"
        );
    }
    let manual = unwrap_mesh_with_seams(&mesh, &opts, &seams).unwrap();
    assert!(manual.matches_mesh(mesh.positions.len(), mesh.triangle_count()));
    assert!(
        manual.islands.len() >= 2,
        "islands: {}",
        manual.islands.len()
    );
    assert_ne!(manual.uvs, auto.uvs, "painted seams change the layout");
    // Empty seam list equals the automatic unwrap.
    let same = unwrap_mesh_with_seams(&mesh, &opts, &[]).unwrap();
    assert_eq!(same.uvs, auto.uvs);
    // No seams from an empty stroke or a zero radius.
    assert!(seam_segments(&mesh, &[], 0.08).is_empty());
    assert!(seam_segments(&mesh, &ring, 0.0).is_empty());
}

#[test]
fn uv_bake_writes_multiscale_and_selective_maps() {
    // Use the head shape: it has concave creases and varying curvature, so the multi-scale
    // maps differ and AO is not uniformly open.
    let mut doc = SculptDoc::new("v17-mesh", build_shape("head", 24.0).unwrap());
    let mesh = extract_mesh(&doc.volume);
    let uv = unwrap_mesh(&mesh, &UvOptions::default()).unwrap();
    let mut opts = UvBakeOptions {
        resolution: 48,
        normal: true,
        ao: true,
        cavity: false,
        curvature: true,
        thickness: false,
        color: false,
        ao_wide: true,
        curvature_wide: true,
        ao_wide_radius_voxels: 48.0,
        curvature_wide_radius_voxels: 12.0,
        ..UvBakeOptions::default()
    };
    opts.validate().unwrap();
    let res = bake_uv_maps(&doc.volume, &mesh, &uv, &opts, &|_| {}).unwrap();
    assert_eq!(res.space, "uv");
    assert_eq!(res.files.len(), 5);
    let names: Vec<&str> = res.files.iter().map(|f| f.map.as_str()).collect();
    for n in ["normal", "ao", "curvature", "ao_wide", "curvature_wide"] {
        assert!(names.contains(&n), "{names:?}");
        assert_eq!(file(&res.files, n).file_name, format!("{n}.png"));
        assert_eq!(file(&res.files, n).width, 48);
    }
    // Wide maps use wider radii, so they differ from the base maps on a shape with creases.
    let ao = decode_png_map(&file(&res.files, "ao").data).unwrap().3;
    let ao_wide = decode_png_map(&file(&res.files, "ao_wide").data).unwrap().3;
    let curv = decode_png_map(&file(&res.files, "curvature").data)
        .unwrap()
        .3;
    let curv_wide = decode_png_map(&file(&res.files, "curvature_wide").data)
        .unwrap()
        .3;
    let mean_covered = |v: &[u8]| -> f64 {
        let nz: Vec<u8> = v.iter().copied().filter(|&b| b != 0).collect();
        mean(&nz)
    };
    assert!(mean_covered(&ao) > 120.0 && mean_covered(&ao_wide) > 120.0);
    assert_ne!(ao, ao_wide);
    assert_ne!(curv, curv_wide);
    let curv_min = curv
        .iter()
        .copied()
        .filter(|&b| b != 0)
        .min()
        .unwrap_or(255);
    let curv_max = curv.iter().copied().max().unwrap_or(0);
    assert!(
        curv_min < 124 && curv_max > 136,
        "curvature has range: min {curv_min}, max {curv_max}"
    );

    // Smoothed tangent normals: z near 1, x/y near 0.5 on a smooth sphere.
    let normal = decode_png_map(&file(&res.files, "normal").data).unwrap().3;
    assert!(normal.len() == 48 * 48 * 3);
    let covered: Vec<&[u8; 3]> = normal
        .as_chunks::<3>()
        .0
        .iter()
        .filter(|p| **p != [0, 0, 0])
        .collect();
    assert!(
        covered.len() > 500,
        "normal map has coverage: {}",
        covered.len()
    );
    let mean_z = covered.iter().map(|p| p[2] as f64 / 255.0).sum::<f64>() / covered.len() as f64;
    assert!(
        mean_z > 0.9,
        "tangent normals point out of the surface: {mean_z}"
    );

    // Selective bake: with no selection AO is neutral 1.0 and curvature is 0.5.
    opts.select_only = true;
    let empty = bake_uv_maps(&doc.volume, &mesh, &uv, &opts, &|_| {}).unwrap();
    let ao_sel = decode_png_map(&file(&empty.files, "ao").data).unwrap().3;
    let curv_sel = decode_png_map(&file(&empty.files, "curvature").data)
        .unwrap()
        .3;
    for &v in &ao_sel {
        assert!(v == 0 || v >= 254, "unselected AO stays open: {v}");
    }
    for &v in &curv_sel {
        assert!(
            v == 0 || (127..=129).contains(&v),
            "unselected curvature stays flat: {v}"
        );
    }
    assert!(ao_sel.iter().any(|&v| v >= 254 && v != 0));
    // Select the whole surface: the selective bake equals the full bake.
    doc.select_all().unwrap();
    let full_sel = bake_uv_maps(&doc.volume, &mesh, &uv, &opts, &|_| {}).unwrap();
    let ao_full = decode_png_map(&file(&full_sel.files, "ao").data).unwrap().3;
    assert_eq!(ao_full, ao);
    let curv_full = decode_png_map(&file(&full_sel.files, "curvature").data)
        .unwrap()
        .3;
    assert_eq!(curv_full, curv);

    // A lasso on the front touches only part of the surface.
    doc.clear_selection().unwrap();
    let mut loop_pts = Vec::new();
    for i in 0..10 {
        let a = std::f32::consts::TAU * i as f32 / 10.0;
        loop_pts.push(Vec3::new(a.cos() * 0.2, a.sin() * 0.2, 0.8));
    }
    doc.lasso_select(&loop_pts, SelectMode::Replace, 0.0)
        .unwrap();
    let partial = bake_uv_maps(&doc.volume, &mesh, &uv, &opts, &|_| {}).unwrap();
    let ao_part = decode_png_map(&file(&partial.files, "curvature").data)
        .unwrap()
        .3;
    let curv_part = ao_part;
    assert!(curv_part.iter().any(|&v| (127..=129).contains(&v)));
    assert!(
        curv_part.iter().zip(curv_sel.iter()).any(|(a, b)| a != b),
        "inside the lasso curvature is baked"
    );
}

#[test]
fn cage_bake_transfers_high_detail_to_the_low_mesh() {
    let (_low_doc, low_mesh) = sphere(24.0);
    let (_high_doc, high_mesh) = sphere(48.0);
    let high_doc = SculptDoc::new("v17-high", build_shape("sphere", 48.0).unwrap());
    let uv = unwrap_mesh(&low_mesh, &UvOptions::default()).unwrap();
    let opts = CageBakeOptions {
        resolution: 48,
        envelope: 0.06,
        normal: true,
        ao: true,
        curvature: true,
        ..CageBakeOptions::default()
    };
    opts.validate().unwrap();
    let res = bake_cage_maps(
        &low_mesh,
        &uv,
        CageHigh::Volume(&high_doc.volume),
        &opts,
        &|_| {},
    )
    .unwrap();
    assert_eq!(res.space, "cage");
    assert_eq!(res.normal_space, "tangent");
    assert_eq!(res.files.len(), 3);
    assert!(res.coverage > 0.2, "coverage {}", res.coverage);
    let normal = decode_png_map(&file(&res.files, "normal").data).unwrap().3;
    let covered: Vec<&[u8; 3]> = normal
        .as_chunks::<3>()
        .0
        .iter()
        .filter(|p| **p != [0, 0, 0])
        .collect();
    assert!(!covered.is_empty());
    let deviating = covered
        .iter()
        .filter(|p| {
            (p[0] as i32 - 128).abs() > 8
                || (p[1] as i32 - 128).abs() > 8
                || (p[2] as i32 - 255).abs() > 12
        })
        .count();
    assert!(
        deviating > 0,
        "high-to-low normals carry detail or curvature deviation"
    );
    let ao = decode_png_map(&file(&res.files, "ao").data).unwrap().3;
    let curv = decode_png_map(&file(&res.files, "curvature").data)
        .unwrap()
        .3;
    let ao_vals: Vec<u8> = ao.into_iter().filter(|&v| v != 0).collect();
    let curv_vals: Vec<u8> = curv.into_iter().filter(|&v| v != 0).collect();
    assert!(!ao_vals.is_empty() && mean(&ao_vals) > 120.0);
    assert!(!curv_vals.is_empty() && mean(&curv_vals) > 60.0);

    // A separate high mesh supports the normal map only.
    let normal_only = CageBakeOptions {
        ao: false,
        curvature: false,
        ..opts.clone()
    };
    let mesh_res = bake_cage_maps(
        &low_mesh,
        &uv,
        CageHigh::Mesh(&high_mesh),
        &normal_only,
        &|_| {},
    )
    .unwrap();
    assert_eq!(mesh_res.files.len(), 1);
    assert_eq!(mesh_res.files[0].map, "normal");
    assert!(mesh_res.coverage > 0.2);
    let err =
        bake_cage_maps(&low_mesh, &uv, CageHigh::Mesh(&high_mesh), &opts, &|_| {}).unwrap_err();
    assert!(err.contains("normal map only"), "{err}");

    // Option errors are clear.
    let bad = CageBakeOptions {
        envelope: 9.0,
        ..opts.clone()
    };
    assert!(bake_cage_maps(&low_mesh, &uv, CageHigh::Mesh(&high_mesh), &bad, &|_| {}).is_err());
    let bad_uv = UvOptions {
        angle_deg: 60.0,
        ..UvOptions::default()
    };
    let _ = bad_uv;
    // A layout built for another mesh is refused.
    let small = gouge_mesh::extract_mesh(&build_shape("sphere", 12.0).unwrap());
    let small_uv = unwrap_mesh(&small, &UvOptions::default()).unwrap();
    let err = bake_cage_maps(
        &low_mesh,
        &small_uv,
        CageHigh::Mesh(&high_mesh),
        &normal_only,
        &|_| {},
    );
    assert!(err.is_err());
    let _ = NormalSpace::Tangent;
}
