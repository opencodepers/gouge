//! v1.0.0 tests: morph layers, format v5, remesh keeping higher levels and attributes,
//! and the changed-block multires propagation.

use glam::Vec3;
use gouge_core::brush::{BrushKind, BrushParams, Falloff};
use gouge_core::doc::{RemeshOptions, SculptDoc};
use gouge_core::remesh::{propagate_delta, propagate_delta_changed};
use gouge_core::volume::BCoord;
use gouge_core::{build_shape, fileio, load_doc, save_doc, Volume};
use std::path::PathBuf;

fn tmp(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("gouge-core-v10-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn field_eq(a: &Volume, b: &Volume) -> bool {
    if a.res != b.res || a.origin != b.origin {
        return false;
    }
    let mut coords: Vec<BCoord> = a.active_coords();
    coords.extend(b.active_coords());
    for ((x, y), ranges) in a.solid_columns().into_iter().chain(b.solid_columns()) {
        for (lo, hi) in ranges {
            for z in lo..hi {
                coords.push([x, y, z]);
            }
        }
    }
    coords.sort_unstable();
    coords.dedup();
    coords
        .iter()
        .all(|&c| a.block_values_at(c) == b.block_values_at(c))
}

fn field_close(a: &Volume, b: &Volume, eps: f32) -> bool {
    if a.res != b.res || a.origin != b.origin {
        return false;
    }
    let mut coords: Vec<BCoord> = a.active_coords();
    coords.extend(b.active_coords());
    for ((x, y), ranges) in a.solid_columns().into_iter().chain(b.solid_columns()) {
        for (lo, hi) in ranges {
            for z in lo..hi {
                coords.push([x, y, z]);
            }
        }
    }
    coords.sort_unstable();
    coords.dedup();
    coords.iter().all(|&c| {
        let x = a.block_values_at(c);
        let y = b.block_values_at(c);
        x.iter().zip(y.iter()).all(|(p, q)| (p - q).abs() <= eps)
    })
}

fn hit_of(vol: &Volume, dir: Vec3, from: Vec3) -> Vec3 {
    vol.raycast(from, dir, 50.0).expect("ray hit").1
}

fn params() -> BrushParams {
    BrushParams {
        kind: BrushKind::Draw,
        radius: 0.2,
        strength: 0.5,
        falloff: Falloff::Smooth,
        spacing: 0.25,
        symmetry_x: false,
        ..Default::default()
    }
}

#[test]
fn layers_record_strokes_scale_mute_bake_remove_and_save_v5() {
    let dir = tmp("layers");
    let path = dir.join("layers.gouge");
    let mut doc = SculptDoc::new("layers", build_shape("sphere", 20.0).unwrap());
    let hit = hit_of(
        &doc.volume,
        Vec3::new(-1.0, 0.0, 0.0),
        Vec3::new(5.0, 0.0, 0.0),
    );
    let before = doc.volume.clone();
    assert!(doc.layers_info().layers.is_empty());
    assert_eq!(doc.layers_info().active_layer, None);

    // Add a layer: it is empty, selected and records strokes on the active level.
    let info = doc.add_layer("bump").unwrap();
    assert_eq!(info.layers.len(), 1);
    assert_eq!(info.active_layer, Some(0));
    let l = &info.layers[0];
    assert!(l.selected && l.recording && l.on_active_level);
    assert_eq!((l.level, l.strength, l.muted, l.blocks), (0, 1.0, false, 0));

    // A stroke on the layer is recorded as deltas and leaves the undo stack with one entry.
    let depth = doc.undo_depth();
    doc.apply_stroke(&params(), &[hit, hit + Vec3::new(0.0, 0.0, 0.12)])
        .unwrap();
    assert_eq!(doc.undo_depth(), depth + 1);
    let info = doc.layers_info();
    assert!(info.layers[0].blocks > 0, "layer recorded delta blocks");
    let with_layer = doc.volume.clone();
    assert!(
        !field_close(&with_layer, &before, 1e-4),
        "layer changes the field"
    );

    // Muting takes the layer out of the evaluated level exactly.
    doc.set_layer_muted(0, true).unwrap();
    assert!(
        field_close(&doc.volume, &before, 1e-4),
        "muted layer leaves base"
    );
    assert!(doc.layers_info().layers[0].muted);
    // A muted layer does not record: a stroke then edits the base field.
    let blocks = doc.layers_info().layers[0].blocks;
    doc.apply_stroke(&params(), &[hit]).unwrap();
    assert_eq!(doc.layers_info().layers[0].blocks, blocks);
    doc.undo().unwrap();
    doc.set_layer_muted(0, false).unwrap();
    assert!(
        field_close(&doc.volume, &with_layer, 1e-4),
        "unmute restores layer"
    );

    // Strength: 0 turns the layer off, 0.5 scales it, -1 inverts it, 1 restores it.
    doc.set_layer_strength(0, 0.0).unwrap();
    assert!(
        field_close(&doc.volume, &before, 1e-4),
        "strength 0 leaves base"
    );
    doc.set_layer_strength(0, 0.5).unwrap();
    assert!(!field_close(&doc.volume, &with_layer, 1e-4));
    assert!(!field_close(&doc.volume, &before, 1e-4));
    doc.set_layer_strength(0, -1.0).unwrap();
    assert!(!field_close(&doc.volume, &with_layer, 1e-4));
    assert!(doc.set_layer_strength(0, 2.0).is_err());
    assert!(doc.set_layer_strength(0, f32::NAN).is_err());
    doc.set_layer_strength(0, 1.0).unwrap();
    assert!(field_close(&doc.volume, &with_layer, 1e-4));
    assert_eq!(doc.layers_info().layers[0].strength, 1.0);

    // Undo and redo walk the layer edits.
    doc.undo().unwrap();
    assert_eq!(doc.layers_info().layers[0].strength, -1.0);
    doc.redo().unwrap();
    assert_eq!(doc.layers_info().layers[0].strength, 1.0);
    assert!(field_close(&doc.volume, &with_layer, 1e-4));

    // Bake: the visible effect becomes base and the layer goes away; undo brings it back.
    let before_bake = doc.volume.clone();
    let info = doc.bake_layer(0).unwrap();
    assert!(info.layers.is_empty());
    assert_eq!(info.active_layer, None);
    assert!(
        field_close(&doc.volume, &before_bake, 1e-4),
        "bake keeps the shape"
    );
    doc.undo().unwrap();
    assert_eq!(doc.layers_info().layers.len(), 1);
    assert!(field_close(&doc.volume, &with_layer, 1e-4));
    doc.redo().unwrap();
    assert!(doc.layers_info().layers.is_empty());
    doc.undo().unwrap();

    // Selecting no layer sends strokes to the base field; a second layer records again.
    let info = doc.add_layer("").unwrap();
    assert_eq!(info.layers[1].name, "layer 2");
    assert_eq!(info.active_layer, Some(1));
    doc.select_layer(None).unwrap();
    let base_before = doc.volume.clone();
    doc.apply_stroke(&params(), &[hit + Vec3::new(0.0, 0.15, 0.0)])
        .unwrap();
    assert_eq!(doc.layers_info().layers[1].blocks, 0);
    assert!(!field_close(&doc.volume, &base_before, 1e-4));
    assert!(doc.select_layer(Some(9)).is_err());

    doc.select_layer(Some(1)).unwrap();
    doc.apply_stroke(&params(), &[hit + Vec3::new(0.0, -0.15, 0.0)])
        .unwrap();
    assert!(doc.layers_info().layers[1].blocks > 0);
    let second_blocks = doc.layers_info().layers[1].blocks;
    doc.undo().unwrap();
    assert_eq!(doc.layers_info().layers[1].blocks, 0);
    doc.redo().unwrap();
    assert_eq!(doc.layers_info().layers[1].blocks, second_blocks);

    // Remove takes the effect out and fixes the selection; undo restores both.
    let with_two = doc.volume.clone();
    let info = doc.remove_layer(1).unwrap();
    assert_eq!(info.layers.len(), 1);
    assert_eq!(info.active_layer, None);
    assert!(!field_close(&doc.volume, &with_two, 1e-4));
    assert!(doc.remove_layer(5).is_err());
    doc.undo().unwrap();
    assert_eq!(doc.layers_info().layers.len(), 2);
    assert!(field_close(&doc.volume, &with_two, 1e-4));

    // Save and load in format v5 keeps layers, selection and the evaluated field.
    let bytes = save_doc(&doc, &path).unwrap();
    assert!(bytes > 0);
    assert_eq!(fileio::FORMAT_VERSION, 12);
    let loaded = load_doc(&path).unwrap();
    assert_eq!(
        serde_json::to_value(loaded.layers_info()).unwrap(),
        serde_json::to_value(doc.layers_info()).unwrap()
    );
    assert!(field_close(&loaded.volume, &doc.volume, 1e-4));
    // Editing the loaded layer still works.
    let mut loaded = loaded;
    loaded.select_layer(Some(0)).unwrap();
    loaded.set_layer_strength(0, -0.5).unwrap();
    assert!(!field_close(&loaded.volume, &doc.volume, 1e-4));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn layers_are_level_local_and_pruned_with_their_level() {
    let mut doc = SculptDoc::new("levels", build_shape("sphere", 16.0).unwrap());
    let hit = hit_of(
        &doc.volume,
        Vec3::new(-1.0, 0.0, 0.0),
        Vec3::new(5.0, 0.0, 0.0),
    );
    doc.add_layer("low").unwrap();
    doc.apply_stroke(&params(), &[hit]).unwrap();
    let low_blocks = doc.layers_info().layers[0].blocks;
    assert!(low_blocks > 0);

    // Subdivide: the new level is active, the layer stays on level 0 (not recording).
    doc.subdivide().unwrap();
    let top = doc.active_level();
    assert_eq!(top, 1);
    let info = doc.layers_info();
    assert_eq!(info.layers.len(), 1);
    assert_eq!(info.layers[0].level, 0);
    assert!(!info.layers[0].on_active_level);
    assert!(!info.layers[0].recording);
    // A stroke on the top level edits the base field, not the level-0 layer (no propagation).
    let top_before = doc.volume.clone();
    doc.apply_stroke(&params(), &[hit]).unwrap();
    assert_eq!(doc.layers_info().layers[0].blocks, low_blocks);
    assert!(!field_eq(&doc.volume, &top_before));

    // A layer on the top level records there; lowering and deleting higher levels drops it.
    doc.add_layer("high").unwrap();
    doc.apply_stroke(&params(), &[hit + Vec3::new(0.0, 0.1, 0.0)])
        .unwrap();
    assert!(doc.layers_info().layers[1].blocks > 0);
    doc.set_level(0).unwrap();
    doc.delete_higher_levels().unwrap();
    let info = doc.layers_info();
    assert_eq!(
        info.layers.len(),
        1,
        "top-level layer dropped with its level"
    );
    assert_eq!(info.layers[0].name, "low");
    // Undo restores the level and both layers.
    doc.undo().unwrap();
    assert_eq!(doc.layers_info().layers.len(), 2);
    assert_eq!(doc.levels_info().count, 2);
    // Deleting higher levels again drops only the top layer; the low layer is still active-able.
    doc.delete_higher_levels().unwrap();
    doc.select_layer(Some(0)).unwrap();
    assert!(doc.layers_info().layers[0].recording);
}

#[test]
fn remesh_keeps_higher_levels_masks_groups_colour_and_undo_redo() {
    let mut doc = SculptDoc::new("remesh", build_shape("sphere", 24.0).unwrap());
    let hit = hit_of(
        &doc.volume,
        Vec3::new(-1.0, 0.0, 0.0),
        Vec3::new(5.0, 0.0, 0.0),
    );
    doc.paint_group(
        &[
            hit,
            hit + Vec3::new(0.0, 0.2, 0.0),
            hit + Vec3::new(0.0, -0.2, 0.0),
        ],
        0.3,
        2,
    )
    .unwrap();
    doc.paint_color(&[hit], 0.25, [0.9, 0.1, 0.1], 1.0).unwrap();
    doc.mask_by_group(2, false).unwrap();
    let groups_before = doc.groups_info();
    assert!(!groups_before.is_empty());

    // Detail on a higher level.
    doc.subdivide().unwrap();
    let top = doc.active_level();
    let detail = BrushParams {
        kind: BrushKind::Inflate,
        radius: 0.18,
        strength: 0.8,
        ..Default::default()
    };
    doc.apply_stroke(&detail, &[hit, hit + Vec3::new(0.0, 0.05, 0.1)])
        .unwrap();
    let top_before = doc.volume.clone();
    let top_value = top_before.sample_world(hit);
    let top_blocks = top_before.stats().active_blocks;
    assert!(top_blocks > 0);

    // Remesh the base level to a new resolution.
    doc.set_level(0).unwrap();
    let base_before = doc.volume.clone();
    let stats = doc
        .remesh_with(&RemeshOptions {
            res: Some(30.0),
            ..RemeshOptions::default()
        })
        .unwrap();
    assert_eq!(stats.removed_higher_levels, 0);
    assert_eq!(stats.higher_levels_kept, 1);
    assert!(stats.masks_kept > 0, "mask blocks kept");
    assert!(stats.groups_kept > 0, "group blocks kept");
    assert!(stats.colors_kept > 0, "colour blocks kept");
    assert_eq!(doc.levels_info().count, 2, "higher level is kept");
    assert!(!doc.groups_info().is_empty(), "polygroups survive remesh");
    assert!(doc.volume.stats().mask_blocks > 0);
    assert!(doc.volume.stats().color_blocks > 0);
    // The higher level still holds its own detail and received the base change.
    let top_after = doc.subtool_snapshot(0).unwrap().levels[top].clone();
    assert!(top_after.stats().active_blocks > 0);
    let top_value_after = top_after.sample_world(hit);
    assert!(
        (top_value_after - top_value).abs() < 0.75,
        "detail kept on the higher level ({top_value} -> {top_value_after})"
    );

    // Undo restores the old grid, the higher level and the attributes; redo keeps them again.
    doc.undo().unwrap();
    assert_eq!(doc.levels_info().count, 2);
    assert_eq!(doc.groups_info(), groups_before);
    assert!(field_eq(&doc.volume, &base_before));
    let top_undo = doc.subtool_snapshot(0).unwrap().levels[top].clone();
    assert!(field_eq(&top_undo, &top_before));
    doc.redo().unwrap();
    assert_eq!(doc.levels_info().count, 2);
    assert!(!doc.groups_info().is_empty());
    assert!(doc.volume.stats().mask_blocks > 0);
}

#[test]
fn remesh_drops_layers_on_the_remeshed_grid() {
    let mut doc = SculptDoc::new("rl", build_shape("sphere", 16.0).unwrap());
    let hit = hit_of(
        &doc.volume,
        Vec3::new(-1.0, 0.0, 0.0),
        Vec3::new(5.0, 0.0, 0.0),
    );
    doc.add_layer("bump").unwrap();
    doc.apply_stroke(&params(), &[hit]).unwrap();
    let layers_before = doc.layers_info();
    assert_eq!(layers_before.layers.len(), 1);
    doc.remesh_with(&RemeshOptions {
        res: Some(20.0),
        ..RemeshOptions::default()
    })
    .unwrap();
    assert!(doc.layers_info().layers.is_empty());
    doc.undo().unwrap();
    assert_eq!(
        serde_json::to_value(doc.layers_info()).unwrap(),
        serde_json::to_value(layers_before).unwrap()
    );
}

#[test]
fn propagation_from_changed_blocks_matches_a_full_pass() {
    let mut doc = SculptDoc::new("prop", build_shape("sphere", 12.0).unwrap());
    doc.subdivide().unwrap();
    doc.subdivide().unwrap();
    assert_eq!(doc.levels().len(), 3);
    doc.set_level(0).unwrap();
    let pre = doc.levels().to_vec();
    let hit = hit_of(
        &doc.volume,
        Vec3::new(-1.0, 0.0, 0.0),
        Vec3::new(5.0, 0.0, 0.0),
    );
    doc.apply_stroke(&params(), &[hit, hit + Vec3::new(0.0, 0.1, 0.1)])
        .unwrap();
    let post = doc.levels().to_vec();
    assert!(!field_eq(&pre[0], &post[0]));
    for j in 1..3 {
        // The incremental (changed-blocks) path must match a full pass over every block.
        let mut full = pre[j].clone();
        let full_snap = propagate_delta(&pre[0], &post[0], &mut full);
        assert!(
            field_eq(&full, &post[j]),
            "level {j} matches full propagation"
        );
        // And the incremental function on its own gives the same result.
        let mut inc = pre[j].clone();
        let changed: Vec<BCoord> = pre[0]
            .active_coords()
            .into_iter()
            .chain(post[0].active_coords())
            .filter(|&b| pre[0].block_values_at(b) != post[0].block_values_at(b))
            .collect();
        let inc_snap = propagate_delta_changed(&pre[0], &post[0], Some(&changed), &mut inc);
        assert!(field_eq(&inc, &full));
        assert_eq!(inc_snap.blocks.len(), full_snap.blocks.len());
    }
    // Undo and redo of the stroke use the same incremental path and restore exactly.
    let after = doc.levels().to_vec();
    doc.undo().unwrap();
    for (j, p) in pre.iter().enumerate() {
        assert!(field_eq(&doc.levels()[j], p), "undo level {j}");
    }
    doc.redo().unwrap();
    for (j, a) in after.iter().enumerate() {
        assert!(field_eq(&doc.levels()[j], a), "redo level {j}");
    }
}

#[test]
fn v4_files_without_layers_still_open() {
    let json = r#"{"format":"gouge","format_version":4,"gouge_version":"0.6.0","name":"old","symmetry_x":false,"active_subtool":0,"subtools":[{"name":"base","visible":true,"material":"clay","active_level":0,"levels":[{"res":8.0,"origin":[0.0,0.0,0.0],"solid":[],"blocks":[],"masks":[],"groups":[],"colors":[]}]}]}"#;
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"GOUGE\0");
    bytes.extend_from_slice(&4u16.to_le_bytes());
    bytes.extend_from_slice(&(json.len() as u32).to_le_bytes());
    bytes.extend_from_slice(json.as_bytes());
    let doc = fileio::from_bytes(&bytes).expect("v4 file loads");
    assert_eq!(doc.name, "old");
    assert!(doc.layers_info().layers.is_empty());
    assert_eq!(doc.layers_info().active_layer, None);
    // Reading a future version fails with a clear error.
    bytes[6] = 99;
    let err = match fileio::from_bytes(&bytes) {
        Err(e) => e,
        Ok(_) => panic!("future format version must fail"),
    };
    assert!(
        err.contains("unsupported .gouge format version 99"),
        "{err}"
    );
}
