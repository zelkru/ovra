//! Generic plugin parameter panel (sliders from the plugin's parameter list).
//!
//! The native plugin editor window will replace this panel; see
//! `OvraApp::open_plugin_editor` in `app.rs`, the single switch-over point.

use std::collections::HashMap;

use egui::{Context, RichText, ScrollArea, Slider};
use ovra_engine::ParamInfo;
use ovra_ui::tokens::{color, font};

use crate::actions::Target;

#[derive(Debug)]
pub struct ParamPanel {
    pub target: Target,
    pub slot: usize,
    pub title: String,
    pub params: Vec<ParamInfo>,
    pub values: HashMap<u32, f64>,
}

impl ParamPanel {
    pub fn new(target: Target, slot: usize, title: String, params: Vec<ParamInfo>) -> Self {
        let params: Vec<ParamInfo> = params.into_iter().filter(|p| !p.hidden).collect();
        let values = params.iter().map(|p| (p.id, p.default)).collect();
        Self {
            target,
            slot,
            title,
            params,
            values,
        }
    }

    /// Draws the window. Returns the parameter changes made this frame and
    /// whether the window was closed.
    pub fn show(&mut self, ctx: &Context) -> (Vec<(u32, f64)>, bool) {
        let mut open = true;
        let mut changes = Vec::new();
        egui::Window::new(RichText::new(&self.title).font(font::semibold(13.0)))
            .id(egui::Id::NULL.with(("plugin-params", self.slot)))
            .open(&mut open)
            .default_width(380.0)
            .default_height(420.0)
            .show(ctx, |ui| {
                if self.params.is_empty() {
                    ui.label(
                        RichText::new("This plugin exposes no parameters.").color(color::TEXT_DIM),
                    );
                }
                ScrollArea::vertical().show(ui, |ui| {
                    for p in &self.params {
                        let v = self.values.entry(p.id).or_insert(p.default);
                        let range = p.min..=p.max;
                        let mut s = Slider::new(v, range).text(p.name.as_str());
                        if p.step_count > 0 {
                            s = s.step_by((p.max - p.min) / f64::from(p.step_count));
                        }
                        if !p.units.is_empty() {
                            s = s.suffix(format!(" {}", p.units));
                        }
                        let r = ui.add_enabled(!p.read_only, s);
                        if r.changed() {
                            changes.push((p.id, *v));
                        }
                    }
                });
            });
        (changes, !open)
    }
}
