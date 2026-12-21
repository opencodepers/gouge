//! GitHub Octicons for the Gouge editor.
//!
//! The SVG sources in `assets/octicons/svg/` are unmodified 16px Octicons from
//! <https://github.com/primer/octicons> (MIT licence, see `assets/octicons/LICENSE.txt`).
//! `scripts/gen-octicons.py` rasterizes them to white 64x64 RGBA PNGs in
//! `assets/octicons/png/`; this module decodes a PNG once, caches it as an egui texture and
//! draws it tinted with the requested colour, so icons stay crisp at any DPI and no font
//! glyphs or emoji are used in the interface.

use eframe::egui::{self, Color32, Painter, Pos2, Rect, TextureHandle, TextureOptions};

/// Shipped Octicons (name, PNG bytes), all rasterized from the committed SVGs.
const ICONS: &[(&str, &[u8])] = &[
    ("alert", include_bytes!("../assets/octicons/png/alert.png")),
    (
        "arrow-down",
        include_bytes!("../assets/octicons/png/arrow-down.png"),
    ),
    (
        "arrow-switch",
        include_bytes!("../assets/octicons/png/arrow-switch.png"),
    ),
    (
        "arrow-up",
        include_bytes!("../assets/octicons/png/arrow-up.png"),
    ),
    ("check", include_bytes!("../assets/octicons/png/check.png")),
    (
        "circle",
        include_bytes!("../assets/octicons/png/circle.png"),
    ),
    (
        "circle-slash",
        include_bytes!("../assets/octicons/png/circle-slash.png"),
    ),
    (
        "cursor",
        include_bytes!("../assets/octicons/png/cursor.png"),
    ),
    ("dash", include_bytes!("../assets/octicons/png/dash.png")),
    (
        "download",
        include_bytes!("../assets/octicons/png/download.png"),
    ),
    (
        "file-added",
        include_bytes!("../assets/octicons/png/file-added.png"),
    ),
    (
        "file-directory-open-fill",
        include_bytes!("../assets/octicons/png/file-directory-open-fill.png"),
    ),
    (
        "file-media",
        include_bytes!("../assets/octicons/png/file-media.png"),
    ),
    ("gear", include_bytes!("../assets/octicons/png/gear.png")),
    (
        "grabber",
        include_bytes!("../assets/octicons/png/grabber.png"),
    ),
    ("image", include_bytes!("../assets/octicons/png/image.png")),
    ("info", include_bytes!("../assets/octicons/png/info.png")),
    (
        "mirror",
        include_bytes!("../assets/octicons/png/mirror.png"),
    ),
    ("moon", include_bytes!("../assets/octicons/png/moon.png")),
    (
        "package",
        include_bytes!("../assets/octicons/png/package.png"),
    ),
    (
        "paintbrush",
        include_bytes!("../assets/octicons/png/paintbrush.png"),
    ),
    (
        "pencil",
        include_bytes!("../assets/octicons/png/pencil.png"),
    ),
    ("plus", include_bytes!("../assets/octicons/png/plus.png")),
    ("pulse", include_bytes!("../assets/octicons/png/pulse.png")),
    ("redo", include_bytes!("../assets/octicons/png/redo.png")),
    (
        "screen-full",
        include_bytes!("../assets/octicons/png/screen-full.png"),
    ),
    (
        "screen-normal",
        include_bytes!("../assets/octicons/png/screen-normal.png"),
    ),
    (
        "shield",
        include_bytes!("../assets/octicons/png/shield.png"),
    ),
    (
        "shield-slash",
        include_bytes!("../assets/octicons/png/shield-slash.png"),
    ),
    (
        "sparkle",
        include_bytes!("../assets/octicons/png/sparkle.png"),
    ),
    (
        "split-view",
        include_bytes!("../assets/octicons/png/split-view.png"),
    ),
    (
        "square",
        include_bytes!("../assets/octicons/png/square.png"),
    ),
    ("stack", include_bytes!("../assets/octicons/png/stack.png")),
    (
        "stack-add",
        include_bytes!("../assets/octicons/png/stack-add.png"),
    ),
    ("sun", include_bytes!("../assets/octicons/png/sun.png")),
    ("sync", include_bytes!("../assets/octicons/png/sync.png")),
    ("tab", include_bytes!("../assets/octicons/png/tab.png")),
    ("trash", include_bytes!("../assets/octicons/png/trash.png")),
    ("undo", include_bytes!("../assets/octicons/png/undo.png")),
    (
        "unwrap",
        include_bytes!("../assets/octicons/png/unwrap.png"),
    ),
    (
        "upload",
        include_bytes!("../assets/octicons/png/upload.png"),
    ),
    ("x", include_bytes!("../assets/octicons/png/x.png")),
    (
        "zoom-in",
        include_bytes!("../assets/octicons/png/zoom-in.png"),
    ),
    (
        "zoom-out",
        include_bytes!("../assets/octicons/png/zoom-out.png"),
    ),
];

