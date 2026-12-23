//! Headless screenshot path for the editor. It runs the real `EditorApp::ui` code through an
//! offscreen egui-wgpu render target, so showcase images come from the app without a display.

use crate::app::{BakeSpace, EditorApp};
use crate::theme;
use eframe::egui::{self, Align2, Color32, FontFamily, FontId, Pos2, Rect, Vec2};
use glam::Vec3;
use gouge_render::write_png;
use std::path::PathBuf;
use std::sync::mpsc;

#[derive(Clone)]
pub struct ScreenshotOptions {
    pub out: PathBuf,
    pub width: u32,
    pub height: u32,
    pub open: Option<PathBuf>,
    pub demo: Option<String>,
    pub social_card: bool,
    pub view: Option<String>,
    pub tab: Option<String>,
    /// Open the custom falloff curve editor with a shaping curve (Sculpt tab screenshots).
    pub curve: bool,
    /// Bake the maps into this folder before the screenshot (Export tab screenshots).
    pub bake: Option<PathBuf>,
    /// Theme to render: `dark` (default) or `light`.
    pub theme: String,
    /// Run the automatic UV unwrap before the screenshot (UV and UV-bake screenshots).
    pub unwrap: bool,
    /// Bake space used with `bake`: `world` (default) or `uv`.
    pub bake_space: String,
    /// Output format used with a UV bake: `png` (default), `png16` or `exr`.
    pub bake_format: String,
    /// Comma list of maps for a UV bake (default: all six).
    pub bake_maps: Option<String>,
    /// Resolution used with `bake` (default 512).
    pub bake_res: Option<u32>,
    /// Material preview (cavity and curvature from the mesh) on for the screenshot.
    pub preview: bool,
    /// Cavity strength for the preview (0..1, default 0.7).
    pub cavity: Option<f32>,
    /// Curvature strength for the preview (0..1, default 0.6).
    pub curvature: Option<f32>,
    /// Surface curve points "x,y,z;x,y,z": adds a curve with the active brush settings and
    /// shows its handles in the viewport.
    pub surface_curve: Option<String>,
    /// Close the surface curve shown with `surface_curve`.
    pub curve_closed: bool,
    /// Enable dynamic topology with default settings for the screenshot.
    pub dyn_topo: bool,
    /// Minimum brush radius in voxels for `dyn_topo` (default 4).
    pub dyn_min_radius: Option<f32>,
    /// Export the painted mask to this folder (mask.png) before the screenshot.
    pub export_mask: Option<PathBuf>,
    /// Import a painted mask PNG before the screenshot.
    pub import_mask: Option<PathBuf>,
    /// Deformers to add before the screenshot, each "kind:axis:strength".
    pub deform: Vec<String>,
    /// Extract a shell before the screenshot as "thickness,smooth,source".
    pub shell: Option<String>,
    /// Run the thickness check before the screenshot.
    pub thickness_check: bool,
    /// Minimum thickness for the thickness check (default 0.04).
    pub thin_min: Option<f32>,
    /// Mark thin cells during the thickness check.
    pub mark_thin: bool,
    /// Brush kind selected before the screenshot (Sculpt tab screenshots).
    pub brush: Option<String>,
    /// Clip-curve mode: `plane` or `stroke` (Sculpt tab screenshots).
    pub clip_mode: Option<String>,
    /// Do not copy mask, colour, polygroups and layers when extracting a shell.
    pub no_shell_copy: bool,
    /// Rays per surface cell for the thickness check (1 to 9).
    pub rays: Option<u8>,
    /// Cone half-angle in degrees for the thickness check (0 to 60).
    pub cone_deg: Option<f32>,
    /// Cage envelope for `bake_space: "cage"` (default 0.05).
    pub cage_envelope: Option<f32>,
    /// Switch the Bake panel to cage mode and show the cage preview overlay.
    pub cage_preview: bool,
    /// Selective bake: only the lasso selection is shaded for AO, cavity and curvature.
    pub bake_select: bool,
    /// Enable the multi-scale maps `ao_wide` and `curvature_wide` in UV mode.
    pub bake_wide: bool,
    /// Lasso loop "x,y,z;..." applied before the screenshot (Replace mode).
    pub lasso: Option<String>,
    /// Feather of `lasso` in world units (default 0).
    pub lasso_feather: Option<f32>,
    /// Seam stroke "x,y,z;..." painted before the screenshot (radius 0.06); leaves the seam tool on.
    pub seams: Option<String>,
    /// Add a second UV set after the unwrap.
    pub uv_new_set: bool,
    /// Run a small turntable export (4 frames, 128 px) before the screenshot.
    pub turntable: bool,
    /// Selected UV island for hand-editing screenshots.
    pub uv_island: Option<usize>,
    /// UV snap grid step for hand-editing screenshots.
    pub uv_snap: Option<f32>,
    /// Pack margin in atlas pixels for Packing screenshots.
    pub uv_pack_margin: Option<f32>,
    /// Pack without island rotation for Packing screenshots.
    pub uv_no_pack_rotate: bool,
    /// Assign the selected island to this UDIM tile (and make it the active tile).
    pub uv_tile: Option<u32>,
    /// Turn the per-edge seam pick tool on before the screenshot.
    pub uv_pick_edge: bool,
    /// Cage projection mode for the bake / cage screenshots: `ray` or `offset`.
    pub cage_mode: Option<String>,
    /// Per-vertex bake margin in world units for the offset-shell cage.
    pub bake_margin: Option<f32>,
    /// Offset-shell rays per texel (1..=9).
    pub cage_rays: Option<u32>,
    /// Offset-shell cone half-angle in degrees (0..=60).
    pub cage_cone: Option<f32>,
    /// Cone-traced AO with denoise for the bake screenshots.
    pub ao_cone: bool,
    /// Cone AO rays per texel (1..=256).
    pub ao_samples: Option<u32>,
    /// Cone AO half-angle in degrees (0..=90).
    pub ao_cone_deg: Option<f32>,
    /// Cone AO denoise passes (0..=4).
    pub ao_denoise: Option<u32>,
    /// Camera-orbit turntable path instead of the fixed spin (shows the orbit controls).
    pub turntable_orbit: bool,
    /// Orbit end azimuth in degrees.
    pub turntable_end: Option<f32>,
    /// Orbit camera elevation in degrees.
    pub turntable_elevation: Option<f32>,
    /// Orbit camera radius in world units (0 = fitted).
    pub turntable_radius: Option<f32>,
    /// Per-frame GIF palettes for the turntable.
    pub gif_per_frame: bool,
    /// Second island (B) for merging and cross-tile packing (v1.9.0).
    pub uv_island_b: Option<usize>,
    /// Enable cross-tile packing in the UV pack.
    pub uv_cross_tile: bool,
    /// Turn the stitch edge pick tool on (v1.9.0).
    pub uv_stitch_pick: bool,
    /// Painted bake-margin brush: "paint" or "erase" (v1.9.0).
    pub margin_brush: Option<String>,
    /// Painted bake-margin value in world units (-0.5 to 0.5).
    pub margin_value: Option<f32>,
    /// Margin brush radius in world units.
    pub margin_radius: Option<f32>,
    /// Margin brush stroke "x,y,z;..." applied before the screenshot.
    pub margin_points: Option<String>,
    /// Turn the cage push brush on before the screenshot.
    pub cage_mesh_push: bool,
    /// Comma list of cage mesh operations: init, smooth, inflate, deflate, push, reset.
    pub cage_mesh_op: Option<String>,
    /// AO denoise filter: "blur" or "bilateral".
    pub ao_denoise_mode: Option<String>,
    /// EXR compression: "none", "zip" or "zips".
    pub exr_compression: Option<String>,
    /// EXR tile edge in pixels (None = scanlines).
    pub exr_tiles: Option<u32>,
    /// Per-tile resolution overrides "UDIM:RES" (for example "1002:512").
    pub tile_res: Vec<String>,
    /// v1.10: also write the lossy VP8 WebP next to the lossless one (`--turntable-lossy`).
    pub turntable_lossy: bool,
    /// v1.10: lossy WebP quality 50 to 95 (`--webp-quality`).
    pub webp_quality: Option<u8>,
    /// v1.10: merge islands A and B (with auto re-solve) before the screenshot.
    pub uv_merge_a: Option<usize>,
    /// v1.10: island B of the scripted merge.
    pub uv_merge_b: Option<usize>,
    /// v1.10: turn the auto re-solve after merge/stitch off (`--uv-no-auto-resolve`).
    pub uv_no_auto_resolve: bool,
    /// v1.10: use the strong cost-based packer (`--uv-strong-pack`).
    pub uv_strong_pack: bool,
    /// v1.10: strong packer tiles 1 / 2 / 4 / 8 (`--uv-pack-tiles`).
    pub uv_pack_tiles: Option<u32>,
    /// v1.10: per-material bake file names (`--bake-material NAME`).
    pub bake_material: Option<String>,
    /// v1.10: turn mirrored-island bake reuse off (`--bake-no-mirror-reuse`).
    pub bake_no_mirror_reuse: bool,
    /// v1.10: run Pack (with the selected Shelf/Strong packer and tiles) before the screenshot.
    pub uv_pack_run: bool,
}

