//! Installs the Ovra look into an egui context: bundled fonts, a fully
//! customized dark style, and the user zoom.

use std::sync::Arc;

use egui::{
    epaint::Shadow, Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, Stroke,
    TextStyle, Visuals,
};

use crate::tokens::{color, font};

/// Lowest and highest user zoom.
pub const ZOOM_MIN: f32 = 0.75;
pub const ZOOM_MAX: f32 = 2.0;
/// Step used by the zoom control and shortcuts.
pub const ZOOM_STEP: f32 = 0.05;

const INTER_REGULAR: &[u8] = include_bytes!("../assets/fonts/Inter-Regular.otf");
const INTER_SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/Inter-SemiBold.otf");
const JETBRAINS_MONO: &[u8] = include_bytes!("../assets/fonts/JetBrainsMono-Medium.ttf");

/// Clamps a zoom factor to the supported range and snaps it to the step.
pub fn clamp_zoom(zoom: f32) -> f32 {
    let snapped = (zoom / ZOOM_STEP).round() * ZOOM_STEP;
    snapped.clamp(ZOOM_MIN, ZOOM_MAX)
}

/// Applies the user zoom (on top of the system DPI scale).
pub fn set_zoom(ctx: &Context, zoom: f32) {
    let zoom = clamp_zoom(zoom);
    if (ctx.zoom_factor() - zoom).abs() > f32::EPSILON {
        ctx.set_zoom_factor(zoom);
    }
}

/// Installs fonts and the dark style. Call once at startup.
pub fn install(ctx: &Context) {
    ctx.set_fonts(fonts());
    ctx.set_visuals_of(egui::Theme::Dark, visuals());
    ctx.set_visuals_of(egui::Theme::Light, visuals());
    ctx.options_mut(|o| o.fallback_theme = egui::Theme::Dark);
    ctx.set_theme(egui::ThemePreference::Dark);
    ctx.all_styles_mut(style);
}

fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(
        "inter".into(),
        Arc::new(FontData::from_static(INTER_REGULAR)),
    );
    fonts.font_data.insert(
        "inter-semibold".into(),
        Arc::new(FontData::from_static(INTER_SEMIBOLD)),
    );
    fonts.font_data.insert(
        "jetbrains-mono".into(),
        Arc::new(FontData::from_static(JETBRAINS_MONO)),
    );
    let proportional = fonts.families.entry(FontFamily::Proportional).or_default();
    proportional.insert(0, "inter".into());
    let monospace = fonts.families.entry(FontFamily::Monospace).or_default();
    monospace.insert(0, "jetbrains-mono".into());
    let fallback: Vec<String> = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let mut semibold = vec!["inter-semibold".to_owned()];
    semibold.extend(fallback.into_iter().filter(|n| n != "inter"));
    fonts
        .families
        .insert(FontFamily::Name(font::SEMIBOLD.into()), semibold);
    fonts
}

fn visuals() -> Visuals {
    let mut v = Visuals::dark();
    let control = CornerRadius::same(crate::tokens::radius::CONTROL as u8);
    let panel = CornerRadius::same(crate::tokens::radius::PANEL as u8);

    v.dark_mode = true;
    v.override_text_color = None;
    v.panel_fill = color::CANVAS;
    v.window_fill = color::RAISED;
    v.extreme_bg_color = color::CANVAS;
    v.faint_bg_color = color::SURFACE;
    v.window_stroke = Stroke::new(1.0, color::LINE);
    v.window_corner_radius = panel;
    v.menu_corner_radius = control;
    v.window_shadow = Shadow {
        offset: [0, 8],
        blur: 24,
        spread: 0,
        color: Color32::from_black_alpha(140),
    };
    v.popup_shadow = v.window_shadow;
    v.hyperlink_color = color::ACCENT;
    v.warn_fg_color = color::SIGNAL_MID;
    v.error_fg_color = color::SIGNAL_HIGH;
    v.selection.bg_fill = color::ACCENT.gamma_multiply(0.35);
    v.selection.stroke = Stroke::new(1.0, color::ACCENT);
    v.slider_trailing_fill = true;

    let w = &mut v.widgets;
    w.noninteractive.bg_fill = color::SURFACE;
    w.noninteractive.weak_bg_fill = color::SURFACE;
    w.noninteractive.bg_stroke = Stroke::new(1.0, color::LINE);
    w.noninteractive.fg_stroke = Stroke::new(1.0, color::TEXT);
    w.noninteractive.corner_radius = control;

    w.inactive.bg_fill = color::RAISED;
    w.inactive.weak_bg_fill = color::RAISED;
    w.inactive.bg_stroke = Stroke::NONE;
    w.inactive.fg_stroke = Stroke::new(1.0, color::TEXT);
    w.inactive.corner_radius = control;

    w.hovered.bg_fill = color::RAISED_HOVER;
    w.hovered.weak_bg_fill = color::RAISED_HOVER;
    w.hovered.bg_stroke = Stroke::new(1.0, color::LINE);
    w.hovered.fg_stroke = Stroke::new(1.0, color::TEXT);
    w.hovered.corner_radius = control;
    w.hovered.expansion = 0.0;

    w.active.bg_fill = color::RAISED_HOVER;
    w.active.weak_bg_fill = color::RAISED_HOVER;
    w.active.bg_stroke = Stroke::new(1.0, color::ACCENT);
    w.active.fg_stroke = Stroke::new(1.0, color::TEXT);
    w.active.corner_radius = control;
    w.active.expansion = 0.0;

    w.open.bg_fill = color::RAISED_HOVER;
    w.open.weak_bg_fill = color::RAISED_HOVER;
    w.open.bg_stroke = Stroke::new(1.0, color::LINE);
    w.open.fg_stroke = Stroke::new(1.0, color::TEXT);
    w.open.corner_radius = control;
    v
}

fn style(style: &mut egui::Style) {
    style.spacing.item_spacing = egui::vec2(6.0, 6.0);
    style.spacing.button_padding = egui::vec2(8.0, 4.0);
    style.spacing.window_margin = egui::Margin::same(12);
    style.spacing.menu_margin = egui::Margin::same(8);
    style.spacing.interact_size = egui::vec2(24.0, 22.0);
    style.spacing.combo_width = 120.0;
    style.spacing.scroll = egui::style::ScrollStyle::floating();
    style.interaction.tooltip_delay = 0.4;
    style.animation_time = 0.12;
    style.text_styles = [
        (TextStyle::Heading, font::semibold(18.0)),
        (TextStyle::Body, font::ui(12.5)),
        (TextStyle::Button, font::ui(12.5)),
        (TextStyle::Small, font::ui(10.5)),
        (TextStyle::Monospace, font::mono(11.5)),
    ]
    .into();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_is_clamped_and_snapped() {
        assert_eq!(clamp_zoom(0.1), ZOOM_MIN);
        assert_eq!(clamp_zoom(9.0), ZOOM_MAX);
        assert!((clamp_zoom(1.02) - 1.0).abs() < 1e-5);
        assert!((clamp_zoom(1.28) - 1.3).abs() < 1e-5);
    }
}
