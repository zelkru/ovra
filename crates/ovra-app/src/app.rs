//! The application shell: session ownership, frame loop, shortcuts, and the
//! translation of interface actions into session calls.

use std::time::Duration;

use egui::{Frame, Margin, Modifiers, RichText, Vec2, ViewportCommand, WindowLevel};
use ovra_engine::{Session, SlotOwner};
use ovra_scene::DeviceRef;
use ovra_ui::tokens::{color, font};
use ovra_ui::{theme, Breakpoint};

use crate::actions::{Action, Selection, Target, View};
use crate::drawer::{drawer, DRAWER_HEIGHT};
use crate::header::header;
use crate::meters::Meters;
use crate::mini::{mini_row, MINI_HEIGHT};
use crate::panels::mixing_surface;
use crate::params_panel::ParamPanel;
use crate::settings::{scene_path, Settings};
use crate::simple::simple_surface;
use crate::toast::{Kind, Toasts};
use crate::voice;
use crate::widgets::{Ctx, Devices, UiState};

pub const MIN_WIDTH: f32 = 560.0;
pub const MIN_HEIGHT: f32 = 380.0;
const MINI_MIN: Vec2 = Vec2::new(320.0, 180.0);

pub struct OvraApp {
    #[cfg(windows)]
    tray: Option<crate::tray::Tray>,
    mark: egui::TextureHandle,
    session: Session,
    meters: Meters,
    devices: Devices,
    toasts: Toasts,
    settings: Settings,
    state: UiState,
    start_error: Option<String>,
    mini_applied: bool,
    normal_size: Vec2,
    window_size: Vec2,
    title: String,
    params: Option<ParamPanel>,
    pending_note: Option<String>,
}

fn load_session() -> (Session, Option<String>, Vec<(String, String)>) {
    let path = scene_path();
    let _ = std::fs::create_dir_all(path.parent().unwrap_or(std::path::Path::new(".")));
    if path.exists() {
        match Session::open(&path) {
            Ok(s) => return (s, None, Vec::new()),
            Err(e) => {
                let bak = path.with_extension("toml.bak");
                let _ = std::fs::rename(&path, &bak);
                let (scene, applied) = voice::first_run_scene();
                let mut s = Session::new(scene, Some(path));
                let _ = s.save();
                return (
                    s,
                    Some(format!(
                        "Scene could not be read ({e}). A backup was kept as {}",
                        bak.display()
                    )),
                    applied,
                );
            }
        }
    }
    let (scene, applied) = voice::first_run_scene();
    let mut s = Session::new(scene, Some(path));
    let _ = s.save();
    (s, None, applied)
}

impl OvraApp {
    pub fn new(cc: &eframe::CreationContext<'_>, settings: Settings) -> Self {
        let ctx = &cc.egui_ctx;
        theme::install(ctx);
        let icon = crate::icon();
        let image = egui::ColorImage::from_rgba_unmultiplied(
            [icon.width as usize, icon.height as usize],
            &icon.rgba,
        );
        let mark = ctx.load_texture("ovra-mark", image, egui::TextureOptions::LINEAR);
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        theme::set_zoom(ctx, settings.zoom);

        let (mut session, load_note, applied) = load_session();
        let mut settings = settings;
        for (strip, preset) in applied {
            settings.presets.insert(strip, preset);
        }
        settings.save();
        let start_error = session.start().err().map(|e| e.to_string());
        let mut toasts = Toasts::default();
        if let Some(n) = load_note {
            toasts.push(ctx, Kind::Warn, n);
        }
        let normal_size = Vec2::new(settings.width, settings.height);
        let mut state = UiState::default();
        // OVRA_SELECT=strip:N or bus:N opens the drawer at start (used for screenshots).
        if let Ok(v) = std::env::var("OVRA_SELECT") {
            let (kind, n) = v.split_once(':').unwrap_or(("", "0"));
            let n = n.parse().unwrap_or(0);
            state.selection = match kind {
                "strip" => Selection::Strip(n),
                "bus" => Selection::Bus(n),
                _ => Selection::None,
            };
            state.drawer_open = state.selection != Selection::None;
        }
        Self {
            #[cfg(windows)]
            tray: crate::tray::Tray::new(cc),
            mark,
            session,
            meters: Meters::default(),
            devices: Devices::scan(),
            toasts,
            state,
            start_error,
            mini_applied: false,
            normal_size,
            window_size: normal_size,
            settings,
            title: "Ovra".into(),
            params: None,
            pending_note: None,
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        ctx.input_mut(|i| {
            if i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, egui::Key::Z) {
                actions.push(Action::Redo);
            }
            if i.consume_key(Modifiers::COMMAND, egui::Key::Z) {
                actions.push(Action::Undo);
            }
            if i.consume_key(Modifiers::COMMAND, egui::Key::Y) {
                actions.push(Action::Redo);
            }
            if i.consume_key(Modifiers::COMMAND, egui::Key::S) {
                actions.push(Action::Save);
            }
            let z = self.settings.zoom;
            if i.consume_key(Modifiers::COMMAND, egui::Key::Equals)
                || i.consume_key(Modifiers::COMMAND, egui::Key::Plus)
            {
                actions.push(Action::SetZoom(z + theme::ZOOM_STEP * 2.0));
            }
            if i.consume_key(Modifiers::COMMAND, egui::Key::Minus) {
                actions.push(Action::SetZoom(z - theme::ZOOM_STEP * 2.0));
            }
            if i.consume_key(Modifiers::COMMAND, egui::Key::Num0) {
                actions.push(Action::SetZoom(1.0));
            }
        });
    }

