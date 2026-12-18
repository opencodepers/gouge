//! Meridian design tokens and shared widgets for the Gouge editor (dark studio palette).

use crate::icons::draw_icon;
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin,
    Painter, Pos2, Rect, Response, Sense, Stroke, StrokeKind, TextStyle, Ui, Vec2,
};
use std::sync::Arc;

// Meridian v1.1 tokens (dark studio).
pub const BG: Color32 = Color32::from_rgb(0x0B, 0x0B, 0x0C);
pub const SURFACE: Color32 = Color32::from_rgb(0x14, 0x14, 0x15);
pub const SURFACE_2: Color32 = Color32::from_rgb(0x1C, 0x1C, 0x1E);
pub const SURFACE_3: Color32 = Color32::from_rgb(0x23, 0x23, 0x26);
pub const LINE: Color32 = Color32::from_rgb(0x26, 0x26, 0x2A);
pub const LINE_STRONG: Color32 = Color32::from_rgb(0x3A, 0x3A, 0x40);
pub const TEXT: Color32 = Color32::from_rgb(0xF4, 0xF4, 0xF5);
pub const MUTED: Color32 = Color32::from_rgb(0xA1, 0xA1, 0xA9);
pub const FAINT: Color32 = Color32::from_rgb(0x76, 0x76, 0x7E);
pub const BRAND: Color32 = Color32::from_rgb(0xF4, 0xF4, 0xF5);
pub const ON_BRAND: Color32 = Color32::from_rgb(0x0B, 0x0B, 0x0C);
pub const SUCCESS: Color32 = Color32::from_rgb(0x1E, 0x9E, 0x6A);
pub const WARNING: Color32 = Color32::from_rgb(0xC9, 0x8A, 0x1B);
pub const DANGER: Color32 = Color32::from_rgb(0xD6, 0x45, 0x45);
pub const INFO: Color32 = Color32::from_rgb(0x4F, 0x7C, 0xFF);

pub fn alpha(color: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), a)
}

/// Install Inter and JetBrains Mono and the dark studio style on an egui context.
pub fn setup(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(
        "Inter".to_owned(),
        Arc::new(FontData::from_static(include_bytes!(
            "../assets/fonts/Inter.ttf"
        ))),
    );
    fonts.font_data.insert(
        "JetBrains Mono".to_owned(),
        Arc::new(FontData::from_static(include_bytes!(
            "../assets/fonts/JetBrainsMono.ttf"
        ))),
    );
    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, "Inter".to_owned());
    fonts
        .families
        .entry(FontFamily::Monospace)
        .or_default()
        .insert(0, "JetBrains Mono".to_owned());
    ctx.set_fonts(fonts);

    let mut style = (*ctx.style()).clone();
    style.visuals = egui::Visuals::dark();
    style.visuals.panel_fill = BG;
    style.visuals.window_fill = SURFACE;
    style.visuals.faint_bg_color = SURFACE_2;
    style.visuals.extreme_bg_color = BG;
    style.visuals.override_text_color = Some(TEXT);
    style.visuals.widgets.noninteractive.bg_fill = SURFACE;
    style.visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, MUTED);
    style.visuals.widgets.inactive.bg_fill = SURFACE_2;
    style.visuals.widgets.inactive.weak_bg_fill = SURFACE_2;
    style.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, LINE);
    style.visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    style.visuals.widgets.hovered.bg_fill = SURFACE_3;
    style.visuals.widgets.hovered.weak_bg_fill = SURFACE_3;
    style.visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, LINE_STRONG);
    style.visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, TEXT);
    style.visuals.widgets.active.bg_fill = SURFACE_3;
    style.visuals.widgets.active.weak_bg_fill = SURFACE_3;
    style.visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, BRAND);
    style.visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, TEXT);
    style.visuals.selection.bg_fill = alpha(INFO, 60);
    style.visuals.selection.stroke = Stroke::new(1.0_f32, INFO);
    style.visuals.window_stroke = Stroke::new(1.0_f32, LINE_STRONG);
    style.visuals.window_corner_radius = CornerRadius::same(12);
    style.spacing.item_spacing = Vec2::new(8.0, 8.0);
    style.spacing.button_padding = Vec2::new(10.0, 6.0);
    style.spacing.window_margin = Margin::same(16);
    style.text_styles.insert(
        TextStyle::Heading,
        FontId::new(17.0, FontFamily::Proportional),
    );
    style
        .text_styles
        .insert(TextStyle::Body, FontId::new(13.0, FontFamily::Proportional));
    style.text_styles.insert(
        TextStyle::Button,
        FontId::new(13.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Small,
        FontId::new(11.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Monospace,
        FontId::new(12.0, FontFamily::Monospace),
    );
    ctx.set_style(style);
}

/// Gouge brand mark: a clay stone with a gouge scoop cut out of the upper right and a chip.
/// `cut` must match the surface behind the mark.
pub fn draw_mark(painter: &Painter, center: Pos2, radius: f32, color: Color32, cut: Color32) {
    let r = radius;
    painter.circle_filled(center + Vec2::new(-r * 0.14, r * 0.10), r * 0.80, color);
    painter.circle_filled(center + Vec2::new(r * 0.62, -r * 0.56), r * 0.70, cut);
    painter.circle_filled(center + Vec2::new(r * 0.66, r * 0.42), r * 0.17, color);
}

/// A square icon-only button with a tooltip.
pub fn icon_button(
    ui: &mut Ui,
    icon: &str,
    tooltip: &str,
    active: bool,
    enabled: bool,
) -> Response {
    let size = Vec2::new(32.0, 32.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let hovered = response.hovered() && enabled;
    let painter = ui.painter();
    if active {
        painter.rect_filled(rect, CornerRadius::same(8), SURFACE_3);
        painter.rect_stroke(
            rect,
            CornerRadius::same(8),
            Stroke::new(1.0_f32, LINE_STRONG),
            StrokeKind::Inside,
        );
    } else if hovered {
        painter.rect_filled(rect, CornerRadius::same(8), SURFACE_2);
    }
    let color = if !enabled {
        FAINT
    } else if active || hovered {
        TEXT
    } else {
        MUTED
    };
    draw_icon(painter, rect.shrink(8.0), icon, color, 1.55);
    if response.hovered() {
        response.on_hover_text(tooltip)
    } else {
        response
    }
}

/// A button with a Lucide icon and a text label. Primary uses the brand fill.
pub fn action_button(
    ui: &mut Ui,
    icon: &str,
    label: &str,
    primary: bool,
    enabled: bool,
) -> Response {
    let font = FontId::new(13.0, FontFamily::Proportional);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), TEXT);
    let width = galley.size().x + 46.0;
    let height = 32.0;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    let hovered = response.hovered() && enabled;
    let painter = ui.painter();
    let fill = if !enabled {
        SURFACE_2
    } else if primary {
        if hovered {
            Color32::from_rgb(0xFF, 0xFF, 0xFF)
        } else {
            BRAND
        }
    } else if hovered {
        SURFACE_3
    } else {
        SURFACE_2
    };
    painter.rect_filled(rect, CornerRadius::same(8), fill);
    if !primary {
        painter.rect_stroke(
            rect,
            CornerRadius::same(8),
            Stroke::new(1.0_f32, if hovered { LINE_STRONG } else { LINE }),
            StrokeKind::Inside,
        );
    }
    let fg = if !enabled {
        FAINT
    } else if primary {
        ON_BRAND
    } else {
        TEXT
    };
    let icon_rect = Rect::from_center_size(
        egui::pos2(rect.left() + 18.0, rect.center().y),
        Vec2::splat(16.0),
    );
    draw_icon(painter, icon_rect, icon, fg, 1.6);
    painter.text(
        egui::pos2(rect.left() + 32.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        font,
        fg,
    );
    response
}

pub fn section_label(ui: &mut Ui, text: &str) {
    ui.label(
        egui::RichText::new(text.to_uppercase())
            .size(10.5)
            .color(FAINT)
            .strong(),
    );
}

/// A labelled key/value row in the inspector.
pub fn kv_row(ui: &mut Ui, key: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(key).size(12.0).color(MUTED));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                egui::RichText::new(value)
                    .size(12.0)
                    .color(TEXT)
                    .family(FontFamily::Monospace),
            );
        });
    });
}

