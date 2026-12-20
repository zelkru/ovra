//! Application-level building blocks shared by the panels.

use egui::{Align2, Color32, Key, Rect, Response, RichText, Sense, TextEdit, Ui, Vec2};
use ovra_engine::{DeviceDirection, EngineHandle};
use ovra_scene::Scene;
use ovra_ui::tokens::{color, font};
use ovra_ui::Breakpoint;

use crate::actions::{Action, Selection, Target};

/// Cached audio device names.
#[derive(Debug, Default)]
pub struct Devices {
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
}

impl Devices {
    pub fn scan() -> Self {
        let mut d = Self::default();
        if let Ok(list) = ovra_engine::list_devices() {
            for dev in list {
                match dev.direction {
                    DeviceDirection::Input => d.inputs.push(dev.name),
                    DeviceDirection::Output => d.outputs.push(dev.name),
                }
            }
        }
        d.inputs.sort();
        d.inputs.dedup();
        d.outputs.sort();
        d.outputs.dedup();
        d
    }
}

/// Interface-only state that never reaches the scene.
#[derive(Debug, Default)]
pub struct UiState {
    pub selection: Selection,
    pub drawer_open: bool,
    pub eq_sel: usize,
    pub tab: Tab,
    pub snap_name: String,
    pub plugins: Option<Vec<std::path::PathBuf>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Inputs,
    Buses,
}

/// Read-only view of the console for one frame, plus the action queue.
pub struct Ctx<'a> {
    pub scene: &'a Scene,
    pub engine: Option<&'a EngineHandle>,
    pub devices: &'a Devices,
    pub bp: Breakpoint,
    pub advanced: bool,
    pub mixer: bool,
    pub presets: &'a std::collections::BTreeMap<String, String>,
    pub actions: Vec<Action>,
}

impl Ctx<'_> {
    pub fn push(&mut self, a: Action) {
        self.actions.push(a);
    }
}

/// Truncates to `max` characters with an ellipsis.
pub fn trunc(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_owned()
    } else {
        let head: String = s.chars().take(max.saturating_sub(1)).collect();
        format!("{head}\u{2026}")
    }
}

/// Small uppercase section caption.
pub fn caption(ui: &mut Ui, text: &str) {
    ui.label(
        RichText::new(text)
            .font(font::semibold(10.0))
            .color(color::TEXT_DIM),
    );
}

/// A label that selects on click and renames on double-click. Returns the
/// click response and a committed new name, if any.
pub fn name_label(
    ui: &mut Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    name: &str,
    width: f32,
    selected: bool,
) -> (Response, Option<String>) {
    let id = ui.make_persistent_id(id);
    let edit_id = id.with("edit");
    if let Some(mut text) = ui.data(|d| d.get_temp::<String>(id)) {
        let out = TextEdit::singleline(&mut text)
            .id(edit_id)
            .font(font::semibold(12.0))
            .desired_width(width)
            .margin(Vec2::new(2.0, 1.0))
            .show(ui);
        let resp = out.response.response;
        if resp.lost_focus() {
            ui.data_mut(|d| d.remove_temp::<String>(id));
            let cancel = ui.input(|i| i.key_pressed(Key::Escape));
            let t = text.trim().to_owned();
            return (resp, (!cancel && !t.is_empty() && t != name).then_some(t));
        }
        ui.data_mut(|d| d.insert_temp(id, text));
        return (resp, None);
    }
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 18.0), Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Select {name}"))
    });
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        trunc(name, ((width / 6.6) as usize).max(4)),
        font::semibold(12.0),
        if selected || resp.hovered() {
            color::TEXT
        } else {
            color::TEXT.gamma_multiply(0.88)
        },
    );
    if resp.double_clicked() {
        ui.data_mut(|d| d.insert_temp(id, name.to_owned()));
        ui.memory_mut(|m| m.request_focus(edit_id));
    }
    (
        resp.on_hover_text(format!("{name}\nDouble-click to rename")),
        None,
    )
}