    fn handle_events(&mut self, ctx: &egui::Context) {
        use ovra_control::Event;
        for e in self.session.tick() {
            match e {
                Event::Rejected { reason } => self.toasts.push(ctx, Kind::Error, reason),
                Event::Xrun { device, .. } => {
                    self.toasts
                        .push(ctx, Kind::Warn, format!("Audio glitch on {device}"))
                }
                Event::DeviceLost { device } => {
                    self.toasts
                        .push(ctx, Kind::Warn, format!("Device lost: {device}"))
                }
                Event::DeviceRestored { device } => {
                    self.toasts
                        .push(ctx, Kind::Info, format!("Device restored: {device}"))
                }
                Event::PrivacyBusOpened { bus } => {
                    let id = self
                        .session
                        .scene()
                        .buses
                        .get(bus.0 as usize)
                        .map_or("bus", |b| b.id.as_str())
                        .to_owned();
                    self.toasts
                        .push(ctx, Kind::Warn, format!("Privacy bus {id} is open"));
                }
                Event::Started { .. } | Event::Stopped => {}
            }
        }
    }

    fn apply(&mut self, ctx: &egui::Context, actions: Vec<Action>) {
        for a in actions {
            let result = match a {
                Action::Cmd(c) => self.session.apply(c),
                Action::OpenPrivacy(b) => self.session.open_privacy_bus(b),
                Action::Device(t, dev) => {
                    let dev = dev.map(DeviceRef::named);
                    self.session.edit_structure(|s| match t {
                        Target::Strip(i) => {
                            if let Some(x) = s.strips.get_mut(i) {
                                x.device = dev;
                            }
                        }
                        Target::Bus(i) => {
                            if let Some(x) = s.buses.get_mut(i) {
                                x.device = dev;
                            }
                        }
                    })
                }
                Action::Rename(t, name) => self.session.edit_structure(|s| match t {
                    Target::Strip(i) => {
                        if let Some(x) = s.strips.get_mut(i) {
                            x.name = name;
                        }
                    }
                    Target::Bus(i) => {
                        if let Some(x) = s.buses.get_mut(i) {
                            x.name = name;
                        }
                    }
                }),
                Action::AddInsert(t, p) => self.session.edit_structure(|s| {
                    let slots = match t {
                        Target::Strip(i) => s.strips.get_mut(i).map(|x| &mut x.inserts),
                        Target::Bus(i) => s.buses.get_mut(i).map(|x| &mut x.inserts),
                    };
                    if let Some(slots) = slots {
                        slots.push(ovra_scene::InsertSlot::new(p));
                    }
                }),
                Action::RemoveInsert(t, idx) => self.session.edit_structure(|s| {
                    let slots = match t {
                        Target::Strip(i) => s.strips.get_mut(i).map(|x| &mut x.inserts),
                        Target::Bus(i) => s.buses.get_mut(i).map(|x| &mut x.inserts),
                    };
                    if let Some(slots) = slots {
                        if idx < slots.len() {
                            slots.remove(idx);
                        }
                    }
                }),
                Action::SetInsert {
                    target,
                    index,
                    bypass,
                    mix,
                } => self.session.edit_structure(|s| {
                    let slots = match target {
                        Target::Strip(i) => s.strips.get_mut(i).map(|x| &mut x.inserts),
                        Target::Bus(i) => s.buses.get_mut(i).map(|x| &mut x.inserts),
                    };
                    if let Some(slot) = slots.and_then(|v| v.get_mut(index)) {
                        slot.bypass = bypass;
                        slot.mix = mix.clamp(0.0, 1.0);
                    }
                }),
                Action::Capture(name) => {
                    self.session.capture_snapshot(&name);
                    self.toasts
                        .push(ctx, Kind::Info, format!("Snapshot \"{name}\" saved"));
                    Ok(())
                }
                Action::Recall(name) => self.session.recall_snapshot(&name),
                Action::Undo => self.session.undo().map(|_| ()),
                Action::Redo => self.session.redo().map(|_| ()),
                Action::Save => {
                    let r = self.session.save();
                    if r.is_ok() {
                        self.toasts.push(ctx, Kind::Info, "Scene saved");
                    }
                    r
                }
                Action::Retry => {
                    self.devices = Devices::scan();
                    match self.session.start() {
                        Ok(()) => {
                            self.start_error = None;
                            Ok(())
                        }
                        Err(e) => {
                            self.start_error = Some(e.to_string());
                            Ok(())
                        }
                    }
                }
                Action::SetZoom(z) => {
                    self.settings.zoom = theme::clamp_zoom(z);
                    theme::set_zoom(ctx, self.settings.zoom);
                    self.settings.save();
                    Ok(())
                }
                Action::EditPlugin(t, slot) => {
                    self.open_plugin_editor(t, slot);
                    Ok(())
                }
                Action::ApplyPreset(i, id) => {
                    let mut ok = false;
                    let r = self.session.edit_structure(|s| {
                        if let Some(strip) = s.strips.get_mut(i) {
                            ok = voice::apply_voice_preset(strip, &id);
                        }
                    });
                    if ok {
                        if let Some(strip) = self.session.scene().strips.get(i) {
                            self.settings.presets.insert(strip.id.clone(), id);
                            self.settings.save();
                        }
                    } else if r.is_ok() {
                        self.toasts.push(ctx, Kind::Error, "Unknown voice preset");
                    }
                    r
                }
                Action::ToggleLimiter(i) => self.session.edit_structure(|s| {
                    if let Some(strip) = s.strips.get_mut(i) {
                        match strip
                            .inserts
                            .iter_mut()
                            .find(|x| voice::is_limiter(&x.processor))
                        {
                            Some(slot) => slot.bypass = !slot.bypass,
                            None => voice::ensure_limiter(strip),
                        }
                    }
                }),
                Action::SetView(view) => {
                    self.settings.mini = view == View::Mini;
                    self.settings.advanced = view == View::Advanced;
                    self.settings.mixer = view == View::Mixer;
                    if !self.settings.advanced {
                        self.state.drawer_open = false;
                    }
                    self.settings.save();
                    Ok(())
                }
                Action::RescanDevices => {
                    self.devices = Devices::scan();
                    Ok(())
                }
                Action::Error(m) => {
                    self.toasts.push(ctx, Kind::Error, m);
                    Ok(())
                }
            };
            if let Err(e) = result {
                self.toasts.push(ctx, Kind::Error, e.to_string());
            }
        }
        // Keep the selection valid after structural edits.
        let (ns, nb) = (
            self.session.scene().strips.len(),
            self.session.scene().buses.len(),
        );
        match self.state.selection {
            Selection::Strip(i) if i >= ns => self.state.selection = Selection::None,
            Selection::Bus(i) if i >= nb => self.state.selection = Selection::None,
            _ => {}
        }
    }

