//! Privacy bus indicators and the press-and-hold opener.

use egui::{pos2, vec2, Color32, Key, Painter, Pos2, Response, Sense, Shape, Stroke, Ui};

use crate::tokens::{color, font, metrics};

/// Normalized progress of a hold gesture, `0.0..=1.0`.
pub fn hold_progress(held_secs: f32, duration: f32) -> f32 {
    (held_secs / duration).clamp(0.0, 1.0)
}

/// Paints a padlock centered on `c`. `size` is the body width.
pub fn lock_icon(painter: &Painter, c: Pos2, size: f32, col: Color32, open: bool) {
    let w = size;
    let h = size * 0.72;
    let body = egui::Rect::from_center_size(pos2(c.x, c.y + h * 0.22), vec2(w, h));
    painter.rect_filled(body, w * 0.18, col);
    let r = w * 0.30;
    let base_y = body.top();
    let cx = if open { c.x + r * 0.9 } else { c.x };
    let mut pts = Vec::with_capacity(14);
    let steps = 12;
    for i in 0..=steps {
        let a = std::f32::consts::PI * i as f32 / steps as f32;
        pts.push(pos2(cx - a.cos() * r, base_y - a.sin() * r));
    }
    if open {
        pts.insert(0, pos2(cx - r, base_y - r * 0.2));
    } else {
        pts.insert(0, pos2(cx - r, base_y));
        pts.push(pos2(cx + r, base_y));
    }
    painter.add(Shape::line(pts, Stroke::new((size * 0.14).max(1.4), col)));
    painter.circle_filled(body.center(), (w * 0.08).max(1.0), color::SURFACE);
}

/// Bus-name chip with a lock glyph. Closed (muted) privacy buses are violet;
/// an open one turns amber so a live private bus is never ambiguous.
pub fn privacy_badge(ui: &mut Ui, name: &str, open: bool) -> Response {
    let col = if open {
        color::SIGNAL_MID
    } else {
        color::PRIVACY
    };
    let galley = ui
        .painter()
        .layout_no_wrap(name.to_owned(), font::semibold(11.0), col);
    let size = vec2(galley.size().x + 28.0, 22.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        p.rect_filled(rect, 11.0, col.gamma_multiply(0.16));
        p.rect_stroke(
            rect,
            11.0,
            Stroke::new(1.0, col.gamma_multiply(0.5)),
            egui::StrokeKind::Inside,
        );
        lock_icon(p, pos2(rect.left() + 12.0, rect.center().y), 8.0, col, open);
        p.galley(
            pos2(rect.left() + 22.0, rect.center().y - galley.size().y * 0.5),
            galley,
            col,
        );
    }
    resp.on_hover_text(if open {
        "Privacy bus is OPEN: audio is leaving this bus"
    } else {
        "Privacy bus is closed"
    })
}

/// Press-and-hold button that opens a privacy bus after 600 ms, with a radial
/// progress ring. Pointer press or Space/Enter while focused both count.
/// Returns `true` once, when the hold completes.
pub fn hold_to_open(ui: &mut Ui, size: f32, label: &str) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(size, size), Sense::click_and_drag());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    let id = resp.id;
    let now = ui.input(|i| i.time);
    let key_down =
        resp.has_focus() && ui.input(|i| i.key_down(Key::Space) || i.key_down(Key::Enter));
    let held = resp.is_pointer_button_down_on() || key_down;
    let start: Option<f64> = ui.data(|d| d.get_temp(id));
    let mut fired = false;
    let mut progress = 0.0;
    if held {
        let start = match start {
            Some(s) => s,
            None => {
                ui.data_mut(|d| d.insert_temp(id, now));
                now
            }
        };
        progress = hold_progress((now - start) as f32, metrics::PRIVACY_HOLD_S);
        if progress >= 1.0 {
            fired = true;
            ui.data_mut(|d| d.remove_temp::<f64>(id));
            progress = 0.0;
        } else {
            ui.ctx().request_repaint();
        }
    } else if start.is_some() {
        ui.data_mut(|d| d.remove_temp::<f64>(id));
    }

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let c = rect.center();
        let r = size * 0.5;
        let hover = ui
            .ctx()
            .animate_bool_with_time(id.with("hover"), resp.hovered(), 0.1);
        p.circle_filled(c, r, color::PRIVACY.gamma_multiply(0.14 + 0.1 * hover));
        p.circle_stroke(
            c,
            r - 1.0,
            Stroke::new(1.5, color::PRIVACY.gamma_multiply(0.35)),
        );
        if progress > 0.0 {
            let steps = (progress * 48.0).ceil().max(2.0) as usize;
            let pts: Vec<Pos2> = (0..=steps)
                .map(|i| {
                    let a = -std::f32::consts::FRAC_PI_2
                        + progress * std::f32::consts::TAU * i as f32 / steps as f32;
                    pos2(c.x + a.cos() * (r - 1.0), c.y + a.sin() * (r - 1.0))
                })
                .collect();
            p.add(Shape::line(pts, Stroke::new(2.5, color::PRIVACY)));
        }
        lock_icon(p, c, size * 0.34, color::PRIVACY, false);
        if resp.has_focus() {
            p.circle_stroke(c, r + 2.0, Stroke::new(1.0, color::ACCENT));
        }
    }
    resp.on_hover_text("Press and hold to open this privacy bus");
    fired
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hold_progress_reaches_one_at_the_duration() {
        assert_eq!(hold_progress(0.0, 0.6), 0.0);
        assert!((hold_progress(0.3, 0.6) - 0.5).abs() < 1e-6);
        assert_eq!(hold_progress(0.6, 0.6), 1.0);
        assert_eq!(hold_progress(5.0, 0.6), 1.0);
    }
}
