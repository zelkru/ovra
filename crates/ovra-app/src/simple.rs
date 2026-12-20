//! Simple mode: a calm, plain-language mixer for people who just want to
//! talk, sing, and hear themselves.

use egui::{
    pos2, vec2, Align2, Color32, Rect, RichText, ScrollArea, Sense, Shape, Stroke, Ui, Vec2,
};
use ovra_control::{BusIndex, Command, StripIndex};
use ovra_scene::{BusConfig, StripConfig, StripKind};
use ovra_ui::tokens::{color, font, radius, space};
use ovra_ui::{
    fmt_db, hold_to_open, parse_db, readout_edit, toggle, Breakpoint, Fader, Meter, MeterBallistics,
};

use crate::actions::{Action, Selection, Target};
use crate::meters::Meters;
use crate::voice::{headphone_bus, is_limiter, VOICE_PRESETS};
use crate::widgets::{caption, device_picker, name_label, panel, trunc, Ctx, Tab, UiState};

const GAP: f32 = 10.0;
const MIC_W: f32 = 280.0;
const APP_W: f32 = 172.0;
const BUS_W: f32 = 164.0;

/// What the status banner of a card says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Disconnected,
    Live,
    Muted,
    PrivateClosed,
    PrivateOpen,
}

pub fn status_of(mute: bool, privacy: bool) -> Status {
    match (privacy, mute) {
        (true, true) => Status::PrivateClosed,
        (true, false) => Status::PrivateOpen,
        (false, true) => Status::Muted,
        (false, false) => Status::Live,
    }
}

fn status_banner(ui: &mut Ui, width: f32, status: Status, live_text: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, 28.0), Sense::hover());
    let (col, text, strong) = match status {
        Status::Disconnected => (color::TEXT_DIM, "No input", false),
        Status::Live => (color::SIGNAL_LOW, live_text, false),
        Status::Muted => (color::SIGNAL_HIGH, "MUTED", true),
        Status::PrivateClosed => (color::PRIVACY, "PRIVATE  Closed", false),
        Status::PrivateOpen => (color::SIGNAL_MID, "PRIVATE  OPEN", true),
    };
    let p = ui.painter();
    p.rect_filled(
        rect,
        radius::CONTROL,
        col.gamma_multiply(if strong { 0.22 } else { 0.12 }),
    );
    p.rect_stroke(
        rect,
        radius::CONTROL,
        Stroke::new(1.0, col.gamma_multiply(if strong { 0.8 } else { 0.35 })),
        egui::StrokeKind::Inside,
    );
    p.circle_filled(pos2(rect.left() + 14.0, rect.center().y), 4.5, col);
    p.text(
        pos2(rect.left() + 28.0, rect.center().y),
        Align2::LEFT_CENTER,
        text,
        font::semibold(if strong { 12.5 } else { 11.5 }),
        if strong { col } else { color::TEXT },
    );
}

/// Headphones glyph.
fn headphones(p: &egui::Painter, c: egui::Pos2, size: f32, col: Color32) {
    let r = size * 0.42;
    let pts: Vec<_> = (0..=14)
        .map(|i| {
            let a = std::f32::consts::PI * i as f32 / 14.0;
            pos2(c.x - a.cos() * r, c.y - a.sin() * r * 1.05 + size * 0.08)
        })
        .collect();
    p.add(Shape::line(pts, Stroke::new(size * 0.09, col)));
    for dx in [-r, r] {
        let cup = Rect::from_center_size(
            pos2(c.x + dx, c.y + size * 0.16),
            vec2(size * 0.2, size * 0.34),
        );
        p.rect_filled(cup, size * 0.07, col);
    }
}