/// A missing device has different meanings depending on the channel.
pub fn device_fallback(scene: &Scene, target: Target) -> &'static str {
    match target {
        Target::Strip(i) if scene.strips[i].kind == ovra_scene::StripKind::Virtual => "Automatic",
        Target::Strip(i)
            if scene
                .strips
                .iter()
                .position(|s| s.kind == ovra_scene::StripKind::Hardware)
                == Some(i) =>
        {
            "System default"
        }
        Target::Bus(i)
            if scene
                .engine
                .clock_bus
                .as_deref()
                .and_then(|id| scene.bus_index(id))
                .unwrap_or(0)
                == i =>
        {
            "System default"
        }
        Target::Bus(i) if scene.buses[i].kind == ovra_scene::BusKind::Virtual => "Automatic",
        _ => "Unassigned",
    }
}

/// Compact device picker.
pub fn device_picker(
    ui: &mut Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    current: Option<&str>,
    fallback: &str,
    options: &[String],
    width: f32,
) -> Option<Option<String>> {
    let mut picked = None;
    let shown = match current {
        Some(n) => trunc(n, ((width / 6.2) as usize).max(4)),
        None => fallback.to_owned(),
    };
    egui::ComboBox::from_id_salt(id)
        .width(width)
        .wrap_mode(egui::TextWrapMode::Truncate)
        .selected_text(RichText::new(shown).font(font::ui(11.0)))
        .show_ui(ui, |ui| {
            ui.set_min_width(220.0);
            if ui.selectable_label(current.is_none(), fallback).clicked() {
                picked = Some(None);
            }
            for name in options {
                if ui
                    .selectable_label(current == Some(name.as_str()), name)
                    .clicked()
                {
                    picked = Some(Some(name.clone()));
                }
            }
            if options.is_empty() {
                ui.label(RichText::new("No devices found").color(color::TEXT_DIM));
            }
        })
        .response
        .on_hover_text(current.unwrap_or(fallback));
    picked
}

/// Rounded surface used by strips, buses, and drawer sections.
fn panel_frame(selected: bool) -> egui::Frame {
    egui::Frame::new()
        .fill(color::SURFACE)
        .corner_radius(ovra_ui::tokens::radius::PANEL)
        .inner_margin(egui::Margin::same(6))
        .stroke(egui::Stroke::new(
            1.0,
            if selected {
                color::ACCENT.gamma_multiply(0.8)
            } else {
                Color32::TRANSPARENT
            },
        ))
}

/// Paints a tiny colored dot.
pub fn dot(ui: &mut Ui, col: Color32) -> Rect {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 3.5, col);
    rect
}

/// Draws `add` inside a surface panel with a top-down layout, whatever the
/// parent layout is.
pub fn panel<R>(ui: &mut Ui, selected: bool, add: impl FnOnce(&mut Ui) -> R) -> R {
    panel_frame(selected)
        .show(ui, |ui| ui.vertical(add).inner)
        .inner
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_first_hardware_input_and_clock_output_use_system_defaults() {
        let mut scene = Scene::default_console();
        scene.engine.clock_bus = Some("A2".into());
        assert_eq!(device_fallback(&scene, Target::Strip(0)), "System default");
        assert_eq!(device_fallback(&scene, Target::Strip(1)), "Unassigned");
        assert_eq!(device_fallback(&scene, Target::Strip(3)), "Automatic");
        assert_eq!(device_fallback(&scene, Target::Bus(0)), "Unassigned");
        assert_eq!(device_fallback(&scene, Target::Bus(1)), "System default");
        assert_eq!(device_fallback(&scene, Target::Bus(3)), "Automatic");
    }

    #[test]
    fn truncates_with_an_ellipsis() {
        assert_eq!(trunc("Microphone", 20), "Microphone");
        assert_eq!(trunc("Microphone Array", 8), "Microph\u{2026}");
    }
}
