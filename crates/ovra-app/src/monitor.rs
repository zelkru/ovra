//! Everyday microphone controls. Routing and additional channels live in Mixer.
use egui::{vec2, Align, Layout, RichText, Ui};
use ovra_control::{BusIndex, Command, StripIndex};
use ovra_engine::LinkRole;
use ovra_scene::StripKind;
use ovra_ui::{
    toggle,
    tokens::{color, font},
};

use crate::{
    actions::{Action, Target},
    meters::Meters,
    voice::{headphone_bus, is_limiter, VOICE_PRESETS},
    widgets::Ctx,
};

fn row(ui: &mut Ui, label: &str, controls: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            vec2(106.0, 30.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.set_min_width(106.0);
                ui.label(RichText::new(label).font(font::ui(13.0)));
            },
        );
        controls(ui);
    });
}

fn device(
    ui: &mut Ui,
    label: &str,
    selected: Option<&str>,
    active: Option<&str>,
    fallback: &str,
    options: &[String],
) -> Option<Option<String>> {
    let mut change = None;
    row(ui, label, |ui| {
        let name = selected.or(active).unwrap_or(fallback);
        egui::ComboBox::from_id_salt(label)
            .width(ui.available_width())
            .wrap_mode(egui::TextWrapMode::Truncate)
            .selected_text(name)
            .show_ui(ui, |ui| {
                if ui.selectable_label(selected.is_none(), fallback).clicked() {
                    change = Some(None);
                }
                for item in options {
                    if ui
                        .selectable_label(selected == Some(item.as_str()), item)
                        .clicked()
                    {
                        change = Some(Some(item.clone()));
                    }
                }
            })
            .response
            .on_hover_text(if ovra_engine::is_virtual_cable(name) {
                "For lower monitoring latency, select the physical device directly."
            } else {
                name
            });
    });
    change
}

pub fn surface(ui: &mut Ui, cx: &mut Ctx, meters: &Meters) {
    let Some((idx, mic)) = cx
        .scene
        .strips
        .iter()
        .enumerate()
        .find(|(_, s)| s.kind == StripKind::Hardware)
    else {
        ui.label("This scene has no hardware input. Open Mixer to view its channels.");
        return;
    };
    let input = cx.engine.and_then(|e| {
        e.links()
            .iter()
            .find(|link| matches!(link.role, LinkRole::Input { strip } if strip == idx))
    });
    let hp = headphone_bus(cx.scene);
    let strip = StripIndex(idx as u16);
    egui::ScrollArea::vertical().show(ui, |ui| {
        ui.spacing_mut().item_spacing = vec2(10.0, 10.0);
        ui.spacing_mut().interact_size.y = 30.0;
        ui.add_space(10.0);
        if let Some(pick) = device(
            ui,
            "Microphone",
            mic.device.as_ref().map(|d| d.name.as_str()),
            input.map(|l| l.device.as_str()),
            "System default",
            &cx.devices.inputs,
        ) {
            cx.push(Action::Device(Target::Strip(idx), pick));
        }
        if let Some(i) = hp {
            let bus = &cx.scene.buses[i];
            let active = cx.engine.filter(|e| {
                cx.scene
                    .engine
                    .clock_bus
                    .as_ref()
                    .map_or(i == 0, |id| *id == bus.id)
                    && !e.clock_device().is_empty()
            });
            if let Some(pick) = device(
                ui,
                "Headphones",
                bus.device.as_ref().map(|d| d.name.as_str()),
                active.map(|e| e.clock_device()),
                crate::widgets::device_fallback(cx.scene, Target::Bus(i)),
                &cx.devices.outputs,
            ) {
                cx.push(Action::Device(Target::Bus(i), pick));
            }
        }
        row(ui, "Preset", |ui| {
            let current = cx
                .presets
                .get(&mic.id)
                .and_then(|id| VOICE_PRESETS.iter().find(|p| p.id == id));
            egui::ComboBox::from_id_salt("preset")
                .width(ui.available_width())
                .selected_text(current.map_or("Custom", |p| p.name))
                .show_ui(ui, |ui| {
                    for p in VOICE_PRESETS {
                        if ui
                            .selectable_label(current.is_some_and(|v| v.id == p.id), p.name)
                            .on_hover_text(p.description)
                            .clicked()
                        {
                            cx.push(Action::ApplyPreset(idx, p.id.to_owned()));
                        }
                    }
                });
        });
        ui.add_space(6.0);
        ui.separator();
        row(ui, "Mic gain", |ui| {
            let mut value = mic.gain_db;
            ui.spacing_mut().slider_width = (ui.available_width() - 84.0).max(60.0);
            if ui
                .add(
                    egui::Slider::new(&mut value, -60.0..=12.0)
                        .suffix(" dB")
                        .fixed_decimals(1),
                )
                .changed()
            {
                cx.push(Action::Cmd(Command::SetStripGain { strip, db: value }));
            }
        });
        row(ui, "Input level", |ui| {
            let level = meters
                .strips
                .get(idx)
                .map_or(-90.0, |m| m.ch[0].peak_db.max(m.ch[1].peak_db));
            let (rect, _) = ui.allocate_exact_size(
                vec2((ui.available_width() - 84.0).max(60.0), 5.0),
                egui::Sense::hover(),
            );
            ui.painter().rect_filled(rect, 2.5, color::LINE);
            if level > -60.0 && input.is_some() {
                let mut bar = rect;
                bar.set_width(rect.width() * ((level + 60.0) / 60.0).min(1.0));
                ui.painter().rect_filled(
                    bar,
                    2.5,
                    if level >= 0.0 {
                        color::SIGNAL_HIGH
                    } else {
                        color::SIGNAL_LOW
                    },
                );
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let text = if input.is_none() {
                    "Offline".into()
                } else if level < -89.0 {
                    "Silent".into()
                } else {
                    format!("{level:.0} dBFS")
                };
                ui.label(
                    RichText::new(text)
                        .font(font::mono(11.0))
                        .color(color::TEXT_DIM),
                );
            });
        });
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            let size = vec2((ui.available_width() - 20.0) / 3.0, 34.0);
            if let Some(i) = hp {
                let on = mic.routes.contains(&cx.scene.buses[i].id);
                if toggle(ui, "Hear myself", on, color::ACCENT, size)
                    .on_hover_text("Send this microphone to the headphone bus")
                    .clicked()
                {
                    cx.push(Action::Cmd(Command::SetRoute {
                        strip,
                        bus: BusIndex(i as u16),
                        enabled: !on,
                    }));
                }
            }
            let limited = mic
                .inserts
                .iter()
                .any(|i| is_limiter(&i.processor) && !i.bypass);
            if toggle(ui, "Limiter", limited, color::ACCENT, size).clicked() {
                cx.push(Action::ToggleLimiter(idx));
            }
            if toggle(
                ui,
                if mic.mute { "Muted" } else { "Mute" },
                mic.mute,
                color::SIGNAL_HIGH,
                size,
            )
            .clicked()
            {
                cx.push(Action::Cmd(Command::SetStripMute {
                    strip,
                    mute: !mic.mute,
                }));
            }
        });
    });
}