/// Older icon names used by existing call sites, mapped to the shipped Octicon for that role.
const ALIASES: &[(&str, &str)] = &[
    ("box", "package"),
    ("brush", "paintbrush"),
    ("crop", "tab"),
    ("eraser", "circle-slash"),
    ("expand", "screen-full"),
    ("file-plus", "file-added"),
    ("flip-horizontal-2", "mirror"),
    ("folder-open", "file-directory-open-fill"),
    ("hand", "grabber"),
    ("layers", "stack"),
    ("maximize-2", "screen-full"),
    ("minus", "dash"),
    ("mouse-pointer-2", "cursor"),
    ("move", "arrow-switch"),
    ("palette", "paintbrush"),
    ("redo-2", "redo"),
    ("refresh-cw", "sync"),
    ("rotate-3d", "sync"),
    ("save", "download"),
    ("settings", "gear"),
    ("shield-off", "shield-slash"),
    ("shrink", "screen-normal"),
    ("slice", "split-view"),
    ("sparkles", "sparkle"),
    ("square-dashed", "square"),
    ("trash-2", "trash"),
    ("triangle-alert", "alert"),
    ("undo-2", "undo"),
    ("waves", "pulse"),
];

fn canonical(name: &str) -> &str {
    if ICONS.iter().any(|(key, _)| *key == name) {
        return name;
    }
    ALIASES
        .iter()
        .find(|(alias, _)| *alias == name)
        .map(|(_, target)| *target)
        .unwrap_or("")
}

fn png_bytes(name: &str) -> Option<&'static [u8]> {
    ICONS
        .iter()
        .find(|(key, _)| *key == name)
        .map(|(_, bytes)| *bytes)
}

/// Canonical names of the shipped Octicons.
pub fn names() -> Vec<&'static str> {
    ICONS.iter().map(|(name, _)| *name).collect()
}

/// True when `name` (a canonical name or one of the legacy aliases) resolves to a shipped
/// Octicon.
pub fn has_icon(name: &str) -> bool {
    !canonical(name).is_empty()
}

/// Decode a shipped Octicon (or an alias) into a 64x64 RGBA image: white shapes with straight
/// alpha, ready to be tinted or shown directly.
pub fn icon_image(name: &str) -> Option<egui::ColorImage> {
    let (w, h, rgba) = decode_png(png_bytes(canonical(name))?)?;
    Some(egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba))
}

/// Decode a 64x64 RGBA PNG into straight alpha pixels.
fn decode_png(png: &[u8]) -> Option<(usize, usize, Vec<u8>)> {
    let decoder = png::Decoder::new(std::io::Cursor::new(png));
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let frame = reader.next_frame(&mut buf).ok()?;
    if frame.color_type != png::ColorType::Rgba || frame.bit_depth != png::BitDepth::Eight {
        return None;
    }
    let w = frame.width as usize;
    let h = frame.height as usize;
    Some((w, h, buf[..frame.buffer_size()].to_vec()))
}

/// Draw an Octicon centred in `rect`, tinted with `color`. `stroke_px` is accepted for
/// compatibility with the old stroke icons and ignored: Octicons are filled shapes.
/// Unknown names draw nothing.
pub fn draw_icon(painter: &Painter, rect: Rect, name: &str, color: Color32, stroke_px: f32) {
    let _ = stroke_px;
    let key = canonical(name);
    if key.is_empty() {
        return;
    }
    let side = rect.width().min(rect.height());
    if side <= 1.0 {
        return;
    }
    let Some(png) = png_bytes(key) else {
        return;
    };
    let ctx = painter.ctx();
    let id = egui::Id::new(("gouge-octicon", key));
    let cached = ctx.data(|d| d.get_temp::<TextureHandle>(id));
    let texture = match cached {
        Some(tex) => tex,
        None => {
            let Some((w, h, rgba)) = decode_png(png) else {
                return;
            };
            let image = egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba);
            let tex = ctx.load_texture(format!("octicon-{key}"), image, TextureOptions::LINEAR);
            ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
            tex
        }
    };
    let target = Rect::from_center_size(rect.center(), egui::Vec2::splat(side));
    painter.image(
        texture.id(),
        target,
        Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
        color,
    );
}
