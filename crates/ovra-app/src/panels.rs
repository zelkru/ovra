//! Strip and bus panels and the mixing surface that holds them.

use egui::{pos2, vec2, Align2, RichText, ScrollArea, Sense, Ui};
use ovra_control::{BusIndex, Command, StripIndex};
use ovra_scene::{BusConfig, Scene, StripConfig};
use ovra_ui::tokens::{color, font, space};
use ovra_ui::{
    fmt_db, hold_to_open, parse_db, privacy_badge, readout_edit, toggle, Breakpoint, Fader, Knob,
    Meter, MeterBallistics,
};

use crate::actions::{Action, Selection, Target};
use crate::meters::Meters;
use crate::widgets::{caption, device_picker, name_label, panel, Ctx, Tab, UiState};

const GAP: f32 = 6.0;

/// Vertical space taken by everything in a strip except the fader.
fn strip_chrome(buses: usize) -> f32 {
    let rows = buses.div_ceil(2) as f32;
    18.0 + 24.0 + 18.0 + 52.0 + 22.0 + rows * 24.0 + 26.0 + 64.0
}

fn bus_chrome(closed_privacy: bool) -> f32 {
    let tail = if closed_privacy { 78.0 } else { 52.0 };
    18.0 + 18.0 + 24.0 + 24.0 + 22.0 + 26.0 + 58.0 + tail - 20.0
}

fn fader_height(avail: f32, chrome: f32) -> f32 {
    (avail - chrome).clamp(110.0, 420.0)
}

/// Pan readout: `C`, `L40`, or `R25`.
pub fn pan_text(pan: f32) -> String {
    let pct = (pan.abs() * 100.0).round() as i32;
    if pct == 0 {
        "C".into()
    } else if pan < 0.0 {
        format!("L{pct}")
    } else {
        format!("R{pct}")
    }
}

/// Fader, meter, and typed readout, centered in the panel.
#[allow(clippy::too_many_arguments)]
fn level_group(
    ui: &mut Ui,
    id: impl std::hash::Hash + std::fmt::Debug + Copy,
    name: &str,
    db: &mut f32,
    meter: &mut MeterBallistics,
    height: f32,
    inner: f32,
    labels: bool,
) -> bool {
    let mut changed = false;
    let fader = Fader::new(db, height).labels(labels).name(name);
    let total = fader.width() + 4.0 + Meter::WIDTH;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.add_space(((inner - total) * 0.5).max(0.0));
        changed |= fader.show(ui).changed();
        Meter::new(meter, height).show(ui);
    });
    let mut shown = String::new();
    fmt_db(&mut shown, *db);
    ui.vertical_centered(|ui| {
        let (_, typed) = readout_edit(ui, (id, "gain"), &shown, inner.min(60.0));
        if let Some(v) = typed.as_deref().and_then(parse_db) {
            *db = v.clamp(-60.0, 12.0);
            changed = true;
        }
    });
    changed
}

fn chain_summary(ui: &mut Ui, strip: &StripConfig, width: f32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 16.0), Sense::click());
    let parts = [
        ("G", strip.gate.enabled),
        ("EQ", strip.eq.enabled),
        ("C", strip.compressor.enabled),
    ];
    let mut x = rect.left() + 2.0;
    for (label, on) in parts {
        let col = if on {
            color::ACCENT
        } else {
            color::TEXT_DIM.gamma_multiply(0.55)
        };
        let r = ui.painter().text(
            pos2(x, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            font::semibold(10.0),
            col,
        );
        x = r.right() + 5.0;
    }
    if !strip.inserts.is_empty() {
        ui.painter().text(
            pos2(x, rect.center().y),
            Align2::LEFT_CENTER,
            format!("+{}", strip.inserts.len()),
            font::semibold(10.0),
            color::PRIVACY,
        );
    }
    resp.on_hover_text("Processing chain: gate, EQ, compressor, inserts. Click to open details.")
}

