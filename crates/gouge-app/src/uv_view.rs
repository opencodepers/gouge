//! UV view canvas: draws the UV layout as an atlas image with island tints, triangle
//! wireframe and highlighted seams, cached as an egui texture.

use crate::theme::{self, ThemeMode};
use eframe::egui::{self, Color32, ColorImage, TextureHandle, TextureOptions};
use gouge_core::UvLayout;

/// Default canvas resolution in pixels.
pub const CANVAS_SIZE: u32 = 768;

/// Cached atlas texture for the UV tab.
/// Quantised UV edge endpoints, used to find island borders and seams.
type EdgeKey = ((i64, i64), (i64, i64));

pub struct UvCanvas {
    tex: Option<TextureHandle>,
    key: u64,
}

impl Default for UvCanvas {
    fn default() -> Self {
        Self::new()
    }
}

impl UvCanvas {
    pub fn new() -> Self {
        Self { tex: None, key: 0 }
    }

    /// Drop the cached texture so the next frame rebuilds it.
    pub fn invalidate(&mut self) {
        self.tex = None;
        self.key = 0;
    }

    fn layout_key(uv: &UvLayout, mode: ThemeMode, size: u32) -> u64 {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        let mut mix = |v: u64| {
            h ^= v;
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        };
        mix(uv.uvs.len() as u64);
        mix(uv.triangles as u64);
        mix(uv.ms.to_bits());
        mix(uv.angle_deg.to_bits() as u64);
        mix(uv.active_tile as u64);
        mix(mode as u64 + 1);
        mix(size as u64);
        // Hash every corner and island tile so island edits, tile assignments and repacks
        // always rebuild the atlas texture.
        for c in &uv.uvs {
            mix(c[0].to_bits() as u64);
            mix(c[1].to_bits() as u64);
        }
        for isl in &uv.islands {
            mix(isl.tile as u64);
            mix(isl.uv_area.to_bits() as u64);
        }
        h
    }

    /// Return the cached atlas texture, rebuilding it when the layout or theme changed.
    pub fn texture(&mut self, ctx: &egui::Context, uv: &UvLayout) -> &TextureHandle {
        let mode = theme::mode();
        let key = Self::layout_key(uv, mode, CANVAS_SIZE);
        if self.tex.is_none() || self.key != key {
            let image = Self::image(uv, mode, CANVAS_SIZE);
            self.tex = Some(ctx.load_texture("gouge-uv-atlas", image, TextureOptions::LINEAR));
            self.key = key;
        }
        self.tex.as_ref().expect("texture was just set")
    }

