//! Headless screenshot path for the editor. It runs the real `EditorApp::ui` code through an
//! offscreen egui-wgpu render target, so showcase images come from the app without a display.

use crate::app::EditorApp;
use crate::theme;
use eframe::egui::{self, Align2, Color32, FontFamily, FontId, Pos2, Rect, Vec2};
use gouge_render::write_png;
use std::path::PathBuf;
use std::sync::mpsc;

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
}

pub fn run(opts: &ScreenshotOptions) -> Result<(), String> {
    if opts.width == 0 || opts.height == 0 || opts.width > 4096 || opts.height > 4096 {
        return Err("screenshot dimensions must be between 1 and 4096".to_owned());
    }
    let ctx = egui::Context::default();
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
                    .frame(egui::Frame::NONE.fill(theme::BG))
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
        if let Some(dir) = &opts.bake {
            app.set_bake_dir(&dir.display().to_string());
            app.set_bake_options(512, gouge_core::BakeView::Front);
            app.do_bake();
            app.wait_for_bake();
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
                        r: 0.043,
                        g: 0.043,
                        b: 0.047,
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
        egui::Stroke::new(1.0_f32, theme::LINE),
        egui::StrokeKind::Inside,
    );
    // Subtle grid dots.
    let mut x = inner.left() + 28.0;
    while x < inner.right() - 10.0 {
        let mut y = inner.top() + 28.0;
        while y < inner.bottom() - 10.0 {
            painter.circle_filled(Pos2::new(x, y), 1.0, theme::alpha(theme::LINE_STRONG, 150));
            y += 28.0;
        }
        x += 28.0;
    }
    // Mark.
    let mark_center = Pos2::new(rect.left() + rect.width() * 0.2, cy - 6.0);
    theme::draw_mark(painter, mark_center, 92.0, theme::BRAND, bg);
    // Wordmark and copy.
    let tx = rect.left() + rect.width() * 0.36;
    painter.text(
        Pos2::new(tx, cy - 96.0),
        Align2::LEFT_CENTER,
        "Gouge",
        FontId::new(104.0, FontFamily::Proportional),
        theme::TEXT,
    );
    painter.text(
        Pos2::new(tx + 4.0, cy + 6.0),
        Align2::LEFT_CENTER,
        "Sculpt with tens of millions of polygons.",
        FontId::new(27.0, FontFamily::Proportional),
        theme::MUTED,
    );
    painter.text(
        Pos2::new(tx + 4.0, cy + 46.0),
        Align2::LEFT_CENTER,
        "Free and MIT licensed. Rust + wgpu. Linux, macOS, Windows.",
        FontId::new(19.0, FontFamily::Proportional),
        theme::FAINT,
    );
    let chip = Rect::from_min_size(Pos2::new(tx + 4.0, cy + 76.0), Vec2::new(322.0, 30.0));
    painter.rect_filled(chip, egui::CornerRadius::same(15), theme::SURFACE_2);
    painter.rect_stroke(
        chip,
        egui::CornerRadius::same(15),
        egui::Stroke::new(1.0_f32, theme::LINE_STRONG),
        egui::StrokeKind::Inside,
    );
    painter.text(
        chip.center(),
        Align2::CENTER_CENTER,
        "v0.2.0  ·  github.com/opencodepers/gouge",
        FontId::new(13.0, FontFamily::Monospace),
        theme::MUTED,
    );
}
