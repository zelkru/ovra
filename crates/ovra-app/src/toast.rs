//! Unobtrusive toasts for errors and notices.

use egui::{Align2, Color32, Context, Frame, Margin, RichText, Stroke};
use ovra_ui::tokens::{color, font, radius};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Info,
    Warn,
    Error,
}

#[derive(Debug)]
struct Toast {
    text: String,
    kind: Kind,
    born: f64,
}

const LIFETIME_S: f64 = 4.5;
const FADE_S: f64 = 0.4;
const MAX_TOASTS: usize = 4;

#[derive(Debug, Default)]
pub struct Toasts {
    items: Vec<Toast>,
}

impl Toasts {
    pub fn push(&mut self, ctx: &Context, kind: Kind, text: impl Into<String>) {
        let text = text.into();
        let now = ctx.input(|i| i.time);
        // Refresh a duplicate instead of stacking it.
        if let Some(t) = self.items.iter_mut().find(|t| t.text == text) {
            t.born = now;
            return;
        }
        self.items.push(Toast {
            text,
            kind,
            born: now,
        });
        if self.items.len() > MAX_TOASTS {
            self.items.remove(0);
        }
        ctx.request_repaint();
    }

    pub fn is_active(&self) -> bool {
        !self.items.is_empty()
    }

    pub fn show(&mut self, ctx: &Context) {
        let now = ctx.input(|i| i.time);
        self.items.retain(|t| now - t.born < LIFETIME_S);
        if self.items.is_empty() {
            return;
        }
        egui::Area::new(egui::Id::NULL.with("toasts"))
            .order(egui::Order::Tooltip)
            .anchor(Align2::RIGHT_BOTTOM, [-16.0, -16.0])
            .interactable(false)
            .show(ctx, |ui| {
                for t in &self.items {
                    let age = now - t.born;
                    let fade = ((LIFETIME_S - age) / FADE_S).clamp(0.0, 1.0) as f32;
                    let accent = match t.kind {
                        Kind::Info => color::ACCENT,
                        Kind::Warn => color::SIGNAL_MID,
                        Kind::Error => color::SIGNAL_HIGH,
                    };
                    Frame::new()
                        .fill(color::RAISED.gamma_multiply(fade))
                        .stroke(Stroke::new(1.0, accent.gamma_multiply(0.6 * fade)))
                        .corner_radius(radius::CONTROL)
                        .inner_margin(Margin::symmetric(12, 8))
                        .shadow(egui::epaint::Shadow {
                            offset: [0, 4],
                            blur: 14,
                            spread: 0,
                            color: Color32::from_black_alpha((110.0 * fade) as u8),
                        })
                        .show(ui, |ui| {
                            ui.set_max_width(380.0);
                            ui.label(
                                RichText::new(&t.text)
                                    .font(font::ui(12.0))
                                    .color(color::TEXT.gamma_multiply(fade)),
                            );
                        });
                }
            });
        ctx.request_repaint();
    }
}
