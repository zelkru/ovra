//! Detail drawer: gate, EQ, compressor, and inserts of the selection.

use egui::{vec2, Align, Layout, RichText, ScrollArea, Ui};
use ovra_control::{BusIndex, Command, StripIndex};
use ovra_scene::{CompressorConfig, EqConfig, GateConfig, InsertProcessor, InsertSlot};
use ovra_ui::tokens::{color, font, space};
use ovra_ui::{compressor_curve, gate_view, param_knob, toggle, EqEditor, Knob, KnobScale};

use crate::actions::{Action, Selection, Target};
use crate::inserts;
use crate::meters::Meters;
use crate::widgets::{caption, panel, trunc, Ctx, UiState};

pub const DRAWER_HEIGHT: f32 = 352.0;

fn section(
    ui: &mut Ui,
    title: &str,
    enabled: Option<bool>,
    width: f32,
    body: impl FnOnce(&mut Ui),
) -> bool {
    let mut flip = false;
    panel(ui, false, |ui| {
        ui.set_width(width);
        ui.set_min_height(DRAWER_HEIGHT - 70.0);
        ui.horizontal(|ui| {
            caption(ui, title);
            if let Some(on) = enabled {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    flip = toggle(
                        ui,
                        if on { "On" } else { "Off" },
                        on,
                        color::ACCENT,
                        vec2(36.0, 20.0),
                    )
                    .clicked();
                });
            }
        });
        ui.add_space(space::XS);
        body(ui);
    });
    flip
}

fn gate_section(ui: &mut Ui, cx: &mut Ctx, idx: usize, gate: &GateConfig, level_db: f32) {
    let sidx = StripIndex(idx as u16);
    let mut g = *gate;
    let mut changed = false;
    if section(ui, "GATE", Some(gate.enabled), 236.0, |ui| {
        if let Some(c) = gate_view(ui, ("gate-view", idx), gate, Some(level_db), 212.0) {
            g = c;
            changed = true;
        }
        ui.add_space(space::S);
        ui.horizontal_wrapped(|ui| {
            changed |= param_knob(
                ui,
                ("g-range", idx),
                "Range",
                &mut g.range_db,
                -80.0..=0.0,
                -80.0,
                KnobScale::Linear,
                " dB",
                0,
            );
            changed |= param_knob(
                ui,
                ("g-att", idx),
                "Attack",
                &mut g.attack_ms,
                0.1..=100.0,
                0.5,
                KnobScale::Log,
                " ms",
                1,
            );
            changed |= param_knob(
                ui,
                ("g-hold", idx),
                "Hold",
                &mut g.hold_ms,
                1.0..=500.0,
                50.0,
                KnobScale::Log,
                " ms",
                0,
            );
            changed |= param_knob(
                ui,
                ("g-rel", idx),
                "Release",
                &mut g.release_ms,
                5.0..=2000.0,
                120.0,
                KnobScale::Log,
                " ms",
                0,
            );
        });
    }) {
        g.enabled = !gate.enabled;
        changed = true;
    }
    if changed {
        cx.push(Action::Cmd(Command::SetStripGate {
            strip: sidx,
            gate: g,
        }));
    }
}

fn compressor_section(
    ui: &mut Ui,
    cx: &mut Ctx,
    idx: usize,
    comp: &CompressorConfig,
    level_db: f32,
) {
    let sidx = StripIndex(idx as u16);
    let mut c = *comp;
    let mut changed = false;
    if section(ui, "COMPRESSOR", Some(comp.enabled), 332.0, |ui| {
        ui.horizontal(|ui| {
            if let Some(n) = compressor_curve(ui, ("comp-curve", idx), comp, Some(level_db), 150.0)
            {
                c = n;
                changed = true;
            }
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    changed |= param_knob(
                        ui,
                        ("c-thr", idx),
                        "Threshold",
                        &mut c.threshold_db,
                        -60.0..=0.0,
                        -18.0,
                        KnobScale::Linear,
                        " dB",
                        0,
                    );
                    changed |= param_knob(
                        ui,
                        ("c-ratio", idx),
                        "Ratio",
                        &mut c.ratio,
                        1.0..=20.0,
                        3.0,
                        KnobScale::Log,
                        ":1",
                        1,
                    );
                    changed |= param_knob(
                        ui,
                        ("c-knee", idx),
                        "Knee",
                        &mut c.knee_db,
                        0.0..=24.0,
                        6.0,
                        KnobScale::Linear,
                        " dB",
                        0,
                    );
                });
                ui.horizontal(|ui| {
                    changed |= param_knob(
                        ui,
                        ("c-att", idx),
                        "Attack",
                        &mut c.attack_ms,
                        0.1..=200.0,
                        5.0,
                        KnobScale::Log,
                        " ms",
                        1,
                    );
                    changed |= param_knob(
                        ui,
                        ("c-rel", idx),
                        "Release",
                        &mut c.release_ms,
                        5.0..=2000.0,
                        80.0,
                        KnobScale::Log,
                        " ms",
                        0,
                    );
                    changed |= param_knob(
                        ui,
                        ("c-mk", idx),
                        "Makeup",
                        &mut c.makeup_db,
                        0.0..=24.0,
                        0.0,
                        KnobScale::Linear,
                        " dB",
                        1,
                    );
                });
            });
        });
    }) {
        c.enabled = !comp.enabled;
        changed = true;
    }
    if changed {
        cx.push(Action::Cmd(Command::SetStripCompressor {
            strip: sidx,
            compressor: c,
        }));
    }
}

