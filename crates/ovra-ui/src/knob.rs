//! Rotary knob for pan and processor parameters.

use std::f32::consts::PI;
use std::ops::RangeInclusive;

use egui::{pos2, vec2, Color32, Key, Response, Sense, Shape, Stroke, Ui};

use crate::readout::readout_edit;
use crate::tokens::{color, font};

/// How the knob maps its range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KnobScale {
    Linear,
    /// Logarithmic, for times and frequencies. The range must be positive.
    Log,
}

/// Start and end of the sweep, in radians from straight up.
const SWEEP: f32 = 0.75 * PI;
/// Full range per this many dragged pixels.
const DRAG_RANGE_PX: f32 = 170.0;

/// Maps a value to `0..=1`.
pub fn to_norm(v: f32, range: &RangeInclusive<f32>, scale: KnobScale) -> f32 {
    let (lo, hi) = (*range.start(), *range.end());
    let n = match scale {
        KnobScale::Linear => (v - lo) / (hi - lo),
        KnobScale::Log => (v.max(lo).ln() - lo.ln()) / (hi.ln() - lo.ln()),
    };
    n.clamp(0.0, 1.0)
}

/// Maps `0..=1` back to a value.
pub fn from_norm(n: f32, range: &RangeInclusive<f32>, scale: KnobScale) -> f32 {
    let (lo, hi) = (*range.start(), *range.end());
    let n = n.clamp(0.0, 1.0);
    match scale {
        KnobScale::Linear => lo + (hi - lo) * n,
        KnobScale::Log => (lo.ln() + (hi.ln() - lo.ln()) * n).exp(),
    }
}

/// The knob widget.
#[derive(Debug)]
pub struct Knob<'a> {
    value: &'a mut f32,
    range: RangeInclusive<f32>,
    default: f32,
    scale: KnobScale,
    diameter: f32,
    bipolar: bool,
    accent: Color32,
    name: &'a str,
}

impl<'a> Knob<'a> {
    pub fn new(value: &'a mut f32, range: RangeInclusive<f32>, default: f32) -> Self {
        Self {
            value,
            range,
            default,
            scale: KnobScale::Linear,
            diameter: 30.0,
            bipolar: false,
            accent: color::ACCENT,
            name: "Knob",
        }
    }

    pub fn scale(mut self, scale: KnobScale) -> Self {
        self.scale = scale;
        self
    }

    pub fn diameter(mut self, d: f32) -> Self {
        self.diameter = d;
        self
    }

    /// Draw the value arc from the center (for pan).
    pub fn bipolar(mut self, bipolar: bool) -> Self {
        self.bipolar = bipolar;
        self
    }

    pub fn accent(mut self, c: Color32) -> Self {
        self.accent = c;
        self
    }

    pub fn name(mut self, name: &'a str) -> Self {
        self.name = name;
        self
    }

    pub fn show(self, ui: &mut Ui) -> Response {
        let (rect, mut resp) =
            ui.allocate_exact_size(vec2(self.diameter, self.diameter), Sense::click_and_drag());
        let before = *self.value;
        let mut n = to_norm(before, &self.range, self.scale);
        let fine = ui.input(|i| i.modifiers.shift);
        let k = if fine { 0.1 } else { 1.0 };

        if resp.dragged() {
            n -= resp.drag_delta().y / DRAG_RANGE_PX * k;
        }
        if resp.double_clicked() {
            n = to_norm(self.default, &self.range, self.scale);
        }
        if resp.hovered() {
            let s = ui.input(|i| i.smooth_scroll_delta.y);
            n += s / 50.0 * 0.02 * k.max(0.25);
        }
        if resp.has_focus() {
            let (up, down) = ui.input(|i| {
                (
                    i.key_pressed(Key::ArrowUp) || i.key_pressed(Key::ArrowRight),
                    i.key_pressed(Key::ArrowDown) || i.key_pressed(Key::ArrowLeft),
                )
            });
            if up {
                n += 0.02 * k.max(0.25);
            }
            if down {
                n -= 0.02 * k.max(0.25);
            }
        }
        if (n - to_norm(before, &self.range, self.scale)).abs() > 1e-6 {
            *self.value = from_norm(n, &self.range, self.scale);
            resp.mark_changed();
        }
        let v = *self.value;
        let name = self.name;
        resp.widget_info(|| egui::WidgetInfo::slider(true, f64::from(v), name));

        if ui.is_rect_visible(rect) {
            self.paint(ui, rect, &resp);
        }
        resp
    }