    /// Opens the editing surface for a plugin insert.
    ///
    /// SWITCH-OVER POINT: replace the body with `PluginControl::open_editor(title)`
    /// to open the native editor, and call `session.for_each_plugin(|c| c.idle())`
    /// once per frame (see `service_plugins`).
    fn open_plugin_editor(&mut self, t: Target, slot: usize) {
        let owner = match t {
            Target::Strip(i) => SlotOwner::Strip(i),
            Target::Bus(i) => SlotOwner::Bus(i),
        };
        let title = match t {
            Target::Strip(i) => self
                .session
                .scene()
                .strips
                .get(i)
                .and_then(|s| s.inserts.get(slot)),
            Target::Bus(i) => self
                .session
                .scene()
                .buses
                .get(i)
                .and_then(|b| b.inserts.get(slot)),
        }
        .map_or_else(
            || "Plugin".to_owned(),
            |s| crate::inserts::processor_name(&s.processor),
        );
        match self.session.plugin_mut(owner, slot) {
            Some(c) => self.params = Some(ParamPanel::new(t, slot, title, c.params())),
            None => {
                self.pending_note = Some(
                    "This plugin is not running (it failed to load or the engine is stopped)"
                        .into(),
                )
            }
        }
    }

    /// Per-frame plugin servicing and the parameter panel.
    fn service_plugins(&mut self, ctx: &egui::Context) {
        // SWITCH-OVER POINT: call `self.session.for_each_plugin(|c| c.idle());` here.
        let Some(panel) = self.params.as_mut() else {
            return;
        };
        let (changes, closed) = panel.show(ctx);
        let owner = match panel.target {
            Target::Strip(i) => SlotOwner::Strip(i),
            Target::Bus(i) => SlotOwner::Bus(i),
        };
        let slot = panel.slot;
        if let Some(c) = self.session.plugin_mut(owner, slot) {
            for (id, v) in changes {
                c.set_param(id, v);
            }
        }
        if closed {
            self.params = None;
        }
    }

