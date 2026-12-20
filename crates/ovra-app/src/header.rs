//! Application header: scene, snapshots, engine status, load, diagnostics,
//! privacy badges, and view controls.

use egui::{pos2, vec2, Align, Align2, Layout, RichText, Sense, Stroke, TextEdit, Ui};
use ovra_engine::{EngineHandle, LinkRole};
use ovra_scene::LatencyProfile;
use ovra_ui::tokens::{color, font, radius};
use ovra_ui::{privacy_badge, toggle};
use std::sync::atomic::Ordering;

use crate::actions::{Action, View};
use crate::widgets::{caption, Ctx, UiState};

/// DSP load as a percentage from the engine's permille reading.
pub fn load_percent(permille: u32) -> f32 {
    permille as f32 / 10.0
}

/// Estimated link latency: the largest input link plus the largest output
/// link, in milliseconds.
pub fn link_latency_ms(engine: &EngineHandle) -> f32 {
    let mut input = 0.0_f32;
    let mut output = 0.0_f32;
    for l in engine.links() {
        let ms = l.stats.latency_ms(l.device_rate);
        match l.role {
            LinkRole::Input { .. } => input = input.max(ms),
            LinkRole::Output { .. } => output = output.max(ms),
        }
    }
    input + output
}

fn profile_name(p: LatencyProfile) -> &'static str {
    match p {
        LatencyProfile::Safe => "Safe",
        LatencyProfile::Balanced => "Balanced",
        LatencyProfile::Performance => "Performance",
    }
}

fn wordmark(ui: &mut Ui, mark: egui::TextureId) {
    let (rect, _) = ui.allocate_exact_size(vec2(74.0, 28.0), Sense::hover());
    let p = ui.painter();
    p.image(
        mark,
        egui::Rect::from_center_size(pos2(rect.left() + 10.0, rect.center().y), vec2(21.0, 21.0)),
        egui::Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        egui::Color32::WHITE,
    );
    p.text(
        pos2(rect.left() + 27.0, rect.center().y),
        Align2::LEFT_CENTER,
        "Ovra",
        font::semibold(17.0),
        color::TEXT,
    );
}

fn load_bar(ui: &mut Ui, engine: Option<&EngineHandle>) {
    let (permille, peak) = engine.map_or((0, 0), |e| {
        (
            e.stats().load_permille.load(Ordering::Relaxed),
            e.stats().peak_load_permille.load(Ordering::Relaxed),
        )
    });
    let (rect, resp) = ui.allocate_exact_size(vec2(96.0, 22.0), Sense::hover());
    let pct = load_percent(permille);
    let col = if pct < 50.0 {
        color::SIGNAL_LOW
    } else if pct < 80.0 {
        color::SIGNAL_MID
    } else {
        color::SIGNAL_HIGH
    };
    let bar = egui::Rect::from_min_size(
        pos2(rect.left() + 28.0, rect.center().y - 3.0),
        vec2(rect.width() - 28.0, 6.0),
    );
    let p = ui.painter();
    p.text(
        pos2(rect.left(), rect.center().y),
        Align2::LEFT_CENTER,
        "DSP",
        font::semibold(10.0),
        color::TEXT_DIM,
    );
    p.rect_filled(bar, 3.0, color::LINE);
    let w = (pct / 100.0).clamp(0.0, 1.0) * bar.width();
    p.rect_filled(
        egui::Rect::from_min_size(bar.min, vec2(w, bar.height())),
        3.0,
        col,
    );
    let pk = (load_percent(peak) / 100.0).clamp(0.0, 1.0) * bar.width();
    p.line_segment(
        [
            pos2(bar.left() + pk, bar.top() - 2.0),
            pos2(bar.left() + pk, bar.bottom() + 2.0),
        ],
        Stroke::new(1.0, color::TEXT_DIM),
    );
    resp.on_hover_text(format!(
        "DSP load {pct:.0}% (peak {:.0}%)",
        load_percent(peak)
    ));
}