/// A large button with an icon, a title, and a one-line explanation.
#[allow(clippy::too_many_arguments)]
fn big_button(
    ui: &mut Ui,
    title: &str,
    sub: &str,
    on: bool,
    on_col: Color32,
    size: Vec2,
    headphone_icon: bool,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Switch, true, on, title));
    let t = ui.ctx().animate_bool_with_time(resp.id, on, 0.14);
    let hover = ui
        .ctx()
        .animate_bool_with_time(resp.id.with("h"), resp.hovered(), 0.1);
    let base = color::RAISED.lerp_to_gamma(color::RAISED_HOVER, hover);
    let p = ui.painter();
    p.rect_filled(
        rect,
        radius::CONTROL + 2.0,
        base.lerp_to_gamma(on_col.gamma_multiply(0.28), t),
    );
    p.rect_stroke(
        rect,
        radius::CONTROL + 2.0,
        Stroke::new(1.0 + t, on_col.gamma_multiply(0.15 + 0.7 * t)),
        egui::StrokeKind::Inside,
    );
    if resp.has_focus() {
        p.rect_stroke(
            rect,
            radius::CONTROL + 2.0,
            Stroke::new(1.5, color::ACCENT),
            egui::StrokeKind::Outside,
        );
    }
    let icon_col = color::TEXT_DIM.lerp_to_gamma(on_col, t);
    let mut x = rect.left() + 12.0;
    if headphone_icon {
        headphones(p, pos2(x + 11.0, rect.center().y), 22.0, icon_col);
        x += 30.0;
    }
    let two_lines = !sub.is_empty();
    p.text(
        pos2(x, rect.center().y - if two_lines { 8.0 } else { 0.0 }),
        Align2::LEFT_CENTER,
        title,
        font::semibold(13.0),
        color::TEXT_DIM.lerp_to_gamma(color::TEXT, 0.4 + 0.6 * t),
    );
    if two_lines {
        p.text(
            pos2(x, rect.center().y + 9.0),
            Align2::LEFT_CENTER,
            sub,
            font::ui(10.5),
            color::TEXT_DIM,
        );
    }
    resp
}

fn limiter_chip(ui: &mut Ui, on: bool) -> egui::Response {
    let label = if on { "Limiter on" } else { "Limiter off" };
    let col = if on {
        color::SIGNAL_LOW
    } else {
        color::TEXT_DIM
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font::semibold(11.0), col);
    let (rect, resp) = ui.allocate_exact_size(vec2(galley.size().x + 26.0, 22.0), Sense::click());
    let p = ui.painter();
    p.rect_filled(
        rect,
        11.0,
        col.gamma_multiply(if resp.hovered() { 0.22 } else { 0.13 }),
    );
    p.circle_filled(pos2(rect.left() + 11.0, rect.center().y), 3.5, col);
    p.galley(
        pos2(rect.left() + 20.0, rect.center().y - galley.size().y * 0.5),
        galley,
        col,
    );
    resp.on_hover_text(
        "The limiter keeps loud moments from distorting. Click to turn it on or off.",
    )
}

/// Fader, meter, and typed value in a column. Returns the new dB when changed.
fn level_column(
    ui: &mut Ui,
    id: &str,
    name: &str,
    db: f32,
    meter: &mut MeterBallistics,
    h: f32,
    dim: bool,
) -> Option<f32> {
    let mut out = None;
    let mut v = db;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        if Fader::new(&mut v, h)
            .labels(false)
            .name(name)
            .show(ui)
            .changed()
        {
            out = Some(v);
        }
        let rect_before = ui.cursor().min;
        Meter::new(meter, h).bar_width(14.0).show(ui);
        if dim {
            let r = Rect::from_min_size(rect_before, vec2(Meter::WIDTH + 16.0, h));
            ui.painter()
                .rect_filled(r, 3.0, color::SIGNAL_HIGH.gamma_multiply(0.10));
        }
    });
    let mut shown = String::new();
    fmt_db(&mut shown, v);
    shown.push_str(" dB");
    let (_, typed) = readout_edit(ui, (id, "vol"), &shown, 70.0);
    if let Some(t) = typed
        .as_deref()
        .map(|t| t.trim().trim_end_matches("dB").trim().to_owned())
        .as_deref()
        .and_then(parse_db)
    {
        out = Some(t.clamp(-60.0, 12.0));
    }
    out
}