fn eq_section(ui: &mut Ui, cx: &mut Ctx, state: &mut UiState, target: Target, eq: &EqConfig) {
    let rate = cx
        .engine
        .map_or(cx.scene.engine.sample_rate, |e| e.sample_rate()) as f32;
    let width = (ui.available_width() - 12.0).clamp(380.0, 560.0);
    let mut edit = None;
    let flip = section(ui, "EQUALIZER", Some(eq.enabled), width, |ui| {
        let id = ("eq", format!("{target:?}"));
        edit = EqEditor::new(id, &eq.bands, eq.enabled, rate, &mut state.eq_sel)
            .height(150.0)
            .show(ui);
    });
    if flip {
        cx.push(Action::Cmd(match target {
            Target::Strip(i) => Command::SetStripEqEnabled {
                strip: StripIndex(i as u16),
                enabled: !eq.enabled,
            },
            Target::Bus(i) => Command::SetBusEqEnabled {
                bus: BusIndex(i as u16),
                enabled: !eq.enabled,
            },
        }));
    }
    if let Some(e) = edit {
        cx.push(Action::Cmd(match target {
            Target::Strip(i) => Command::SetStripEqBand {
                strip: StripIndex(i as u16),
                band: e.band,
                config: e.config,
            },
            Target::Bus(i) => Command::SetBusEqBand {
                bus: BusIndex(i as u16),
                band: e.band,
                config: e.config,
            },
        }));
        // Editing a band switches the processor on, so the change is audible.
        if !eq.enabled {
            cx.push(Action::Cmd(match target {
                Target::Strip(i) => Command::SetStripEqEnabled {
                    strip: StripIndex(i as u16),
                    enabled: true,
                },
                Target::Bus(i) => Command::SetBusEqEnabled {
                    bus: BusIndex(i as u16),
                    enabled: true,
                },
            }));
        }
    }
}

fn insert_row(ui: &mut Ui, cx: &mut Ctx, target: Target, index: usize, slot: &InsertSlot) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let name = inserts::processor_name(&slot.processor);
        ui.vertical(|ui| {
            ui.set_width(104.0);
            ui.label(
                RichText::new(trunc(&name, 16))
                    .font(font::semibold(12.0))
                    .color(if slot.bypass {
                        color::TEXT_DIM
                    } else {
                        color::TEXT
                    }),
            )
            .on_hover_text(match &slot.processor {
                InsertProcessor::Plugin { path, .. } => path.clone(),
                _ => name.clone(),
            });
            ui.label(
                RichText::new(inserts::processor_tag(&slot.processor))
                    .font(font::ui(9.5))
                    .color(color::PRIVACY),
            );
        });
        // Bypass toggle: lit means the slot is active.
        if toggle(ui, "On", !slot.bypass, color::SIGNAL_LOW, vec2(30.0, 20.0))
            .on_hover_text("Toggle bypass")
            .clicked()
        {
            cx.push(Action::SetInsert {
                target,
                index,
                bypass: !slot.bypass,
                mix: slot.mix,
            });
        }
        // Mix knob: the engine rebuilds on commit, so apply when released.
        let id = ui.make_persistent_id(("insert-mix", format!("{target:?}"), index));
        let mut mix = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(slot.mix);
        let r = Knob::new(&mut mix, 0.0..=1.0, 1.0)
            .diameter(24.0)
            .name("Insert mix")
            .show(ui);
        if r.changed() {
            ui.data_mut(|d| d.insert_temp(id, mix));
        }
        if (r.drag_stopped() || (r.changed() && !r.dragged())) && (mix - slot.mix).abs() > 1e-4 {
            cx.push(Action::SetInsert {
                target,
                index,
                bypass: slot.bypass,
                mix,
            });
        }
        if !r.dragged() && !r.changed() {
            ui.data_mut(|d| d.remove_temp::<f32>(id));
        }
        ui.label(
            RichText::new(format!("{:.0}%", mix * 100.0))
                .font(font::mono(10.0))
                .color(color::TEXT_DIM),
        );
        if matches!(slot.processor, InsertProcessor::Plugin { .. })
            && toggle(ui, "Edit", false, color::ACCENT, vec2(34.0, 20.0))
                .on_hover_text("Edit plugin parameters")
                .clicked()
        {
            cx.push(Action::EditPlugin(target, index));
        }
        if toggle(ui, "x", false, color::SIGNAL_HIGH, vec2(22.0, 20.0))
            .on_hover_text("Remove insert")
            .clicked()
        {
            cx.push(Action::RemoveInsert(target, index));
        }
    });
}

