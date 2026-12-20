//! Mini mode: one row with a meter, mute, and fader per strip and bus.

use egui::{vec2, Align2, ScrollArea, Ui};
use ovra_control::{BusIndex, Command, StripIndex};
use ovra_ui::tokens::{color, font};
use ovra_ui::{toggle, Fader, Meter};

use crate::actions::Action;
use crate::meters::Meters;
use crate::widgets::{trunc, Ctx};

pub const MINI_HEIGHT: f32 = 236.0;

pub fn mini_row(ui: &mut Ui, cx: &mut Ctx, meters: &mut Meters) {
    let h = (ui.available_height() - 58.0).clamp(80.0, 300.0);
    ScrollArea::horizontal()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                for (i, s) in cx.scene.strips.iter().enumerate() {
                    let sidx = StripIndex(i as u16);
                    ui.vertical(|ui| {
                        ui.set_width(48.0);
                        label(ui, &s.name, color::TEXT);
                        let mut db = s.gain_db;
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 3.0;
                            if Fader::new(&mut db, h)
                                .labels(false)
                                .name(&s.name)
                                .show(ui)
                                .changed()
                            {
                                cx.push(Action::Cmd(Command::SetStripGain { strip: sidx, db }));
                            }
                            if let Some(m) = meters.strips.get_mut(i) {
                                Meter::new(m, h).show(ui);
                            }
                        });
                        if toggle(ui, "M", s.mute, color::mute(), vec2(48.0, 20.0)).clicked() {
                            cx.push(Action::Cmd(Command::SetStripMute {
                                strip: sidx,
                                mute: !s.mute,
                            }));
                        }
                    });
                }
                ui.separator();
                for (i, b) in cx.scene.buses.iter().enumerate() {
                    let bidx = BusIndex(i as u16);
                    ui.vertical(|ui| {
                        ui.set_width(48.0);
                        label(ui, &b.id, color::ACCENT);
                        let mut db = b.gain_db;
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 3.0;
                            if Fader::new(&mut db, h)
                                .labels(false)
                                .name(&b.name)
                                .show(ui)
                                .changed()
                            {
                                cx.push(Action::Cmd(Command::SetBusGain { bus: bidx, db }));
                            }
                            if let Some(m) = meters.buses.get_mut(i) {
                                Meter::new(m, h).show(ui);
                            }
                        });
                        // A closed privacy bus cannot be unmuted here; it opens only
                        // from the full view with a press-and-hold.
                        let locked = b.privacy && b.mute;
                        if toggle(
                            ui,
                            if locked { "Lock" } else { "M" },
                            b.mute,
                            if locked {
                                color::PRIVACY
                            } else {
                                color::mute()
                            },
                            vec2(48.0, 20.0),
                        )
                        .clicked()
                            && !locked
                        {
                            cx.push(Action::Cmd(Command::SetBusMute {
                                bus: bidx,
                                mute: !b.mute,
                            }));
                        }
                    });
                }
            });
        });
}

fn label(ui: &mut Ui, text: &str, col: egui::Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(48.0, 14.0), egui::Sense::hover());
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        trunc(text, 8),
        font::semibold(10.0),
        col,
    );
}