fn pills(ui: &mut Ui, cx: &mut Ctx, idx: usize, strip: &StripConfig, width: f32) {
    caption(ui, "SEND TO");
    ui.horizontal_wrapped(|ui| {
        ui.set_max_width(width);
        ui.spacing_mut().item_spacing = vec2(5.0, 5.0);
        for (b, bus) in cx.scene.buses.iter().enumerate() {
            let on = strip.routes.contains(&bus.id);
            let label = bus.id.clone();
            let r = toggle(ui, &label, on, color::ACCENT, vec2(34.0, 24.0))
                .on_hover_text(format!("{} ({})", bus.name, bus.id));
            if r.clicked() {
                cx.push(Action::Cmd(Command::SetRoute {
                    strip: StripIndex(idx as u16),
                    bus: BusIndex(b as u16),
                    enabled: !on,
                }));
            }
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn strip_card(
    ui: &mut Ui,
    cx: &mut Ctx,
    state: &mut UiState,
    meter: &mut MeterBallistics,
    idx: usize,
    strip: &StripConfig,
    avail_h: f32,
) {
    let is_mic = strip.kind == StripKind::Hardware;
    let w = if is_mic { MIC_W } else { APP_W };
    let inner = w - 12.0;
    let h = (avail_h - if is_mic { 168.0 } else { 196.0 }).clamp(110.0, 380.0);
    let target = Target::Strip(idx);
    let sidx = StripIndex(idx as u16);
    let hp = headphone_bus(cx.scene);
    panel(ui, false, |ui| {
        ui.set_width(inner);
        ui.set_min_height((avail_h - 16.0).max(0.0));
        ui.spacing_mut().item_spacing = vec2(6.0, 7.0);
        let (_, renamed) = name_label(ui, ("simple-strip", &strip.id), &strip.name, inner, false);
        if let Some(n) = renamed {
            cx.push(Action::Rename(target, n));
        }
        let current = strip.device.as_ref().map(|d| d.name.as_str());
        let active = cx.engine.and_then(|engine| {
            engine.links().iter().find(
                |link| matches!(link.role, ovra_engine::LinkRole::Input { strip } if strip == idx),
            )
        });
        let dev_note = active.map_or_else(
            || "Select an input".to_owned(),
            |link| trunc(&link.device, if is_mic { 40 } else { 24 }),
        );
        if let Some(p) = device_picker(
            ui,
            ("simple-dev", &strip.id),
            current,
            crate::widgets::device_fallback(cx.scene, target),
            &cx.devices.inputs,
            inner - 8.0,
        ) {
            cx.push(Action::Device(target, p));
        }
        ui.label(
            RichText::new(dev_note)
                .font(font::ui(10.0))
                .color(color::TEXT_DIM),
        );
        let live = if strip.routes.is_empty() {
            "LIVE  Not sent anywhere yet"
        } else {
            "LIVE  Your mic is on"
        };
        status_banner(
            ui,
            inner,
            if active.is_none() && !strip.mute {
                Status::Disconnected
            } else {
                status_of(strip.mute, false)
            },
            if is_mic { live } else { "LIVE" },
        );

        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            ui.vertical(|ui| {
                ui.set_width(70.0);
                caption(ui, "VOLUME");
                if let Some(db) = level_column(
                    ui,
                    &strip.id,
                    &strip.name,
                    strip.gain_db,
                    meter,
                    h,
                    strip.mute,
                ) {
                    cx.push(Action::Cmd(Command::SetStripGain { strip: sidx, db }));
                }
            });
            ui.vertical(|ui| {
                ui.set_width(inner - 82.0);
                if is_mic {
                    let hearing = hp.is_some_and(|b| strip.routes.contains(&cx.scene.buses[b].id));
                    if big_button(
                        ui,
                        "Hear myself",
                        if hearing {
                            "On. You hear your mic"
                        } else {
                            "Off"
                        },
                        hearing,
                        color::SIGNAL_LOW,
                        vec2(inner - 82.0, 46.0),
                        true,
                    )
                    .clicked()
                    {
                        if let Some(b) = hp {
                            cx.push(Action::Cmd(Command::SetRoute {
                                strip: sidx,
                                bus: BusIndex(b as u16),
                                enabled: !hearing,
                            }));
                        }
                    }
                    voice_preset(ui, cx, idx, strip, inner - 82.0);
                    let limiter = strip
                        .inserts
                        .iter()
                        .any(|i| is_limiter(&i.processor) && !i.bypass);
                    if limiter_chip(ui, limiter).clicked() {
                        cx.push(Action::ToggleLimiter(idx));
                    }
                }
                pills(ui, cx, idx, strip, inner - 82.0);
                ui.add_space(space::XS);
                let label = if strip.mute { "Muted" } else { "Mute" };
                if big_button(
                    ui,
                    label,
                    if strip.mute { "Click to unmute" } else { "" },
                    strip.mute,
                    color::SIGNAL_HIGH,
                    vec2(inner - 82.0, 38.0),
                    false,
                )
                .clicked()
                {
                    cx.push(Action::Cmd(Command::SetStripMute {
                        strip: sidx,
                        mute: !strip.mute,
                    }));
                }
            });
        });
        let _ = state;
    });
}

fn voice_preset(ui: &mut Ui, cx: &mut Ctx, idx: usize, strip: &StripConfig, width: f32) {
    caption(ui, "VOICE PRESET");
    let cur = cx
        .presets
        .get(&strip.id)
        .and_then(|id| VOICE_PRESETS.iter().find(|p| p.id == id));
    egui::ComboBox::from_id_salt(("voice-preset", &strip.id))
        .width(width - 8.0)
        .wrap_mode(egui::TextWrapMode::Truncate)
        .selected_text(
            RichText::new(cur.map_or("Choose a voice", |p| p.name)).font(font::semibold(12.0)),
        )
        .show_ui(ui, |ui| {
            ui.set_min_width(280.0);
            for p in VOICE_PRESETS {
                let selected = cur.is_some_and(|c| c.id == p.id);
                if ui
                    .selectable_label(selected, RichText::new(p.name).font(font::semibold(12.5)))
                    .clicked()
                {
                    cx.push(Action::ApplyPreset(idx, p.id.to_owned()));
                }
                ui.label(
                    RichText::new(p.description)
                        .font(font::ui(10.5))
                        .color(color::TEXT_DIM),
                );
                ui.add_space(4.0);
            }
        });
    if let Some(p) = cur {
        ui.add(
            egui::Label::new(
                RichText::new(p.description)
                    .font(font::ui(10.5))
                    .color(color::TEXT_DIM),
            )
            .wrap(),
        );
    }
}

fn bus_card(
    ui: &mut Ui,
    cx: &mut Ctx,
    meter: &mut MeterBallistics,
    idx: usize,
    bus: &BusConfig,
    avail_h: f32,
) {
    let inner = BUS_W - 12.0;
    let h = (avail_h - 224.0).clamp(110.0, 380.0);
    let bidx = BusIndex(idx as u16);
    let target = Target::Bus(idx);
    panel(ui, false, |ui| {
        ui.set_width(inner);
        ui.set_min_height((avail_h - 16.0).max(0.0));
        ui.spacing_mut().item_spacing = vec2(6.0, 7.0);
        let title = if bus.privacy {
            format!("{} (private)", bus.name)
        } else {
            bus.name.clone()
        };
        let (_, renamed) = name_label(ui, ("simple-bus", &bus.id), &bus.name, inner, false);
        if let Some(n) = renamed {
            cx.push(Action::Rename(target, n));
        }
        ui.label(
            RichText::new(if bus.privacy {
                title
            } else {
                format!("Output {}", bus.id)
            })
            .font(font::ui(10.5))
            .color(if bus.privacy {
                color::PRIVACY
            } else {
                color::TEXT_DIM
            }),
        );
        let current = bus.device.as_ref().map(|d| d.name.as_str());
        if let Some(p) = device_picker(
            ui,
            ("simple-bus-dev", &bus.id),
            current,
            crate::widgets::device_fallback(cx.scene, target),
            &cx.devices.outputs,
            inner - 8.0,
        ) {
            cx.push(Action::Device(target, p));
        }
        status_banner(ui, inner, status_of(bus.mute, bus.privacy), "LIVE");
        ui.vertical(|ui| {
            ui.set_width(70.0);
            caption(ui, "VOLUME");
            if let Some(db) = level_column(ui, &bus.id, &bus.name, bus.gain_db, meter, h, false) {
                cx.push(Action::Cmd(Command::SetBusGain { bus: bidx, db }));
            }
        });
        if bus.privacy && bus.mute {
            ui.horizontal(|ui| {
                if hold_to_open(ui, 36.0, &format!("Open private bus {}", bus.name)) {
                    cx.push(Action::OpenPrivacy(bidx));
                }
                ui.label(
                    RichText::new("Hold to open.\nNobody hears this until you do.")
                        .font(font::ui(10.5))
                        .color(color::TEXT_DIM),
                );
            });
        } else if big_button(
            ui,
            if bus.mute { "Muted" } else { "Mute" },
            "",
            bus.mute,
            color::SIGNAL_HIGH,
            vec2(inner - 8.0, 38.0),
            false,
        )
        .clicked()
        {
            cx.push(Action::Cmd(Command::SetBusMute {
                bus: bidx,
                mute: !bus.mute,
            }));
        }
    });
}

fn mics_row(
    ui: &mut Ui,
    cx: &mut Ctx,
    state: &mut UiState,
    meters: &mut Meters,
    h: f32,
    kind: StripKind,
) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        let scene = cx.scene;
        for (i, s) in scene
            .strips
            .iter()
            .enumerate()
            .filter(|(_, s)| s.kind == kind)
        {
            if let Some(m) = meters.strips.get_mut(i) {
                strip_card(ui, cx, state, m, i, s, h);
            }
        }
    });
}

