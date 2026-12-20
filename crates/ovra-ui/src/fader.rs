//! Long-throw channel fader.
//!
//! * Drag moves the cap; hold Shift for fine adjustment (10x finer).
//! * Double-click resets to unity (0 dB).
//! * Scroll nudges 0.5 dB per notch.
//! * Arrow keys nudge 0.5 dB (Shift 0.1 dB), Page Up/Down 3 dB, Home unity.
//! * A value bubble follows the cap while dragging.

use egui::{
    pos2, vec2, Align2, Id, Key, LayerId, Order, Rect, Response, Sense, Stroke, StrokeKind, Ui,
    Vec2,
};

use crate::readout::fmt_db;
use crate::scale::FADER;
use crate::tokens::{color, font};

const CAP_W: f32 = 24.0;
const CAP_H: f32 = 13.0;
const SLOT_W: f32 = 4.0;
const LABEL_W: f32 = 17.0;
/// Pixels of scroll per notch as reported by egui.
const SCROLL_PER_NOTCH: f32 = 50.0;

/// Tick marks of the dB scale.
pub const TICKS: [f32; 9] = [12.0, 6.0, 0.0, -6.0, -12.0, -24.0, -36.0, -48.0, -60.0];

/// Applies one fader gesture to a level. Pure so it can be tested.
///
/// `delta_pos` is the movement in normalized throw units.
pub fn nudge_drag(db: f32, delta_pos: f32, fine: bool) -> f32 {
    let k = if fine { 0.1 } else { 1.0 };
    FADER.db(FADER.pos(db) + delta_pos * k)
}

/// Rounds to the nearest 0.1 dB, snapping to unity within 0.15 dB.
pub fn snap(db: f32) -> f32 {
    if db.abs() < 0.15 {
        0.0
    } else {
        (db * 10.0).round() / 10.0
    }
}

/// The fader widget.
#[derive(Debug)]
pub struct Fader<'a> {
    db: &'a mut f32,
    height: f32,
    labels: bool,
    name: &'a str,
}

impl<'a> Fader<'a> {
    pub fn new(db: &'a mut f32, height: f32) -> Self {
        Self {
            db,
            height,
            labels: true,
            name: "Fader",
        }
    }

    /// Draw the numeric dB labels next to the ticks (full layout only).
    pub fn labels(mut self, labels: bool) -> Self {
        self.labels = labels;
        self
    }

    /// Accessible name.
    pub fn name(mut self, name: &'a str) -> Self {
        self.name = name;
        self
    }

    /// Total width of the widget.
    pub fn width(&self) -> f32 {
        CAP_W + 2.0 + if self.labels { LABEL_W } else { 0.0 }
    }