/// Format a byte count as MiB with one decimal.
pub fn fmt_bytes(bytes: usize) -> String {
    let mib = bytes as f64 / (1024.0 * 1024.0);
    if mib >= 1.0 {
        format!("{mib:.1} MiB")
    } else {
        format!("{:.0} KiB", bytes as f64 / 1024.0)
    }
}

/// Format an integer with thousands separators.
pub fn fmt_count(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// Draw a small shaded clay ball swatch for a material and return its response.
pub fn material_swatch(ui: &mut Ui, color: [u8; 3], selected: bool, label: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(56.0, 64.0), Sense::click());
    let painter = ui.painter();
    let center = egui::pos2(rect.center().x, rect.top() + 24.0);
    let base = Color32::from_rgb(color[0], color[1], color[2]);
    let dark = Color32::from_rgb(
        (color[0] as f32 * 0.42) as u8,
        (color[1] as f32 * 0.40) as u8,
        (color[2] as f32 * 0.40) as u8,
    );
    let light = Color32::from_rgb(
        (color[0] as f32 + (255.0 - color[0] as f32) * 0.55) as u8,
        (color[1] as f32 + (255.0 - color[1] as f32) * 0.55) as u8,
        (color[2] as f32 + (255.0 - color[2] as f32) * 0.50) as u8,
    );
    // Soft shade: dark disc, offset base disc, highlight crescent.
    painter.circle_filled(center, 20.0, dark);
    painter.circle_filled(center + Vec2::new(-2.0, -2.5), 17.5, base);
    painter.circle_filled(center + Vec2::new(-6.5, -7.0), 7.5, alpha(light, 120));
    painter.circle_filled(
        center + Vec2::new(-8.0, -8.5),
        3.2,
        alpha(Color32::WHITE, 150),
    );
    if selected {
        painter.circle_stroke(center, 22.0, Stroke::new(1.5_f32, BRAND));
    } else if response.hovered() {
        painter.circle_stroke(center, 22.0, Stroke::new(1.0_f32, LINE_STRONG));
    }
    painter.text(
        egui::pos2(rect.center().x, rect.bottom() - 8.0),
        Align2::CENTER_CENTER,
        label,
        FontId::new(10.5, FontFamily::Proportional),
        if selected { TEXT } else { MUTED },
    );
    response.on_hover_text(label)
}
