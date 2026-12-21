//! GitHub Primer theme for the Gouge editor: Primer primitives tokens for dark and light,
//! 4px spacing grid, 1px borders and Primer component styling on the native egui theme.
//!
//! Tokens follow `@primer/primitives` naming: canvas (default, subtle, inset), border (muted,
//! default), foreground (default, muted, subtle), accent, success, attention, danger and the
//! primary button colours. Call [`set_mode`] and [`apply`] to switch between dark and light.

use crate::icons::draw_icon;
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin,
    Painter, Pos2, Rect, Response, Sense, Stroke, StrokeKind, TextStyle, Ui, Vec2,
};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

/// Colour scheme of the editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeMode {
    Dark,
    Light,
}

impl ThemeMode {
    pub fn name(self) -> &'static str {
        match self {
            ThemeMode::Dark => "dark",
            ThemeMode::Light => "light",
        }
    }

    pub fn parse(s: &str) -> Option<ThemeMode> {
        match s.to_ascii_lowercase().as_str() {
            "dark" => Some(ThemeMode::Dark),
            "light" => Some(ThemeMode::Light),
            _ => None,
        }
    }
}

static MODE: AtomicU8 = AtomicU8::new(0);

/// Current theme mode (default dark).
pub fn mode() -> ThemeMode {
    if MODE.load(Ordering::Relaxed) == 1 {
        ThemeMode::Light
    } else {
        ThemeMode::Dark
    }
}

/// Set the theme mode. Call [`apply`] afterwards to restyle a live egui context.
pub fn set_mode(mode: ThemeMode) {
    MODE.store(
        match mode {
            ThemeMode::Dark => 0,
            ThemeMode::Light => 1,
        },
        Ordering::Relaxed,
    );
}

/// Flip dark and light.
pub fn toggle() -> ThemeMode {
    let next = match mode() {
        ThemeMode::Dark => ThemeMode::Light,
        ThemeMode::Light => ThemeMode::Dark,
    };
    set_mode(next);
    next
}

fn c(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// Primer `canvas.default`: app background.
pub fn bg() -> Color32 {
    match mode() {
        ThemeMode::Dark => c(0x0D1117),
        ThemeMode::Light => c(0xFFFFFF),
    }
}

/// Primer `canvas.subtle`: panels and cards.
pub fn surface() -> Color32 {
    match mode() {
        ThemeMode::Dark => c(0x151B23),
        ThemeMode::Light => c(0xF6F8FA),
    }
}

/// Primer `neutral.muted`: controls and inset surfaces.
pub fn surface_2() -> Color32 {
    match mode() {
        ThemeMode::Dark => c(0x1F2630),
        ThemeMode::Light => c(0xEAEEF2),
    }
}

/// Hover and pressed control fill.
pub fn surface_3() -> Color32 {
    match mode() {
        ThemeMode::Dark => c(0x262C36),
        ThemeMode::Light => c(0xDDE3EA),
    }
}

/// Primer `border.muted`: quiet separators.
pub fn line() -> Color32 {
    match mode() {
        ThemeMode::Dark => c(0x21262D),
        ThemeMode::Light => c(0xD8DEE4),
    }
}

/// Primer `border.default`: control and panel borders.
pub fn line_strong() -> Color32 {
    match mode() {
        ThemeMode::Dark => c(0x30363D),
        ThemeMode::Light => c(0xB7C0CA),
    }
}

/// Primer `fg.default`: primary text.
pub fn text() -> Color32 {
    match mode() {
        ThemeMode::Dark => c(0xE6EDF3),
        ThemeMode::Light => c(0x1F2328),
    }
}

/// Primer `fg.muted`: secondary text.
pub fn muted() -> Color32 {
    match mode() {
        ThemeMode::Dark => c(0x9198A1),
        ThemeMode::Light => c(0x59636E),
    }
}

/// Primer `fg.subtle`: hints and captions.
pub fn faint() -> Color32 {
    match mode() {
        ThemeMode::Dark => c(0x6E7681),
        ThemeMode::Light => c(0x6E7781),
    }
}

/// Primer `accent.fg`: links, focus rings and selected outlines.
pub fn brand() -> Color32 {
    match mode() {
        ThemeMode::Dark => c(0x2F81F7),
        ThemeMode::Light => c(0x0969DA),
    }
}

/// Text on an accent fill.
pub fn on_brand() -> Color32 {
    c(0xFFFFFF)
}

/// Primer `success.fg`.
pub fn success() -> Color32 {
    match mode() {
        ThemeMode::Dark => c(0x3FB950),
        ThemeMode::Light => c(0x1A7F37),
    }
}

/// Primer `attention.fg`.
pub fn warning() -> Color32 {
    match mode() {
        ThemeMode::Dark => c(0xD29922),
        ThemeMode::Light => c(0x9A6700),
    }
}

/// Primer `danger.fg`.
pub fn danger() -> Color32 {
    match mode() {
        ThemeMode::Dark => c(0xF85149),
        ThemeMode::Light => c(0xCF222E),
    }
}

/// Primer `accent.fg` (same as [`brand`]).
pub fn info() -> Color32 {
    brand()
}

/// Primer primary button fill (`btn-primary-bg`).
pub fn primary() -> Color32 {
    match mode() {
        ThemeMode::Dark => c(0x238636),
        ThemeMode::Light => c(0x1F883D),
    }
}

/// Primer primary button hover fill.
pub fn primary_hover() -> Color32 {
    match mode() {
        ThemeMode::Dark => c(0x2EA043),
        ThemeMode::Light => c(0x1A7F37),
    }
}

/// Error text on a danger fill.
pub fn on_danger() -> Color32 {
    c(0xFFFFFF)
}

pub fn alpha(color: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), a)
}

