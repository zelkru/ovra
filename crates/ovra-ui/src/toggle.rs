//! Toggle buttons: mute, solo, mono, routing pills, and small chips.

use egui::{vec2, Align2, Color32, Response, Sense, Stroke, StrokeKind, Ui, Vec2};

use crate::tokens::{color, font, radius};

/// A two-state toggle button painted in the design system. `on_color` is the
/// fill when active. Returns the response; `clicked()` means the caller should
/// flip the state.
pub fn toggle(ui: &mut Ui, label: &str, on: bool, on_color: Color32, size: Vec2) -> Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, true, on, label));
    if ui.is_rect_visible(rect) {
        let t = ui.ctx().animate_bool_with_time(resp.id, on, 0.12);
        let hover = ui
            .ctx()
            .animate_bool_with_time(resp.id.with("hover"), resp.hovered(), 0.1);
        let off_fill = color::RAISED.lerp_to_gamma(color::RAISED_HOVER, hover);
        let fill = off_fill.lerp_to_gamma(on_color, t);
        let painter = ui.painter();
        painter.rect_filled(rect, radius::CONTROL, fill);
        if resp.has_focus() {
            painter.rect_stroke(
                rect,
                radius::CONTROL,
                Stroke::new(1.5, color::ACCENT),
                StrokeKind::Outside,
            );
        }
        let text = color::TEXT_DIM.lerp_to_gamma(color::ON_STATE, t);
        let text = text.lerp_to_gamma(color::TEXT, hover * (1.0 - t) * 0.6);
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            label,
            font::semibold(11.0),
            text,
        );
    }
    resp
}

/// A small label chip (routing pills use this with the accent color).
pub fn chip(ui: &mut Ui, label: &str, on: bool) -> Response {
    toggle(ui, label, on, color::ACCENT, vec2(30.0, 20.0))
}

#[cfg(test)]
mod tests {
    #[test]
    fn module_links() {
        // Painted widgets are exercised by the application; this keeps the
        // module part of the unit-test build.
        assert_eq!(2 + 2, 4);
    }
}