impl Default for ScreenshotOptions {
    fn default() -> Self {
        Self {
            out: PathBuf::new(),
            width: 1440,
            height: 900,
            open: None,
            demo: None,
            social_card: false,
            view: None,
            tab: None,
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
            turntable_lossy: false,
            webp_quality: None,
            uv_merge_a: None,
            uv_merge_b: None,
            uv_no_auto_resolve: false,
            uv_strong_pack: false,
            uv_pack_tiles: None,
            bake_material: None,
            bake_no_mirror_reuse: false,
            uv_pack_run: false,
        }
    }
}

/// Parse "x,y,z;x,y,z" into world points.
fn parse_curve_points(text: &str) -> Result<Vec<Vec3>, String> {
    let mut out = Vec::new();
    for part in text.split(';') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let nums: Vec<f32> = part
            .split(',')
            .map(|v| v.trim().parse::<f32>())
            .collect::<Result<Vec<f32>, _>>()
            .map_err(|_| format!("invalid point '{part}' (expected x,y,z)"))?;
        if nums.len() != 3 || nums.iter().any(|v| !v.is_finite()) {
            return Err(format!(
                "invalid point '{part}' (expected three numbers x,y,z)"
            ));
        }
        out.push(Vec3::new(nums[0], nums[1], nums[2]));
    }
    if out.len() < 2 {
        return Err("a curve needs at least two points (x,y,z;x,y,z)".to_owned());
    }
    Ok(out)
}