    /// Shows the fader. `response.changed()` is true when the level moved.
    pub fn show(self, ui: &mut Ui) -> Response {
        let size = vec2(self.width(), self.height);
        let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
        let id = resp.id;

        let label_w = if self.labels { LABEL_W } else { 0.0 };
        let cap_x = rect.left() + label_w + CAP_W * 0.5 + 2.0;
        let top = rect.top() + CAP_H * 0.5;
        let bottom = rect.bottom() - CAP_H * 0.5;
        let throw = (bottom - top).max(1.0);

        let before = *self.db;
        let mut db = before;
        let fine = ui.input(|i| i.modifiers.shift);

        if resp.drag_started() {
            if let Some(p) = resp.interact_pointer_pos() {
                let cap_y = bottom - FADER.pos(db) * throw;
                if (p.y - cap_y).abs() > CAP_H {
                    let pos = ((bottom - p.y) / throw).clamp(0.0, 1.0);
                    db = FADER.db(pos);
                }
            }
        }
        if resp.dragged() {
            let dy = resp.drag_delta().y;
            db = nudge_drag(db, -dy / throw, fine);
        }
        if resp.double_clicked() {
            db = 0.0;
        }
        if resp.hovered() || resp.dragged() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                let step = if fine { 0.1 } else { 0.5 };
                db += scroll / SCROLL_PER_NOTCH * step;
            }
        }
        if resp.has_focus() {
            let (up, down, pgup, pgdn, home) = ui.input(|i| {
                (
                    i.key_pressed(Key::ArrowUp) || i.key_pressed(Key::ArrowRight),
                    i.key_pressed(Key::ArrowDown) || i.key_pressed(Key::ArrowLeft),
                    i.key_pressed(Key::PageUp),
                    i.key_pressed(Key::PageDown),
                    i.key_pressed(Key::Home),
                )
            });
            let step = if fine { 0.1 } else { 0.5 };
            if up {
                db += step;
            }
            if down {
                db -= step;
            }
            if pgup {
                db += 3.0;
            }
            if pgdn {
                db -= 3.0;
            }
            if home {
                db = 0.0;
            }
        }
        let db = db.clamp(FADER.min_db(), FADER.max_db());
        if (db - before).abs() > f32::EPSILON {
            *self.db = if resp.dragged() || resp.has_focus() {
                db
            } else {
                snap(db)
            };
            resp.mark_changed();
        }
        let db = *self.db;

        let name = self.name;
        resp.widget_info(|| egui::WidgetInfo::slider(true, f64::from(db), name));

        if ui.is_rect_visible(rect) {
            self.paint(ui, rect, cap_x, top, bottom, &resp, id);
        }
        if resp.dragged() {
            bubble(
                ui,
                id,
                pos2(rect.right() + 6.0, bottom - FADER.pos(db) * throw),
                db,
            );
        }
        resp
    }

    #[allow(clippy::too_many_arguments)]
    fn paint(
        &self,
        ui: &Ui,
        rect: Rect,
        cap_x: f32,
        top: f32,
        bottom: f32,
        resp: &Response,
        id: Id,
    ) {
        let painter = ui.painter();
        let throw = bottom - top;
        let db = *self.db;

        // Ticks and labels.
        for t in TICKS {
            let y = bottom - FADER.pos(t) * throw;
            let major = t == 0.0;
            let x1 = cap_x - CAP_W * 0.5 - 2.0;
            painter.line_segment(
                [pos2(x1 - if major { 5.0 } else { 3.0 }, y), pos2(x1, y)],
                Stroke::new(1.0, if major { color::TEXT_DIM } else { color::LINE }),
            );
            if self.labels && (major || t == 12.0 || t == -12.0 || t == -24.0 || t == -48.0) {
                let mut s = String::new();
                fmt_db(&mut s, t);
                let s = s.trim_end_matches(".0").trim_start_matches('+');
                painter.text(
                    pos2(rect.left() + LABEL_W - 7.0, y),
                    Align2::RIGHT_CENTER,
                    s,
                    font::mono(8.5),
                    if major {
                        color::TEXT_DIM
                    } else {
                        color::TEXT_DIM.gamma_multiply(0.7)
                    },
                );
            }
        }

        // Slot, with the filled part below the cap.
        let slot = Rect::from_min_max(
            pos2(cap_x - SLOT_W * 0.5, top),
            pos2(cap_x + SLOT_W * 0.5, bottom),
        );
        painter.rect_filled(slot, 2.0, color::LINE);
        let cap_y = bottom - FADER.pos(db) * throw;
        let focus = resp.has_focus();
        let active = resp.dragged();
        let glow = ui
            .ctx()
            .animate_bool_with_time(id.with("glow"), active || resp.hovered(), 0.12);
        let fill = Rect::from_min_max(pos2(slot.left(), cap_y), slot.right_bottom());
        painter.rect_filled(fill, 2.0, color::ACCENT.gamma_multiply(0.35 + 0.35 * glow));
        // Unity marker on the slot.
        let uy = bottom - FADER.pos(0.0) * throw;
        painter.line_segment(
            [pos2(slot.left() - 3.0, uy), pos2(slot.right() + 3.0, uy)],
            Stroke::new(1.0, color::TEXT_DIM.gamma_multiply(0.8)),
        );

        // Cap.
        let cap = Rect::from_center_size(pos2(cap_x, cap_y), vec2(CAP_W, CAP_H));
        painter.rect_filled(
            cap.translate(vec2(0.0, 1.5)),
            4.0,
            egui::Color32::from_black_alpha(90),
        );
        let body = color::RAISED_HOVER.lerp_to_gamma(color::TEXT, 0.12 + 0.10 * glow);
        painter.rect_filled(cap, 4.0, body);
        painter.rect_stroke(
            cap,
            4.0,
            Stroke::new(
                1.0,
                if focus || active {
                    color::ACCENT
                } else {
                    color::LINE
                },
            ),
            StrokeKind::Inside,
        );
        painter.line_segment(
            [
                pos2(cap.left() + 4.0, cap_y),
                pos2(cap.right() - 4.0, cap_y),
            ],
            Stroke::new(1.5, color::SURFACE),
        );
    }
}

fn bubble(ui: &Ui, id: Id, anchor: egui::Pos2, db: f32) {
    let painter = ui
        .ctx()
        .layer_painter(LayerId::new(Order::Tooltip, id.with("bubble")));
    let mut text = String::new();
    fmt_db(&mut text, db);
    text.push_str(" dB");
    let galley = painter.layout_no_wrap(text, font::mono(11.5), color::TEXT);
    let size: Vec2 = galley.size() + vec2(12.0, 6.0);
    let rect = Rect::from_min_size(pos2(anchor.x, anchor.y - size.y * 0.5), size);
    painter.rect_filled(
        rect.translate(vec2(0.0, 2.0)),
        6.0,
        egui::Color32::from_black_alpha(80),
    );
    painter.rect_filled(rect, 6.0, color::RAISED);
    painter.rect_stroke(
        rect,
        6.0,
        Stroke::new(1.0, color::ACCENT),
        StrokeKind::Inside,
    );
    painter.galley(rect.min + vec2(6.0, 3.0), galley, color::TEXT);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dragging_a_full_throw_spans_the_whole_range() {
        assert!((nudge_drag(-60.0, 1.0, false) - 12.0).abs() < 1e-3);
        assert!((nudge_drag(12.0, -1.0, false) + 60.0).abs() < 1e-3);
    }

    #[test]
    fn shift_is_ten_times_finer() {
        let coarse = nudge_drag(0.0, 0.02, false);
        let fine = nudge_drag(0.0, 0.02, true);
        assert!((coarse / fine - 10.0).abs() < 0.5, "{coarse} vs {fine}");
    }

    #[test]
    fn snap_rounds_and_catches_unity() {
        assert_eq!(snap(0.1), 0.0);
        assert_eq!(snap(-0.14), 0.0);
        assert_eq!(snap(-3.04), -3.0);
        assert_eq!(snap(2.26), 2.3);
    }
}
