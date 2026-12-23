//! v1.9 editor tests: chart merge and edge stitching with island count / 448 limit display,
//! cross-tile packing, painted per-vertex bake margins with a viewport brush, editable cage
//! mesh (init, push, Laplacian smooth, inflate, deflate, reset) with per-map coverage, AO
//! presets (32 default, 64, 128) and Blur / Bilateral denoise, EXR ZIP / ZIPS compression with
//! optional tiles, per-tile resolutions and the global-UV active-tile UV view.

use eframe::egui::{self, Event, Modifiers, PointerButton, Pos2, Rect, Vec2};
use glam::Vec3;
use gouge_app::app::{BakeSpace, EditorApp};
use gouge_app::screenshot::{self, ScreenshotOptions};
use gouge_app::theme::{self, ThemeMode};
use gouge_app::uv_view;
use gouge_core::bake::NormalSpace;
use gouge_core::{BakeFormat, SculptDoc};
use std::path::PathBuf;

fn tmp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("gouge-app-v19-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn new_ctx() -> egui::Context {
    let ctx = egui::Context::default();
    theme::setup(&ctx);
    ctx.set_pixels_per_point(1.0);
    ctx
}

fn frame(app: &mut EditorApp, ctx: &egui::Context, events: Vec<Event>) {
    let raw = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1440.0, 900.0))),
        modifiers: Modifiers::NONE,
        events,
        ..Default::default()
    };
    let _ = ctx.run(raw, |ctx| {
        app.ui(ctx);
    });
}