pub fn run(opts: &ScreenshotOptions) -> Result<(), String> {
    if opts.width == 0 || opts.height == 0 || opts.width > 4096 || opts.height > 4096 {
        return Err("screenshot dimensions must be between 1 and 4096".to_owned());
    }
    let ctx = egui::Context::default();
    let mode = theme::ThemeMode::parse(&opts.theme)
        .ok_or_else(|| format!("unknown theme '{}' (expected dark or light)", opts.theme))?;
    theme::set_mode(mode);
    theme::setup(&ctx);
    ctx.set_pixels_per_point(1.0);
    let raw_input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(
            Pos2::ZERO,
            Vec2::new(opts.width as f32, opts.height as f32),
        )),
        ..Default::default()
    };

    let mut deltas: Vec<(egui::TextureId, egui::epaint::ImageDelta)> = Vec::new();
    let mut final_paint_jobs = Vec::new();

    if opts.social_card {
        for _ in 0..2 {
            let out = ctx.run(raw_input.clone(), |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE.fill(theme::bg()))
                    .show(ctx, |ui| {
                        let rect = ui.max_rect();
                        draw_social_card(ui.painter(), rect);
                    });
            });
            deltas.extend(out.textures_delta.set.iter().cloned());
            final_paint_jobs = ctx.tessellate(out.shapes, 1.0);
        }
    } else {
        let mut app = EditorApp::new();
        if let Some(path) = &opts.open {
            app.open_document(&path.display().to_string());
        }
        if let Some(demo) = &opts.demo {
            app.load_demo(demo)?;
        }
        if let Some(v) = &opts.view {
            app.set_view_mode(v);
        }
        if let Some(t) = &opts.tab {
            app.set_inspector_tab(t);
        }
        if let Some(name) = &opts.brush {
            let kind = gouge_core::BrushKind::parse(name)
                .ok_or_else(|| format!("unknown brush '{name}'"))?;
            app.set_brush_kind(kind);
        }
        if let Some(name) = &opts.clip_mode {
            let mode = gouge_core::ClipMode::parse(name)
                .ok_or_else(|| format!("unknown clip mode '{name}' (plane or stroke)"))?;
            app.set_clip_mode(mode);
        }
        app.set_preview_settings(
            opts.preview,
            opts.cavity.unwrap_or(0.7),
            opts.curvature.unwrap_or(0.6),
        );
        if opts.dyn_topo {
            let min_r = opts.dyn_min_radius.unwrap_or(4.0);
            if !app.set_dynamic_topology(true, min_r, 1024.0, 3) {
                return Err(format!(
                    "dynamic topology before screenshot failed: {}",
                    app.status_text()
                ));
            }
        }
        if let Some(text) = &opts.surface_curve {
            let pts = parse_curve_points(text)?;
            app.do_add_curve_points(&pts)?;
            if opts.curve_closed {
                app.do_close_curve(true);
            }
            let mid = (pts.len() - 1) / 2;
            app.set_curve_selected_point(Some(mid));
            app.set_curve_tool("edit");
        }
        for spec in &opts.deform {
            let parts: Vec<&str> = spec.split(':').collect();
            if parts.len() != 3 {
                return Err(format!("--deform expects kind:axis:strength, got '{spec}'"));
            }
            let kind = gouge_core::DeformerKind::parse(parts[0])
                .ok_or_else(|| format!("unknown deformer kind '{}'", parts[0]))?;
            let axis = gouge_core::DeformAxis::parse(parts[1])
                .ok_or_else(|| format!("unknown deformer axis '{}'", parts[1]))?;
            let strength: f32 = parts[2]
                .parse()
                .map_err(|_| format!("invalid deformer strength '{}'", parts[2]))?;
            let doc = app.doc_mut().ok_or_else(|| "no document open".to_owned())?;
            doc.add_deformer(kind, axis, strength)?;
        }
        if !opts.deform.is_empty() {
            app.refresh_after_transform();
        }
        if let Some(text) = &opts.shell {
            let parts: Vec<&str> = text.split(',').collect();
            if parts.len() != 3 {
                return Err(format!(
                    "--shell expects thickness,smooth,source, got '{text}'"
                ));
            }
            let thickness: f32 = parts[0]
                .parse()
                .map_err(|_| format!("invalid shell thickness '{}'", parts[0]))?;
            let smooth: u32 = parts[1]
                .parse()
                .map_err(|_| format!("invalid shell smooth '{}'", parts[1]))?;
            let source = gouge_core::ShellSource::parse(parts[2])
                .ok_or_else(|| format!("unknown shell source '{}'", parts[2]))?;
            app.set_shell_options(thickness, smooth, source)?;
            app.set_shell_copy(!opts.no_shell_copy);
            if !app.do_extract_shell() {
                return Err(format!(
                    "extract shell before screenshot failed: {}",
                    app.status_text()
                ));
            }
        }
        if opts.rays.is_some() || opts.cone_deg.is_some() {
            let (rays, cone) = app.thin_ray_options();
            app.set_thin_ray_options(opts.rays.unwrap_or(rays), opts.cone_deg.unwrap_or(cone))?;
        }
        if opts.thickness_check {
            if let Some(min) = opts.thin_min {
                let (cav, _) = app.thin_options();
                app.set_thin_options(min, cav, opts.mark_thin)?;
            } else if opts.mark_thin {
                let (min, cav) = app.thin_options();
                app.set_thin_options(min, cav, true)?;
            }
            if !app.do_thickness_check() {
                return Err(format!(
                    "thickness check before screenshot failed: {}",
                    app.status_text()
                ));
            }
        }
        if opts.curve {
            app.set_falloff_curve(&[
                [0.0, 1.0],
                [0.18, 0.92],
                [0.42, 0.55],
                [0.68, 0.32],
                [0.86, 0.12],
                [1.0, 0.0],
            ])?;
        }
        if opts.unwrap {
            app.do_unwrap();
            app.wait_for_unwrap();
        }
        if opts.uv_new_set {
            app.do_new_uv_set();
        }
        if opts.uv_island.is_some()
            || opts.uv_snap.is_some()
            || opts.uv_pack_margin.is_some()
            || opts.uv_no_pack_rotate
        {
            app.set_uv_edit_options(
                opts.uv_island.unwrap_or(0),
                opts.uv_snap.unwrap_or(0.0),
                opts.uv_pack_margin.unwrap_or(2.0),
                !opts.uv_no_pack_rotate,
                true,
            )?;
        }
        if let Some(udim) = opts.uv_tile {
            if !app.do_set_island_tile(udim) {
                return Err(format!(
                    "assign UDIM tile before screenshot failed: {}",
                    app.unwrap_status()
                ));
            }
            app.do_activate_uv_tile(udim);
        }
        if opts.uv_pick_edge {
            app.set_seam_pick(true);
        }
        if opts.uv_island_b.is_some() || opts.uv_cross_tile || opts.uv_stitch_pick {
            app.set_uv_v19_options(
                opts.uv_island_b.unwrap_or(1),
                opts.uv_cross_tile,
                opts.uv_stitch_pick,
            )?;
        }
        if opts.uv_no_auto_resolve || opts.uv_strong_pack || opts.uv_pack_tiles.is_some() {
            let tiles = match opts.uv_pack_tiles.unwrap_or(1) {
                1 => 0,
                2 => 2,
                4 => 4,
                8 => 8,
                other => return Err(format!("--uv-pack-tiles expects 1, 2, 4 or 8, got {other}")),
            };
            app.set_uv_v110_options(!opts.uv_no_auto_resolve, opts.uv_strong_pack, tiles)?;
        }
        if opts.uv_merge_a.is_some() || opts.uv_merge_b.is_some() {
            app.set_uv_merge_pair(opts.uv_merge_a.unwrap_or(0), opts.uv_merge_b.unwrap_or(1))?;
            if !app.do_merge_islands() {
                return Err(format!(
                    "merge before screenshot failed: {}",
                    app.unwrap_status()
                ));
            }
        }
        if opts.uv_pack_run && !app.do_pack_uv() {
            return Err(format!(
                "pack before screenshot failed: {}",
                app.unwrap_status()
            ));
        }
        if let Some(tool) = &opts.margin_brush {
            app.set_margin_brush(
                tool,
                opts.margin_value.unwrap_or(0.1),
                opts.margin_radius.unwrap_or(0.15),
            )?;
            if let Some(text) = &opts.margin_points {
                let pts = parse_curve_points(text)?;
                app.apply_margin_stroke(&pts)?;
            }
        }
        if opts.cage_mesh_push {
            app.set_cage_push(true);
        }
        if let Some(ops) = &opts.cage_mesh_op {
            for part in ops.split(',') {
                let p = part.trim();
                if p.is_empty() {
                    continue;
                }
                if p == "push" {
                    app.ensure_cage_mesh();
                    app.apply_cage_stroke(&[glam::Vec3::ZERO], 0.02)?;
                } else if !app.do_cage_op(p) {
                    return Err(format!(
                        "cage mesh operation '{p}' before screenshot failed: {}",
                        app.status_text()
                    ));
                }
            }
        }
        if let Some(mode) = &opts.ao_denoise_mode {
            app.set_ao_denoise_mode(mode)?;
        }
        if opts.exr_compression.is_some() || opts.exr_tiles.is_some() {
            app.set_exr_options(
                opts.exr_compression.as_deref().unwrap_or("none"),
                opts.exr_tiles,
            )?;
        }
        for spec in &opts.tile_res {
            let (udim, res) = spec
                .split_once(':')
                .ok_or_else(|| format!("--tile-res expects UDIM:RES, got '{spec}'"))?;
            let udim: u32 = udim
                .trim()
                .parse()
                .map_err(|_| format!("invalid UDIM '{udim}' in --tile-res"))?;
            let res: u32 = res
                .trim()
                .parse()
                .map_err(|_| format!("invalid resolution '{res}' in --tile-res"))?;
            let tile = gouge_core::uv::parse_udim(udim)
                .ok_or_else(|| format!("UDIM {udim} is outside 1001..=1100"))?;
            app.set_tile_res(tile, res)?;
        }
        let v18_cage = |app: &mut EditorApp| -> Result<(), String> {
            app.set_cage_v18_options(
                opts.cage_mode.as_deref().unwrap_or("ray"),
                opts.bake_margin.unwrap_or(0.0),
                opts.cage_rays.unwrap_or(5),
                opts.cage_cone.unwrap_or(20.0),
                opts.ao_cone,
                opts.ao_samples
                    .unwrap_or(gouge_core::bake::DEFAULT_AO_SAMPLES),
                opts.ao_cone_deg.unwrap_or(60.0),
                opts.ao_denoise.unwrap_or(1),
            )
        };
        if opts.cage_mode.is_some() || opts.bake_margin.is_some() {
            v18_cage(&mut app)?;
            if opts.bake.is_none() {
                app.set_bake_mode("cage");
            }
        }
        if opts.ao_cone
            || opts.ao_samples.is_some()
            || opts.ao_cone_deg.is_some()
            || opts.ao_denoise.is_some()
        {
            app.set_uv_cone_ao(
                opts.ao_cone,
                opts.ao_samples
                    .unwrap_or(gouge_core::bake::DEFAULT_AO_SAMPLES),
                opts.ao_cone_deg.unwrap_or(60.0),
                opts.ao_denoise.unwrap_or(1),
            )?;
        }
        if let Some(text) = &opts.seams {
            let pts = parse_curve_points(text)?;
            app.paint_seams_path(&pts, 0.06)?;
            app.set_seam_tool(true);
        }
        if let Some(text) = &opts.lasso {
            let pts = parse_curve_points(text)?;
            app.apply_lasso_points(
                &pts,
                gouge_core::select::SelectMode::Replace,
                opts.lasso_feather.unwrap_or(0.0),
            )?;
        }
        if opts.bake_select {
            app.set_bake_select_only(true);
        }
        if opts.bake_wide {
            app.set_bake_wide(true, true);
        }
        if opts.cage_preview {
            app.set_bake_mode("cage");
            app.set_cage_preview(true);
        }
        if let Some(env) = opts.cage_envelope {
            app.set_cage_options(env, true, true, true)?;
        }
        if let Some(path) = &opts.import_mask {
            if !app.do_import_mask(&path.display().to_string()) {
                return Err(format!(
                    "import mask before screenshot failed: {}",
                    app.status_text()
                ));
            }
            app.wait_for_mesh();
        }
        if let Some(dir) = &opts.export_mask {
            let res = app.mask_res();
            app.do_export_mask(&dir.display().to_string(), res);
            if !dir.join("mask.png").exists() {
                return Err(format!(
                    "export mask before screenshot failed: {}",
                    app.status_text()
                ));
            }
        }
        if opts.bake_material.is_some() || opts.bake_no_mirror_reuse {
            app.set_bake_v110_options(opts.bake_material.as_deref(), !opts.bake_no_mirror_reuse);
        }
        if let Some(dir) = &opts.bake {
            app.set_bake_dir(&dir.display().to_string());
            let res = opts.bake_res.unwrap_or(512);
            if opts.bake_space.eq_ignore_ascii_case("cage") {
                let fmt = gouge_core::BakeFormat::parse(&opts.bake_format)
                    .ok_or_else(|| format!("unknown bake format '{}'", opts.bake_format))?;
                app.set_bake_mode("cage");
                app.set_uv_bake_options(res, fmt, gouge_core::NormalSpace::Tangent);
                app.set_cage_options(opts.cage_envelope.unwrap_or(0.05), true, true, true)?;
                v18_cage(&mut app)?;
                app.set_bake_select_only(opts.bake_select);
                app.set_cage_preview(opts.cage_preview);
                app.do_bake();
                app.wait_for_bake();
                if let Err(e) = app.bake_error() {
                    return Err(format!("cage bake before screenshot failed: {e}"));
                }
            } else if opts.bake_space.eq_ignore_ascii_case("uv") {
                let fmt = gouge_core::BakeFormat::parse(&opts.bake_format)
                    .ok_or_else(|| format!("unknown bake format '{}'", opts.bake_format))?;
                app.set_bake_mode("field");
                app.set_bake_space(BakeSpace::Uv);
                app.set_uv_bake_options(res, fmt, gouge_core::NormalSpace::Tangent);
                let list = opts
                    .bake_maps
                    .clone()
                    .unwrap_or_else(|| "normal,ao,cavity,curvature,thickness,color".to_owned());
                let mut maps = [false; 8];
                for name in list.split(',') {
                    match name.trim() {
                        "normal" => maps[0] = true,
                        "ao" => maps[1] = true,
                        "cavity" => maps[2] = true,
                        "curvature" => maps[3] = true,
                        "thickness" => maps[4] = true,
                        "color" | "colour" => maps[5] = true,
                        "ao_wide" | "aowide" => maps[6] = true,
                        "curvature_wide" | "curvwide" => maps[7] = true,
                        "all" => maps = [true; 8],
                        "" => {}
                        other => return Err(format!("unknown bake map '{other}'")),
                    }
                }
                if opts.bake_wide {
                    maps[6] = true;
                    maps[7] = true;
                }
                app.set_uv_bake_maps(maps[0], maps[1], maps[2], maps[3], maps[4], maps[5]);
                app.set_bake_wide(maps[6], maps[7]);
                app.set_bake_select_only(opts.bake_select);
            } else {
                app.set_bake_mode("field");
                app.set_bake_space(BakeSpace::World);
                app.set_bake_options(res, gouge_core::BakeView::Front);
            }
            app.do_bake();
            app.wait_for_bake();
            if let Err(e) = app.bake_error() {
                return Err(format!("bake before screenshot failed: {e}"));
            }
        }
        if opts.turntable {
            let Some(dir) = &opts.bake else {
                return Err(
                    "turntable screenshot needs --bake DIR for the output folder".to_owned(),
                );
            };
            app.set_bake_dir(&dir.display().to_string());
            app.set_turntable_v18_options(
                if opts.turntable_orbit {
                    "orbit"
                } else {
                    "spin"
                },
                opts.turntable_end.unwrap_or(360.0),
                opts.turntable_elevation.unwrap_or(15.0),
                opts.turntable_radius.unwrap_or(0.0),
                if opts.gif_per_frame {
                    "frame"
                } else {
                    "global"
                },
            )?;
            app.set_turntable_options(4, "y", 128)?;
            app.set_turntable_v110_options(opts.turntable_lossy, opts.webp_quality.unwrap_or(75))?;
            app.do_turntable();
            app.wait_for_turntable();
            if app.turntable_status().contains("failed") {
                return Err(format!(
                    "turntable before screenshot failed: {}",
                    app.turntable_status()
                ));
            }
        }
        // Extraction runs on a worker thread; screenshots wait for the fresh mesh.
        app.wait_for_mesh();
        // Two warm-up passes settle layout and upload the viewport texture; the third is captured.
        for pass in 0..3 {
            let out = ctx.run(raw_input.clone(), |ctx| {
                app.ui(ctx);
            });
            deltas.extend(out.textures_delta.set.iter().cloned());
            if pass == 2 {
                final_paint_jobs = ctx.tessellate(out.shapes, 1.0);
            }
        }
    }

    let (device, queue, adapter_info) = gouge_render::create_headless_gpu()
        .map_err(|err| format!("creating wgpu device for screenshot: {err}"))?;
    println!(
        "screenshot device: {} ({:?}, {:?})",
        adapter_info.name, adapter_info.backend, adapter_info.device_type
    );
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut renderer = egui_wgpu::Renderer::new(&device, format, None, 1, false);
    for (id, delta) in &deltas {
        renderer.update_texture(&device, &queue, *id, delta);
    }
    let screen_descriptor = egui_wgpu::ScreenDescriptor {
        size_in_pixels: [opts.width, opts.height],
        pixels_per_point: 1.0,
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("gouge-screenshot"),
        size: wgpu::Extent3d {
            width: opts.width,
            height: opts.height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("gouge-screenshot-encoder"),
    });
    let user_cmd_bufs = renderer.update_buffers(
        &device,
        &queue,
        &mut encoder,
        &final_paint_jobs,
        &screen_descriptor,
    );
    {
        let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("gouge-screenshot-pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: theme::bg().r() as f64 / 255.0,
                        g: theme::bg().g() as f64 / 255.0,
                        b: theme::bg().b() as f64 / 255.0,
                        a: 1.0,
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        renderer.render(
            &mut pass.forget_lifetime(),
            &final_paint_jobs,
            &screen_descriptor,
        );
    }
    let unpadded = opts.width * 4;
    let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let padded = unpadded.div_ceil(align) * align;
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("gouge-screenshot-readback"),
        size: padded as u64 * opts.height as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &readback,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
                rows_per_image: Some(opts.height),
            },
        },
        wgpu::Extent3d {
            width: opts.width,
            height: opts.height,
            depth_or_array_layers: 1,
        },
    );
    queue.submit(
        user_cmd_bufs
            .into_iter()
            .chain(std::iter::once(encoder.finish())),
    );
    let slice = readback.slice(..);
    let (tx, rx) = mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |result| {
        let _ = tx.send(result);
    });
    let _ = device.poll(wgpu::Maintain::Wait);
    rx.recv()
        .map_err(|err| format!("screenshot readback channel: {err}"))?
        .map_err(|err| format!("screenshot readback: {err}"))?;
    let mapped = slice.get_mapped_range();
    let mut rgba = Vec::with_capacity((opts.width * opts.height * 4) as usize);
    for row in 0..opts.height as usize {
        let start = row * padded as usize;
        rgba.extend_from_slice(&mapped[start..start + unpadded as usize]);
    }
    drop(mapped);
    readback.unmap();
    let bytes = write_png(&opts.out, opts.width, opts.height, &rgba)?;
    println!(
        "Wrote screenshot {} ({} x {}, {} bytes)",
        opts.out.display(),
        opts.width,
        opts.height,
        bytes
    );
    Ok(())
}