fn diagnostics(ui: &mut Ui, cx: &Ctx) {
    ui.set_min_width(420.0);
    caption(ui, "ENGINE");
    let Some(e) = cx.engine else {
        ui.label(RichText::new("Engine is not running.").color(color::TEXT_DIM));
        return;
    };
    let s = e.stats();
    let mono = |t: String| RichText::new(t).font(font::mono(11.0));
    ui.label(mono(format!(
        "clock {}  |  {} Hz  |  callbacks {}  |  underruns {}  |  peak load {:.0}%",
        e.clock_device(),
        e.sample_rate(),
        s.callbacks.load(Ordering::Relaxed),
        s.underruns.load(Ordering::Relaxed),
        load_percent(s.peak_load_permille.load(Ordering::Relaxed)),
    )));
    ui.add_space(6.0);
    caption(ui, "DEVICE LINKS");
    egui::Grid::new("links")
        .num_columns(5)
        .spacing([14.0, 4.0])
        .show(ui, |ui| {
            for h in ["Link", "Device", "Latency", "Drift", "Fill"] {
                ui.label(RichText::new(h).font(font::ui(10.0)).color(color::TEXT_DIM));
            }
            ui.end_row();
            for l in e.links() {
                let name = match l.role {
                    LinkRole::Input { strip } => cx
                        .scene
                        .strips
                        .get(strip)
                        .map_or("input".into(), |s| format!("In {}", s.name)),
                    LinkRole::Output { bus } => cx
                        .scene
                        .buses
                        .get(bus)
                        .map_or("output".into(), |b| format!("Out {}", b.id)),
                };
                ui.label(RichText::new(name).font(font::ui(11.0)));
                ui.label(RichText::new(crate::widgets::trunc(&l.device, 28)).font(font::ui(11.0)));
                ui.label(mono(format!("{:.1} ms", l.stats.latency_ms(l.device_rate))));
                ui.label(mono(format!(
                    "{:+} ppm",
                    l.stats.correction_ppm.load(Ordering::Relaxed)
                )));
                ui.label(mono(format!("{}", l.stats.fill.load(Ordering::Relaxed))));
                ui.end_row();
            }
        });
}