/// Install Inter and JetBrains Mono and restyle an egui context with the Primer theme.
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
    apply(ctx);
}

/// Apply the current dark or light Primer style to a live egui context.
pub fn apply(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    let visuals = match mode() {
        ThemeMode::Dark => egui::Visuals::dark(),
        ThemeMode::Light => egui::Visuals::light(),
    };
    style.visuals = visuals;
    let v = &mut style.visuals;
    v.panel_fill = bg();
    v.window_fill = surface();
    v.faint_bg_color = surface_2();
    v.extreme_bg_color = match mode() {
        ThemeMode::Dark => c(0x010409),
        ThemeMode::Light => c(0xFFFFFF),
    };
    v.code_bg_color = surface_2();
    v.override_text_color = Some(text());
    v.window_stroke = Stroke::new(1.0_f32, line_strong());
    v.window_corner_radius = CornerRadius::same(12);
    v.menu_corner_radius = CornerRadius::same(8);
    v.widgets.noninteractive.bg_fill = surface();
    v.widgets.noninteractive.weak_bg_fill = surface();
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, line());
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, muted());
    v.widgets.inactive.bg_fill = surface_2();
    v.widgets.inactive.weak_bg_fill = surface_2();
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, line_strong());
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, text());
    v.widgets.hovered.bg_fill = surface_3();
    v.widgets.hovered.weak_bg_fill = surface_3();
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, line_strong());
    v.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, text());
    v.widgets.active.bg_fill = surface_3();
    v.widgets.active.weak_bg_fill = surface_3();
    v.widgets.active.bg_stroke = Stroke::new(1.0_f32, brand());
    v.widgets.active.fg_stroke = Stroke::new(1.0_f32, text());
    v.widgets.open.bg_fill = surface_3();
    v.widgets.open.weak_bg_fill = surface_3();
    v.widgets.open.bg_stroke = Stroke::new(1.0_f32, line_strong());
    v.widgets.open.fg_stroke = Stroke::new(1.0_f32, text());
    v.selection.bg_fill = alpha(brand(), if mode() == ThemeMode::Dark { 70 } else { 50 });
    v.selection.stroke = Stroke::new(1.0_f32, brand());
    v.hyperlink_color = brand();
    v.warn_fg_color = warning();
    v.error_fg_color = danger();
    // 4px spacing grid.
    style.spacing.item_spacing = Vec2::new(8.0, 4.0);
    style.spacing.button_padding = Vec2::new(8.0, 4.0);
    style.spacing.window_margin = Margin::same(12);
    style.spacing.menu_margin = Margin::same(4);
    style.spacing.indent = 16.0;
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

/// A square icon-only button with a tooltip, styled as a Primer invisible/subtle icon button.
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
        painter.rect_filled(rect, CornerRadius::same(6), surface_3());
        painter.rect_stroke(
            rect,
            CornerRadius::same(6),
            Stroke::new(1.0_f32, line_strong()),
            StrokeKind::Inside,
        );
    } else if hovered {
        painter.rect_filled(rect, CornerRadius::same(6), surface_2());
    }
    let color = if !enabled {
        faint()
    } else if active || hovered {
        text()
    } else {
        muted()
    };
    draw_icon(painter, rect.shrink(8.0), icon, color, 1.55);
    if response.hovered() {
        response.on_hover_text(tooltip)
    } else {
        response
    }
}

/// A button with an Octicon and a text label: Primer primary (green) or default button.
pub fn action_button(
    ui: &mut Ui,
    icon: &str,
    label: &str,
    primary_button: bool,
    enabled: bool,
) -> Response {
    let font = FontId::new(13.0, FontFamily::Proportional);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), text());
    let width = galley.size().x + 44.0;
    let height = 32.0;
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    let hovered = response.hovered() && enabled;
    let painter = ui.painter();
    let fill = if !enabled {
        surface_2()
    } else if primary_button {
        if hovered {
            primary_hover()
        } else {
            primary()
        }
    } else if hovered {
        surface_3()
    } else {
        surface_2()
    };
    painter.rect_filled(rect, CornerRadius::same(6), fill);
    if !primary_button {
        painter.rect_stroke(
            rect,
            CornerRadius::same(6),
            Stroke::new(1.0_f32, line_strong()),
            StrokeKind::Inside,
        );
    }
    let fg = if !enabled {
        faint()
    } else if primary_button {
        on_brand()
    } else {
        text()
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
            .color(faint())
            .strong(),
    );
}

/// A labelled key/value row in the inspector.
pub fn kv_row(ui: &mut Ui, key: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(key).size(12.0).color(muted()));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                egui::RichText::new(value)
                    .size(12.0)
                    .color(text())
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
        painter.circle_stroke(center, 22.0, Stroke::new(1.5_f32, brand()));
    } else if response.hovered() {
        painter.circle_stroke(center, 22.0, Stroke::new(1.0_f32, line_strong()));
    }
    painter.text(
        egui::pos2(rect.center().x, rect.bottom() - 8.0),
        Align2::CENTER_CENTER,
        label,
        FontId::new(10.5, FontFamily::Proportional),
        if selected { text() } else { muted() },
    );
    response.on_hover_text(label)
}
