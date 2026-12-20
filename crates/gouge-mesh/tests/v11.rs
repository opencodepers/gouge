//! v1.1.0 mesh tests: per-subtool material slots on merged extraction.

use gouge_core::{build_shape, SculptDoc};
use gouge_mesh::{extract_doc_mesh, extract_doc_mesh_materials, material_index};

#[test]
fn material_index_maps_names_and_unknown_to_clay() {
    assert_eq!(material_index("clay"), 0);
    assert_eq!(material_index("stone"), 1);
    assert_eq!(material_index("terracotta"), 2);
    assert_eq!(material_index("graphite"), 3);
    assert_eq!(material_index("unknown"), 0);
    assert_eq!(material_index(""), 0);
}

#[test]
fn merged_extraction_carries_per_vertex_material_slots() {
    let mut doc = SculptDoc::new("mat", build_shape("sphere", 20.0).unwrap());
    doc.add_subtool("orb", build_shape("sphere", 20.0).unwrap(), "stone")
        .unwrap();

    let (mesh, slots) = extract_doc_mesh_materials(&doc);
    assert!(!slots.is_empty());
    assert_eq!(slots.len(), mesh.positions.len());
    let clay = slots.iter().filter(|&&s| s == 0).count();
    let stone = slots.iter().filter(|&&s| s == 1).count();
    assert_eq!(clay + stone, slots.len(), "only clay and stone slots");
    assert!(clay > 0 && stone > 0, "both subtools contribute vertices");

    // The geometry is the same as the plain merged extraction.
    let merged = extract_doc_mesh(&doc, true);
    assert_eq!(merged.positions, mesh.positions);
    assert_eq!(merged.indices, mesh.indices);

    // A hidden subtool contributes no vertices and no slots.
    doc.set_subtool_visible(1, false).unwrap();
    let (hidden_mesh, hidden_slots) = extract_doc_mesh_materials(&doc);
    assert_eq!(hidden_slots.len(), hidden_mesh.positions.len());
    assert!(hidden_slots.iter().all(|&s| s == 0));
    assert_eq!(hidden_slots.len(), clay);
    assert!(hidden_mesh.positions.len() < mesh.positions.len());

    // Changing the materials changes the slots.
    doc.set_subtool_visible(1, true).unwrap();
    doc.set_subtool_material(0, "graphite").unwrap();
    doc.set_subtool_material(1, "terracotta").unwrap();
    let (_, slots) = extract_doc_mesh_materials(&doc);
    assert!(slots.contains(&3), "base is graphite");
    assert!(slots.contains(&2), "orb is terracotta");
    assert!(!slots.contains(&0), "no clay slot remains");
}