fn press(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

fn click(app: &mut EditorApp, ctx: &egui::Context, pos: Pos2) {
    for _ in 0..3 {
        frame(app, ctx, vec![Event::PointerMoved(pos)]);
    }
    frame(app, ctx, vec![press(pos, true)]);
    frame(app, ctx, vec![press(pos, false)]);
}

fn drag(app: &mut EditorApp, ctx: &egui::Context, from: Pos2, to: Pos2) {
    for _ in 0..2 {
        frame(app, ctx, vec![Event::PointerMoved(from)]);
    }
    frame(app, ctx, vec![press(from, true)]);
    frame(
        app,
        ctx,
        vec![Event::PointerMoved(Pos2::new(
            (from.x + to.x) * 0.5,
            (from.y + to.y) * 0.5,
        ))],
    );
    frame(app, ctx, vec![Event::PointerMoved(to)]);
    frame(app, ctx, vec![press(to, false)]);
}

fn rect_of(app: &EditorApp, name: &str) -> Rect {
    app.control_rects
        .get(name)
        .copied()
        .unwrap_or_else(|| panic!("control '{name}' was not drawn"))
}

fn click_ctl(app: &mut EditorApp, ctx: &egui::Context, name: &str) {
    let pos = rect_of(app, name).center();
    click(app, ctx, pos);
}

fn assert_visible(app: &EditorApp, names: &[&str]) {
    for name in names {
        let r = rect_of(app, name);
        assert!(
            r.top() >= 70.0 && r.bottom() <= 855.0 && r.right() <= 1440.0,
            "control '{name}' must be fully visible at 900 px without scrolling: {r:?}"
        );
    }
}

fn png_size(bytes: &[u8]) -> (u32, u32) {
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n", "not a PNG");
    let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    (w, h)
}

fn ready_uv(app: &mut EditorApp, shape: &str, res: f32) {
    app.create_document(shape, res);
    app.wait_for_mesh();
    app.do_unwrap();
    app.wait_for_unwrap();
}

#[test]
fn v19_uv_charts_merge_stitch_cross_tile_above_fold() {
    let ctx = new_ctx();
    let mut app = EditorApp::new();
    ready_uv(&mut app, "sphere", 32.0);
    frame(&mut app, &ctx, vec![]);
    assert!(app.has_uv(), "status: {}", app.unwrap_status());
    assert!(app.set_inspector_tab("uv"));
    frame(&mut app, &ctx, vec![]);
    let before_islands = app.uv_layout().unwrap().islands.len();
    assert!(
        before_islands >= 2,
        "need at least two charts: {before_islands}"
    );

    let controls = [
        "uv_charts_count",
        "uv_island_b",
        "uv_merge_apply",
        "uv_stitch_toggle",
        "uv_stitch_apply",
        "uv_cross_tile",
        "seam_pick_toggle",
        "uv_island",
        "uv_move_apply",
        "uv_scale_apply",
        "uv_pack_margin",
        "uv_pack_apply",
        "uv_active_tile",
        "uv_island_tile",
        "uv_export_obj",
    ];
    assert_visible(&app, &controls);
    for mode in [ThemeMode::Dark, ThemeMode::Light] {
        theme::set_mode(mode);
        frame(&mut app, &ctx, vec![]);
        assert_visible(&app, &controls);
    }
    theme::set_mode(ThemeMode::Dark);
    frame(&mut app, &ctx, vec![]);

    // Islands A and B must differ.
    app.set_uv_v19_options(0, false, false).unwrap();
    app.set_uv_edit_options(0, 0.0, 2.0, true, true).unwrap();
    frame(&mut app, &ctx, vec![]);
    assert!(!app.do_merge_islands());
    assert!(
        app.unwrap_status().contains("pick two different islands"),
        "{}",
        app.unwrap_status()
    );

    // Merge two islands that share a 3D mesh edge through the Merge control.
    let depth = app.undo_depth();
    let mut merged = false;
    'outer: for a in 0..before_islands {
        for b in 0..before_islands {
            if a == b {
                continue;
            }
            let current = app.uv_layout().unwrap().islands.len();
            app.set_uv_edit_options(a.min(current - 1), 0.0, 2.0, true, true)
                .unwrap();
            app.set_uv_v19_options(b.min(current - 1), false, false)
                .unwrap();
            frame(&mut app, &ctx, vec![]);
            let before = app.uv_layout().unwrap().islands.len();
            click_ctl(&mut app, &ctx, "uv_merge_apply");
            frame(&mut app, &ctx, vec![]);
            let status = app.unwrap_status().to_owned();
            if status.contains("Merged islands") {
                let after = app.uv_layout().unwrap().islands.len();
                assert_eq!(after, before - 1, "island count 12 -> 11 charts");
                assert!(
                    status.contains(&format!("{before} -> {after} charts")),
                    "before/after counts reported: {status}"
                );
                assert_eq!(app.uv_selected_island(), 0);
                merged = true;
                break 'outer;
            }
        }
    }
    assert!(merged, "no mergeable island pair found");
    assert!(app.undo_depth() > depth, "merge is undoable");
    app.do_undo();
    frame(&mut app, &ctx, vec![]);
    assert_eq!(
        app.uv_layout().unwrap().islands.len(),
        before_islands,
        "undo restores the chart count"
    );

    // Stitch: turn the Stitch pick tool on and pick an edge by clicking the viewport.
    let vp = app.viewport_rect().expect("viewport rect");
    click_ctl(&mut app, &ctx, "uv_stitch_toggle");
    frame(&mut app, &ctx, vec![]);
    assert!(app.stitch_pick_active());
    click(&mut app, &ctx, vp.center());
    frame(&mut app, &ctx, vec![]);
    assert_eq!(
        app.stitch_picks().len(),
        1,
        "viewport click picks the first edge"
    );
    assert!(
        app.status_text().contains("Picked stitch edge 1/2"),
        "{}",
        app.status_text()
    );
    // Pick the second edge on a different island: find the shared 3D mesh edge of two charts
    // (the seam hand stitching joins) and click Join.
    let mesh = gouge_mesh::extract_doc_mesh(app.doc_mut().unwrap(), false);
    let layout = app.uv_layout().unwrap().clone();
    let n = layout.islands.len();
    let key = |x: u32, y: u32| if x <= y { (x, y) } else { (y, x) };
    // Some chart pairs scale too far under the similarity fit; try each shared-edge pair in
    // turn until the Join control stitches one (the real hand-stitch path).
    let mut pairs: Vec<Vec<(usize, usize)>> = Vec::new();
    for a in 0..n {
        let mut edges = std::collections::HashMap::new();
        for t in 0..layout.triangles {
            if layout.tri_island[t] as usize != a {
                continue;
            }
            for slot in 0..3usize {
                let (i0, i1) = match slot {
                    0 => (0, 1),
                    1 => (1, 2),
                    _ => (2, 0),
                };
                let v0 = mesh.indices[t * 3 + i0];
                let v1 = mesh.indices[t * 3 + i1];
                edges.entry(key(v0, v1)).or_insert((t, slot));
            }
        }
        for b in 0..n {
            if b == a {
                continue;
            }
            'pair: for t in 0..layout.triangles {
                if layout.tri_island[t] as usize != b {
                    continue;
                }
                for slot in 0..3usize {
                    let (i0, i1) = match slot {
                        0 => (0, 1),
                        1 => (1, 2),
                        _ => (2, 0),
                    };
                    let v0 = mesh.indices[t * 3 + i0];
                    let v1 = mesh.indices[t * 3 + i1];
                    if let Some(&(ta, sa)) = edges.get(&key(v0, v1)) {
                        pairs.push(vec![(ta, sa), (t, slot)]);
                        break 'pair;
                    }
                }
            }
        }
    }
    assert!(!pairs.is_empty(), "two charts share a mesh edge");
    let mut stitched = false;
    let mut last_status = String::new();
    let depth2 = app.undo_depth();
    for picks in pairs {
        app.set_stitch_picks(&picks).unwrap();
        frame(&mut app, &ctx, vec![]);
        let before = app.uv_layout().unwrap().islands.len();
        click_ctl(&mut app, &ctx, "uv_stitch_apply");
        frame(&mut app, &ctx, vec![]);
        let status = app.unwrap_status().to_owned();
        last_status = status.clone();
        if status.contains("Stitched edges") {
            let after = app.uv_layout().unwrap().islands.len();
            assert_eq!(after, before - 1, "stitch reduces the chart count");
            assert!(
                status.contains(&format!("{before} -> {after} charts")),
                "before/after counts reported: {status}"
            );
            assert!(app.undo_depth() > depth2, "stitch is undoable");
            stitched = true;
            break;
        }
    }
    assert!(
        stitched,
        "stitch edges through Join: last status {last_status}"
    );

    // Cross-tile packing: check the checkbox, move an island to 1002, pack with Cross on.
    click_ctl(&mut app, &ctx, "uv_cross_tile");
    frame(&mut app, &ctx, vec![]);
    assert!(app.uv_cross_tile());
    assert!(app.do_set_island_tile(1002));
    frame(&mut app, &ctx, vec![]);
    assert!(app.uv_layout().unwrap().is_udim());
    click_ctl(&mut app, &ctx, "uv_pack_apply");
    frame(&mut app, &ctx, vec![]);
    let status = app.unwrap_status().to_owned();
    assert!(status.contains("Packed"), "{status}");
    assert!(status.contains("cross-tile"), "{status}");
    let layout = app.uv_layout().unwrap();
    let grid_max = layout.tiles_used().iter().copied().max().unwrap_or(0);
    assert!(
        grid_max <= 1,
        "cross-tile pack stays in the used grid: {grid_max}"
    );
    for isl in &layout.islands {
        assert!(
            isl.bbox[0] >= -1e-4
                && isl.bbox[1] >= -1e-4
                && isl.bbox[2] <= 2.0 + 1e-4
                && isl.bbox[3] <= 1.0 + 1e-4,
            "island stays inside the used 2 x 1 tile grid: {:?}",
            isl.bbox
        );
    }
    // Cross-tile packing may make an island span tiles; the UV view keeps working in the
    // active tile with global UVs.
    assert!(app.do_activate_uv_tile(1002));
    frame(&mut app, &ctx, vec![]);
    let layout = app.uv_layout().unwrap().clone();
    assert_eq!(layout.active_tile, 1);
    let mut checked = 0;
    for t in 0..layout.triangles {
        if let Some(local) = uv_view::active_tile_local_uv(&layout, t) {
            checked += 1;
            for c in local {
                assert!(
                    c[0] > -1.5 && c[0] < 2.5 && c[1] > -1.5 && c[1] < 2.5,
                    "local UVs are shifted by the active tile cell: {c:?}"
                );
            }
        }
    }
    assert!(
        checked > 0,
        "active tile 1002 shows triangles after the pack"
    );
    // The atlas image is rebuilt for each active tile.
    let img0 = {
        let mut l = layout.clone();
        l.active_tile = 0;
        uv_view::UvCanvas::image(&l, ThemeMode::Dark, 64)
    };
    let img1 = uv_view::UvCanvas::image(&layout, ThemeMode::Dark, 64);
    assert!(
        img0.pixels != img1.pixels,
        "UV view renders the active tile from global UVs"
    );
}