#[allow(clippy::too_many_arguments)]
pub fn strip_panel(
    ui: &mut Ui,
    cx: &mut Ctx,
    state: &mut UiState,
    meter: &mut MeterBallistics,
    index: usize,
    strip: &StripConfig,
    avail_h: f32,
) {
    let w = cx.bp.strip_width();
    let inner = w - 12.0;
    let compact = cx.bp.is_compact();
    let selected = state.selection == Selection::Strip(index);
    let fh = fader_height(avail_h, strip_chrome(cx.scene.buses.len()));
    let sidx = StripIndex(index as u16);
    let target = Target::Strip(index);

    panel(ui, selected, |ui| {
        ui.set_width(inner);
        ui.set_min_height((avail_h - 16.0).max(0.0));
        ui.spacing_mut().item_spacing = vec2(4.0, 5.0);
        let (resp, renamed) =
            name_label(ui, ("strip-name", &strip.id), &strip.name, inner, selected);
        if let Some(n) = renamed {
            cx.push(Action::Rename(target, n));
        }
        if resp.clicked() {
            state.selection = Selection::Strip(index);
            state.drawer_open = true;
        }
        let current = strip.device.as_ref().map(|d| d.name.as_str());
        if let Some(p) = device_picker(
            ui,
            ("strip-dev", &strip.id),
            current,
            crate::widgets::device_fallback(cx.scene, target),
            &cx.devices.inputs,
            inner - 8.0,
        ) {
            cx.push(Action::Device(target, p));
        }
        if chain_summary(ui, strip, inner).clicked() {
            state.selection = Selection::Strip(index);
            state.drawer_open = true;
        }

        ui.vertical_centered(|ui| {
            let mut pan = strip.pan;
            let k = Knob::new(&mut pan, -1.0..=1.0, 0.0)
                .bipolar(true)
                .diameter(30.0)
                .name("Pan")
                .show(ui);
            if k.changed() {
                cx.push(Action::Cmd(Command::SetStripPan { strip: sidx, pan }));
            }
            ui.label(
                RichText::new(pan_text(strip.pan))
                    .font(font::mono(10.5))
                    .color(color::TEXT_DIM),
            );
        });

        let mut gain = strip.gain_db;
        if level_group(
            ui,
            ("strip-gain", &strip.id),
            &strip.name,
            &mut gain,
            meter,
            fh,
            inner,
            !compact,
        ) {
            cx.push(Action::Cmd(Command::SetStripGain {
                strip: sidx,
                db: gain,
            }));
        }

        // Routing pills A1..Bn.
        let pill_w = ((inner - 4.0) * 0.5).floor();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
            for (b, bus) in cx.scene.buses.iter().enumerate() {
                let on = strip.routes.contains(&bus.id);
                if chip_sized(ui, &bus.id, on, pill_w).clicked() {
                    cx.push(Action::Cmd(Command::SetRoute {
                        strip: sidx,
                        bus: BusIndex(b as u16),
                        enabled: !on,
                    }));
                }
            }
        });

        let tw = ((inner - 8.0) / 3.0).floor();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let sz = vec2(tw, 22.0);
            if toggle(ui, "M", strip.mute, color::mute(), sz)
                .on_hover_text("Mute")
                .clicked()
            {
                cx.push(Action::Cmd(Command::SetStripMute {
                    strip: sidx,
                    mute: !strip.mute,
                }));
            }
            if toggle(ui, "S", strip.solo, color::SOLO, sz)
                .on_hover_text("Solo")
                .clicked()
            {
                cx.push(Action::Cmd(Command::SetStripSolo {
                    strip: sidx,
                    solo: !strip.solo,
                }));
            }
            if toggle(ui, "Mo", strip.mono, color::ACCENT, sz)
                .on_hover_text("Mono")
                .clicked()
            {
                cx.push(Action::Cmd(Command::SetStripMono {
                    strip: sidx,
                    mono: !strip.mono,
                }));
            }
        });
    });
}

