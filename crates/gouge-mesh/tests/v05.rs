//! v0.5.0 mesh tests: vertex attributes on extraction, view modes, colour in export,
//! decimation and retopology, split colour transfer.

use glam::Vec3;
use gouge_core::build_shape;
use gouge_core::doc::SculptDoc;
use gouge_mesh::{
    decimate_mesh, extract_doc_mesh, extract_mesh, obj_string, obj_string_quads, retopo_volume,
    split_by_polygroup, view_colors, write_ply, RetopoOptions,
};

fn painted_doc() -> SculptDoc {
    let mut doc = SculptDoc::new("paint", build_shape("sphere", 32.0).unwrap());
    let hit = doc
        .volume
        .raycast(Vec3::new(5.0, 0.0, 0.0), Vec3::new(-1.0, 0.0, 0.0), 50.0)
        .unwrap()
        .1;
    doc.paint_color(&[hit], 0.2, [0.9, 0.1, 0.1], 1.0).unwrap();
    doc
}

#[test]
fn extraction_carries_colour_mask_and_polygroup_attributes() {
    let mut doc = SculptDoc::new("attrs", build_shape("sphere", 32.0).unwrap());
    let hit = doc
        .volume
        .raycast(Vec3::new(5.0, 0.0, 0.0), Vec3::new(-1.0, 0.0, 0.0), 50.0)
        .unwrap()
        .1;
    // Unpainted, unmasked, ungrouped: attributes are None so export is unchanged.
    let plain = extract_mesh(&doc.volume);
    assert!(plain.colors.is_none() && plain.masks.is_none() && plain.groups.is_none());
    assert!(view_colors(&plain, "clay").unwrap().is_none());

    doc.paint_color(&[hit], 0.2, [0.9, 0.1, 0.1], 1.0).unwrap();
    doc.paint_group(&[hit], 0.2, 2).unwrap();
    doc.mask_by_group(2, false).unwrap();
    let mesh = extract_mesh(&doc.volume);
    let n = mesh.positions.len();
    let colors = mesh.colors.as_ref().expect("colours");
    let masks = mesh.masks.as_ref().expect("masks");
    let groups = mesh.groups.as_ref().expect("groups");
    assert_eq!(colors.len(), n);
    assert_eq!(masks.len(), n);
    assert_eq!(groups.len(), n);
    // Vertices in group 2 are painted red and masked.
    let mut red = 0;
    let mut masked = 0;
    let mut grouped = 0;
    for i in 0..n {
        if groups[i] == 2 {
            grouped += 1;
            assert!(masks[i] > 0.5);
            if colors[i][0] > 0.75 && colors[i][1] < 0.4 {
                red += 1;
            }
        }
        if masks[i] > 0.5 {
            masked += 1;
        }
    }
    assert!(
        grouped > 5 && red > 3 && masked > 5,
        "grouped {grouped} red {red} masked {masked}"
    );

    // View modes: painted uses polypaint, mask overlays blue, polygroup uses palette colours.
    let painted = view_colors(&mesh, "painted").unwrap().unwrap();
    assert_eq!(painted.len(), n);
    let masked_view = view_colors(&mesh, "mask").unwrap().unwrap();
    let mut blue = 0;
    for (i, c) in masked_view.iter().enumerate() {
        if masks[i] > 0.5 && c[2] > c[0] + 0.15 {
            blue += 1;
        }
    }
    assert!(blue > 5, "masked vertices are blue in mask view: {blue}");
    let groups_view = view_colors(&mesh, "polygroup").unwrap().unwrap();
    let g2 = groups_view
        .iter()
        .enumerate()
        .find(|(i, _)| groups[*i] == 2)
        .map(|(_, c)| *c)
        .unwrap();
    assert!(g2 != gouge_core::PAINT_BASE);
    assert!(view_colors(&mesh, "bogus").is_err());

    // Decimation carries the attributes across collapses.
    let (dec, stats) = decimate_mesh(&mesh, 0.5);
    assert!(stats.after_triangles < stats.before_triangles);
    let dn = dec.positions.len();
    assert_eq!(dec.colors.as_ref().map(|c| c.len()), Some(dn));
    assert_eq!(dec.masks.as_ref().map(|c| c.len()), Some(dn));
    assert_eq!(dec.groups.as_ref().map(|c| c.len()), Some(dn));
    assert!(dec
        .colors
        .as_ref()
        .unwrap()
        .iter()
        .any(|c| c[0] > 0.7 && c[1] < 0.25));

    // Retopology carries polypaint: output vertices sample the source level colour.
    let doc = painted_doc();
    let res = retopo_volume(
        &doc.volume,
        &RetopoOptions {
            target_quads: 400,
            guides: Vec::new(),
            curvature: 0.5,
            loops: true,
        },
    )
    .unwrap();
    let rc = res.mesh.colors.as_ref().expect("retopo colours");
    assert_eq!(rc.len(), res.mesh.positions.len());
    let best = rc
        .iter()
        .map(|c| c[0] - c[1])
        .fold(f32::NEG_INFINITY, f32::max);
    assert!(
        best > 0.35,
        "retopo vertices near the painted patch keep a red bias (best redness {best:.3})"
    );
    let rview = view_colors(&res.mesh, "painted").unwrap().unwrap();
    assert_eq!(rview.len(), rc.len());
}