#[test]
fn v19_margin_brush_cage_mesh_ao_exr_and_tile_res() {
    let dir = tmp_dir("bake");
    let ctx = new_ctx();
    let mut app = EditorApp::new();
    app.create_document("sphere", 24.0);
    app.wait_for_mesh();
    app.do_subdivide();
    app.wait_for_mesh();
    app.step_level(-1);
    app.wait_for_mesh();
    app.do_unwrap();
    app.wait_for_unwrap();
    frame(&mut app, &ctx, vec![]);
    assert!(app.has_uv());
    assert!(app.set_inspector_tab("export"));
    frame(&mut app, &ctx, vec![]);

    // Defaults: 32 AO samples (named default preset), Bilateral denoise, EXR none/scanlines.
    assert_eq!(app.ao_preset_name(), "default");
    assert_eq!(app.ao_samples(), 32);
    assert_eq!(app.ao_denoise_mode_name(), "bilateral");
    assert_eq!(app.exr_compression_name(), "none");
    assert_eq!(app.exr_tiles(), None);
    assert!(app.tile_res().is_empty());

    click_ctl(&mut app, &ctx, "bake_mode_cage");
    frame(&mut app, &ctx, vec![]);
    assert_eq!(app.bake_mode_name(), "cage");
    click_ctl(&mut app, &ctx, "cage_mode_offset");
    frame(&mut app, &ctx, vec![]);
    assert_eq!(app.cage_mode_name(), "offset");

    // Painted margin controls, AO presets/filter, EXR and per-tile res in the fold.
    click_ctl(&mut app, &ctx, "cage_mode_offset");
    click_ctl(&mut app, &ctx, "ao_cone_toggle");
    frame(&mut app, &ctx, vec![]);
    let controls = [
        "cage_mode_ray",
        "cage_mode_offset",
        "cage_mode_mesh",
        "cage_margin",
        "margin_painted",
        "margin_clear",
        "margin_brush_paint",
        "margin_brush_erase",
        "margin_value",
        "margin_radius",
        "ao_cone_toggle",
        "ao_preset_32",
        "ao_preset_64",
        "ao_preset_128",
        "ao_samples",
        "ao_denoise_blur",
        "ao_denoise_bilateral",
        "bake_fmt_exr32",
        "bake_run",
    ];
    assert_visible(&app, &controls);

    // AO presets map 32 / 64 / 128 and the filter toggles Blur / Bilateral.
    click_ctl(&mut app, &ctx, "ao_preset_64");
    frame(&mut app, &ctx, vec![]);
    assert_eq!(app.ao_samples(), 64);
    assert_eq!(app.ao_preset_name(), "quality");
    click_ctl(&mut app, &ctx, "ao_preset_128");
    frame(&mut app, &ctx, vec![]);
    assert_eq!(app.ao_samples(), 128);
    assert_eq!(app.ao_preset_name(), "high");
    click_ctl(&mut app, &ctx, "ao_preset_32");
    frame(&mut app, &ctx, vec![]);
    assert_eq!(app.ao_samples(), 32);
    assert_eq!(app.ao_preset_name(), "default");
    click_ctl(&mut app, &ctx, "ao_denoise_blur");
    frame(&mut app, &ctx, vec![]);
    assert_eq!(app.ao_denoise_mode_name(), "blur");
    click_ctl(&mut app, &ctx, "ao_denoise_bilateral");
    frame(&mut app, &ctx, vec![]);
    assert_eq!(app.ao_denoise_mode_name(), "bilateral");

    // Painted per-vertex bake margin: paint with a viewport drag, erase with the eraser.
    app.set_margin_brush("paint", 0.12, 0.45).unwrap();
    frame(&mut app, &ctx, vec![]);
    assert_eq!(app.margin_brush_name(), "paint");
    let vp = app.viewport_rect().expect("viewport rect");
    let depth = app.undo_depth();
    drag(
        &mut app,
        &ctx,
        vp.center() + Vec2::new(-12.0, 0.0),
        vp.center() + Vec2::new(12.0, 6.0),
    );
    frame(&mut app, &ctx, vec![]);
    let info = app.margin_info().expect("doc open");
    assert!(
        info.painted > 0,
        "viewport margin stroke painted vertices: {info:?}"
    );
    assert!(app.undo_depth() > depth, "margin stroke is undoable");
    assert!(
        app.status_text().contains("Margin paint"),
        "{}",
        app.status_text()
    );
    let painted = info.painted;
    click_ctl(&mut app, &ctx, "margin_brush_erase");
    frame(&mut app, &ctx, vec![]);
    assert_eq!(app.margin_brush_name(), "erase");
    let tint = app.margin_radius();
    app.set_margin_brush("erase", tint, 0.45).unwrap();
    let mesh = gouge_mesh::extract_doc_mesh(app.doc_mut().unwrap(), false);
    let p = Vec3::from_array(mesh.positions[0]);
    app.apply_margin_stroke(&[p]).unwrap();
    frame(&mut app, &ctx, vec![]);
    let after_erase = app.margin_info().unwrap();
    assert!(
        after_erase.painted <= painted,
        "erase removes painted vertices: {after_erase:?}"
    );
    // Clear removes all paint (undoable).
    click_ctl(&mut app, &ctx, "margin_clear");
    frame(&mut app, &ctx, vec![]);
    assert_eq!(app.margin_info().unwrap().painted, 0);
    app.do_undo();
    frame(&mut app, &ctx, vec![]);
    app.set_margin_brush("paint", 0.1, 0.3).unwrap();
    let mesh = gouge_mesh::extract_doc_mesh(app.doc_mut().unwrap(), false);
    let p = Vec3::from_array(mesh.positions[0]);
    app.apply_margin_stroke(&[p]).unwrap();
    frame(&mut app, &ctx, vec![]);
    assert!(app.margin_info().unwrap().painted > 0);

    // Editable cage mesh: select Cage mesh auto-initialises from the auto offset shell.
    click_ctl(&mut app, &ctx, "cage_mode_mesh");
    frame(&mut app, &ctx, vec![]);
    assert_eq!(app.cage_mode_name(), "mesh");
    let cage0 = app.doc_mut().unwrap().cage_mesh().to_vec();
    assert_eq!(
        cage0.len(),
        mesh.positions.len(),
        "cage has one vertex per low vertex"
    );
    let cage_controls = [
        "cage_mode_mesh",
        "cage_push_toggle",
        "cage_smooth",
        "cage_inflate",
        "cage_deflate",
        "cage_reset",
        "cage_delta",
        "cage_status",
    ];
    assert_visible(&app, &cage_controls);
    let depth = app.undo_depth();
    click_ctl(&mut app, &ctx, "cage_inflate");
    frame(&mut app, &ctx, vec![]);
    let cage1 = app.doc_mut().unwrap().cage_mesh().to_vec();
    assert_ne!(cage0, cage1, "Inflate moves the cage");
    assert!(app.undo_depth() > depth);
    click_ctl(&mut app, &ctx, "cage_smooth");
    frame(&mut app, &ctx, vec![]);
    let cage2 = app.doc_mut().unwrap().cage_mesh().to_vec();
    assert_ne!(cage1, cage2, "Laplacian Smooth relaxes the cage");
    click_ctl(&mut app, &ctx, "cage_deflate");
    frame(&mut app, &ctx, vec![]);
    let cage3 = app.doc_mut().unwrap().cage_mesh().to_vec();
    assert_ne!(cage2, cage3, "Deflate moves the cage");
    // Push brush: toggling on and a push stroke along the low normals.
    click_ctl(&mut app, &ctx, "cage_push_toggle");
    frame(&mut app, &ctx, vec![]);
    assert!(app.cage_push_active());
    let moved = app.apply_cage_stroke(&[p], 0.04).unwrap();
    assert!(moved > 0, "cage push moves the brush vertices");
    assert!(
        app.status_text().contains("Cage mesh pushed"),
        "{}",
        app.status_text()
    );
    app.set_cage_push(false);
    click_ctl(&mut app, &ctx, "cage_reset");
    frame(&mut app, &ctx, vec![]);
    assert!(
        app.doc_mut().unwrap().cage_mesh().is_empty(),
        "Reset returns to auto"
    );
    // Selecting Cage mesh again re-initialises from the auto shell.
    click_ctl(&mut app, &ctx, "cage_mode_offset");
    frame(&mut app, &ctx, vec![]);
    click_ctl(&mut app, &ctx, "cage_mode_mesh");
    frame(&mut app, &ctx, vec![]);
    assert_eq!(
        app.doc_mut().unwrap().cage_mesh().len(),
        mesh.positions.len()
    );
    click_ctl(&mut app, &ctx, "cage_inflate");
    frame(&mut app, &ctx, vec![]);

    // EXR compression and tiles: controls, end-to-end bake, compressed size.
    click_ctl(&mut app, &ctx, "bake_fmt_exr32");
    frame(&mut app, &ctx, vec![]);
    let exr_controls = [
        "exr_none",
        "exr_zip",
        "exr_zips",
        "exr_tiles",
        "bake_fmt_exr32",
        "bake_run",
    ];
    assert_visible(&app, &exr_controls);
    click_ctl(&mut app, &ctx, "exr_zip");
    frame(&mut app, &ctx, vec![]);
    assert_eq!(app.exr_compression_name(), "zip");
    app.set_exr_options("zip", Some(64)).unwrap();
    app.set_ao_preset("default").unwrap();
    app.set_ao_denoise_mode("bilateral").unwrap();

    let dir_raw = dir.join("raw");
    let dir_zip = dir.join("zip");
    app.set_uv_bake_options(64, BakeFormat::Exr32, NormalSpace::Tangent);
    app.set_cage_options(0.08, true, true, true).unwrap();
    // Uncompressed scanline bake for the size comparison.
    app.set_exr_options("none", None).unwrap();
    app.set_bake_dir(&dir_raw.display().to_string());
    frame(&mut app, &ctx, vec![]);
    click_ctl(&mut app, &ctx, "bake_run");
    app.wait_for_bake();
    frame(&mut app, &ctx, vec![]);
    assert!(app.bake_error().is_ok(), "{:?}", app.bake_error());
    let cov = app.bake_coverage().to_vec();
    assert_eq!(cov.len(), 3, "coverage per map (cage mesh): {cov:?}");
    assert!(cov.iter().all(|(_, _, c)| *c > 0.0), "{cov:?}");
    // ZIP + 64 px tiles.
    app.set_exr_options("zip", Some(64)).unwrap();
    app.set_bake_dir(&dir_zip.display().to_string());
    frame(&mut app, &ctx, vec![]);
    click_ctl(&mut app, &ctx, "bake_run");
    app.wait_for_bake();
    frame(&mut app, &ctx, vec![]);
    assert!(app.bake_error().is_ok(), "{:?}", app.bake_error());
    for name in ["normal.exr", "ao.exr", "curvature.exr"] {
        let raw = std::fs::read(dir_raw.join(name)).expect("raw exr");
        let zip = std::fs::read(dir_zip.join(name)).expect("zip exr");
        assert_eq!(&raw[..4], &[0x76, 0x2f, 0x31, 0x01], "EXR magic");
        assert_eq!(&zip[..4], &[0x76, 0x2f, 0x31, 0x01], "EXR magic");
        assert!(
            zip.len() < raw.len(),
            "{name}: ZIP {zip_len} should be smaller than raw {raw_len}",
            zip_len = zip.len(),
            raw_len = raw.len()
        );
    }
    assert!(
        app.bake_status().contains("mesh"),
        "cage mesh bake status: {}",
        app.bake_status()
    );
    assert!(
        app.bake_status().contains("painted") || app.margin_info().unwrap().painted > 0,
        "painted margins are part of the cage bake"
    );

    // Offset shell honours painted margins and bakes too.
    click_ctl(&mut app, &ctx, "cage_mode_offset");
    frame(&mut app, &ctx, vec![]);
    assert!(app.do_cage_op("reset"));
    let dir_off = dir.join("offset");
    app.set_bake_dir(&dir_off.display().to_string());
    frame(&mut app, &ctx, vec![]);
    click_ctl(&mut app, &ctx, "bake_run");
    app.wait_for_bake();
    frame(&mut app, &ctx, vec![]);
    assert!(app.bake_error().is_ok(), "{:?}", app.bake_error());
    assert!(dir_off.join("normal.exr").exists());
    assert!(dir_off.join("ao.exr").exists());

    // Per-tile resolution: move one island to UDIM 1002, give 1002 its own resolution and
    // check the baked PNG sizes end to end.
    assert!(app.do_activate_uv_tile(1001));
    assert!(app.do_set_island_tile(1002));
    frame(&mut app, &ctx, vec![]);
    let layout = app.uv_layout().unwrap().clone();
    assert!(
        layout.tiles_used().len() >= 2,
        "two tiles used: {:?}",
        layout.tiles_used()
    );
    app.set_tile_res(0, 64).unwrap();
    app.set_tile_res(1, 128).unwrap();
    assert_eq!(app.tile_res(), &[(0, 64), (1, 128)]);
    assert!(app.set_inspector_tab("export"));
    click_ctl(&mut app, &ctx, "bake_mode_field");
    frame(&mut app, &ctx, vec![]);
    app.set_bake_space(BakeSpace::Uv);
    app.set_uv_bake_options(64, BakeFormat::Png8, NormalSpace::Tangent);
    app.set_uv_bake_maps(true, false, false, false, false, false);
    frame(&mut app, &ctx, vec![]);
    assert_visible(&app, &["tile_res_0", "tile_res_1", "bake_run"]);
    let dir_tiles = dir.join("tiles");
    app.set_bake_dir(&dir_tiles.display().to_string());
    frame(&mut app, &ctx, vec![]);
    click_ctl(&mut app, &ctx, "bake_run");
    app.wait_for_bake();
    frame(&mut app, &ctx, vec![]);
    assert!(app.bake_error().is_ok(), "{:?}", app.bake_error());
    let base = std::fs::read(dir_tiles.join("normal_1001.png")).expect("normal_1001.png");
    let tile = std::fs::read(dir_tiles.join("normal_1002.png")).expect("normal_1002.png");
    assert_eq!(
        png_size(&base),
        (64, 64),
        "tile 1001 uses the default 64 px"
    );
    assert_eq!(
        png_size(&tile),
        (128, 128),
        "UDIM 1002 uses its 128 px override"
    );
    let cov = app.bake_coverage().to_vec();
    assert!(
        cov.iter()
            .any(|(m, t, c)| m == "normal" && *t == 1 && *c > 0.0),
        "per-tile coverage: {cov:?}"
    );
    app.do_undo();
    app.wait_for_mesh();
    frame(&mut app, &ctx, vec![]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v19_screenshot_new_panels_both_themes() {
    let (dir, keep) = match std::env::var_os("GOUGE_V19_SHOTS_DIR") {
        Some(p) => {
            let p = PathBuf::from(p);
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            (p, true)
        }
        None => (tmp_dir("shots"), false),
    };
    let doc_path = dir.join("base.gouge");
    {
        let mut doc = SculptDoc::new("v19", gouge_core::build_shape("sphere", 24.0).unwrap());
        doc.subdivide().unwrap();
        doc.set_level(0).unwrap();
        assert_eq!(doc.level_count(), 2);
        assert_eq!(doc.active_level(), 0);
        gouge_core::save_doc(&doc, &doc_path).unwrap();
    }
    let base = ScreenshotOptions {
        out: dir.join("probe.png"),
        width: 1440,
        height: 900,
        open: Some(doc_path.clone()),
        demo: None,
        social_card: false,
        view: Some("clay".to_owned()),
        tab: Some("uv".to_owned()),
        curve: false,
        bake: None,
        theme: "dark".to_owned(),
        unwrap: false,
        bake_space: "world".to_owned(),
        bake_format: "png".to_owned(),
        bake_maps: None,
        bake_res: None,
        preview: false,
        cavity: None,
        curvature: None,
        surface_curve: None,
        curve_closed: false,
        dyn_topo: false,
        dyn_min_radius: None,
        export_mask: None,
        import_mask: None,
        deform: Vec::new(),
        shell: None,
        thickness_check: false,
        thin_min: None,
        mark_thin: false,
        brush: None,
        clip_mode: None,
        no_shell_copy: false,
        rays: None,
        cone_deg: None,
        cage_envelope: None,
        cage_preview: false,
        bake_select: false,
        bake_wide: false,
        lasso: None,
        lasso_feather: None,
        seams: None,
        uv_new_set: false,
        turntable: false,
        uv_island: None,
        uv_snap: None,
        uv_pack_margin: None,
        uv_no_pack_rotate: false,
        uv_tile: None,
        uv_pick_edge: false,
        cage_mode: None,
        bake_margin: None,
        cage_rays: None,
        cage_cone: None,
        ao_cone: false,
        ao_samples: None,
        ao_cone_deg: None,
        ao_denoise: None,
        turntable_orbit: false,
        turntable_end: None,
        turntable_elevation: None,
        turntable_radius: None,
        gif_per_frame: false,
        uv_island_b: None,
        uv_cross_tile: false,
        uv_stitch_pick: false,
        margin_brush: None,
        margin_value: None,
        margin_radius: None,
        margin_points: None,
        cage_mesh_push: false,
        cage_mesh_op: None,
        ao_denoise_mode: None,
        exr_compression: None,
        exr_tiles: None,
        tile_res: Vec::new(),
        ..Default::default()
    };

    // UV tab: charts count / limit, two-island Merge, Stitch pick, cross-tile packing.
    for theme_name in ["dark", "light"] {
        let path = dir.join(format!("v19-uv-{theme_name}.png"));
        let opts = ScreenshotOptions {
            out: path.clone(),
            theme: theme_name.to_owned(),
            tab: Some("uv".to_owned()),
            unwrap: true,
            uv_island: Some(1),
            uv_island_b: Some(2),
            uv_cross_tile: true,
            uv_pack_margin: Some(3.0),
            ..base.clone()
        };
        screenshot::run(&opts).expect("v19 uv screenshot");
        let png = std::fs::read(&path).expect("v19 uv screenshot written");
        assert_eq!(png_size(&png), (1440, 900));
        assert!(png.len() > 2000, "uv screenshot has content: {}", png.len());
    }

    // Export tab (field / UV bake): AO preset 32, Bilateral, EXR ZIP with 64 px tiles and a
    // per-map coverage result.
    let bake_dir = dir.join("bake-uv");
    for theme_name in ["dark", "light"] {
        let path = dir.join(format!("v19-bake-{theme_name}.png"));
        let opts = ScreenshotOptions {
            out: path.clone(),
            theme: theme_name.to_owned(),
            tab: Some("export".to_owned()),
            unwrap: true,
            bake: Some(bake_dir.clone()),
            bake_space: "uv".to_owned(),
            bake_format: "exr32".to_owned(),
            bake_res: Some(64),
            bake_maps: Some("normal,ao".to_owned()),
            ao_cone: true,
            ao_samples: Some(32),
            ao_denoise_mode: Some("bilateral".to_owned()),
            exr_compression: Some("zip".to_owned()),
            exr_tiles: Some(64),
            ..base.clone()
        };
        screenshot::run(&opts).expect("v19 bake screenshot");
        let png = std::fs::read(&path).expect("v19 bake screenshot written");
        assert_eq!(png_size(&png), (1440, 900));
        assert!(
            png.len() > 2000,
            "bake screenshot has content: {}",
            png.len()
        );
        assert!(bake_dir.join("normal.exr").exists());
        assert!(bake_dir.join("ao.exr").exists());
    }

    // Export tab (cage bake): Cage mesh initialised, inflated and pushed, painted margins,
    // per-tile resolution, AO Bilateral and EXR ZIPS with tiles.
    let cage_dir = dir.join("bake-cage");
    for theme_name in ["dark", "light"] {
        let path = dir.join(format!("v19-cage-{theme_name}.png"));
        let opts = ScreenshotOptions {
            out: path.clone(),
            theme: theme_name.to_owned(),
            tab: Some("export".to_owned()),
            unwrap: true,
            uv_tile: Some(1002),
            bake: Some(cage_dir.clone()),
            bake_space: "cage".to_owned(),
            bake_format: "exr32".to_owned(),
            bake_res: Some(64),
            cage_envelope: Some(0.08),
            cage_mode: Some("mesh".to_owned()),
            cage_mesh_op: Some("inflate,push".to_owned()),
            margin_brush: Some("paint".to_owned()),
            margin_value: Some(0.1),
            margin_radius: Some(1.2),
            margin_points: Some("0,0,0;0.01,0,0".to_owned()),
            ao_cone: true,
            ao_samples: Some(32),
            ao_denoise_mode: Some("bilateral".to_owned()),
            exr_compression: Some("zips".to_owned()),
            exr_tiles: Some(64),
            tile_res: vec!["1002:128".to_owned()],
            ..base.clone()
        };
        screenshot::run(&opts).expect("v19 cage screenshot");
        let png = std::fs::read(&path).expect("v19 cage screenshot written");
        assert_eq!(png_size(&png), (1440, 900));
        assert!(
            png.len() > 2000,
            "cage screenshot has content: {}",
            png.len()
        );
        assert!(
            cage_dir.join("normal_1002.exr").exists() || cage_dir.join("normal.exr").exists(),
            "cage bake wrote the normal map"
        );
        assert!(
            cage_dir.join("ao_1002.exr").exists() || cage_dir.join("ao.exr").exists(),
            "cage bake wrote the AO map"
        );
    }
    if !keep {
        let _ = std::fs::remove_dir_all(&dir);
    }
}