    fn sync_window(&mut self, ctx: &egui::Context) {
        if self.settings.mini != self.mini_applied {
            self.mini_applied = self.settings.mini;
            if self.settings.mini {
                self.normal_size = self.window_size;
                let w = (ctx.content_rect().width())
                    .clamp(MINI_MIN.x, 900.0)
                    .max(560.0);
                ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(MINI_MIN));
                ctx.send_viewport_cmd(ViewportCommand::InnerSize(Vec2::new(w, MINI_HEIGHT)));
                ctx.send_viewport_cmd(ViewportCommand::WindowLevel(WindowLevel::AlwaysOnTop));
            } else {
                ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(Vec2::new(
                    MIN_WIDTH, MIN_HEIGHT,
                )));
                ctx.send_viewport_cmd(ViewportCommand::InnerSize(self.normal_size));
                ctx.send_viewport_cmd(ViewportCommand::WindowLevel(WindowLevel::Normal));
            }
        }
        if !self.settings.mini {
            if let Some(r) = ctx.input(|i| i.viewport().inner_rect) {
                self.window_size = r.size();
            }
        }
        let open_private = self
            .session
            .scene()
            .buses
            .iter()
            .any(|b| b.privacy && !b.mute);
        let title = if open_private {
            "Ovra (private bus open)"
        } else {
            "Ovra"
        };
        if self.title != title {
            self.title = title.to_owned();
            ctx.send_viewport_cmd(ViewportCommand::Title(self.title.clone()));
        }
    }
}