fn inserts_section(
    ui: &mut Ui,
    cx: &mut Ctx,
    state: &mut UiState,
    target: Target,
    slots: &[InsertSlot],
) {
    section(ui, "INSERTS", None, 300.0, |ui| {
        if slots.is_empty() {
            ui.label(
                RichText::new("No inserts yet. Add a reverb or any CLAP or VST3 plugin.")
                    .font(font::ui(11.0))
                    .color(color::TEXT_DIM),
            );
        }
        for (i, slot) in slots.iter().enumerate() {
            insert_row(ui, cx, target, i, slot);
        }
        ui.add_space(space::S);
        let btn = ui.add(
            egui::Button::new(RichText::new("+ Add insert").font(font::semibold(12.0)))
                .min_size(vec2(120.0, 26.0)),
        );
        egui::Popup::menu(&btn).width(260.0).show(|ui| {
            if ui
                .button(RichText::new("Browse for plugin file...").font(font::semibold(12.0)))
                .clicked()
            {
                if let Some(path) = rfd::FileDialog::new()
                    .set_title("Choose a plugin")
                    .add_filter("CLAP or VST3 plugin", &["clap", "vst3"])
                    .pick_file()
                {
                    match inserts::plugin_from_path(&path) {
                        Some(p) => cx.push(Action::AddInsert(target, p)),
                        None => cx.push(Action::Error(
                            "That file is not a CLAP or VST3 plugin".into(),
                        )),
                    }
                }
                ui.close();
            }
            ui.separator();
            caption(ui, "BUILT-IN");
            for (label, kind) in [("De-esser", "de-esser"), ("Limiter", "limiter")] {
                if ui.button(label).clicked() {
                    if let Some(p) = inserts::builtin(kind) {
                        cx.push(Action::AddInsert(target, p));
                    }
                    ui.close();
                }
            }
            ui.separator();
            caption(ui, "SCANNED PLUGINS");
            let list = state.plugins.get_or_insert_with(inserts::scan);
            if list.is_empty() {
                ui.label(
                    RichText::new("None found in standard folders")
                        .font(font::ui(11.0))
                        .color(color::TEXT_DIM),
                );
            }
            ScrollArea::vertical().max_height(160.0).show(ui, |ui| {
                for p in list.iter() {
                    let name = p
                        .file_stem()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    if ui
                        .button(trunc(&name, 34))
                        .on_hover_text(p.to_string_lossy())
                        .clicked()
                    {
                        if let Some(proc) = inserts::plugin_from_path(p) {
                            cx.push(Action::AddInsert(target, proc));
                        }
                        ui.close();
                    }
                }
            });
        });
    });
}

/// Draws the drawer content for the current selection.
pub fn drawer(ui: &mut Ui, cx: &mut Ctx, state: &mut UiState, meters: &Meters) {
    let scene = cx.scene;
    let (title, body): (String, u8) = match state.selection {
        Selection::Strip(i) if i < scene.strips.len() => {
            (format!("{}  ·  Input", scene.strips[i].name), 0)
        }
        Selection::Bus(i) if i < scene.buses.len() => (
            format!("{}  ·  Bus {}", scene.buses[i].name, scene.buses[i].id),
            1,
        ),
        _ => return,
    };
    ui.horizontal(|ui| {
        ui.label(RichText::new(title.replace("  ·  ", " / ")).font(font::semibold(14.0)));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if toggle(ui, "x", false, color::SIGNAL_HIGH, vec2(24.0, 20.0))
                .on_hover_text("Close details")
                .clicked()
            {
                state.drawer_open = false;
            }
        });
    });
    ui.add_space(space::XS);
    ScrollArea::horizontal()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = space::S;
                match (body, state.selection) {
                    (0, Selection::Strip(i)) => {
                        let s = &scene.strips[i];
                        let level = meters.strips.get(i).map_or(-90.0, |m| m.peak_db());
                        let rms = meters.strips.get(i).map_or(-90.0, |m| m.rms_db());
                        gate_section(ui, cx, i, &s.gate, level);
                        eq_section(ui, cx, state, Target::Strip(i), &s.eq);
                        compressor_section(ui, cx, i, &s.compressor, rms);
                        inserts_section(ui, cx, state, Target::Strip(i), &s.inserts);
                    }
                    (1, Selection::Bus(i)) => {
                        let b = &scene.buses[i];
                        eq_section(ui, cx, state, Target::Bus(i), &b.eq);
                        inserts_section(ui, cx, state, Target::Bus(i), &b.inserts);
                    }
                    _ => {}
                }
            });
        });
}
