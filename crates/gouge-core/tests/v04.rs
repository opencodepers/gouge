//! v0.4.0 tests: polygroups, mask ops, subtools and format v3 persistence.

use glam::Vec3;
use gouge_core::doc::RemeshOptions;
use gouge_core::{build_shape, fileio, load_doc, save_doc, SculptDoc};

fn tmp(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("gouge-v04-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn surface_hit(doc: &SculptDoc) -> Vec3 {
    doc.volume
        .raycast(Vec3::new(5.0, 0.0, 0.0), Vec3::new(-1.0, 0.0, 0.0), 50.0)
        .expect("sphere hit")
        .1
}

#[test]
fn polygroups_mask_save_load_levels_and_remesh() {
    let dir = tmp("groups");
    let path = dir.join("groups.gouge");
    let mut doc = SculptDoc::new("groups", build_shape("sphere", 32.0).unwrap());
    let hit = surface_hit(&doc);
    let filled = doc.fill_group(hit, 1).unwrap();
    assert!(filled.cells > 100 && filled.group == 1);
    let painted = doc
        .paint_group(&[hit, hit + Vec3::new(0.0, 0.1, 0.0)], 0.15, 2)
        .unwrap();
    assert!(painted.cells > 0);
    let info = doc.groups_info();
    assert_eq!(info.len(), 2);
    assert!(info
        .iter()
        .any(|g| g.group == 2 && g.cells == painted.cells));
    assert!(
        doc.paint_group(&[hit], 0.1, 0).is_err(),
        "group 0 is rejected"
    );

    let mask = doc.mask_by_group(2, false).unwrap();
    assert!(mask.protected_cells > 0 && mask.mask_blocks > 0);
    let inverted = doc.invert_mask().unwrap();
    assert!(inverted.protected_cells > mask.protected_cells);
    let inv_mask = doc.mask_by_group(2, true).unwrap();
    assert_eq!(inv_mask.protected_cells, inverted.protected_cells);
    let grown = doc.grow_mask(1).unwrap();
    assert!(grown.protected_cells >= inv_mask.protected_cells);
    let shrunk = doc.shrink_mask(1).unwrap();
    assert!(shrunk.protected_cells <= grown.protected_cells);
    let cleared = doc.clear_mask().unwrap();
    assert_eq!(cleared.protected_cells, 0);

    // Save and load keeps polygroups and masks (format v5 since v1.0.0).
    doc.mask_by_group(2, false).unwrap();
    let bytes = save_doc(&doc, &path).unwrap();
    assert!(bytes > 0);
    let loaded = load_doc(&path).unwrap();
    assert_eq!(loaded.groups_info(), doc.groups_info());
    assert_eq!(
        loaded.volume.stats().mask_blocks,
        doc.volume.stats().mask_blocks
    );
    assert_eq!(fileio::FORMAT_VERSION, 12);

    // Polygroups survive level switches; the new level starts empty.
    doc.subdivide().unwrap();
    assert!(
        doc.groups_info().is_empty(),
        "new level starts without polygroups"
    );
    assert_eq!(doc.volume.stats().mask_blocks, 0);
    doc.set_level(0).unwrap();
    assert_eq!(doc.groups_info(), info);
    assert!(doc.volume.stats().mask_blocks > 0);
    doc.set_level(1).unwrap();

    // Remesh keeps polygroups and masks on the remeshed level; undo brings the old grid back.
    doc.set_level(0).unwrap();
    let opts = RemeshOptions {
        res: Some(40.0),
        ..RemeshOptions::default()
    };
    let stats = doc.remesh_with(&opts).unwrap();
    assert_eq!(stats.removed_higher_levels, 0);
    assert_eq!(stats.higher_levels_kept, 1);
    assert!(stats.groups_kept > 0 && stats.masks_kept > 0);
    assert!(!doc.groups_info().is_empty(), "polygroups survive remesh");
    assert!(doc.volume.stats().mask_blocks > 0, "mask survives remesh");
    doc.undo().expect("undo remesh");
    assert_eq!(doc.groups_info(), info);
    assert!(doc.volume.stats().mask_blocks > 0);

    // Clear groups is undoable too.
    let n = doc.groups_info().len();
    doc.clear_groups().unwrap();
    assert!(doc.groups_info().is_empty());
    doc.undo().unwrap();
    assert_eq!(doc.groups_info().len(), n);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn subtools_lifecycle_undo_and_persistence() {
    let dir = tmp("subtools");
    let path = dir.join("subs.gouge");
    let mut doc = SculptDoc::new("multi", build_shape("sphere", 24.0).unwrap());
    let base_blocks = doc.volume.stats().active_blocks;
    let info = doc
        .add_subtool("part b", build_shape("cube", 32.0).unwrap(), "stone")
        .unwrap();
    assert_eq!(info.count, 2);
    assert_eq!(info.active, 1);
    assert_eq!(info.subtools[1].name, "part b");
    assert_eq!(info.subtools[1].res, 32.0);
    assert_eq!(info.subtools[1].material, "stone");
    assert_eq!(
        info.subtools[0].res, 24.0,
        "first subtool keeps its own resolution"
    );

    doc.rename_subtool(1, "renamed").unwrap();
    doc.set_subtool_visible(1, false).unwrap();
    doc.set_subtool_material(1, "graphite").unwrap();
    let dup = doc.duplicate_subtool().unwrap();
    assert_eq!(dup.count, 3);
    assert_eq!(dup.active, 2);
    assert_eq!(dup.subtools[2].name, "renamed copy");
    assert_eq!(dup.subtools[2].material, "graphite");

    doc.switch_subtool(0).unwrap();
    assert_eq!(doc.volume.res, 24.0);
    assert_eq!(doc.volume.stats().active_blocks, base_blocks);

    // Save/load keeps every subtool, its level stack, visibility and material.
    save_doc(&doc, &path).unwrap();
    let mut loaded = load_doc(&path).unwrap();
    let a = doc.subtools_info();
    let b = loaded.subtools_info();
    assert_eq!(a.count, b.count);
    assert_eq!(a.active, b.active);
    for (x, y) in a.subtools.iter().zip(b.subtools.iter()) {
        assert_eq!(x.name, y.name);
        assert_eq!(x.res, y.res);
        assert_eq!(x.visible, y.visible);
        assert_eq!(x.material, y.material);
        assert_eq!(x.active_blocks, y.active_blocks);
    }

    // Merge the hidden copy (index 2) into active (index 0): union on the active level, source removed.
    loaded.switch_subtool(0).unwrap();
    let before_blocks = loaded.volume.stats().active_blocks;
    let merged = loaded.merge_subtool(2).unwrap();
    assert!(merged.removed_subtool);
    assert_eq!(merged.source, "renamed copy");
    assert_eq!(merged.target, "base");
    assert_eq!(merged.target_res, 24.0);
    assert!(
        merged.source_resampled,
        "the 32 v/unit copy is resampled to 24 v/unit"
    );
    assert!(
        loaded.volume.stats().active_blocks > before_blocks,
        "the resampled cube adds surface blocks to the sphere"
    );
    assert_eq!(loaded.subtools_info().count, 2);

    // Undo restores the merged subtool list.
    loaded.undo().unwrap();
    assert_eq!(loaded.subtools_info().count, 3);

    // A cube merged into a sphere grows the occupied blocks.
    loaded.switch_subtool(1).unwrap();
    loaded.set_subtool_visible(1, true).unwrap();
    loaded.switch_subtool(0).unwrap();
    let sphere_blocks = loaded.volume.stats().active_blocks;
    let m = loaded.merge_subtool(1).unwrap();
    assert!(
        m.source_resampled,
        "32 v/unit source is resampled to 24 v/unit"
    );
    assert!(loaded.volume.stats().active_blocks > sphere_blocks);
    assert_eq!(loaded.subtools_info().count, 2);

    // Remove is undoable; the last subtool cannot be removed.
    loaded.remove_subtool(1).unwrap();
    assert_eq!(loaded.subtools_info().count, 1);
    assert!(loaded.remove_subtool(0).is_err());
    loaded.undo().unwrap();
    assert_eq!(loaded.subtools_info().count, 2);

    // Switching to a subtool after undo still works.
    loaded.switch_subtool(1).unwrap();
    assert_eq!(loaded.active_subtool(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}