#[test]
fn export_writes_vertex_colour_where_supported_and_split_keeps_paint() {
    let dir = std::env::temp_dir().join(format!("gouge-mesh-v05-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut doc = painted_doc();
    let hit = doc
        .volume
        .raycast(Vec3::new(5.0, 0.0, 0.0), Vec3::new(-1.0, 0.0, 0.0), 50.0)
        .unwrap()
        .1;
    doc.paint_group(&[hit], 0.2, 1).unwrap();
    let mesh = extract_doc_mesh(&doc, false);

    // OBJ: vertices carry "v x y z r g b" with 6 numbers.
    let obj = obj_string(&mesh, true);
    let colored = obj
        .lines()
        .filter(|l| l.starts_with("v ") && l.split_whitespace().count() == 7)
        .count();
    assert_eq!(colored, mesh.vertex_count());
    let obj_quads = obj_string_quads(&mesh, true, true);
    assert!(obj_quads
        .lines()
        .any(|l| l.starts_with("v ") && l.split_whitespace().count() == 7));

    // PLY: header has uchar RGB properties when colour is present.
    let ply = dir.join("c.ply");
    write_ply(&ply, &mesh).unwrap();
    let bytes = std::fs::read(&ply).unwrap();
    let header_end = bytes
        .windows(11)
        .position(|w| w == b"end_header\n")
        .expect("ply header");
    let header = String::from_utf8_lossy(&bytes[..header_end]);
    assert!(header.contains("property uchar red"));
    assert!(header.contains("property uchar green"));
    assert!(header.contains("property uchar blue"));

    // Unpainted mesh: OBJ stays plain and PLY has no colour properties.
    let plain = extract_mesh(&build_shape("sphere", 24.0).unwrap());
    let plain_obj = obj_string(&plain, true);
    assert!(plain_obj
        .lines()
        .filter(|l| l.starts_with("v "))
        .all(|l| l.split_whitespace().count() == 4));
    let ply2 = dir.join("plain.ply");
    write_ply(&ply2, &plain).unwrap();
    let b2 = std::fs::read(&ply2).unwrap();
    let he = b2.windows(11).position(|w| w == b"end_header\n").unwrap();
    assert!(!String::from_utf8_lossy(&b2[..he]).contains("property uchar red"));

    // Split by polygroup keeps polypaint on both parts.
    let res = split_by_polygroup(&mut doc, 1).unwrap();
    assert!(res.new_triangles > 0);
    let mut doc_parts = doc.subtools_info();
    assert_eq!(doc_parts.count, 2);
    doc_parts = doc.subtools_info();
    let active = doc_parts.active;
    assert!(doc.volume.color_block_count() > 0, "source keeps paint");
    doc.switch_subtool(1).unwrap();
    assert!(doc.volume.color_block_count() > 0, "split part gets paint");
    let _ = active;

    let _ = std::fs::remove_dir_all(&dir);
}