#[allow(clippy::too_many_arguments)]
pub fn header(
    ui: &mut Ui,
    cx: &mut Ctx,
    state: &mut UiState,
    undo: bool,
    redo: bool,
    zoom: f32,
    mini: bool,
    running: bool,
    mark: egui::TextureId,
) {
    let compact = cx.bp.is_compact();
    let w = ui.available_width();
    let wide = w >= 1100.0;
    let medium = w >= 940.0;
    let roomy = w >= 640.0;
    let advanced = cx.advanced;
    ui.horizontal_centered(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        wordmark(ui, mark);
        if !advanced || mini {
            if let Some(engine) = cx.engine.filter(|_| w > 460.0) {
                crate::widgets::dot(ui, color::SIGNAL_LOW);
                ui.label(
                    RichText::new(format!("{:.1} kHz", engine.sample_rate() as f32 / 1000.0))
                        .font(font::mono(11.0))
                        .color(color::TEXT_DIM),
                );
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                view_picker(
                    ui,
                    cx,
                    if mini {
                        View::Mini
                    } else if state.mixer {
                        View::Mixer
                    } else {
                        View::Voice
                    },
                );
                for b in cx.scene.buses.iter().filter(|b| b.privacy && !b.mute) {
                    privacy_badge(ui, &b.id, true);
                }
            });
            return;
        }
        ui.label(
            RichText::new(&cx.scene.name)
                .font(font::semibold(13.0))
                .color(color::TEXT_DIM),
        );
        ui.separator();

        // Snapshot picker with capture and recall.
        if roomy && advanced {
            let snaps: Vec<String> = cx.scene.snapshots.iter().map(|s| s.name.clone()).collect();
            egui::ComboBox::from_id_salt("snapshots")
                .width(120.0)
                .selected_text(RichText::new("Snapshots").font(font::ui(12.0)))
                .show_ui(ui, |ui| {
                    if snaps.is_empty() {
                        ui.label(RichText::new("No snapshots yet").color(color::TEXT_DIM));
                    }
                    for n in &snaps {
                        if ui
                            .selectable_label(false, n)
                            .on_hover_text("Recall (privacy buses stay closed)")
                            .clicked()
                        {
                            cx.push(Action::Recall(n.clone()));
                        }
                    }
                });
            let cap = ui.add(egui::Button::new(
                RichText::new("Capture").font(font::ui(12.0)),
            ));
            egui::Popup::from_toggle_button_response(&cap)
                .width(220.0)
                .show(|ui| {
                    caption(ui, "SNAPSHOT NAME");
                    let r = ui.add(
                        TextEdit::singleline(&mut state.snap_name)
                            .hint_text("Podcast")
                            .desired_width(190.0),
                    );
                    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if (ui.button("Save snapshot").clicked() || enter)
                        && !state.snap_name.trim().is_empty()
                    {
                        cx.push(Action::Capture(state.snap_name.trim().to_owned()));
                        state.snap_name.clear();
                        ui.close();
                    }
                });
        }
        if roomy && advanced {
            ui.separator();
        }

        // Latency profile and engine status.
        let status_col = if running {
            color::SIGNAL_LOW
        } else {
            color::SIGNAL_HIGH
        };
        crate::widgets::dot(ui, status_col);
        let rate = cx
            .engine
            .map_or(cx.scene.engine.sample_rate, |e| e.sample_rate());
        let latency = cx.engine.map_or(0.0, link_latency_ms);
        let text = if running {
            format!("{:.1} kHz", rate as f32 / 1000.0)
        } else {
            "Engine stopped".into()
        };
        ui.label(RichText::new(text).font(font::mono(11.5)));
        ui.label(
            RichText::new(profile_name(cx.scene.engine.profile))
                .font(font::semibold(11.5))
                .color(color::ACCENT),
        );
        if running && wide && !compact {
            ui.label(
                RichText::new(format!("{latency:.1} ms link"))
                    .font(font::mono(11.5))
                    .color(color::TEXT_DIM),
            );
        }
        if advanced {
            let diag = ui.add(egui::Button::new(
                RichText::new("Diagnostics").font(font::ui(12.0)),
            ));
            egui::Popup::from_toggle_button_response(&diag)
                .width(440.0)
                .show(|ui| diagnostics(ui, cx));
        }

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            view_picker(ui, cx, View::Advanced);
            if wide {
                if toggle(ui, "+", false, color::ACCENT, vec2(24.0, 24.0))
                    .on_hover_text("Zoom in (Ctrl +)")
                    .clicked()
                {
                    cx.push(Action::SetZoom(zoom + ovra_ui::theme::ZOOM_STEP * 2.0));
                }
                ui.label(
                    RichText::new(format!("{:.0}%", zoom * 100.0))
                        .font(font::mono(11.0))
                        .color(color::TEXT_DIM),
                );
                if toggle(ui, "-", false, color::ACCENT, vec2(24.0, 24.0))
                    .on_hover_text("Zoom out (Ctrl -)")
                    .clicked()
                {
                    cx.push(Action::SetZoom(zoom - ovra_ui::theme::ZOOM_STEP * 2.0));
                }
            }
            if medium {
                ui.separator();
                if toggle(ui, "Redo", false, color::ACCENT, vec2(40.0, 24.0))
                    .on_hover_text("Redo (Ctrl+Y)")
                    .clicked()
                    && redo
                {
                    cx.push(Action::Redo);
                }
                if toggle(ui, "Undo", false, color::ACCENT, vec2(40.0, 24.0))
                    .on_hover_text("Undo (Ctrl+Z)")
                    .clicked()
                    && undo
                {
                    cx.push(Action::Undo);
                }
            }
            if medium {
                ui.separator();
                load_bar(ui, cx.engine);
            }
            for b in cx.scene.buses.iter().filter(|b| b.privacy) {
                privacy_badge(ui, &b.id, !b.mute);
            }
        });
    });
    let _ = radius::PANEL;
}

fn view_picker(ui: &mut Ui, cx: &mut Ctx, current: View) {
    egui::ComboBox::from_id_salt("view")
        .selected_text(format!("{current:?}"))
        .width(100.0)
        .show_ui(ui, |ui| {
            for view in [View::Voice, View::Mixer, View::Advanced, View::Mini] {
                if ui
                    .selectable_label(current == view, format!("{view:?}"))
                    .clicked()
                {
                    cx.push(Action::SetView(view));
                }
            }
            ui.separator();
            if ui.button("Rescan devices").clicked() {
                cx.push(Action::RescanDevices);
                ui.close();
            }
        });
}