fn chip_sized(ui: &mut Ui, label: &str, on: bool, w: f32) -> egui::Response {
    toggle(ui, label, on, color::ACCENT, vec2(w, 20.0))
}

pub fn bus_panel(
    ui: &mut Ui,
    cx: &mut Ctx,
    state: &mut UiState,
    meter: &mut MeterBallistics,
    index: usize,
    bus: &BusConfig,
    avail_h: f32,
) {
    let w = cx.bp.strip_width();
    let inner = w - 12.0;
    let compact = cx.bp.is_compact();
    let selected = state.selection == Selection::Bus(index);
    let fh = fader_height(avail_h, bus_chrome(bus.privacy && bus.mute));
    let bidx = BusIndex(index as u16);
    let target = Target::Bus(index);

    panel(ui, selected, |ui| {
        ui.set_width(inner);
        ui.set_min_height((avail_h - 16.0).max(0.0));
        ui.spacing_mut().item_spacing = vec2(4.0, 5.0);
        ui.vertical_centered(|ui| {
            if bus.privacy {
                privacy_badge(ui, &bus.id, !bus.mute);
            } else {
                ui.label(
                    RichText::new(&bus.id)
                        .font(font::semibold(13.0))
                        .color(color::ACCENT),
                );
            }
        });
        let (resp, renamed) = name_label(ui, ("bus-name", &bus.id), &bus.name, inner, selected);
        if let Some(n) = renamed {
            cx.push(Action::Rename(target, n));
        }
        if resp.clicked() {
            state.selection = Selection::Bus(index);
            state.drawer_open = true;
        }
        let current = bus.device.as_ref().map(|d| d.name.as_str());
        if let Some(p) = device_picker(
            ui,
            ("bus-dev", &bus.id),
            current,
            crate::widgets::device_fallback(cx.scene, target),
            &cx.devices.outputs,
            inner - 8.0,
        ) {
            cx.push(Action::Device(target, p));
        }
        ui.vertical_centered(|ui| {
            if toggle(
                ui,
                "EQ",
                bus.eq.enabled,
                color::ACCENT,
                vec2(inner - 8.0, 22.0),
            )
            .on_hover_text("Bus EQ on/off")
            .clicked()
            {
                cx.push(Action::Cmd(Command::SetBusEqEnabled {
                    bus: bidx,
                    enabled: !bus.eq.enabled,
                }));
            }
        });

        let mut gain = bus.gain_db;
        if level_group(
            ui,
            ("bus-gain", &bus.id),
            &bus.name,
            &mut gain,
            meter,
            fh,
            inner,
            !compact,
        ) {
            cx.push(Action::Cmd(Command::SetBusGain {
                bus: bidx,
                db: gain,
            }));
        }

        ui.vertical_centered(|ui| {
            if bus.privacy && bus.mute {
                if hold_to_open(ui, 30.0, &format!("Open privacy bus {}", bus.id)) {
                    cx.push(Action::OpenPrivacy(bidx));
                }
                caption(ui, "HOLD TO OPEN");
            } else {
                let tw = ((inner - 8.0) * 0.5).floor();
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    if toggle(ui, "M", bus.mute, color::mute(), vec2(tw, 22.0))
                        .on_hover_text("Mute")
                        .clicked()
                    {
                        cx.push(Action::Cmd(Command::SetBusMute {
                            bus: bidx,
                            mute: !bus.mute,
                        }));
                    }
                    if toggle(ui, "Mo", bus.mono, color::ACCENT, vec2(tw, 22.0))
                        .on_hover_text("Mono")
                        .clicked()
                    {
                        cx.push(Action::Cmd(Command::SetBusMono {
                            bus: bidx,
                            mono: !bus.mono,
                        }));
                    }
                });
                if bus.privacy {
                    caption(ui, "PRIVATE");
                }
            }
        });
    });
}