fn outputs_row(ui: &mut Ui, cx: &mut Ctx, meters: &mut Meters, h: f32) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        let scene = cx.scene;
        for (i, b) in scene.buses.iter().enumerate() {
            if let Some(m) = meters.buses.get_mut(i) {
                bus_card(ui, cx, m, i, b, h);
            }
        }
    });
}

fn section(ui: &mut Ui, title: &str, subtitle: &str, add: impl FnOnce(&mut Ui)) {
    ui.vertical(|ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(title).font(font::semibold(14.0)));
            ui.label(
                RichText::new(subtitle)
                    .font(font::ui(11.0))
                    .color(color::TEXT_DIM),
            );
        });
        ui.add_space(space::XS);
        add(ui);
    });
}

/// The simple-mode surface.
pub fn simple_surface(ui: &mut Ui, cx: &mut Ctx, state: &mut UiState, meters: &mut Meters) {
    state.selection = Selection::None;
    let avail = ui.available_size();
    let h = (avail.y - 34.0).max(260.0);
    let scene = cx.scene;
    let has_apps = scene.strips.iter().any(|s| s.kind == StripKind::Virtual);

    if cx.bp == Breakpoint::Narrow {
        ui.horizontal(|ui| {
            for (tab, label) in [(Tab::Inputs, "Inputs"), (Tab::Buses, "Outputs")] {
                if toggle(ui, label, state.tab == tab, color::ACCENT, vec2(80.0, 26.0)).clicked() {
                    state.tab = tab;
                }
            }
        });
        ui.add_space(space::XS);
        ScrollArea::both()
            .auto_shrink([false, false])
            .show(ui, |ui| match state.tab {
                Tab::Inputs => {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = GAP;
                        mics_row(ui, cx, state, meters, h - 40.0, StripKind::Hardware);
                        mics_row(ui, cx, state, meters, h - 40.0, StripKind::Virtual);
                    });
                }
                Tab::Buses => outputs_row(ui, cx, meters, h - 40.0),
            });
        return;
    }

    ScrollArea::horizontal()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 22.0;
                section(ui, "Microphones", "Your voice", |ui| {
                    mics_row(ui, cx, state, meters, h, StripKind::Hardware)
                });
                if has_apps {
                    section(ui, "Apps and system", "Music, games, calls", |ui| {
                        mics_row(ui, cx, state, meters, h, StripKind::Virtual)
                    });
                }
                section(ui, "Outputs", "Where sound goes", |ui| {
                    outputs_row(ui, cx, meters, h)
                });
            });
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_prefers_privacy_wording() {
        assert_eq!(status_of(true, false), Status::Muted);
        assert_eq!(status_of(false, false), Status::Live);
        assert_eq!(status_of(true, true), Status::PrivateClosed);
        assert_eq!(status_of(false, true), Status::PrivateOpen);
    }
}