impl eframe::App for OvraApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        let c = color::CANVAS;
        [
            c.r() as f32 / 255.0,
            c.g() as f32 / 255.0,
            c.b() as f32 / 255.0,
            1.0,
        ]
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // eframe skips painting hidden windows. Keep autosave, graph
        // retirement and device events independent of meter redraws.
        #[cfg(windows)]
        if let Some(tray) = &self.tray {
            tray.update(ctx);
        }
        self.handle_events(ctx);
        ctx.request_repaint_after(Duration::from_millis(250));
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let dt = ctx.input(|i| i.stable_dt).clamp(0.001, 0.1);
        let mut meters_active = self.meters.update(&self.session, dt);
        self.sync_window(&ctx);

        let mut actions = Vec::new();
        self.shortcuts(&ctx, &mut actions);

        let width = ctx.content_rect().width();
        let bp = Breakpoint::for_width(width);
        let running = self.session.is_running();
        let (undo, redo) = (self.session.can_undo(), self.session.can_redo());
        let mini = self.settings.mini;
        let zoom = self.settings.zoom;

        // Borrow the session read-only for the frame; changes go through actions.
        let mut cx = Ctx {
            scene: self.session.scene(),
            engine: self.session.engine(),
            devices: &self.devices,
            bp,
            advanced: self.settings.advanced,
            mixer: self.settings.mixer,
            presets: &self.settings.presets,
            actions,
        };
        let state = &mut self.state;
        let meters = &mut self.meters;
        let start_error = self.start_error.clone();

        let pad = Margin::symmetric(14, 8);
        egui::Panel::top("header")
            .exact_size(52.0)
            .show_separator_line(false)
            .frame(Frame::new().fill(color::SURFACE).inner_margin(pad))
            .show(ui, |ui| {
                header(
                    ui,
                    &mut cx,
                    state,
                    undo,
                    redo,
                    zoom,
                    mini,
                    running,
                    self.mark.id(),
                );
            });

        if !running && !mini {
            egui::Panel::top("banner")
                .show_separator_line(false)
                .frame(
                    Frame::new()
                        .fill(color::SIGNAL_HIGH.gamma_multiply(0.14))
                        .inner_margin(Margin::symmetric(14, 6)),
                )
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "Audio engine is not running: {}",
                                start_error
                                    .as_deref()
                                    .unwrap_or("no audio devices could be opened")
                            ))
                            .font(font::ui(12.0))
                            .color(color::SIGNAL_HIGH),
                        );
                        if ui.button("Retry").clicked() {
                            cx.push(Action::Retry);
                        }
                        if ui.button("Rescan devices").clicked() {
                            cx.push(Action::RescanDevices);
                        }
                    });
                });
        }

        let advanced = self.settings.advanced;
        let docked = advanced
            && bp == Breakpoint::Full
            && state.drawer_open
            && state.selection != Selection::None
            && !mini;
        if docked {
            egui::Panel::bottom("drawer")
                .exact_size(DRAWER_HEIGHT)
                .show_separator_line(false)
                .frame(
                    Frame::new()
                        .fill(color::SURFACE)
                        .inner_margin(Margin::symmetric(14, 10)),
                )
                .show(ui, |ui| drawer(ui, &mut cx, state, meters));
        }

        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(color::CANVAS)
                    .inner_margin(Margin::symmetric(14, 10)),
            )
            .show(ui, |ui| {
                if mini {
                    mini_row(ui, &mut cx, meters);
                } else if !advanced && !cx.mixer {
                    crate::monitor::surface(ui, &mut cx, meters);
                } else if !advanced {
                    simple_surface(ui, &mut cx, state, meters);
                } else {
                    mixing_surface(ui, &mut cx, state, meters);
                }
            });

        // Compact layouts show the drawer as an overlay.
        if advanced && !docked && state.drawer_open && state.selection != Selection::None && !mini {
            let screen = ctx.content_rect();
            let h = DRAWER_HEIGHT.min(screen.height() * 0.7);
            egui::Area::new(egui::Id::NULL.with("drawer-overlay"))
                .order(egui::Order::Foreground)
                .fixed_pos(egui::pos2(screen.left() + 8.0, screen.bottom() - h - 8.0))
                .show(&ctx, |ui| {
                    Frame::new()
                        .fill(color::SURFACE)
                        .stroke(egui::Stroke::new(1.0, color::LINE))
                        .corner_radius(ovra_ui::tokens::radius::PANEL)
                        .inner_margin(Margin::symmetric(14, 10))
                        .shadow(egui::epaint::Shadow {
                            offset: [0, 10],
                            blur: 30,
                            spread: 0,
                            color: egui::Color32::from_black_alpha(160),
                        })
                        .show(ui, |ui| {
                            ui.set_width(screen.width() - 16.0 - 28.0);
                            ui.set_height(h - 20.0);
                            drawer(ui, &mut cx, state, meters);
                        });
                });
        }

        let actions = std::mem::take(&mut cx.actions);
        let _ = cx;
        self.apply(&ctx, actions);
        self.service_plugins(&ctx);
        if let Some(n) = self.pending_note.take() {
            self.toasts.push(&ctx, Kind::Warn, n);
        }
        self.toasts.show(&ctx);

        meters_active |= self.toasts.is_active();
        if meters_active {
            ctx.request_repaint();
        }
    }

    fn on_exit(&mut self) {
        if !self.settings.mini {
            self.settings.width = self.window_size.x;
            self.settings.height = self.window_size.y;
        } else {
            self.settings.width = self.normal_size.x;
            self.settings.height = self.normal_size.y;
        }
        self.settings.save();
        let _ = self.session.save();
        self.session.stop();
    }
}