fn section_header(ui: &mut Ui, title: &str, count: usize) {
    ui.horizontal(|ui| {
        caption(ui, title);
        ui.label(
            RichText::new(count.to_string())
                .font(font::mono(10.0))
                .color(color::TEXT_DIM.gamma_multiply(0.6)),
        );
    });
}

fn inputs_row(
    ui: &mut Ui,
    cx: &mut Ctx,
    state: &mut UiState,
    meters: &mut Meters,
    scene: &Scene,
    h: f32,
) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        for (i, s) in scene.strips.iter().enumerate() {
            if let Some(m) = meters.strips.get_mut(i) {
                strip_panel(ui, cx, state, m, i, s, h);
            }
        }
    });
}

fn buses_row(
    ui: &mut Ui,
    cx: &mut Ctx,
    state: &mut UiState,
    meters: &mut Meters,
    scene: &Scene,
    h: f32,
) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        for (i, b) in scene.buses.iter().enumerate() {
            if let Some(m) = meters.buses.get_mut(i) {
                bus_panel(ui, cx, state, m, i, b, h);
            }
        }
    });
}

/// Total width needed for `n` panels at the layout's strip width.
pub fn row_width(bp: Breakpoint, n: usize) -> f32 {
    n as f32 * (bp.strip_width() + GAP) + 2.0 * GAP
}

/// The mixing surface: inputs on the left, buses on the right, scrolling
/// horizontally when the window is too narrow, tabs below 1024 points.
pub fn mixing_surface(ui: &mut Ui, cx: &mut Ctx, state: &mut UiState, meters: &mut Meters) {
    let scene = cx.scene;
    let avail = ui.available_size();
    let body_h = (avail.y - 24.0).max(200.0);

    if cx.bp == Breakpoint::Narrow {
        ui.horizontal(|ui| {
            for (tab, label) in [(Tab::Inputs, "Inputs"), (Tab::Buses, "Buses")] {
                if toggle(ui, label, state.tab == tab, color::ACCENT, vec2(72.0, 24.0)).clicked() {
                    state.tab = tab;
                }
            }
        });
        ui.add_space(space::XS);
        ScrollArea::horizontal()
            .auto_shrink([false, false])
            .show(ui, |ui| match state.tab {
                Tab::Inputs => inputs_row(ui, cx, state, meters, scene, body_h - 30.0),
                Tab::Buses => buses_row(ui, cx, state, meters, scene, body_h - 30.0),
            });
        return;
    }

    let need = row_width(cx.bp, scene.strips.len()) + row_width(cx.bp, scene.buses.len()) + 24.0;
    if need <= avail.x {
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                section_header(ui, "INPUTS", scene.strips.len());
                inputs_row(ui, cx, state, meters, scene, body_h);
            });
            ui.add_space((avail.x - need).max(0.0));
            ui.vertical(|ui| {
                section_header(ui, "BUSES", scene.buses.len());
                buses_row(ui, cx, state, meters, scene, body_h);
            });
        });
    } else {
        ScrollArea::horizontal()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        section_header(ui, "INPUTS", scene.strips.len());
                        inputs_row(ui, cx, state, meters, scene, body_h - 12.0);
                    });
                    ui.add_space(space::L);
                    ui.vertical(|ui| {
                        section_header(ui, "BUSES", scene.buses.len());
                        buses_row(ui, cx, state, meters, scene, body_h - 12.0);
                    });
                });
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pan_readout() {
        assert_eq!(pan_text(0.0), "C");
        assert_eq!(pan_text(-0.4), "L40");
        assert_eq!(pan_text(0.254), "R25");
    }

    #[test]
    fn fader_height_is_clamped() {
        assert_eq!(fader_height(100.0, 300.0), 110.0);
        assert_eq!(fader_height(2000.0, 300.0), 420.0);
        assert_eq!(fader_height(600.0, 300.0), 300.0);
    }

    #[test]
    fn row_width_grows_with_panels() {
        assert!(row_width(Breakpoint::Full, 5) > row_width(Breakpoint::Compact, 5));
    }
}