    /// Render the atlas image for a layout: checker background, island fills, triangle
    /// wireframe and seam edges on top.
    pub fn image(uv: &UvLayout, mode: ThemeMode, size: u32) -> ColorImage {
        let s = size as usize;
        let mut px = vec![Color32::TRANSPARENT; s * s];
        let (check_a, check_b) = match mode {
            ThemeMode::Dark => (
                Color32::from_rgb(0x0d, 0x11, 0x17),
                Color32::from_rgb(0x16, 0x1c, 0x24),
            ),
            ThemeMode::Light => (
                Color32::from_rgb(0xff, 0xff, 0xff),
                Color32::from_rgb(0xef, 0xf2, 0xf5),
            ),
        };
        let cell = (s / 24).max(4);
        for y in 0..s {
            for x in 0..s {
                let alt = ((x / cell) + (y / cell)).is_multiple_of(2);
                px[y * s + x] = if alt { check_a } else { check_b };
            }
        }
        let tris = uv.uvs.len() / 3;
        if tris == 0 {
            return image_from(s, px);
        }
        // Island membership: triangles that share a UV corner belong to the same island.
        let mut parent: Vec<u32> = (0..tris as u32).collect();
        fn find(p: &mut [u32], mut a: u32) -> u32 {
            while p[a as usize] != a {
                p[a as usize] = p[p[a as usize] as usize];
                a = p[a as usize];
            }
            a
        }
        let quant = |c: [f32; 2]| -> (i64, i64) {
            (
                (c[0].clamp(0.0, 1.0) * 65535.0).round() as i64,
                (c[1].clamp(0.0, 1.0) * 65535.0).round() as i64,
            )
        };
        let mut corner_owner: std::collections::HashMap<(i64, i64), u32> =
            std::collections::HashMap::with_capacity(tris);
        for t in 0..tris {
            for k in 0..3 {
                let key = quant(uv.uvs[t * 3 + k]);
                match corner_owner.get(&key) {
                    Some(&other) => {
                        let a = find(&mut parent, t as u32);
                        let b = find(&mut parent, other);
                        if a != b {
                            parent[a as usize] = b;
                        }
                    }
                    None => {
                        corner_owner.insert(key, t as u32);
                    }
                }
            }
        }
        let mut island_ids: std::collections::HashMap<u32, usize> =
            std::collections::HashMap::new();
        let mut tri_island = vec![0usize; tris];
        for (t, slot) in tri_island.iter_mut().enumerate() {
            let root = find(&mut parent, t as u32);
            let next = island_ids.len();
            let id = *island_ids.entry(root).or_insert(next);
            *slot = id;
        }
        // Only draw the islands that live on the active UDIM tile. Island UVs are tile-local,
        // so different tiles would otherwise overlap in the single atlas view.
        let tri_on_active_tile = |t: usize| -> bool {
            if !uv.is_udim() || uv.tri_island.len() != tris {
                return true;
            }
            let island = uv.tri_island[t] as usize;
            uv.islands
                .get(island)
                .is_none_or(|isl| isl.tile == uv.active_tile)
        };
        let island_colors: Vec<Color32> = (0..island_ids.len())
            .map(|i| island_tint(i, mode))
            .collect();
        let to_px = |c: [f32; 2]| -> (f32, f32) {
            (
                c[0].clamp(0.0, 1.0) * (s - 1) as f32,
                (1.0 - c[1].clamp(0.0, 1.0)) * (s - 1) as f32,
            )
        };
        // Fill every triangle with its island tint blended over the checker.
        let mut uv_px: Vec<(f32, f32)> = uv.uvs.iter().map(|c| to_px(*c)).collect();
        for t in 0..tris {
            if !tri_on_active_tile(t) {
                continue;
            }
            let (a, b, c) = (uv_px[t * 3], uv_px[t * 3 + 1], uv_px[t * 3 + 2]);
            let min_x = a.0.min(b.0).min(c.0).floor().max(0.0) as usize;
            let max_x = (a.0.max(b.0).max(c.0).ceil() as usize).min(s - 1);
            let min_y = a.1.min(b.1).min(c.1).floor().max(0.0) as usize;
            let max_y = (a.1.max(b.1).max(c.1).ceil() as usize).min(s - 1);
            let area = (b.0 - a.0) * (c.1 - a.1) - (c.0 - a.0) * (b.1 - a.1);
            if area.abs() < 1e-9 {
                continue;
            }
            let tint = island_colors[tri_island[t]];
            for y in min_y..=max_y {
                for x in min_x..=max_x {
                    let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                    let w0 = ((b.0 - fx) * (c.1 - fy) - (c.0 - fx) * (b.1 - fy)) / area;
                    let w1 = ((c.0 - fx) * (a.1 - fy) - (a.0 - fx) * (c.1 - fy)) / area;
                    let w2 = 1.0 - w0 - w1;
                    if w0 >= -0.02 && w1 >= -0.02 && w2 >= -0.02 {
                        let dst = px[y * s + x];
                        let fill = match mode {
                            ThemeMode::Dark => 0.62,
                            ThemeMode::Light => 0.78,
                        };
                        px[y * s + x] = blend(dst, tint, fill);
                    }
                }
            }
        }
        // Wireframe: thin lines in the muted text colour on light meshes; dense sculpt meshes
        // skip the triangle edges so island tints and seams stay readable.
        let wire_alpha = if tris > 8000 { 0 } else { 70 };
        let wire = match mode {
            ThemeMode::Dark => Color32::from_rgba_unmultiplied(0xe6, 0xed, 0xf3, wire_alpha),
            ThemeMode::Light => Color32::from_rgba_unmultiplied(0x1f, 0x23, 0x28, wire_alpha),
        };
        let seam_color = match mode {
            ThemeMode::Dark => Color32::from_rgb(0x58, 0xa6, 0xff),
            ThemeMode::Light => Color32::from_rgb(0x09, 0x69, 0xda),
        };
        // Seam edges: UV edges used once (island border) or shared by two islands.
        let mut edge_info: std::collections::HashMap<EdgeKey, (u32, usize)> =
            std::collections::HashMap::with_capacity(tris * 3);
        for t in 0..tris {
            if !tri_on_active_tile(t) {
                continue;
            }
            for k in 0..3 {
                let p = quant(uv.uvs[t * 3 + k]);
                let q = quant(uv.uvs[t * 3 + (k + 1) % 3]);
                let key = if p <= q { (p, q) } else { (q, p) };
                let e = edge_info.entry(key).or_insert((0, tri_island[t]));
                e.0 += 1;
                if e.1 != tri_island[t] {
                    e.1 = usize::MAX;
                }
            }
        }
        let mut seams: Vec<((f32, f32), (f32, f32))> = Vec::new();
        for t in 0..tris {
            if !tri_on_active_tile(t) {
                continue;
            }
            for k in 0..3 {
                let i0 = t * 3 + k;
                let i1 = t * 3 + (k + 1) % 3;
                let p = quant(uv.uvs[i0]);
                let q = quant(uv.uvs[i1]);
                let key = if p <= q { (p, q) } else { (q, p) };
                if let Some(&(count, isl)) = edge_info.get(&key) {
                    if count != 2 || isl == usize::MAX {
                        seams.push((uv_px[i0], uv_px[i1]));
                    } else if wire_alpha > 0 {
                        draw_line(&mut px, s, uv_px[i0], uv_px[i1], wire, 1.0);
                    }
                }
            }
        }
        let _ = &mut uv_px;
        for (a, b) in seams {
            draw_line(&mut px, s, a, b, seam_color, 2.2);
        }
        image_from(s, px)
    }
}