    fn paint(&self, ui: &Ui, rect: egui::Rect, resp: &Response) {
        let painter = ui.painter();
        let c = rect.center();
        let r = self.diameter * 0.5;
        let glow = ui.ctx().animate_bool_with_time(
            resp.id.with("glow"),
            resp.hovered() || resp.dragged(),
            0.12,
        );
        painter.circle_filled(
            c,
            r - 3.0,
            color::RAISED.lerp_to_gamma(color::RAISED_HOVER, glow),
        );

        let n = to_norm(*self.value, &self.range, self.scale);
        let angle = |t: f32| -SWEEP + 2.0 * SWEEP * t;
        let arc = |from: f32, to: f32, stroke: Stroke| {
            let steps = (((to - from).abs() * 2.0 * SWEEP * 12.0) as usize).max(2);
            let pts: Vec<_> = (0..=steps)
                .map(|i| {
                    let a = angle(from + (to - from) * i as f32 / steps as f32);
                    pos2(c.x + a.sin() * (r - 1.0), c.y - a.cos() * (r - 1.0))
                })
                .collect();
            Shape::line(pts, stroke)
        };
        painter.add(arc(0.0, 1.0, Stroke::new(2.0, color::LINE)));
        let (from, to) = if self.bipolar { (0.5, n) } else { (0.0, n) };
        if (to - from).abs() > 1e-4 {
            let col = if resp.has_focus() {
                color::TEXT
            } else {
                self.accent
            };
            painter.add(arc(from, to, Stroke::new(2.5, col)));
        }
        let a = angle(n);
        let (s, co) = a.sin_cos();
        painter.line_segment(
            [
                pos2(c.x + s * (r * 0.28), c.y - co * (r * 0.28)),
                pos2(c.x + s * (r - 5.0), c.y - co * (r - 5.0)),
            ],
            Stroke::new(2.0, color::TEXT),
        );
        if resp.has_focus() {
            painter.circle_stroke(c, r + 1.0, Stroke::new(1.0, color::ACCENT));
        }
    }
}

/// A knob with a typed readout and a caption below it. Returns `true` when
/// the value changed. `format` renders the value without the unit.
#[allow(clippy::too_many_arguments)]
pub fn param_knob(
    ui: &mut Ui,
    id: impl std::hash::Hash + std::fmt::Debug + Copy,
    caption: &str,
    value: &mut f32,
    range: RangeInclusive<f32>,
    default: f32,
    scale: KnobScale,
    unit: &str,
    decimals: usize,
) -> bool {
    let mut changed = false;
    ui.vertical(|ui| {
        ui.set_width(52.0);
        ui.vertical_centered(|ui| {
            let k = Knob::new(value, range.clone(), default)
                .scale(scale)
                .diameter(34.0)
                .name(caption)
                .show(ui);
            changed |= k.changed();
            let shown = format!("{:.*}{}", decimals, *value, unit);
            let (_, typed) = readout_edit(ui, (id, "readout"), &shown, 50.0);
            if let Some(text) = typed {
                let t = text.trim().trim_end_matches(unit).trim();
                if let Ok(v) = t.parse::<f32>() {
                    if v.is_finite() {
                        *value = v.clamp(*range.start(), *range.end());
                        changed = true;
                    }
                }
            }
            ui.label(
                egui::RichText::new(caption)
                    .font(font::ui(10.5))
                    .color(color::TEXT_DIM),
            );
        });
    });
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linear_mapping_round_trips() {
        let r = -1.0..=1.0;
        assert_eq!(to_norm(0.0, &r, KnobScale::Linear), 0.5);
        assert!((from_norm(0.25, &r, KnobScale::Linear) + 0.5).abs() < 1e-6);
    }

    #[test]
    fn log_mapping_round_trips() {
        let r = 1.0..=1000.0;
        for v in [1.0, 5.0, 31.6, 250.0, 1000.0] {
            let back = from_norm(to_norm(v, &r, KnobScale::Log), &r, KnobScale::Log);
            assert!((back - v).abs() / v < 1e-3);
        }
        assert!((to_norm(31.62, &r, KnobScale::Log) - 0.5).abs() < 0.01);
    }
}