/// Meridian social card: dark studio backdrop, Gouge mark, wordmark, tagline and footer.
fn draw_social_card(painter: &egui::Painter, rect: Rect) {
    let bg = Color32::from_rgb(0x0B, 0x0B, 0x0C);
    painter.rect_filled(rect, 0.0, bg);
    // Soft studio glow behind the mark.
    let cx = rect.left() + rect.width() * 0.2;
    let cy = rect.center().y;
    for i in (1..=14).rev() {
        let t = i as f32 / 14.0;
        let r = 330.0 * t;
        let a = ((1.0 - t).powi(2) * 26.0) as u8;
        painter.circle_filled(
            Pos2::new(cx, cy),
            r,
            theme::alpha(Color32::from_rgb(0x4F, 0x5A, 0x7A), a),
        );
    }
    // Hairline frame.
    let inner = rect.shrink(36.0);
    painter.rect_stroke(
        inner,
        egui::CornerRadius::same(16),
        egui::Stroke::new(1.0_f32, theme::line()),
        egui::StrokeKind::Inside,
    );
    // Subtle grid dots.
    let mut x = inner.left() + 28.0;
    while x < inner.right() - 10.0 {
        let mut y = inner.top() + 28.0;
        while y < inner.bottom() - 10.0 {
            painter.circle_filled(
                Pos2::new(x, y),
                1.0,
                theme::alpha(theme::line_strong(), 150),
            );
            y += 28.0;
        }
        x += 28.0;
    }
    // Mark.
    let mark_center = Pos2::new(rect.left() + rect.width() * 0.2, cy - 6.0);
    theme::draw_mark(painter, mark_center, 92.0, theme::brand(), bg);
    // Wordmark and copy.
    let tx = rect.left() + rect.width() * 0.36;
    painter.text(
        Pos2::new(tx, cy - 96.0),
        Align2::LEFT_CENTER,
        "Gouge",
        FontId::new(104.0, FontFamily::Proportional),
        theme::text(),
    );
    painter.text(
        Pos2::new(tx + 4.0, cy + 6.0),
        Align2::LEFT_CENTER,
        "Sculpt with tens of millions of polygons.",
        FontId::new(27.0, FontFamily::Proportional),
        theme::muted(),
    );
    painter.text(
        Pos2::new(tx + 4.0, cy + 46.0),
        Align2::LEFT_CENTER,
        "Free and MIT licensed. Rust + wgpu. Linux, macOS, Windows.",
        FontId::new(19.0, FontFamily::Proportional),
        theme::faint(),
    );
    let chip = Rect::from_min_size(Pos2::new(tx + 4.0, cy + 76.0), Vec2::new(322.0, 30.0));
    painter.rect_filled(chip, egui::CornerRadius::same(15), theme::surface_2());
    painter.rect_stroke(
        chip,
        egui::CornerRadius::same(15),
        egui::Stroke::new(1.0_f32, theme::line_strong()),
        egui::StrokeKind::Inside,
    );
    painter.text(
        chip.center(),
        Align2::CENTER_CENTER,
        "v0.2.0  ·  github.com/opencodepers/gouge",
        FontId::new(13.0, FontFamily::Monospace),
        theme::muted(),
    );
}