fn image_from(s: usize, px: Vec<Color32>) -> ColorImage {
    let mut img = ColorImage::new([s, s], Color32::TRANSPARENT);
    img.pixels = px;
    img
}

fn blend(dst: Color32, src: Color32, a: f32) -> Color32 {
    let f = |d: u8, c: u8| -> u8 { (d as f32 + (c as f32 - d as f32) * a).round() as u8 };
    Color32::from_rgb(
        f(dst.r(), src.r()),
        f(dst.g(), src.g()),
        f(dst.b(), src.b()),
    )
}

fn hsv(h: f32, s: f32, v: f32) -> Color32 {
    let h = (h % 360.0 + 360.0) % 360.0 / 60.0;
    let c = v * s;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    Color32::from_rgb(
        ((r + m) * 255.0).round() as u8,
        ((g + m) * 255.0).round() as u8,
        ((b + m) * 255.0).round() as u8,
    )
}

fn island_tint(i: usize, mode: ThemeMode) -> Color32 {
    let hue = (i as f32 * 137.508 + 205.0) % 360.0;
    match mode {
        ThemeMode::Dark => hsv(hue, 0.55, 0.72),
        ThemeMode::Light => hsv(hue, 0.45, 0.93),
    }
}

fn draw_line(
    px: &mut [Color32],
    s: usize,
    a: (f32, f32),
    b: (f32, f32),
    color: Color32,
    width: f32,
) {
    let r = width * 0.5;
    let steps = ((b.0 - a.0).abs().max((b.1 - a.1).abs())).ceil().max(1.0) as usize;
    let mut plot = |cx: f32, cy: f32| {
        let lo_x = (cx - r).floor().max(0.0) as usize;
        let hi_x = (cx + r).ceil().min(s as f32 - 1.0) as usize;
        let lo_y = (cy - r).floor().max(0.0) as usize;
        let hi_y = (cy + r).ceil().min(s as f32 - 1.0) as usize;
        for y in lo_y..=hi_y {
            for x in lo_x..=hi_x {
                let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
                let d = (dx * dx + dy * dy).sqrt();
                if d <= r + 0.5 {
                    let cover = (r + 0.5 - d).clamp(0.0, 1.0);
                    let dst = px[y * s + x];
                    px[y * s + x] = blend(dst, color, cover * (color.a() as f32) / 255.0);
                }
            }
        }
    };
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        plot(a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
    }
}
